use std::path::Path;

use git_core::{BlobContent, Cancel, ChangeStatus, Git, GraphOptions, RefKind, Session};

struct Fixture {
    git: Git,
    dir: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let git = Git::discover().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let f = Self { git, dir };
        f.run(&["init", "-q", "-b", "main"]);
        for (k, v) in [
            ("user.name", "Ann"),
            ("user.email", "ann@example.invalid"),
            ("commit.gpgsign", "false"),
            ("tag.gpgsign", "false"),
            ("core.autocrlf", "false"),
        ] {
            f.run(&["config", k, v]);
        }
        f
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn run(&self, args: &[&str]) -> String {
        let out = self.git.run(self.path(), args).expect("git");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    fn write(&self, file: &str, text: &str) {
        std::fs::write(self.path().join(file), text).unwrap();
    }

    fn commit(&self, file: &str, text: &str, msg: &str) -> String {
        self.write(file, text);
        self.run(&["add", "-A"]);
        self.run(&["commit", "-q", "-m", msg]);
        self.run(&["rev-parse", "HEAD"])
    }

    /// main: c1 - c2 ------- merge
    ///             \        /
    /// feature:     f1 -- f2      plus tag v1 on c1 and a stash on main.
    fn history() -> Self {
        let f = Self::new();
        f.commit("a.txt", "one\n", "c1");
        f.run(&["tag", "-a", "v1", "-m", "release"]);
        f.commit("a.txt", "one\ntwo\n", "c2");
        f.run(&["checkout", "-q", "-b", "feature"]);
        f.commit("b.txt", "bee\n", "f1: add b");
        f.run(&["mv", "b.txt", "c.txt"]);
        f.run(&["commit", "-q", "-m", "f2: rename b"]);
        f.run(&["checkout", "-q", "main"]);
        f.run(&["merge", "-q", "--no-ff", "-m", "Merge feature", "feature"]);
        f.write("a.txt", "dirty\n");
        f.run(&["stash", "push", "-q", "-m", "wip"]);
        f
    }

    fn session(&self) -> Session {
        Session::open(self.git.clone(), self.path()).unwrap().0
    }
}

mod compare {
    use super::*;
    use git_core::{ChangeStatus::*, Error};

    fn files(c: &git_core::Comparison) -> Vec<(&str, ChangeStatus)> {
        c.files
            .iter()
            .map(|f| (f.path.as_str(), f.status))
            .collect()
    }

    #[test]
    fn diverged_branches() {
        let f = Fixture::new();
        let root = f.commit("common", "root", "root");
        f.run(&["branch", "topic"]);
        let main = f.commit("left", "left", "main");
        f.run(&["switch", "topic"]);
        f.commit("right", "one", "topic");
        let tip = f.commit("right", "two", "again");
        let s = f.session();
        let c = s.compare("main", Some("refs/heads/topic"), false).unwrap();
        assert_eq!((c.ahead, c.behind), (2, 1));
        assert_eq!(c.merge_base.as_ref(), Some(&root));
        assert_eq!(c.base, main);
        assert_eq!(c.to.as_ref(), Some(&tip));
        assert_eq!(files(&c), [("left", Deleted), ("right", Added)]);
        let split = s.compare("main", Some("topic"), true).unwrap();
        assert_eq!(split.base, root);
        assert_eq!(files(&split), [("right", Added)]);
    }

    #[test]
    fn committed_rename_with_edit() {
        let f = Fixture::new();
        f.write("gone", "removed\n");
        let base = f.commit("old", "first\nsecond\n", "base");
        f.run(&["mv", "old", "new"]);
        f.run(&["rm", "gone"]);
        f.write("new", "first\nsecond\nthird\n");
        let tip = f.commit("added", "added\n", "move");
        let s = f.session();
        let c = s.compare("HEAD~1", Some(&tip), false).unwrap();
        assert_eq!(c.from, base);
        assert_eq!(
            files(&c),
            [("added", Added), ("gone", Deleted), ("new", Renamed)]
        );
        let stats = s.compare_stats(&base, Some(&tip)).unwrap();
        assert_eq!((stats.added, stats.removed), (2, 1));
        let rename = &c.files[2];
        assert_eq!(rename.old_path.as_deref(), Some("old"));
        let d = s
            .compare_file(&base, Some(&tip), &rename.path, rename.old_path.as_deref())
            .unwrap();
        assert!(matches!(d.old, BlobContent::Text { text } if text == "first\nsecond\n"));
        assert!(matches!(d.new, BlobContent::Text { text } if text == "first\nsecond\nthird\n"));
    }

    #[test]
    fn working_tree_preserves_index() {
        let f = Fixture::new();
        for name in ["staged", "unstaged", "deleted", "old", "cached"] {
            f.write(name, name);
        }
        let base = f.commit(".gitignore", "ignored\n", "base");
        f.write("staged", "new");
        f.run(&["add", "staged"]);
        f.write("unstaged", "changed");
        std::fs::remove_file(f.path().join("deleted")).unwrap();
        std::fs::rename(f.path().join("old"), f.path().join("new")).unwrap();
        f.run(&["rm", "--cached", "cached"]);
        f.write("ignored", "ignored");
        let special = "a space \u{e9} [a].txt";
        f.write(special, "one\ntwo\n");
        let status = f.run(&["status", "--porcelain"]);
        let index = || std::fs::read(f.path().join(".git/index")).unwrap();
        let before = index();
        let s = f.session();
        let c = s.compare("HEAD", None, false).unwrap();
        assert_eq!(c.to, None);
        assert_eq!(
            files(&c),
            [
                (special, Added),
                ("deleted", Deleted),
                ("new", Renamed),
                ("staged", Modified),
                ("unstaged", Modified)
            ]
        );
        assert_eq!(c.files[2].old_path.as_deref(), Some("old"));
        let stats = s.compare_stats(&base, None).unwrap();
        assert!(
            stats
                .files
                .iter()
                .any(|file| file.path == special && file.added == Some(2))
        );
        let d = s.compare_file(&base, None, special, None).unwrap();
        assert!(matches!(d.old, BlobContent::Missing));
        assert!(matches!(d.new, BlobContent::Text { text } if text == "one\ntwo\n"));
        assert_eq!(index(), before);
        assert_eq!(f.run(&["status", "--porcelain"]), status);
    }

    #[test]
    fn revisions_and_unrelated_histories() {
        let f = Fixture::new();
        let root = f.commit("first", "first", "root");
        f.run(&["tag", "-a", "release", "-m", "version"]);
        f.run(&["switch", "--orphan", "other"]);
        f.commit("second", "second", "unrelated");
        let s = f.session();
        for rev in ["", "unknown", "-x"] {
            assert!(matches!(
                s.compare(rev, Some("HEAD"), false),
                Err(Error::Refused(_))
            ));
        }
        let c = s.compare("release", Some("HEAD"), true).unwrap();
        assert_eq!(c.from, root);
        assert_eq!(c.base, root);
        assert_eq!(c.merge_base, None);
        assert_eq!(files(&c), [("first", Deleted), ("second", Added)]);
    }

    #[test]
    fn missing_index_stays_missing() {
        let f = Fixture::new();
        f.commit("tracked", "same", "base");
        let index = f.path().join(".git/index");
        std::fs::remove_file(&index).unwrap();
        f.write("new", "new");
        let c = f.session().compare("HEAD", None, false).unwrap();
        assert_eq!(files(&c), [("new", Added)]);
        assert!(!index.exists());
    }

    #[test]
    fn bare_repository_refuses_working_tree() {
        let f = Fixture::new();
        f.run(&["init", "--bare", "bare.git"]);
        let s = Session::open(f.git.clone(), &f.path().join("bare.git"))
            .unwrap()
            .0;
        assert!(
            matches!(s.compare("HEAD", None, false), Err(Error::Refused(msg)) if msg.contains("bare"))
        );
    }

    #[test]
    fn disk_paths_and_symlinks() {
        let f = Fixture::new();
        let root = f.commit("file", "contents", "root");
        let s = f.session();
        assert!(matches!(
            s.compare_file(&root, None, "../outside", None),
            Err(Error::Refused(_))
        ));
        assert!(matches!(
            s.compare_file(&root, None, "missing/file", None)
                .unwrap()
                .new,
            BlobContent::Missing
        ));
        #[cfg(unix)]
        use std::os::unix::fs::symlink;
        #[cfg(windows)]
        use std::os::windows::fs::symlink_file as symlink;
        if symlink("file", f.path().join("link")).is_ok() {
            let d = s.compare_file(&root, None, "link", None).unwrap();
            assert!(matches!(d.new, BlobContent::Text { text } if text == "file"));
        }
    }
}

#[test]
fn working_file_requires_an_existing_repo_path() {
    let f = Fixture::new();
    let s = f.session();
    std::fs::create_dir(f.path().join("dir")).unwrap();
    f.write("dir/a & b.txt", "text");
    let file = s.working_file("dir/a & b.txt").unwrap();
    assert_eq!(file, f.path().join("dir").join("a & b.txt"));
    #[cfg(windows)]
    assert!(!file.to_str().unwrap().contains('/'));
    assert!(matches!(
        s.working_file("missing"),
        Err(git_core::Error::Refused(_))
    ));
    for path in ["", "../x", file.to_str().unwrap()] {
        assert!(s.working_file(path).is_err());
    }
}

#[test]
fn working_file_refuses_a_link_outside_the_repo() {
    let f = Fixture::new();
    let base = f.commit("base", "base", "base");
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("x"), "outside").unwrap();
    let link = f.path().join("link");
    #[cfg(windows)]
    let created = std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-Command",
            "New-Item -ItemType Junction -Path $env:LINK_PATH -Target $env:LINK_TARGET",
        ])
        .env("LINK_PATH", &link)
        .env("LINK_TARGET", outside.path())
        .output()
        .is_ok_and(|out| out.status.success());
    #[cfg(unix)]
    let created = std::os::unix::fs::symlink(outside.path(), &link).is_ok();
    if created {
        assert!(matches!(
            f.session().compare_file(&base, None, "link/x", None),
            Err(git_core::Error::Refused(_))
        ));
        assert!(link.join("x").is_file());
        assert!(matches!(
            f.session().working_file("link/x"),
            Err(git_core::Error::Refused(_))
        ));
    }
}

#[test]
fn graph_rows_have_refs_and_lanes() {
    let f = Fixture::history();
    let s = f.session();
    let summary = s.load_graph(&GraphOptions::default()).unwrap();
    // 5 commits + 1 stash.
    assert_eq!(summary.total_rows, 6);
    assert_eq!(summary.max_cols, 2);

    let rows = s.graph_rows(0, 100).unwrap();
    assert_eq!(rows.len(), 6);
    assert!(rows[0].is_stash);
    assert_eq!(rows[0].refs[0].kind, RefKind::Stash);
    let merge = &rows[1];
    assert_eq!(merge.summary, "Merge feature");
    assert_eq!(merge.parent_count, 2);
    assert_eq!(summary.head_row, Some(1));
    assert!(merge.refs.iter().any(|r| r.name == "main" && r.is_head));
    let tagged = rows.iter().find(|r| r.summary == "c1").unwrap();
    assert!(
        tagged
            .refs
            .iter()
            .any(|r| r.kind == RefKind::Tag && r.name == "v1")
    );
    // Paging returns the same rows.
    let page = s.graph_rows(3, 2).unwrap();
    assert_eq!(page[0].oid, rows[3].oid);
    assert_eq!(page[1].passes, rows[4].passes);
}

#[test]
fn graph_options_filter_refs() {
    let f = Fixture::history();
    f.run(&["checkout", "-q", "-b", "side", "HEAD~1"]);
    f.commit("s.txt", "side\n", "s1");
    f.run(&["checkout", "-q", "main"]);
    let s = f.session();

    let all = s.load_graph(&GraphOptions::default()).unwrap().total_rows;
    let hidden = s
        .load_graph(&GraphOptions {
            hidden_refs: vec!["refs/heads/side".into()],
            ..Default::default()
        })
        .unwrap()
        .total_rows;
    assert_eq!(hidden, all - 1);

    let solo = s
        .load_graph(&GraphOptions {
            solo_refs: vec!["refs/heads/side".into()],
            ..Default::default()
        })
        .unwrap();
    // side = s1 + c2 + c1, no stash.
    assert_eq!(solo.total_rows, 3);
    assert!(s.graph_rows(0, 10).unwrap().iter().all(|r| !r.is_stash));
}

#[test]
fn refs_are_listed() {
    let f = Fixture::history();
    let refs = f.session().refs().unwrap();
    assert_eq!(refs.head_branch.as_deref(), Some("main"));
    let names: Vec<_> = refs.local.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, ["feature", "main"]);
    assert_eq!(refs.tags[0].name, "v1");
    assert_eq!(refs.stashes.len(), 1);
    assert!(refs.stashes[0].message.contains("wip"));
}

#[test]
fn search_finds_commits() {
    let f = Fixture::history();
    let s = f.session();
    s.load_graph(&GraphOptions::default()).unwrap();
    let rows = s.graph_rows(0, 100).unwrap();
    let summaries = |hits: Vec<u32>| -> Vec<String> {
        hits.iter()
            .map(|&i| rows[i as usize].summary.clone())
            .collect()
    };
    assert_eq!(summaries(s.search("message:f1").unwrap()), ["f1: add b"]);
    assert_eq!(summaries(s.search("file:c.txt").unwrap()), ["f2: rename b"]);
    assert_eq!(summaries(s.search("change:two").unwrap()), ["c2"]);
    let c1 = rows.iter().find(|r| r.summary == "c1").unwrap();
    assert_eq!(
        summaries(s.search(&format!("commit:{}", &c1.oid[..8])).unwrap()),
        ["c1"]
    );
    assert_eq!(s.search("author:nobody").unwrap(), Vec::<u32>::new());
    assert_eq!(s.search("@me").unwrap().len(), 6);
}

#[test]
fn commit_details_and_diffs() {
    let f = Fixture::history();
    let s = f.session();
    let f2 = f.run(&["rev-parse", "feature"]);
    let d = s.commit_details(&f2).unwrap();
    assert_eq!(d.summary, "f2: rename b");
    assert_eq!(d.author.name, "Ann");
    assert_eq!(d.files.len(), 1);
    assert_eq!(d.files[0].status, ChangeStatus::Renamed);
    assert_eq!(d.files[0].old_path.as_deref(), Some("b.txt"));

    let c2 = f.run(&["rev-parse", "main~1"]);
    let diff = s.file_diff(&c2, "a.txt", None).unwrap();
    assert!(matches!(diff.old, BlobContent::Text { ref text } if text == "one\n"));
    assert!(matches!(diff.new, BlobContent::Text { ref text } if text == "one\ntwo\n"));

    let root = f.run(&["rev-list", "--max-parents=0", "HEAD"]);
    let d = s.commit_details(&root).unwrap();
    assert_eq!(d.files[0].status, ChangeStatus::Added);
    assert!(matches!(
        s.file_diff(&root, "a.txt", None).unwrap().old,
        BlobContent::Missing
    ));
}

#[test]
fn commit_stats_count_lines() {
    let f = Fixture::history();
    let s = f.session();

    // c2 appends one line to a.txt.
    let c2 = f.run(&["rev-parse", "main~1"]);
    let st = s.commit_stats(&c2).unwrap();
    assert_eq!((st.added, st.removed), (1, 0));
    assert_eq!(st.files[0].path, "a.txt");

    // A pure rename is reported under its new path with no line changes.
    let f2 = f.run(&["rev-parse", "feature"]);
    let st = s.commit_stats(&f2).unwrap();
    assert_eq!(st.files.len(), 1);
    assert_eq!(st.files[0].path, "c.txt");
    assert_eq!((st.added, st.removed), (0, 0));

    let root = f.run(&["rev-list", "--max-parents=0", "HEAD"]);
    let st = s.commit_stats(&root).unwrap();
    assert_eq!((st.added, st.removed), (1, 0));

    std::fs::write(f.path().join("x.bin"), [0u8, 1, 2]).unwrap();
    std::fs::write(f.path().join("a.txt"), "one\n").unwrap();
    f.run(&["add", "-A"]);
    f.run(&["commit", "-q", "-m", "bin"]);
    let st = s.commit_stats(&f.run(&["rev-parse", "HEAD"])).unwrap();
    assert_eq!((st.added, st.removed), (0, 1));
    let bin = st.files.iter().find(|f| f.path == "x.bin").unwrap();
    assert_eq!((bin.added, bin.removed), (None, None));
}

#[test]
fn binary_and_image_blobs() {
    let f = Fixture::new();
    std::fs::write(f.path().join("x.bin"), [0u8, 1, 2]).unwrap();
    std::fs::write(f.path().join("x.png"), [0x89, b'P', b'N', b'G', 0]).unwrap();
    f.run(&["add", "-A"]);
    f.run(&["commit", "-q", "-m", "blobs"]);
    let head = f.run(&["rev-parse", "HEAD"]);
    let s = f.session();
    assert!(
        matches!(s.file_at(&head, "x.bin").unwrap(), BlobContent::Binary { size } if size == 3)
    );
    assert!(
        matches!(s.file_at(&head, "x.png").unwrap(), BlobContent::Image { ref data_url, .. } if data_url.starts_with("data:image/png;base64,"))
    );
}

#[test]
fn file_history_follows_renames_and_blame() {
    let f = Fixture::history();
    let s = f.session();
    let head = f.run(&["rev-parse", "feature"]);
    let h = s.file_history(&head, "c.txt").unwrap();
    let summaries: Vec<_> = h.iter().map(|e| e.summary.as_str()).collect();
    assert_eq!(summaries, ["f2: rename b", "f1: add b"]);
    assert_eq!(h[1].path, "b.txt");

    let main = f.run(&["rev-parse", "main"]);
    let blame = s.blame(&main, "a.txt").unwrap();
    let texts: Vec<_> = blame.lines.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(texts, ["one", "two"]);
    let who: Vec<_> = blame
        .lines
        .iter()
        .map(|l| blame.commits[l.commit as usize].summary.as_str())
        .collect();
    assert_eq!(who, ["c1", "c2"]);
}

#[test]
fn reads_blobs_missing_from_a_partial_clone() {
    let f = Fixture::history();
    f.run(&["config", "uploadpack.allowFilter", "true"]);
    let target = tempfile::tempdir().unwrap();
    let dest = target.path().join("partial");
    let url = format!("file://{}", f.path().display()).replace('\\', "/");
    let out = f
        .git
        .run(
            target.path(),
            [
                "clone",
                "-q",
                "--filter=blob:none",
                "--no-checkout",
                &url,
                dest.to_str().unwrap(),
            ],
        )
        .unwrap();
    assert!(out.status.success());

    let s = Session::open(f.git.clone(), &dest).unwrap().0;
    let c2 = f.run(&["rev-parse", "main~1"]);
    let diff = s.file_diff(&c2, "a.txt", None).unwrap();
    assert!(matches!(diff.new, BlobContent::Text { ref text } if text == "one\ntwo\n"));
}

#[test]
fn rejects_option_like_revisions() {
    let f = Fixture::history();
    assert!(f.session().blame("--output=x", "a.txt").is_err());
}

#[test]
fn init_and_clone() {
    let f = Fixture::history();
    let target = tempfile::tempdir().unwrap();
    let fresh = target.path().join("fresh");
    git_core::init_repo(&f.git, &fresh).unwrap();
    assert!(fresh.join(".git").is_dir());

    let dest = target.path().join("copy");
    let url = f.path().to_str().unwrap().to_owned();
    git_core::clone_repo(&f.git, &url, &dest, &Cancel::default(), |_| {}).unwrap();
    let s = Session::open(f.git.clone(), &dest).unwrap().0;
    assert_eq!(s.refs().unwrap().head_branch.as_deref(), Some("main"));

    let err = git_core::clone_repo(
        &f.git,
        "Z:/definitely/missing",
        &target.path().join("bad"),
        &Cancel::default(),
        |_| {},
    );
    assert!(err.is_err());

    let cancel = Cancel::default();
    cancel.cancel();
    let err = git_core::clone_repo(&f.git, &url, &target.path().join("c"), &cancel, |_| {});
    assert!(matches!(err, Err(git_core::Error::Cancelled)));
    assert!(!target.path().join("c").exists());
}

mod working_tree {
    use super::Fixture;
    use git_core::{
        CommitOptions, DiffSide, Error, FileStatus, HunkSelection, LineAction, LineKind,
        StashAction, StashOptions,
    };

    fn lines(f: &Fixture, file: &str) -> String {
        std::fs::read_to_string(f.path().join(file)).unwrap()
    }

    /// Indices of the changed lines in hunk 0 whose text contains `needle`.
    fn pick(diff: &git_core::WorkingDiff, needle: &str) -> Vec<HunkSelection> {
        let picked = diff.hunks[0]
            .lines
            .iter()
            .enumerate()
            .filter(|(_, l)| l.kind != LineKind::Context && l.text.contains(needle))
            .map(|(i, _)| i as u32)
            .collect();
        vec![HunkSelection {
            hunk: 0,
            lines: Some(picked),
        }]
    }

    #[test]
    fn status_lists_staged_unstaged_and_untracked() {
        let f = Fixture::new();
        f.commit("a.txt", "one\n", "c1");
        f.write("a.txt", "two\n");
        f.write("new.txt", "n\n");
        f.write("staged.txt", "s\n");
        f.run(&["add", "staged.txt"]);
        let s = f.session();
        let st = s.status().unwrap();
        assert_eq!(st.branch.as_deref(), Some("main"));
        assert_eq!(st.staged.len(), 1);
        assert_eq!(st.staged[0].status, FileStatus::Added);
        let unstaged: Vec<_> = st.unstaged.iter().map(|f| (&*f.path, f.status)).collect();
        assert!(unstaged.contains(&("a.txt", FileStatus::Modified)));
        assert!(unstaged.contains(&("new.txt", FileStatus::Untracked)));
    }

    #[test]
    fn working_texts_include_context_between_hunks() {
        let f = Fixture::new();
        let old = "first\n1\n2\n3\n4\n5\n6\n7\n8\nlast";
        let new = "start\n1\n2\n3\n4\n5\n6\n7\n8\nend";
        f.commit("a", old, "c1");
        f.write("a", new);
        let s = f.session();
        assert_eq!(
            s.working_diff(DiffSide::Unstaged, "a", None)
                .unwrap()
                .hunks
                .len(),
            2
        );
        let texts = s
            .working_texts(DiffSide::Unstaged, "a", None)
            .unwrap()
            .unwrap();
        assert_eq!(texts.old, old);
        assert_eq!(texts.new, new);
    }

    #[test]
    fn working_texts_follow_staged_rename() {
        let f = Fixture::new();
        f.commit("a", "unchanged line\nold\n", "c1");
        f.run(&["mv", "a", "b"]);
        f.write("b", "unchanged line\nnew\n");
        f.run(&["add", "b"]);
        let texts = f
            .session()
            .working_texts(DiffSide::Staged, "b", Some("a"))
            .unwrap()
            .unwrap();
        assert_eq!(texts.old, "unchanged line\nold");
        assert_eq!(texts.new, "unchanged line\nnew");
    }

    #[test]
    fn working_texts_for_untracked_file() {
        let f = Fixture::new();
        f.write("a", "new\n");
        let texts = f
            .session()
            .working_texts(DiffSide::Unstaged, "a", None)
            .unwrap()
            .unwrap();
        assert_eq!(texts.old, "");
        assert_eq!(texts.new, "new");
    }

    #[test]
    fn working_texts_strip_crlf() {
        let f = Fixture::new();
        f.run(&["config", "core.autocrlf", "false"]);
        f.commit("a", "one\r\ntwo\r\n", "c1");
        f.write("a", "one\r\nthree\r\n");
        let texts = f
            .session()
            .working_texts(DiffSide::Unstaged, "a", None)
            .unwrap()
            .unwrap();
        assert_eq!(texts.old, "one\ntwo");
        assert_eq!(texts.new, "one\nthree");
    }

    #[test]
    fn working_texts_skip_large_diffs() {
        let f = Fixture::new();
        f.write("a", &"x".repeat(512 * 1024));
        assert!(
            f.session()
                .working_texts(DiffSide::Unstaged, "a", None)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn stage_and_unstage_selected_lines() {
        let f = Fixture::new();
        f.commit("a.txt", "a\nb\nc\n", "c1");
        f.write("a.txt", "a\nB1\nc\nadded\n");
        let s = f.session();

        let diff = s.working_diff(DiffSide::Unstaged, "a.txt", None).unwrap();
        assert_eq!(diff.hunks.len(), 1);
        s.apply_lines(
            "a.txt",
            None,
            LineAction::Stage,
            &pick(&diff, "added"),
            &diff.diff_id,
        )
        .unwrap();
        assert_eq!(f.run(&["show", ":a.txt"]), "a\nb\nc\nadded");
        // The working tree is untouched.
        assert_eq!(lines(&f, "a.txt"), "a\nB1\nc\nadded\n");

        let staged = s.working_diff(DiffSide::Staged, "a.txt", None).unwrap();
        s.apply_lines(
            "a.txt",
            None,
            LineAction::Unstage,
            &pick(&staged, "added"),
            &staged.diff_id,
        )
        .unwrap();
        assert_eq!(f.run(&["show", ":a.txt"]), "a\nb\nc");
    }

    #[test]
    fn stale_diff_is_refused() {
        let f = Fixture::new();
        f.commit("a.txt", "a\n", "c1");
        f.write("a.txt", "b\n");
        let s = f.session();
        let diff = s.working_diff(DiffSide::Unstaged, "a.txt", None).unwrap();
        f.write("a.txt", "c\n");
        let all = vec![HunkSelection {
            hunk: 0,
            lines: None,
        }];
        let err = s.apply_lines("a.txt", None, LineAction::Stage, &all, &diff.diff_id);
        assert!(matches!(err, Err(Error::Stale)));
    }

    #[test]
    fn discard_selected_lines() {
        let f = Fixture::new();
        f.commit("a.txt", "a\nb\nc\n", "c1");
        f.write("a.txt", "a\nkeep\nb\nc\ndrop\n");
        let s = f.session();
        let diff = s.working_diff(DiffSide::Unstaged, "a.txt", None).unwrap();
        s.apply_lines(
            "a.txt",
            None,
            LineAction::Discard,
            &pick(&diff, "drop"),
            &diff.diff_id,
        )
        .unwrap();
        assert_eq!(lines(&f, "a.txt"), "a\nkeep\nb\nc\n");
    }

    #[test]
    fn crlf_files_stage_partially() {
        let f = Fixture::new();
        f.commit("w.txt", "a\r\nb\r\n", "c1");
        f.write("w.txt", "a\r\nx\r\nb\r\ny\r\n");
        let s = f.session();
        let diff = s.working_diff(DiffSide::Unstaged, "w.txt", None).unwrap();
        s.apply_lines(
            "w.txt",
            None,
            LineAction::Stage,
            &pick(&diff, "y"),
            &diff.diff_id,
        )
        .unwrap();
        let out = f.git.run(f.path(), ["show", ":w.txt"]).unwrap().stdout;
        assert_eq!(out, b"a\r\nb\r\ny\r\n");
    }

    #[test]
    fn autocrlf_stages_lf_into_index() {
        let f = Fixture::new();
        f.run(&["config", "core.autocrlf", "true"]);
        f.commit("w.txt", "a\r\nb\r\n", "c1");
        f.write("w.txt", "a\r\nx\r\nb\r\ny\r\n");
        let s = f.session();
        let diff = s.working_diff(DiffSide::Unstaged, "w.txt", None).unwrap();
        s.apply_lines(
            "w.txt",
            None,
            LineAction::Stage,
            &pick(&diff, "x"),
            &diff.diff_id,
        )
        .unwrap();
        let out = f.git.run(f.path(), ["show", ":w.txt"]).unwrap().stdout;
        assert_eq!(out, b"a\nx\nb\n");
        assert_eq!(lines(&f, "w.txt"), "a\r\nx\r\nb\r\ny\r\n");
    }

    #[test]
    fn untracked_file_stages_partially() {
        let f = Fixture::new();
        f.commit("a.txt", "a\n", "c1");
        f.write("new.txt", "one\ntwo\n");
        let s = f.session();
        let diff = s.working_diff(DiffSide::Unstaged, "new.txt", None).unwrap();
        assert!(diff.untracked);
        s.apply_lines(
            "new.txt",
            None,
            LineAction::Stage,
            &pick(&diff, "one"),
            &diff.diff_id,
        )
        .unwrap();
        assert_eq!(f.run(&["show", ":new.txt"]), "one");
    }

    #[test]
    fn stage_unstage_discard_files() {
        let f = Fixture::new();
        f.commit("a.txt", "a\n", "c1");
        f.write("a.txt", "b\n");
        std::fs::create_dir(f.path().join("dir")).unwrap();
        f.write("dir/u.txt", "u\n");
        let s = f.session();

        s.stage(&[]).unwrap();
        assert_eq!(s.status().unwrap().staged.len(), 2);
        s.unstage(&["a.txt".into()]).unwrap();
        let st = s.status().unwrap();
        assert_eq!(st.staged.len(), 1);
        s.unstage(&[]).unwrap();
        let st = s.status().unwrap();
        assert!(st.staged.is_empty());

        s.discard(&st.unstaged).unwrap();
        assert!(s.status().unwrap().is_clean());
        assert_eq!(lines(&f, "a.txt"), "a\n");
        assert!(!f.path().join("dir").exists());
    }

    #[test]
    fn bulk_actions_only_touch_selected_paths() {
        let f = Fixture::new();
        f.commit("[a].txt", "original\n", "first");
        f.commit("a.txt", "original\n", "second");
        f.write("a.txt", "keep\n");
        f.write("[a].txt", "changed\n");
        f.write("new.txt", "new\n");
        let s = f.session();
        let paths = vec!["[a].txt".into(), "new.txt".into()];
        s.stage(&paths).unwrap();
        let status = s.status().unwrap();
        assert_eq!(status.staged.len(), 2);
        assert_eq!(status.unstaged[0].path, "a.txt");
        s.unstage(&paths).unwrap();
        s.stash_push(&StashOptions {
            message: Some("selected files".into()),
            include_untracked: true,
            paths: paths.clone(),
        })
        .unwrap();
        assert_eq!(lines(&f, "a.txt"), "keep\n");
        assert_eq!(lines(&f, "[a].txt"), "original\n");
        assert!(!f.path().join("new.txt").exists());
        let stash = &s.refs().unwrap().stashes[0];
        assert!(stash.message.contains("selected files"));
        s.stash_action(0, &stash.oid, StashAction::Pop).unwrap();
        let mut selected = s.status().unwrap().unstaged;
        selected.retain(|file| paths.contains(&file.path));
        assert_eq!(selected.len(), 2);
        s.discard(&selected).unwrap();
        assert_eq!(lines(&f, "a.txt"), "keep\n");
        assert_eq!(lines(&f, "[a].txt"), "original\n");
        assert!(!f.path().join("new.txt").exists());
    }

    #[test]
    fn unstage_in_unborn_repo() {
        let f = Fixture::new();
        f.write("a.txt", "a\n");
        let s = f.session();
        s.stage(&[]).unwrap();
        s.unstage(&[]).unwrap();
        let st = s.status().unwrap();
        assert!(st.staged.is_empty());
        assert_eq!(st.unstaged[0].status, FileStatus::Untracked);
    }

    #[test]
    fn commit_and_amend() {
        let f = Fixture::new();
        f.write("a.txt", "a\n");
        let s = f.session();
        assert_eq!(s.head_message().unwrap(), None);
        s.stage(&[]).unwrap();
        let r = s
            .commit(
                "First\n\nBody",
                &CommitOptions {
                    amend: false,
                    signoff: true,
                },
            )
            .unwrap();
        assert_eq!(r.oid, f.run(&["rev-parse", "HEAD"]));
        let msg = s.head_message().unwrap().unwrap();
        assert!(msg.starts_with("First\n\nBody"));
        assert!(msg.contains("Signed-off-by: Ann <ann@example.invalid>"));

        let r2 = s
            .commit(
                "Reworded",
                &CommitOptions {
                    amend: true,
                    signoff: false,
                },
            )
            .unwrap();
        assert_ne!(r.oid, r2.oid);
        assert_eq!(f.run(&["rev-list", "--count", "HEAD"]), "1");
        assert!(s.commit("  \n", &CommitOptions::default()).is_err());
    }

    #[test]
    fn stash_can_leave_untracked_files_in_place() {
        let f = Fixture::new();
        f.commit("a.txt", "a\n", "c1");
        f.write("a.txt", "b\n");
        f.write("u.txt", "u\n");
        let s = f.session();
        s.stash_push(&StashOptions {
            include_untracked: false,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(lines(&f, "a.txt"), "a\n");
        assert_eq!(lines(&f, "u.txt"), "u\n");
        assert_eq!(s.refs().unwrap().stashes.len(), 1);
    }

    #[test]
    fn stash_push_and_actions_check_oid() {
        let f = Fixture::new();
        f.commit("a.txt", "a\n", "c1");
        f.write("a.txt", "b\n");
        f.write("u.txt", "u\n");
        let s = f.session();
        s.stash_push(&StashOptions {
            message: Some("mine".into()),
            include_untracked: true,
            paths: vec![],
        })
        .unwrap();
        assert!(s.status().unwrap().is_clean());

        let stashes = s.refs().unwrap().stashes;
        assert_eq!(stashes.len(), 1);
        assert!(stashes[0].message.contains("mine"));
        let oid = stashes[0].oid.clone();
        let wrong = "0".repeat(40);
        assert!(matches!(
            s.stash_action(0, &wrong, StashAction::Drop),
            Err(Error::Stale)
        ));
        s.stash_action(0, &oid, StashAction::Pop).unwrap();
        assert_eq!(lines(&f, "a.txt"), "b\n");
        assert_eq!(lines(&f, "u.txt"), "u\n");
        assert!(s.refs().unwrap().stashes.is_empty());
    }

    #[test]
    fn ignore_appends_pattern() {
        let f = Fixture::new();
        f.commit(".gitignore", "x", "c1");
        f.write("build.log", "l\n");
        let s = f.session();
        s.ignore("*.log").unwrap();
        assert_eq!(lines(&f, ".gitignore"), "x\n*.log\n");
        let st = s.status().unwrap();
        assert!(st.unstaged.iter().all(|f| f.path != "build.log"));
    }
}

#[test]
fn watcher_reports_worktree_and_ref_changes() {
    use std::sync::mpsc;
    use std::time::Duration;

    let f = Fixture::new();
    f.commit("a.txt", "a\n", "c1");
    f.write(".gitignore", "*.log\n");
    let s = f.session();
    let (tx, rx) = mpsc::channel();
    let _w = s.watch(move |c| tx.send(c).unwrap()).unwrap();
    std::thread::sleep(Duration::from_millis(300));

    let next = || {
        rx.recv_timeout(Duration::from_secs(5))
            .expect("change event")
    };
    let drain = || while rx.recv_timeout(Duration::from_millis(600)).is_ok() {};
    drain();

    f.write("a.txt", "b\n");
    assert!(next().worktree);
    drain();

    f.write("ignored.log", "x\n");
    assert!(rx.recv_timeout(Duration::from_millis(1000)).is_err());

    f.run(&["branch", "other"]);
    let mut refs = false;
    while let Ok(c) = rx.recv_timeout(Duration::from_millis(1500)) {
        refs |= c.refs;
    }
    assert!(refs);
}

#[test]
fn refs_state_changes_only_with_refs() {
    let f = Fixture::history();
    let first = f.run(&["rev-parse", "HEAD~1"]);
    let s = f.session();
    let mut last = s.refs_state().unwrap();
    let mut changed = |what: &str| {
        let now = s.refs_state().unwrap();
        let changed = now != last;
        last = now;
        assert_eq!(s.refs_state().unwrap(), last, "unstable after {what}");
        changed
    };

    f.write("a.txt", "edited\n");
    f.run(&["add", "a.txt"]);
    f.run(&["update-ref", "refs/trellis/undo/1/index", &first]);
    std::fs::write(f.path().join(".git/FETCH_HEAD"), "x").unwrap();
    assert!(!changed("edits, undo pins and an empty fetch"));

    f.run(&["stash"]);
    f.run(&["stash", "list"]);
    assert!(changed("stash"));
    f.run(&["stash", "drop", "stash@{1}"]);
    assert!(changed("dropping an older stash"));

    let worktree = f.path().join(".git/linked");
    let worktree = worktree.to_str().unwrap();
    for args in [
        &["branch", "other"][..],
        &["branch", "-f", "other", &first],
        &["update-ref", "refs/remotes/origin/main", &first],
        &["tag", "v2"],
        &["checkout", "-q", "other"],
        &["checkout", "-q", "--detach"],
        &["remote", "add", "origin", "https://example.invalid/x"],
        &["config", "branch.main.remote", "origin"],
        &["worktree", "add", "--detach", worktree],
        &["worktree", "lock", worktree],
        &["worktree", "unlock", worktree],
    ] {
        f.run(args);
        assert!(changed(&args.join(" ")), "missed {args:?}");
    }
    std::fs::remove_dir_all(worktree).unwrap();
    assert!(changed("deleting a worktree's folder"));
}

#[test]
fn graph_generation_increases() {
    let f = Fixture::history();
    let s = f.session();
    let load = || s.load_graph(&GraphOptions::default()).unwrap().generation;
    assert!(load() < load());
}

mod branches_and_history {
    use super::Fixture;
    use git_core::{
        CheckoutTarget, Error, MergeChunk, MergeMode, OpControl, OpKind, ResetMode, Resolution,
    };

    fn head(f: &Fixture) -> String {
        f.run(&["rev-parse", "HEAD"])
    }

    fn branch(f: &Fixture) -> String {
        f.run(&["branch", "--show-current"])
    }

    #[test]
    fn create_checkout_rename_delete() {
        let f = Fixture::new();
        let c1 = f.commit("a.txt", "a\n", "c1");
        let s = f.session();

        s.create_branch("topic", &c1, false).unwrap();
        assert_eq!(branch(&f), "main");
        s.create_branch("other", &c1, true).unwrap();
        assert_eq!(branch(&f), "other");
        s.checkout(&CheckoutTarget::Local {
            name: "topic".into(),
        })
        .unwrap();
        assert_eq!(branch(&f), "topic");
        s.rename_branch("other", "renamed").unwrap();
        s.delete_branch("renamed", false).unwrap();
        let refs = s.refs().unwrap();
        let names: Vec<_> = refs.local.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, ["main", "topic"]);

        s.checkout(&CheckoutTarget::Detached { oid: c1.clone() })
            .unwrap();
        assert_eq!(branch(&f), "");
        assert_eq!(s.refs().unwrap().head_branch, None);
    }

    #[test]
    fn option_like_names_are_not_options() {
        let f = Fixture::new();
        let c1 = f.commit("a.txt", "a\n", "c1");
        let s = f.session();
        let err = s.create_branch("--force", &c1, false).unwrap_err();
        assert!(matches!(err, Error::Command { .. }), "{err}");
        assert!(s.delete_branch("-D", false).is_err());
        assert!(s.create_branch("ok", "--all", false).is_err());
    }

    #[test]
    fn upstream_tracking_counts() {
        let f = Fixture::new();
        let c1 = f.commit("a.txt", "a\n", "c1");
        let s = f.session();
        s.create_branch("base", &c1, false).unwrap();
        f.commit("a.txt", "b\n", "c2");
        s.set_upstream("main", Some("base")).unwrap();
        let main = s
            .refs()
            .unwrap()
            .local
            .into_iter()
            .find(|b| b.name == "main")
            .unwrap();
        let up = main.upstream.unwrap();
        assert_eq!((up.name.as_str(), up.ahead, up.behind), ("base", 1, 0));
        s.set_upstream("main", None).unwrap();
        let main = s
            .refs()
            .unwrap()
            .local
            .into_iter()
            .find(|b| b.name == "main")
            .unwrap();
        assert!(main.upstream.is_none());
    }

    #[test]
    fn checkout_remote_creates_tracking_branch() {
        let f = Fixture::new();
        let c1 = f.commit("a.txt", "a\n", "c1");
        f.run(&[
            "remote",
            "add",
            "origin",
            "https://example.invalid/repo.git",
        ]);
        f.run(&["update-ref", "refs/remotes/origin/feat", &c1]);
        let s = f.session();
        s.checkout(&CheckoutTarget::Remote {
            name: "origin/feat".into(),
        })
        .unwrap();
        assert_eq!(branch(&f), "feat");
        assert_eq!(
            f.run(&["rev-parse", "--abbrev-ref", "feat@{upstream}"]),
            "origin/feat"
        );
        // Checking out again switches to the existing local branch.
        s.checkout(&CheckoutTarget::Local {
            name: "main".into(),
        })
        .unwrap();
        s.checkout(&CheckoutTarget::Remote {
            name: "origin/feat".into(),
        })
        .unwrap();
        assert_eq!(branch(&f), "feat");
    }

    #[test]
    fn tags() {
        let f = Fixture::new();
        let c1 = f.commit("a.txt", "a\n", "c1");
        let s = f.session();
        s.create_tag("light", &c1, None).unwrap();
        s.create_tag("v1", &c1, Some("Release one")).unwrap();
        assert_eq!(f.run(&["cat-file", "-t", "v1"]), "tag");
        assert_eq!(f.run(&["cat-file", "-t", "light"]), "commit");
        s.delete_tag("light").unwrap();
        let tags: Vec<_> = s.refs().unwrap().tags.into_iter().map(|t| t.name).collect();
        assert_eq!(tags, ["v1"]);
    }

    #[test]
    fn merge_modes() {
        let f = Fixture::new();
        let c1 = f.commit("a.txt", "a\n", "c1");
        let s = f.session();
        s.create_branch("feat", &c1, true).unwrap();
        let f1 = f.commit("b.txt", "b\n", "f1");
        s.checkout(&CheckoutTarget::Local {
            name: "main".into(),
        })
        .unwrap();

        let out = s
            .merge("refs/heads/feat", MergeMode::NoFastForward)
            .unwrap();
        assert!(!out.conflicts);
        assert_eq!(f.run(&["rev-list", "--count", "--merges", "HEAD"]), "1");
        assert_eq!(f.run(&["log", "-1", "--format=%s"]), "Merge branch 'feat'");

        // A tag with the branch's name must not be merged instead.
        s.reset(&c1, ResetMode::Hard).unwrap();
        s.create_tag("feat", &c1, None).unwrap();
        s.merge("refs/heads/feat", MergeMode::NoFastForward)
            .unwrap();
        assert_eq!(f.run(&["rev-parse", "HEAD^2"]), f1);
        s.delete_tag("feat").unwrap();

        s.reset(&c1, ResetMode::Hard).unwrap();
        s.merge("refs/heads/feat", MergeMode::FastForwardOnly)
            .unwrap();
        assert_eq!(head(&f), f1);
    }

    #[test]
    fn merge_conflict_then_abort() {
        let f = Fixture::new();
        let c1 = f.commit("a.txt", "a\n", "c1");
        let s = f.session();
        s.create_branch("feat", &c1, true).unwrap();
        f.commit("a.txt", "feat\n", "f1");
        s.checkout(&CheckoutTarget::Local {
            name: "main".into(),
        })
        .unwrap();
        let m1 = f.commit("a.txt", "main\n", "m1");

        let out = s.merge("refs/heads/feat", MergeMode::Default).unwrap();
        assert!(out.stopped && out.conflicts, "{}", out.output);
        assert_eq!(s.op_state().map(|o| o.kind), Some(OpKind::Merge));
        assert_eq!(s.status().unwrap().conflicted.len(), 1);
        // A second operation is refused rather than misreported.
        assert!(s.pick(&c1, true).is_err());

        s.op_control(OpControl::Abort).unwrap();
        assert_eq!(s.op_state(), None);
        assert_eq!(head(&f), m1);
    }

    #[test]
    fn cherry_pick_conflict_then_continue() {
        let f = Fixture::new();
        let c1 = f.commit("a.txt", "a\n", "c1");
        let s = f.session();
        s.create_branch("feat", &c1, true).unwrap();
        let f1 = f.commit("a.txt", "feat\n", "f1: change a");
        s.checkout(&CheckoutTarget::Local {
            name: "main".into(),
        })
        .unwrap();
        f.commit("a.txt", "main\n", "m1");

        let out = s.pick(&f1, false).unwrap();
        assert!(out.conflicts);
        assert_eq!(s.op_state().map(|o| o.kind), Some(OpKind::CherryPick));
        f.write("a.txt", "resolved\n");
        s.stage(&[]).unwrap();
        let out = s.op_control(OpControl::Continue).unwrap();
        assert!(!out.conflicts);
        assert_eq!(s.op_state(), None);
        assert_eq!(f.run(&["log", "-1", "--format=%s"]), "f1: change a");
    }

    /// Makes git's editors copy `todo` over the todo list and `message` over
    /// commit messages, standing in for the app's editor.
    fn scripted_editors(f: &Fixture, todo: &str, message: &str) {
        let dir = f.path().join(".git");
        std::fs::write(dir.join("test-todo"), todo).unwrap();
        std::fs::write(dir.join("test-msg"), message).unwrap();
        let cp = |name: &str| {
            let path = dir.join(name).to_string_lossy().replace('\\', "/");
            format!("cp '{path}'")
        };
        f.run(&["config", "sequence.editor", &cp("test-todo")]);
        f.run(&["config", "core.editor", &cp("test-msg")]);
    }

    #[test]
    fn rebase_onto_branch() {
        let f = Fixture::new();
        let c1 = f.commit(
            "a.txt", "a
", "c1",
        );
        let s = f.session();
        s.create_branch("feat", &c1, true).unwrap();
        f.commit(
            "b.txt", "b
", "f1",
        );
        s.checkout(&CheckoutTarget::Local {
            name: "main".into(),
        })
        .unwrap();
        let m1 = f.commit(
            "c.txt", "c
", "m1",
        );
        s.checkout(&CheckoutTarget::Local {
            name: "feat".into(),
        })
        .unwrap();

        let out = s.rebase("refs/heads/main", false, false, false).unwrap();
        assert!(!out.stopped && !out.conflicts, "{}", out.output);
        assert_eq!(f.run(&["rev-parse", "HEAD~1"]), m1);
        assert_eq!(f.run(&["log", "-1", "--format=%s"]), "f1");
        // Another rebase while idle and up to date is a no-op, not an error.
        assert!(!s.rebase(&m1, false, false, false).unwrap().stopped);
    }

    #[test]
    fn rebase_merges_keeps_merge_commits() {
        let f = Fixture::new();
        let c1 = f.commit(
            "a.txt", "a
", "c1",
        );
        let s = f.session();
        s.create_branch("feat", &c1, true).unwrap();
        f.commit(
            "f.txt", "f
", "f1",
        );
        s.checkout(&CheckoutTarget::Local {
            name: "main".into(),
        })
        .unwrap();
        f.commit(
            "m.txt", "m
", "m1",
        );
        f.run(&["merge", "-q", "--no-ff", "-m", "Merge feat", "feat"]);
        let merged = head(&f);
        s.create_branch("base", &c1, true).unwrap();
        let b1 = f.commit(
            "b.txt", "b
", "b1",
        );
        s.checkout(&CheckoutTarget::Local {
            name: "main".into(),
        })
        .unwrap();

        s.rebase("refs/heads/base", false, true, false).unwrap();
        assert_eq!(
            f.run(&["rev-list", "--count", "--merges", &format!("{b1}..HEAD")]),
            "1"
        );
        s.reset(&merged, ResetMode::Hard).unwrap();
        s.rebase("refs/heads/base", false, false, false).unwrap();
        assert_eq!(
            f.run(&["rev-list", "--count", "--merges", &format!("{b1}..HEAD")]),
            "0"
        );
    }

    #[test]
    fn interactive_rebase_reorders_rewords_and_squashes() {
        let f = Fixture::new();
        let c1 = f.commit(
            "a.txt", "a
", "c1",
        );
        let x = f.commit(
            "x.txt", "x
", "x",
        );
        let y = f.commit(
            "y.txt", "y
", "y",
        );
        let z = f.commit(
            "z.txt", "z
", "z",
        );
        scripted_editors(
            &f,
            &format!(
                "pick {z} z
reword {x} x
fixup {y} y
"
            ),
            "x reworded
",
        );
        let s = f.session();

        let out = s.rebase(&c1, true, false, false).unwrap();
        assert!(!out.stopped, "{}", out.output);
        assert_eq!(
            f.run(&["log", "--format=%s", &format!("{c1}..HEAD")]),
            "x reworded
z"
        );
        assert_eq!(
            f.run(&["ls-tree", "--name-only", "HEAD"]),
            "a.txt
x.txt
y.txt
z.txt"
        );
    }

    #[test]
    fn interactive_rebase_edit_step_then_continue() {
        let f = Fixture::new();
        let c1 = f.commit(
            "a.txt", "a
", "c1",
        );
        let x = f.commit(
            "x.txt", "x
", "x",
        );
        let y = f.commit(
            "y.txt", "y
", "y",
        );
        scripted_editors(
            &f,
            &format!(
                "edit {x} x
pick {y} y
"
            ),
            "unused
",
        );
        let s = f.session();

        let out = s.rebase(&c1, true, false, false).unwrap();
        assert!(out.stopped && !out.conflicts, "{}", out.output);
        assert_eq!(s.op_state().map(|o| o.kind), Some(OpKind::Rebase));
        let out = s.op_control(OpControl::Continue).unwrap();
        assert!(!out.stopped, "{}", out.output);
        assert_eq!(head(&f), y);
    }

    #[test]
    fn cancelled_todo_leaves_nothing_in_progress() {
        let f = Fixture::new();
        let c1 = f.commit(
            "a.txt", "a
", "c1",
        );
        let x = f.commit(
            "x.txt", "x
", "x",
        );
        f.run(&["config", "sequence.editor", "false"]);
        let s = f.session();

        assert!(matches!(
            s.rebase(&c1, true, false, false),
            Err(Error::Cancelled)
        ));
        assert_eq!(s.op_state(), None);
        assert_eq!(head(&f), x);
    }

    #[test]
    fn rebase_conflicts_then_continue() {
        let f = Fixture::new();
        let c1 = f.commit(
            "a.txt", "a
", "c1",
        );
        let s = f.session();
        s.create_branch("feat", &c1, true).unwrap();
        f.commit(
            "a.txt", "feat
", "f1",
        );
        f.commit(
            "b.txt", "b
", "f2",
        );
        s.checkout(&CheckoutTarget::Local {
            name: "main".into(),
        })
        .unwrap();
        f.commit(
            "a.txt", "main
", "m1",
        );
        s.checkout(&CheckoutTarget::Local {
            name: "feat".into(),
        })
        .unwrap();
        // Continuing after conflicts lets the user edit the message.
        scripted_editors(
            &f,
            "",
            "f1 resolved
",
        );

        let out = s.rebase("refs/heads/main", false, false, false).unwrap();
        assert!(out.stopped && out.conflicts, "{}", out.output);
        f.write(
            "a.txt",
            "resolved
",
        );
        s.stage(&[]).unwrap();
        let out = s.op_control(OpControl::Continue).unwrap();
        assert!(!out.stopped && !out.conflicts, "{}", out.output);
        assert_eq!(
            f.run(&["log", "--format=%s", "main..HEAD"]),
            "f2
f1 resolved"
        );
    }

    /// main and feat both change `a.txt` (lines 1 and 5 conflict, line 3
    /// merges cleanly); feat deletes `gone.txt`, which main modifies.
    /// Returns with a merge of feat into main stopped on conflicts.
    fn conflicted_merge(f: &Fixture) -> git_core::Session {
        f.write(
            "gone.txt", "keep
",
        );
        let c1 = f.commit(
            "a.txt",
            "1
2
3
4
5
",
            "c1",
        );
        let s = f.session();
        s.create_branch("feat", &c1, true).unwrap();
        f.write(
            "a.txt",
            "1 feat
2
3 feat
4
5 feat
",
        );
        std::fs::remove_file(f.path().join("gone.txt")).unwrap();
        f.run(&["add", "-A"]);
        f.run(&["commit", "-q", "-m", "f1"]);
        s.checkout(&CheckoutTarget::Local {
            name: "main".into(),
        })
        .unwrap();
        f.write(
            "gone.txt", "changed
",
        );
        f.commit(
            "a.txt",
            "1 main
2
3
4
5 main
",
            "m1",
        );
        let out = s.merge("refs/heads/feat", MergeMode::Default).unwrap();
        assert!(out.conflicts, "{}", out.output);
        s
    }

    #[test]
    fn conflict_chunks_and_text_resolution() {
        let f = Fixture::new();
        let s = conflicted_merge(&f);

        let c = s.conflict_file("a.txt").unwrap();
        assert!(c.has_base && c.has_ours && c.has_theirs);
        let chunks = c.chunks.unwrap();
        assert_eq!(
            chunks,
            [
                MergeChunk::Conflict {
                    ours: "1 main
"
                    .into(),
                    base: "1
"
                    .into(),
                    theirs: "1 feat
"
                    .into(),
                },
                MergeChunk::Common {
                    text: "2
3 feat
4
"
                    .into(),
                },
                MergeChunk::Conflict {
                    ours: "5 main
"
                    .into(),
                    base: "5
"
                    .into(),
                    theirs: "5 feat
"
                    .into(),
                },
            ]
        );

        let text = "1 both
2
3 feat
4
5 main
";
        s.resolve_conflict("a.txt", &Resolution::Text { text: text.into() })
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(f.path().join("a.txt")).unwrap(),
            text
        );
        let status = s.status().unwrap();
        assert_eq!(status.conflicted.len(), 1, "only gone.txt is left");
        // Already resolved: the UI is out of date.
        assert!(matches!(s.conflict_file("a.txt"), Err(Error::Stale)));
    }

    #[test]
    fn whole_file_resolutions() {
        let f = Fixture::new();
        let s = conflicted_merge(&f);

        let gone = s.conflict_file("gone.txt").unwrap();
        assert!(gone.has_ours && !gone.has_theirs && gone.chunks.is_none());
        // Taking the side that deleted it deletes it.
        s.resolve_conflict("gone.txt", &Resolution::Theirs).unwrap();
        assert!(!f.path().join("gone.txt").exists());

        s.resolve_conflict("a.txt", &Resolution::Ours).unwrap();
        assert_eq!(
            std::fs::read_to_string(f.path().join("a.txt")).unwrap(),
            "1 main
2
3
4
5 main
"
        );
        assert!(s.status().unwrap().conflicted.is_empty());
        assert!(!s.op_control(OpControl::Continue).unwrap().stopped);
    }

    #[test]
    fn external_merge_tool() {
        let f = Fixture::new();
        let s = conflicted_merge(&f);
        f.run(&["config", "merge.tool", "copytheirs"]);
        f.run(&[
            "config",
            "mergetool.copytheirs.cmd",
            "cp \"$REMOTE\" \"$MERGED\"",
        ]);
        f.run(&["config", "mergetool.copytheirs.trustExitCode", "true"]);

        s.merge_tool("a.txt").unwrap();
        assert_eq!(
            std::fs::read_to_string(f.path().join("a.txt")).unwrap(),
            "1 feat
2
3 feat
4
5 feat
"
        );
        assert_eq!(s.status().unwrap().conflicted.len(), 1);
        assert!(!f.path().join("a.txt.orig").exists());
    }

    #[test]
    fn revert_and_reset() {
        let f = Fixture::new();
        let c1 = f.commit("a.txt", "a\n", "c1");
        let c2 = f.commit("a.txt", "b\n", "c2");
        let s = f.session();
        s.pick(&c2, true).unwrap();
        assert_eq!(
            std::fs::read_to_string(f.path().join("a.txt")).unwrap(),
            "a\n"
        );
        assert!(
            f.run(&["log", "-1", "--format=%s"])
                .starts_with("Revert \"c2\"")
        );

        s.reset(&c1, ResetMode::Soft).unwrap();
        assert_eq!(head(&f), c1);
        // c2's change and its revert cancel out, so nothing is left staged.
        assert!(s.status().unwrap().is_clean());
        s.reset(&c2, ResetMode::Mixed).unwrap();
        assert_eq!(head(&f), c2);
        assert_eq!(s.status().unwrap().unstaged.len(), 1);
        s.reset(&c2, ResetMode::Hard).unwrap();
        assert!(s.status().unwrap().is_clean());
        assert!(s.op_control(OpControl::Abort).is_err());
    }
}

mod remotes {
    use super::Fixture;
    use git_core::{Cancel, Error, PullMode, PushOptions, Session};

    /// A bare "server" repository plus a fixture whose `origin` points at it.
    fn with_origin() -> (Fixture, tempfile::TempDir) {
        let f = Fixture::new();
        f.commit("a.txt", "a\n", "c1");
        let server = tempfile::tempdir().unwrap();
        f.git
            .run(server.path(), ["init", "-q", "--bare", "-b", "main"])
            .unwrap();
        f.run(&["remote", "add", "origin", server.path().to_str().unwrap()]);
        (f, server)
    }

    /// A second clone of `server`, as another developer.
    fn other_clone(f: &Fixture, server: &tempfile::TempDir) -> (Fixture, Session) {
        let g = Fixture::new();
        g.run(&["remote", "add", "origin", server.path().to_str().unwrap()]);
        g.run(&["fetch", "-q", "origin"]);
        g.run(&["reset", "-q", "--hard", "origin/main"]);
        g.run(&["branch", "-q", "--set-upstream-to=origin/main"]);
        let s = g.session();
        let _ = f;
        (g, s)
    }

    fn push_opts(branch: &str) -> PushOptions {
        PushOptions {
            remote: "origin".into(),
            branch: branch.into(),
            remote_branch: None,
            set_upstream: true,
            force: false,
        }
    }

    fn main_upstream(s: &Session) -> git_core::Upstream {
        let refs = s.refs().unwrap();
        let main = refs.local.into_iter().find(|b| b.name == "main").unwrap();
        main.upstream.unwrap()
    }

    #[test]
    fn manage_remotes() {
        let f = Fixture::new();
        let s = f.session();
        assert!(s.remotes().unwrap().is_empty());
        s.add_remote("origin", "https://example.invalid/a.git")
            .unwrap();
        s.add_remote("up", "https://example.invalid/b.git").unwrap();
        s.set_remote_url("up", "https://example.invalid/c.git")
            .unwrap();
        s.rename_remote("up", "upstream").unwrap();
        let remotes = s.remotes().unwrap();
        assert_eq!(remotes.len(), 2);
        assert_eq!(remotes[1].name, "upstream");
        assert_eq!(
            remotes[1].fetch_url.as_deref(),
            Some("https://example.invalid/c.git")
        );
        s.remove_remote("origin").unwrap();
        assert_eq!(s.remotes().unwrap().len(), 1);
        assert!(s.add_remote("--bad", "x").is_err());
    }

    #[test]
    fn push_fetch_pull() {
        let (f, server) = with_origin();
        let s = f.session();
        let cancel = Cancel::default();
        s.push(&push_opts("main"), &cancel, |_| {}).unwrap();
        assert_eq!(main_upstream(&s).name, "origin/main");

        let (g, gs) = other_clone(&f, &server);
        let theirs = g.commit("b.txt", "b\n", "theirs");
        gs.push(&push_opts("main"), &cancel, |_| {}).unwrap();

        s.fetch(None, &cancel, |_| {}).unwrap();
        let up = main_upstream(&s);
        assert_eq!((up.ahead, up.behind), (0, 1));
        let out = s.pull(PullMode::FastForwardOnly, &cancel, |_| {}).unwrap();
        assert!(!out.conflicts);
        assert_eq!(f.run(&["rev-parse", "HEAD"]), theirs);
    }

    #[test]
    fn diverged_pull_and_push() {
        let (f, server) = with_origin();
        let s = f.session();
        let cancel = Cancel::default();
        s.push(&push_opts("main"), &cancel, |_| {}).unwrap();
        let (g, gs) = other_clone(&f, &server);
        g.commit("a.txt", "theirs\n", "theirs");
        gs.push(&push_opts("main"), &cancel, |_| {}).unwrap();
        f.commit("mine.txt", "m\n", "mine");

        // Rejected until we integrate their work.
        let err = s.push(&push_opts("main"), &cancel, |_| {}).unwrap_err();
        assert!(err.to_string().contains("rejected"), "{err}");
        assert!(s.pull(PullMode::FastForwardOnly, &cancel, |_| {}).is_err());
        let out = s.pull(PullMode::Rebase, &cancel, |_| {}).unwrap();
        assert!(!out.conflicts, "{}", out.output);
        assert_eq!(f.run(&["log", "-1", "--format=%s"]), "mine");
        s.push(&push_opts("main"), &cancel, |_| {}).unwrap();
        assert_eq!(main_upstream(&s).ahead, 0);
    }

    #[test]
    fn pull_conflict_is_an_outcome() {
        let (f, server) = with_origin();
        let s = f.session();
        let cancel = Cancel::default();
        s.push(&push_opts("main"), &cancel, |_| {}).unwrap();
        let (g, gs) = other_clone(&f, &server);
        g.commit("a.txt", "theirs\n", "theirs");
        gs.push(&push_opts("main"), &cancel, |_| {}).unwrap();
        f.commit("a.txt", "mine\n", "mine");

        let out = s.pull(PullMode::Merge, &cancel, |_| {}).unwrap();
        assert!(out.conflicts);
        assert!(s.op_state().is_some());
    }

    #[test]
    fn force_push_with_lease() {
        let (f, _server) = with_origin();
        let s = f.session();
        let cancel = Cancel::default();
        s.push(&push_opts("main"), &cancel, |_| {}).unwrap();
        f.run(&["commit", "-q", "--amend", "-m", "rewritten"]);
        assert!(s.push(&push_opts("main"), &cancel, |_| {}).is_err());
        let mut force = push_opts("main");
        force.force = true;
        s.push(&force, &cancel, |_| {}).unwrap();
        assert_eq!(
            f.run(&["rev-parse", "origin/main"]),
            f.run(&["rev-parse", "HEAD"])
        );
    }

    #[test]
    fn push_and_delete_tags_and_branches() {
        let (f, server) = with_origin();
        let s = f.session();
        let cancel = Cancel::default();
        let head = f.run(&["rev-parse", "HEAD"]);
        s.create_tag("v1", &head, Some("one")).unwrap();
        s.push_ref("origin", "refs/tags/v1", false, &cancel, |_| {})
            .unwrap();
        s.push(&push_opts("main"), &cancel, |_| {}).unwrap();
        let remote_refs = || {
            String::from_utf8(
                f.git
                    .run(server.path(), ["for-each-ref", "--format=%(refname)"])
                    .unwrap()
                    .stdout,
            )
            .unwrap()
        };
        assert!(remote_refs().contains("refs/tags/v1"));
        s.create_branch("topic", &head, false).unwrap();
        s.push(&push_opts("topic"), &cancel, |_| {}).unwrap();
        assert!(remote_refs().contains("refs/heads/topic"));
        s.push_ref("origin", "refs/tags/v1", true, &cancel, |_| {})
            .unwrap();
        s.push_ref("origin", "refs/heads/topic", true, &cancel, |_| {})
            .unwrap();
        assert_eq!(remote_refs().trim(), "refs/heads/main");
        assert!(
            s.push_ref("origin", "refs/heads/x:y", false, &cancel, |_| {})
                .is_err()
        );
    }

    #[test]
    fn cancelled_before_start() {
        let (f, _server) = with_origin();
        let s = f.session();
        let cancel = Cancel::default();
        cancel.cancel();
        let err = s.fetch(None, &cancel, |_| {}).unwrap_err();
        assert!(matches!(err, Error::Cancelled));
    }
}

mod undo {
    use super::Fixture;
    use git_core::{
        CheckoutTarget, Error, MergeMode, OpControl, ResetMode, StashAction, StashOptions,
    };

    fn head(f: &Fixture) -> String {
        f.run(&["rev-parse", "HEAD"])
    }

    fn read(f: &Fixture, file: &str) -> Option<String> {
        std::fs::read_to_string(f.path().join(file)).ok()
    }

    fn undo_label(s: &git_core::Session) -> Option<String> {
        s.undo_state().undo.map(|e| e.label)
    }

    fn pins(f: &Fixture) -> usize {
        f.run(&["for-each-ref", "refs/trellis/undo/"])
            .lines()
            .count()
    }

    #[test]
    fn undo_and_redo_a_commit() {
        let f = Fixture::new();
        let c1 = f.commit("a.txt", "one\n", "c1");
        let s = f.session();
        assert_eq!(s.undo_state().undo, None);
        f.write("a.txt", "two\n");
        s.stage(&[]).unwrap();
        let c2 = s.commit("second\n\nbody", &Default::default()).unwrap().oid;
        assert_eq!(
            undo_label(&s).as_deref(),
            Some("Commit \u{201c}second\u{201d}")
        );
        assert!(pins(&f) > 0);

        assert_eq!(s.undo().unwrap(), "Commit \u{201c}second\u{201d}");
        assert_eq!(head(&f), c1);
        // The commit's changes are staged again.
        assert_eq!(f.run(&["diff", "--cached", "--name-only"]), "a.txt");
        assert_eq!(s.undo_state().undo, None);
        assert!(s.undo_state().redo.is_some());

        s.redo().unwrap();
        assert_eq!(head(&f), c2);
        assert!(s.status().unwrap().is_clean());
        assert!(matches!(s.redo(), Err(Error::Refused(_))));
    }

    #[test]
    fn undo_is_refused_after_outside_changes() {
        let f = Fixture::new();
        f.commit("a.txt", "one\n", "c1");
        let s = f.session();
        f.write("a.txt", "two\n");
        s.stage(&[]).unwrap();
        s.commit("c2", &Default::default()).unwrap();
        let c3 = f.commit("a.txt", "three\n", "c3 from the terminal");
        let err = s.undo().unwrap_err();
        assert!(
            matches!(&err, Error::Refused(m) if m.contains("main has changed")),
            "{err}"
        );
        assert_eq!(head(&f), c3);
        assert!(s.undo_state().undo.is_some());
    }

    #[test]
    fn undo_discard_restores_files_and_index() {
        let f = Fixture::new();
        f.commit("a.txt", "one\n", "c1");
        f.commit("b.txt", "bee\n", "c2");
        let s = f.session();
        f.write("a.txt", "staged\n");
        f.run(&["add", "a.txt"]);
        f.write("a.txt", "unstaged\n");
        std::fs::remove_file(f.path().join("b.txt")).unwrap();
        std::fs::create_dir(f.path().join("dir")).unwrap();
        f.write("dir/new.txt", "new\n");

        let unstaged = s.status().unwrap().unstaged;
        assert_eq!(unstaged.len(), 3);
        s.discard(&unstaged).unwrap();
        assert_eq!(read(&f, "a.txt").as_deref(), Some("staged\n"));
        assert!(!f.path().join("dir").exists());

        assert_eq!(s.undo().unwrap(), "Discard changes to 3 files");
        assert_eq!(read(&f, "a.txt").as_deref(), Some("unstaged\n"));
        assert_eq!(read(&f, "b.txt"), None);
        assert_eq!(read(&f, "dir/new.txt").as_deref(), Some("new\n"));
        assert_eq!(f.run(&["show", ":a.txt"]), "staged");

        // Editing a restored file blocks redo rather than losing the edit.
        f.write("a.txt", "edited\n");
        assert!(matches!(s.redo(), Err(Error::Refused(_))));
        f.write("a.txt", "unstaged\n");
        s.redo().unwrap();
        assert_eq!(read(&f, "a.txt").as_deref(), Some("staged\n"));
        assert_eq!(read(&f, "b.txt").as_deref(), Some("bee\n"));
        assert!(!f.path().join("dir").exists());
    }

    #[test]
    fn undo_hard_reset_brings_back_commits_and_changes() {
        let f = Fixture::new();
        let c1 = f.commit("a.txt", "one\n", "c1");
        let c2 = f.commit("a.txt", "two\n", "c2");
        let s = f.session();
        f.write("a.txt", "dirty\n");
        s.reset(&c1, ResetMode::Hard).unwrap();
        assert_eq!(read(&f, "a.txt").as_deref(), Some("one\n"));

        s.undo().unwrap();
        assert_eq!(head(&f), c2);
        assert_eq!(read(&f, "a.txt").as_deref(), Some("dirty\n"));
        s.redo().unwrap();
        assert_eq!(head(&f), c1);
        assert_eq!(read(&f, "a.txt").as_deref(), Some("one\n"));
    }

    #[test]
    fn undo_branch_and_tag_actions() {
        let f = Fixture::new();
        let c1 = f.commit("a.txt", "one\n", "c1");
        let s = f.session();
        let branch = || f.run(&["branch", "--show-current"]);

        s.create_branch("topic", &c1, true).unwrap();
        s.undo().unwrap();
        assert_eq!(branch(), "main");
        assert!(f.run(&["branch", "--list", "topic"]).is_empty());
        s.redo().unwrap();
        assert_eq!(branch(), "topic");

        s.rename_branch("topic", "renamed").unwrap();
        assert_eq!(branch(), "renamed");
        s.undo().unwrap();
        assert_eq!(branch(), "topic");
        assert!(f.run(&["branch", "--list", "renamed"]).is_empty());

        s.checkout(&CheckoutTarget::Local {
            name: "main".into(),
        })
        .unwrap();
        s.delete_branch("topic", true).unwrap();
        s.create_tag("v1", &c1, Some("release")).unwrap();
        let tag = f.run(&["rev-parse", "refs/tags/v1"]);
        s.delete_tag("v1").unwrap();
        s.undo().unwrap();
        assert_eq!(f.run(&["rev-parse", "refs/tags/v1"]), tag);
        s.undo().unwrap();
        assert!(f.run(&["tag", "--list"]).is_empty());
        s.undo().unwrap();
        assert_eq!(f.run(&["rev-parse", "topic"]), c1);
        s.undo().unwrap();
        assert_eq!(branch(), "topic");
    }

    #[test]
    fn undo_stash_push_and_drop() {
        let f = Fixture::new();
        f.commit("a.txt", "one\n", "c1");
        let s = f.session();
        f.write("a.txt", "wip\n");
        s.stash_push(&StashOptions {
            message: Some("work in progress".into()),
            ..Default::default()
        })
        .unwrap();
        let message = s.refs().unwrap().stashes[0].message.clone();
        assert!(message.contains("work in progress"));
        let oid = f.run(&["rev-parse", "stash@{0}"]);
        s.stash_action(0, &oid, StashAction::Drop).unwrap();
        assert!(f.run(&["stash", "list"]).is_empty());

        assert_eq!(s.undo().unwrap(), "Drop stash");
        assert_eq!(f.run(&["rev-parse", "stash@{0}"]), oid);
        assert_eq!(s.undo().unwrap(), "Stash changes");
        assert!(f.run(&["stash", "list"]).is_empty());
        assert_eq!(read(&f, "a.txt").as_deref(), Some("wip\n"));
        s.redo().unwrap();
        assert_eq!(f.run(&["rev-parse", "stash@{0}"]), oid);
        assert_eq!(s.refs().unwrap().stashes[0].message, message);
        assert_eq!(read(&f, "a.txt").as_deref(), Some("one\n"));
    }

    #[test]
    fn a_merge_is_recorded_when_it_finishes() {
        let f = Fixture::new();
        let c1 = f.commit("a.txt", "one\n", "c1");
        f.run(&["switch", "-q", "-c", "feat"]);
        f.commit("a.txt", "feat\n", "f1");
        f.run(&["switch", "-q", "main"]);
        let c2 = f.commit("a.txt", "main\n", "c2");
        let s = f.session();
        let out = s.merge("refs/heads/feat", MergeMode::Default).unwrap();
        assert!(out.conflicts);
        assert_eq!(s.undo_state().undo, None);
        assert!(matches!(s.undo(), Err(Error::Refused(_))));

        f.write("a.txt", "both\n");
        f.run(&["add", "a.txt"]);
        let out = s.op_control(OpControl::Continue).unwrap();
        assert!(!out.stopped);
        assert_eq!(undo_label(&s).as_deref(), Some("Merge feat"));
        s.undo().unwrap();
        assert_eq!(head(&f), c2);
        assert!(s.status().unwrap().is_clean());
        assert_ne!(c1, c2);
    }

    #[test]
    fn undo_that_git_blocks_can_be_retried() {
        let f = Fixture::new();
        f.commit("a.txt", "one\n", "c1");
        f.run(&["switch", "-q", "-c", "feat"]);
        f.commit("a.txt", "feat\n", "f1");
        f.run(&["switch", "-q", "main"]);
        let s = f.session();
        s.checkout(&CheckoutTarget::Local {
            name: "feat".into(),
        })
        .unwrap();
        // Switching back would overwrite this edit, so git refuses.
        f.write("a.txt", "local edit\n");
        assert!(matches!(s.undo(), Err(Error::Command { .. })));
        assert_eq!(f.run(&["branch", "--show-current"]), "feat");
        f.run(&["checkout", "--", "a.txt"]);
        s.undo().unwrap();
        assert_eq!(f.run(&["branch", "--show-current"]), "main");
    }

    #[test]
    fn a_new_action_clears_redo_and_unpins_it() {
        let f = Fixture::new();
        let c1 = f.commit("a.txt", "one\n", "c1");
        let s = f.session();
        s.create_branch("x", &c1, false).unwrap();
        let one = pins(&f);
        s.undo().unwrap();
        s.create_branch("y", &c1, false).unwrap();
        assert_eq!(s.undo_state().redo, None);
        assert_eq!(pins(&f), one);
        // Pins are not shown as branches or tags.
        assert_eq!(s.refs().unwrap().local.len(), 2);
    }
}

mod identity {
    use super::*;
    use git_core::{CommitOptions, Error, Identity, Signing, SigningFormat};

    fn bob(signing: Option<Signing>) -> Identity {
        Identity {
            name: "Bob".into(),
            email: "bob@example.invalid".into(),
            signing,
        }
    }

    fn commit(f: &Fixture, s: &Session, text: &str) {
        f.write("a.txt", text);
        s.stage(&[]).unwrap();
        s.commit("change", &CommitOptions::default()).unwrap();
    }

    fn idents(f: &Fixture) -> String {
        f.run(&["log", "-1", "--format=%an %ae %cn %ce"])
    }

    const ANN: &str = "Ann ann@example.invalid Ann ann@example.invalid";
    const BOB: &str = "Bob bob@example.invalid Bob bob@example.invalid";

    #[test]
    fn applies_per_session_without_touching_config() {
        let f = Fixture::new();
        // More specific than user.*, so it must be overridden too.
        f.run(&["config", "author.email", "ann@example.invalid"]);
        let (s, other) = (f.session(), f.session());
        s.set_identity(Some(bob(None)));
        assert_eq!(
            s.current_identity().as_deref(),
            Some("Bob <bob@example.invalid>")
        );
        commit(&f, &s, "1");
        assert_eq!(idents(&f), BOB);
        commit(&f, &other, "2");
        assert_eq!(idents(&f), ANN);

        s.load_graph(&GraphOptions::default()).unwrap();
        assert_eq!(s.search("@me").unwrap().len(), 1);

        s.set_identity(None);
        commit(&f, &s, "3");
        assert_eq!(idents(&f), ANN);
        assert_eq!(f.run(&["config", "user.name"]), "Ann");
    }

    #[test]
    fn amending_keeps_the_author() {
        let f = Fixture::new();
        f.commit("a.txt", "1", "c1");
        let s = f.session();
        s.set_identity(Some(bob(None)));
        let amend = CommitOptions {
            amend: true,
            ..Default::default()
        };
        s.commit("amended", &amend).unwrap();
        assert_eq!(
            idents(&f),
            "Ann ann@example.invalid Bob bob@example.invalid"
        );
    }

    #[test]
    fn signs_with_an_ssh_key() {
        let f = Fixture::new();
        let keys = tempfile::tempdir().unwrap();
        let key = keys.path().join("id");
        // Git for Windows ships ssh-keygen on the PATH its aliases see.
        f.run(&[
            "-c",
            "alias.keygen=!ssh-keygen",
            "keygen",
            "-q",
            "-t",
            "ed25519",
            "-N",
            "",
            "-f",
            &key.to_string_lossy().replace('\\', "/"),
        ]);
        let s = f.session();
        s.set_identity(Some(bob(Some(Signing {
            key: key.with_extension("pub").to_string_lossy().into_owned(),
            format: SigningFormat::Ssh,
        }))));
        commit(&f, &s, "1");
        assert!(
            f.run(&["cat-file", "commit", "HEAD"])
                .contains("BEGIN SSH SIGNATURE")
        );
    }

    #[test]
    fn writes_to_the_repo_config() {
        let f = Fixture::new();
        let s = f.session();
        assert!(matches!(s.write_identity(), Err(Error::Refused(_))));

        s.set_identity(Some(bob(Some(Signing {
            key: "ABC123".into(),
            format: SigningFormat::Gpg,
        }))));
        s.write_identity().unwrap();
        assert_eq!(f.run(&["config", "--local", "user.name"]), "Bob");
        assert_eq!(f.run(&["config", "--local", "user.signingkey"]), "ABC123");
        assert_eq!(f.run(&["config", "--local", "commit.gpgsign"]), "true");

        // A profile without a key must not keep signing with the old one.
        s.set_identity(Some(bob(None)));
        s.write_identity().unwrap();
        s.write_identity().unwrap();
        let config = f.run(&["config", "--local", "--list"]);
        assert!(!config.contains("signingkey") && !config.contains("commit.gpgsign"));
    }
}

mod worktrees {
    use super::*;
    use git_core::{CommitOptions, Error, WorktreeTarget};

    #[test]
    fn add_use_lock_and_remove() {
        let f = Fixture::new();
        f.commit("a.txt", "1", "c1");
        f.run(&["branch", "feature"]);
        let s = f.session();
        let parent = tempfile::tempdir().unwrap();
        let feature = parent.path().join("my feature");
        let target = WorktreeTarget::Branch {
            name: "feature".into(),
        };
        s.add_worktree(&feature, &target).unwrap();
        s.add_worktree(
            &parent.path().join("new"),
            &WorktreeTarget::NewBranch {
                name: "new".into(),
                start: "refs/heads/feature".into(),
            },
        )
        .unwrap();
        let head = f.run(&["rev-parse", "HEAD"]);
        s.add_worktree(
            &parent.path().join("detached"),
            &WorktreeTarget::Detached { oid: head },
        )
        .unwrap();
        let relative = s.add_worktree(Path::new("x"), &target);
        assert!(matches!(relative, Err(Error::Refused(_))));

        let list = s.worktrees().unwrap();
        let branches: Vec<_> = list.iter().map(|w| w.branch.as_deref()).collect();
        assert_eq!(list.len(), 4);
        assert!(list[0].main && list[0].current && !list[1].current);
        for b in [Some("main"), Some("feature"), Some("new"), None] {
            assert!(branches.contains(&b), "{b:?} in {branches:?}");
        }

        // A linked worktree is a full session with its own undo log.
        let (linked, summary) = Session::open(f.git.clone(), &feature).unwrap();
        assert_eq!(summary.head.branch.as_deref(), Some("feature"));
        std::fs::write(feature.join("b.txt"), "b").unwrap();
        linked.stage(&[]).unwrap();
        linked
            .commit("in worktree", &CommitOptions::default())
            .unwrap();
        assert_eq!(
            f.run(&["log", "-1", "--format=%s", "feature"]),
            "in worktree"
        );
        assert!(linked.undo_state().undo.is_some());
        assert!(s.undo_state().undo.is_none());
        linked.undo().unwrap();
        assert_eq!(f.run(&["log", "-1", "--format=%s", "feature"]), "c1");
        assert!(
            linked
                .worktrees()
                .unwrap()
                .iter()
                .any(|w| w.current && !w.main)
        );
        drop(linked);

        // b.txt is still staged there.
        assert!(s.remove_worktree(&feature, false).is_err());
        s.lock_worktree(&feature, true).unwrap();
        assert!(s.remove_worktree(&feature, true).is_err());
        assert!(s.worktrees().unwrap().iter().any(|w| w.locked.is_some()));
        s.lock_worktree(&feature, false).unwrap();
        s.remove_worktree(&feature, true).unwrap();
        assert!(!feature.exists());

        std::fs::remove_dir_all(parent.path().join("new")).unwrap();
        assert!(s.worktrees().unwrap().iter().any(|w| w.missing));
        s.prune_worktrees().unwrap();
        assert_eq!(s.worktrees().unwrap().len(), 2);
    }
}

/// These need Git LFS, which Git for Windows includes.
mod lfs {
    use super::*;
    use git_core::{DiffSide, MergeMode, Resolution};
    use std::time::{Duration, Instant};

    fn fixture() -> Fixture {
        let f = Fixture::new();
        let s = f.session();
        assert!(!s.uses_lfs());
        s.lfs_install().unwrap();
        s.lfs_track("*.dat", false).unwrap();
        assert!(s.uses_lfs());
        f
    }

    fn delete_objects(f: &Fixture) {
        std::fs::remove_dir_all(f.path().join(".git/lfs/objects")).unwrap();
    }

    #[test]
    fn tracks_and_untracks_patterns() {
        let f = fixture();
        let s = f.session();
        s.lfs_track("my dir/#*.psd", true).unwrap();
        let patterns = || {
            let info = s.lfs_info().unwrap();
            assert!(info.version.is_some() && info.configured);
            info.patterns
                .into_iter()
                .map(|p| (p.pattern, p.lockable))
                .collect::<Vec<_>>()
        };
        let dat = ("*.dat".to_owned(), false);
        assert_eq!(patterns(), [dat.clone(), ("my dir/#*.psd".into(), true)]);
        s.lfs_untrack("my dir/#*.psd").unwrap();
        assert_eq!(patterns(), [dat]);
    }

    #[test]
    fn looking_at_a_repository_installs_no_hooks() {
        let f = Fixture::new();
        f.commit("a.txt", "1", "c1");
        let info = f.session().lfs_info().unwrap();
        assert!(info.patterns.is_empty() && info.files.is_empty());
        assert!(!f.path().join(".git/hooks/pre-push").exists());
        assert!(!f.session().uses_lfs());
    }

    #[test]
    fn diffs_show_contents_instead_of_pointers() {
        let f = fixture();
        let s = f.session();
        let first = f.commit("a.dat", "one\n", "c1");
        f.write("a.dat", "two, longer\n");
        f.write("new.dat", "new\n");
        let sizes = |side, path| {
            let d = s.working_diff(side, path, None).unwrap();
            assert!(d.hunks.is_empty());
            d.lfs.map(|l| (l.old_size, l.new_size))
        };
        assert_eq!(
            sizes(DiffSide::Unstaged, "a.dat"),
            Some((Some(4), Some(12)))
        );
        assert_eq!(sizes(DiffSide::Unstaged, "new.dat"), Some((None, Some(4))));
        s.stage(&["a.dat".into()]).unwrap();
        assert_eq!(sizes(DiffSide::Staged, "a.dat"), Some((Some(4), Some(12))));
        f.run(&["commit", "-qm", "c2"]);

        let second = f.run(&["rev-parse", "HEAD"]);
        let diff = s.file_diff(&second, "a.dat", None).unwrap();
        assert!(matches!(diff.old, BlobContent::Text { text } if text == "one\n"));
        assert!(matches!(diff.new, BlobContent::Text { text } if text == "two, longer\n"));

        let files = || s.lfs_info().unwrap().files;
        assert!(files()[0].downloaded);
        delete_objects(&f);
        // Windows may report the object for a moment after deletion.
        let start = Instant::now();
        while files()[0].downloaded {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "Git LFS still reports a.dat as downloaded 10 seconds after deletion"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(matches!(
            s.file_at(&first, "a.dat").unwrap(),
            BlobContent::LfsPointer { size: 4 }
        ));
    }

    #[test]
    fn refreshes_do_not_race_in_the_filter() {
        let f = fixture();
        f.commit(
            "a.dat", "0000
", "c1",
        );
        let s = f.session();
        for i in 1..=5 {
            f.write(
                "a.dat",
                &format!(
                    "{i:04}
"
                ),
            );
            std::thread::scope(|scope| {
                for _ in 0..2 {
                    scope.spawn(|| s.working_diff(DiffSide::Unstaged, "a.dat", None).unwrap());
                    scope.spawn(|| s.status().unwrap());
                }
            });
        }
    }

    #[test]
    fn conflicts_take_one_side() {
        let f = fixture();
        f.commit("a.dat", "base\n", "base");
        f.run(&["checkout", "-qb", "theirs"]);
        f.commit("a.dat", "theirs\n", "theirs");
        f.run(&["checkout", "-q", "main"]);
        f.commit("a.dat", "ours\n", "ours");
        let s = f.session();
        assert!(s.merge("theirs", MergeMode::Default).unwrap().conflicts);
        assert!(s.conflict_file("a.dat").unwrap().chunks.is_none());
        s.resolve_conflict("a.dat", &Resolution::Theirs).unwrap();
        assert_eq!(
            std::fs::read_to_string(f.path().join("a.dat")).unwrap(),
            "theirs\n"
        );
        assert!(s.status().unwrap().conflicted.is_empty());
    }

    #[test]
    fn pulls_missing_contents() {
        let f = fixture();
        f.commit("a.dat", "one\n", "c1");
        let origin = tempfile::tempdir().unwrap();
        let url = origin.path().to_str().unwrap();
        f.run(&["init", "-q", "--bare", url]);
        f.run(&["remote", "add", "origin", url]);
        f.run(&["push", "-q", "-u", "origin", "main"]);
        delete_objects(&f);
        let s = f.session();
        s.lfs_pull(&Cancel::default(), |_| {}).unwrap();
        assert!(s.lfs_info().unwrap().files[0].downloaded);
    }
}

mod pull_requests {
    use super::*;
    use git_core::{Error, PullRequestRef};

    const PULL: &str = "refs/pull/5/head";

    /// A repository with `origin`, where pull request 5 is branch `work`.
    fn fixture() -> (Fixture, Fixture, String) {
        let origin = Fixture::new();
        origin.commit("a.txt", "1", "c1");
        origin.run(&["checkout", "-qb", "work"]);
        let first = update(&origin, "2");
        let f = Fixture::new();
        f.run(&["remote", "add", "origin", origin.path().to_str().unwrap()]);
        f.run(&["pull", "-q", "origin", "main"]);
        (origin, f, first)
    }

    fn update(origin: &Fixture, text: &str) -> String {
        let oid = origin.commit("a.txt", text, text);
        origin.run(&["update-ref", PULL, "HEAD"]);
        oid
    }

    fn checkout(f: &Fixture, source: Option<&str>) -> Result<String, Error> {
        f.session().checkout_pull_request(
            &PullRequestRef {
                remote: "origin",
                number: 5,
                pull_ref: PULL,
                source,
            },
            &Cancel::default(),
            |_| {},
        )
    }

    #[test]
    fn from_a_fork() {
        let (origin, f, first) = fixture();
        // What another fetch left behind must not matter.
        f.run(&["fetch", "-q", "origin", "main"]);
        assert_eq!(checkout(&f, None).unwrap(), "pr/5");
        assert_eq!(f.run(&["rev-parse", "HEAD"]), first);
        assert_eq!(f.run(&["branch", "--show-current"]), "pr/5");
        assert_eq!(f.run(&["for-each-ref", "refs/trellis/fetch"]), "");
        f.session().refs().unwrap();

        // Updates, both from elsewhere and while checked out.
        let second = update(&origin, "3");
        f.run(&["checkout", "-q", "main"]);
        checkout(&f, None).unwrap();
        assert_eq!(f.run(&["rev-parse", "HEAD"]), second);
        let third = update(&origin, "4");
        checkout(&f, None).unwrap();
        assert_eq!(f.run(&["rev-parse", "pr/5"]), third);
        assert_eq!(f.run(&["status", "--porcelain"]), "");

        // A local commit on top is kept.
        let mine = f.commit("b.txt", "mine", "mine");
        checkout(&f, None).unwrap();
        assert_eq!(f.run(&["rev-parse", "HEAD"]), mine);
    }

    #[test]
    fn from_the_same_repository() {
        let (origin, f, first) = fixture();
        assert_eq!(checkout(&f, Some("work")).unwrap(), "work");
        assert_eq!(f.run(&["rev-parse", "HEAD"]), first);
        assert_eq!(
            f.run(&["rev-parse", "--abbrev-ref", "work@{upstream}"]),
            "origin/work"
        );
        let second = update(&origin, "3");
        f.run(&["checkout", "-q", "main"]);
        checkout(&f, Some("work")).unwrap();
        assert_eq!(f.run(&["rev-parse", "HEAD"]), second);
    }

    #[test]
    fn leaves_unrelated_branches_alone() {
        let (_origin, f, first) = fixture();
        f.run(&["branch", "work"]);
        assert_eq!(checkout(&f, Some("work")).unwrap(), "pr/5");
        assert_eq!(f.run(&["rev-parse", "HEAD"]), first);
        assert_eq!(f.run(&["rev-parse", "work"]), f.run(&["rev-parse", "main"]));

        let (_origin, f, _) = fixture();
        f.run(&["branch", "pr/5"]);
        assert!(matches!(checkout(&f, None), Err(Error::Refused(_))));
    }

    #[test]
    fn failing_changes_nothing() {
        let (origin, f, _) = fixture();
        checkout(&f, None).unwrap();
        let mine = f.commit("b.txt", "mine", "mine");
        f.run(&["checkout", "-q", "main"]);
        update(&origin, "3");
        assert!(matches!(checkout(&f, None), Err(Error::Refused(_))));
        assert_eq!(f.run(&["branch", "--show-current"]), "main");
        assert_eq!(f.run(&["rev-parse", "pr/5"]), mine);

        let (origin, f, first) = fixture();
        checkout(&f, None).unwrap();
        f.run(&["checkout", "-q", "main"]);
        update(&origin, "3");
        f.write("a.txt", "uncommitted");
        assert!(checkout(&f, None).is_err());
        assert_eq!(f.run(&["branch", "--show-current"]), "main");
        assert_eq!(f.run(&["rev-parse", "pr/5"]), first);
    }

    #[test]
    fn can_be_undone() {
        let (_origin, f, _) = fixture();
        checkout(&f, None).unwrap();
        f.session().undo().unwrap();
        assert_eq!(f.run(&["branch", "--show-current"]), "main");
        assert_eq!(f.run(&["branch", "--list", "pr/5"]), "");
    }
}

#[test]
fn a_session_can_be_paused_once() {
    let f = Fixture::history();
    let session = f.session();
    let paused = session.pause();
    assert!(paused.is_some());
    assert!(session.pause().is_none());
    drop(paused);
    assert!(session.pause().is_some());
}

mod history_edits {
    use super::*;
    use git_core::{Error, HistoryEdit::*};

    fn hook(f: &Fixture, name: &str) {
        let path = f.path().join(".git/hooks").join(name);
        std::fs::write(&path, "#!/bin/sh\necho rejected >&2\nexit 1\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    #[test]
    fn reword_preserves_author_files_and_staging() {
        let f = Fixture::new();
        f.commit("a", "base", "base");
        let oid = f.commit("a", "old", "old");
        f.run(&["config", "user.name", "Bob"]);
        f.run(&["config", "user.email", "bob@example.invalid"]);
        f.run(&["commit", "--allow-empty", "-m", "empty"]);
        let head = f.commit("b", "later", "later");
        let author = || f.run(&["show", "-s", "--format=%an %ae %aI", "HEAD~2"]);
        let original = author();
        f.write("a", "staged");
        f.run(&["add", "a"]);
        f.write("a", "working\n");
        f.write("new", "untracked");
        let status = || f.run(&["status", "--porcelain"]);
        let before = status();
        let s = f.session();
        let message = "subject\n\n# keep this\nbody";
        let out = s
            .edit_history(Reword {
                oid: oid.clone(),
                message: message.into(),
            })
            .unwrap();
        assert_eq!(out.unwrap(), f.run(&["rev-parse", "HEAD~2"]));
        assert_eq!(author(), original);
        assert_eq!(f.run(&["show", "-s", "--format=%B", "HEAD~2"]), message);
        assert_eq!(f.run(&["log", "-2", "--format=%s"]), "later\nempty");
        assert_eq!(status(), before);
        assert_eq!(f.run(&["show", ":a"]), "staged");
        assert_eq!(std::fs::read(f.path().join("a")).unwrap(), b"working\n");
        assert_eq!(std::fs::read(f.path().join("new")).unwrap(), b"untracked");
        let rewritten = f.run(&["rev-parse", "HEAD"]);
        assert_eq!(s.undo().unwrap(), format!("Reword {}", &oid[..7]));
        assert_eq!(f.run(&["rev-parse", "HEAD"]), head);
        assert_eq!(status(), before);
        s.redo().unwrap();
        assert_eq!(f.run(&["rev-parse", "HEAD"]), rewritten);
        assert_eq!(status(), before);
    }

    #[test]
    fn reword_preserves_sparse_and_assumed_unchanged_files() {
        let f = Fixture::new();
        std::fs::create_dir(f.path().join("in")).unwrap();
        let oid = f.commit("outside", "excluded", "root");
        f.commit("in/quiet", "unchanged", "inside");
        f.commit("in/file", "initial", "tip");
        f.run(&["sparse-checkout", "set", "--no-cone", "/in/"]);
        f.run(&["update-index", "--assume-unchanged", "in/quiet"]);
        f.write("in/quiet", "local");
        f.write("in/file", "staged");
        f.run(&["add", "in/file"]);
        let flags = f.run(&["ls-files", "-v"]);
        let status = f.run(&["status", "--porcelain"]);
        assert!(flags.contains("S outside") && flags.contains("h in/quiet"));
        f.session()
            .edit_history(Reword {
                oid,
                message: "renamed".into(),
            })
            .unwrap();
        assert_eq!(std::fs::read(f.path().join("in/quiet")).unwrap(), b"local");
        assert_eq!(f.run(&["ls-files", "-v"]), flags);
        assert_eq!(f.run(&["status", "--porcelain"]), status);
    }

    #[test]
    fn reword_root_and_tip() {
        let f = Fixture::new();
        let root = f.commit("a", "one", "one");
        let head = f.commit("b", "two", "two");
        let s = f.session();
        assert!(matches!(
            s.edit_history(Reword {
                oid: head.clone(),
                message: " \n".into()
            }),
            Err(Error::Refused(_))
        ));
        for (oid, message) in [(head, "tip"), (root, "root")] {
            s.edit_history(Reword {
                oid,
                message: message.into(),
            })
            .unwrap();
        }
        assert_eq!(f.run(&["log", "--format=%s"]), "tip\nroot");
    }

    #[test]
    fn hook_failure_leaves_index_unchanged() {
        let f = Fixture::new();
        let oid = f.commit("a", "one", "one");
        let head = f.commit("b", "two", "two");
        f.write("a", "staged");
        f.run(&["add", "a"]);
        f.write("a", "working");
        let index = f.run(&["write-tree"]);
        let status = f.run(&["status", "--porcelain"]);
        hook(&f, "commit-msg");
        let s = f.session();
        let err = s
            .edit_history(Reword {
                oid,
                message: "new".into(),
            })
            .unwrap_err();
        assert!(matches!(err, Error::Command{stderr,..} if stderr.contains("rejected")));
        assert_eq!(f.run(&["rev-parse", "HEAD"]), head);
        assert_eq!(f.run(&["write-tree"]), index);
        assert_eq!(f.run(&["status", "--porcelain"]), status);
        assert_eq!(std::fs::read(f.path().join("a")).unwrap(), b"working");
        assert!(s.op_state().is_none());
        assert!(s.undo_state().undo.is_none());
    }

    #[test]
    fn squash_and_update_stacked_refs() {
        for enabled in [true, false] {
            let f = Fixture::new();
            f.run(&["config", "rebase.updateRefs", &enabled.to_string()]);
            f.commit("base", "base", "base");
            let a = f.commit("a", "a", "a");
            let b = f.commit("b", "b", "b");
            f.run(&["branch", "stack"]);
            let other = tempfile::tempdir().unwrap();
            f.run(&[
                "worktree",
                "add",
                "-b",
                "checked",
                other.path().to_str().unwrap(),
            ]);
            f.run(&["branch", "rebasing"]);
            let linked = tempfile::tempdir().unwrap();
            let path = linked.path().to_str().unwrap();
            f.run(&["worktree", "add", "--detach", path]);
            let git_dir = f.run(&["-C", path, "rev-parse", "--absolute-git-dir"]);
            let rebase = Path::new(&git_dir).join("rebase-merge");
            std::fs::create_dir(&rebase).unwrap();
            std::fs::write(rebase.join("head-name"), "refs/heads/rebasing\n").unwrap();
            let c = f.commit("c", "c", "c");
            f.commit("d", "d", "d");
            let tree = f.run(&["rev-parse", "HEAD^{tree}"]);
            let s = f.session();
            let squash = |oids| {
                s.edit_history(Squash {
                    oids,
                    message: "combined".into(),
                })
            };
            assert!(matches!(
                squash(vec![a.clone(), c.clone()]),
                Err(Error::Refused(_))
            ));
            assert!(matches!(
                squash(vec![a.clone(), a.clone()]),
                Err(Error::Refused(_))
            ));
            let result = squash(vec![c, a, b.clone()]).unwrap();
            let combined = f.run(&["rev-parse", "HEAD~1"]);
            assert_eq!(result.as_ref(), Some(&combined));
            assert_eq!(f.run(&["rev-parse", "checked"]), b);
            assert_eq!(f.run(&["rev-parse", "rebasing"]), b);
            assert_eq!(
                f.run(&["rev-parse", "stack"]),
                if enabled { combined } else { b.clone() }
            );
            assert_eq!(f.run(&["log", "--format=%s"]), "d\ncombined\nbase");
            assert_eq!(f.run(&["rev-parse", "HEAD^{tree}"]), tree);
            assert_eq!(s.undo().unwrap(), "Squash 3 commits");
            assert_eq!(f.run(&["rev-parse", "stack"]), b);
        }
    }

    #[test]
    fn plan_range_and_invalid_lines() {
        let f = Fixture::new();
        let a = f.commit("a", "a", "one\n\nCo-authored-by: B <b@example.invalid>");
        let b = f.commit("b", "b", "two");
        f.run(&["checkout", "-b", "side", &a]);
        let c = f.commit("c", "c", "three");
        let s = f.session();
        let plan = || s.history_plan(vec![c.clone(), a.clone()]).unwrap();
        assert!(!plan().published);
        f.run(&["update-ref", "refs/remotes/origin/main", &b]);
        assert!(plan().published);
        assert_eq!(plan().oids, [a.clone(), c.clone()]);
        assert_eq!(
            plan().message,
            "one\n\nCo-authored-by: B <b@example.invalid>\n\nthree"
        );
        for (from, to) in [(&a, &c), (&c, &a)] {
            let range = s.commit_range(from.clone(), to.clone()).unwrap();
            assert_eq!(range.len(), 2);
            assert_eq!(range[0].oid, a);
            assert_eq!(range[1].summary, "three");
        }
        assert!(matches!(
            s.commit_range(b.clone(), c.clone()),
            Err(Error::Refused(_))
        ));
        assert!(matches!(s.history_plan(vec![b]), Err(Error::Refused(_))));
        f.run(&["merge", "--no-edit", "main"]);
        assert!(matches!(
            s.edit_history(Squash {
                oids: vec![a, c],
                message: "combined".into()
            }),
            Err(Error::Refused(_))
        ));
    }

    #[test]
    fn range_includes_at_most_a_thousand_commits() {
        let f = Fixture::new();
        let input = "commit refs/heads/main\ncommitter Ann <ann@example.invalid> 1234567890 +0000\ndata 1\na\n\n".repeat(1001);
        f.git
            .run_input(f.path(), ["fast-import", "--quiet"], Some(input.as_bytes()))
            .unwrap();
        let head = f.run(&["rev-parse", "HEAD"]);
        let s = f.session();
        let range = |rev| s.commit_range(f.run(&["rev-parse", rev]), head.clone());
        assert_eq!(range("HEAD~999").unwrap().len(), 1000);
        assert!(matches!(range("HEAD~1000"), Err(Error::Refused(_))));
    }

    #[test]
    fn drop_middle_and_root() {
        let f = Fixture::new();
        let a = f.commit("a", "a", "a");
        let b = f.commit("b", "b", "b");
        let c = f.commit("c", "c", "c");
        let s = f.session();
        assert!(matches!(
            s.edit_history(Drop {
                oids: vec![a.clone(), b.clone(), c.clone()]
            }),
            Err(Error::Refused(_))
        ));
        let out = s
            .edit_history(Drop {
                oids: vec![b.clone()],
            })
            .unwrap();
        assert_eq!(out.as_ref(), Some(&a));
        assert!(!f.path().join("b").exists());
        assert_eq!(s.undo().unwrap(), format!("Drop {}", &b[..7]));
        assert_eq!(f.run(&["rev-parse", "HEAD"]), c);
        let out = s
            .edit_history(Drop {
                oids: vec![a.clone(), c],
            })
            .unwrap();
        assert_eq!(out.unwrap(), f.run(&["rev-parse", "HEAD"]));
        assert_eq!(f.run(&["log", "--format=%s"]), "b");
        assert_eq!(s.undo().unwrap(), "Drop 2 commits");
        let out = s.edit_history(Drop { oids: vec![a] }).unwrap();
        assert!(out.is_none());
        assert_eq!(f.run(&["log", "--format=%s"]), "c\nb");
    }

    #[test]
    fn conflicts_refuse_without_changing_state() {
        for fixup in [false, true] {
            let f = Fixture::new();
            let a = f.commit("a", "one", "one");
            let b = f.commit("a", "two", "two");
            let head = f.commit("a", "three", "three");
            let edit = if fixup {
                f.write("a", "fixed");
                f.run(&["add", "a"]);
                Fixup { oid: a }
            } else {
                Drop { oids: vec![b] }
            };
            let status = f.run(&["status", "--porcelain"]);
            let index = f.run(&["write-tree"]);
            let bytes = std::fs::read(f.path().join("a")).unwrap();
            let s = f.session();
            let err = s.edit_history(edit).unwrap_err();
            assert!(
                matches!(&err,Error::Refused(text) if text.contains("in a.")),
                "{err:?}"
            );
            assert_eq!(f.run(&["rev-parse", "HEAD"]), head);
            assert_eq!(f.run(&["write-tree"]), index);
            assert_eq!(f.run(&["status", "--porcelain"]), status);
            assert_eq!(std::fs::read(f.path().join("a")).unwrap(), bytes);
            assert!(s.op_state().is_none());
            assert!(s.undo_state().undo.is_none());
        }
    }

    #[test]
    fn edits_never_check_out_old_ignored_files() {
        let f = Fixture::new();
        f.commit(".env", "tracked", "old");
        let a = f.commit("a", "one", "one");
        let b = f.commit("b", "two", "two");
        f.run(&["rm", ".env"]);
        let head = f.commit(".gitignore", ".env\n", "ignore");
        f.write(".env", "local only");
        let s = f.session();
        for edit in [
            Reword {
                oid: a.clone(),
                message: "new".into(),
            },
            Squash {
                oids: vec![a.clone(), b.clone()],
                message: "joined".into(),
            },
            Drop { oids: vec![b] },
            Fixup { oid: a },
        ] {
            if matches!(edit, Fixup { .. }) {
                f.write("a", "fixed");
                f.run(&["add", "a"]);
            }
            s.edit_history(edit).unwrap();
            assert_eq!(std::fs::read(f.path().join(".env")).unwrap(), b"local only");
            s.undo().unwrap();
            assert_eq!(f.run(&["rev-parse", "HEAD"]), head);
        }
    }

    #[test]
    fn staged_and_working_versions_survive_unrelated_edits() {
        let f = Fixture::new();
        let root = f.commit("a", "base", "base");
        let drop = f.commit("b", "other", "other");
        f.write("a", "X");
        f.run(&["add", "a"]);
        f.write("a", "Y");
        let s = f.session();
        s.edit_history(Drop { oids: vec![drop] }).unwrap();
        assert_eq!(f.run(&["show", ":a"]), "X");
        assert_eq!(std::fs::read(f.path().join("a")).unwrap(), b"Y");
        s.edit_history(Reword {
            oid: root,
            message: "new".into(),
        })
        .unwrap();
        assert_eq!(f.run(&["show", ":a"]), "X");
        assert_eq!(std::fs::read(f.path().join("a")).unwrap(), b"Y");
    }

    #[test]
    fn drop_rolls_back_when_ref_transaction_fails() {
        let f = Fixture::new();
        f.commit("a", "base", "base");
        let head = f.commit("a", "new", "new");
        f.write("b", "staged");
        f.run(&["add", "b"]);
        f.write("b", "working");
        let index = f.run(&["write-tree"]);
        hook(&f, "reference-transaction");
        let s = f.session();
        let err = s
            .edit_history(Drop {
                oids: vec![head.clone()],
            })
            .unwrap_err();
        assert!(matches!(err,Error::Command{stderr,..} if stderr.contains("rejected")));
        assert_eq!(f.run(&["rev-parse", "HEAD"]), head);
        assert_eq!(f.run(&["write-tree"]), index);
        assert_eq!(std::fs::read(f.path().join("a")).unwrap(), b"new");
        assert_eq!(std::fs::read(f.path().join("b")).unwrap(), b"working");
        assert!(s.undo_state().undo.is_none());
    }

    #[test]
    fn drop_refuses_to_overwrite_ignored_file() {
        let f = Fixture::new();
        f.commit(".env", "tracked", "old");
        f.run(&["rm", ".env"]);
        let oid = f.commit(".gitignore", ".env\n", "ignore");
        f.write(".env", "local only");
        let out = f.session().edit_history(Drop { oids: vec![oid] });
        assert!(matches!(out, Err(Error::Refused(_))), "{out:?}");
        assert_eq!(std::fs::read(f.path().join(".env")).unwrap(), b"local only");
    }

    #[test]
    fn drop_does_not_consume_an_already_staged_revert() {
        let f = Fixture::new();
        f.commit("a", "base", "base");
        let head = f.commit("a", "new", "new");
        f.write("a", "base");
        f.run(&["add", "a"]);
        let out = f.session().edit_history(Drop {
            oids: vec![head.clone()],
        });
        assert!(matches!(out, Err(Error::Refused(_))));
        assert_eq!(f.run(&["show", ":a"]), "base");
        assert_eq!(f.run(&["rev-parse", "HEAD"]), head);
    }

    #[test]
    fn drop_refuses_modified_assume_unchanged_file() {
        let f = Fixture::new();
        f.commit("a", "base", "base");
        let head = f.commit("a", "new", "new");
        f.run(&["update-index", "--assume-unchanged", "a"]);
        f.write("a", "local only");
        let result = f.session().edit_history(Drop {
            oids: vec![head.clone()],
        });
        assert_eq!(std::fs::read(f.path().join("a")).unwrap(), b"local only");
        assert!(matches!(result, Err(Error::Refused(_))), "{result:?}");
        assert_eq!(f.run(&["rev-parse", "HEAD"]), head);
    }

    #[test]
    fn drop_refuses_dirty_files() {
        let f = Fixture::new();
        f.commit("a", "old", "old");
        let head = f.commit("a", "new", "new");
        f.write("a", "working");
        let s = f.session();
        let err = s
            .edit_history(Drop {
                oids: vec![head.clone()],
            })
            .unwrap_err();
        assert!(
            matches!(&err,Error::Refused(text) if text.contains("uncommitted")),
            "{err:?}"
        );
        assert_eq!(f.run(&["rev-parse", "HEAD"]), head);
        assert_eq!(f.run(&["show", ":a"]), "new");
        assert_eq!(std::fs::read(f.path().join("a")).unwrap(), b"working");
        assert!(s.undo_state().undo.is_none());
    }

    #[test]
    fn edits_copy_notes_only_for_rewritten_commits() {
        let f = Fixture::new();
        let oid = f.commit("a", "one", "one");
        f.run(&["config", "notes.rewriteRef", "refs/notes/commits"]);
        f.run(&["notes", "add", "-m", "annotation"]);
        f.session()
            .edit_history(Reword {
                oid,
                message: "new".into(),
            })
            .unwrap();
        assert_eq!(f.run(&["notes", "show"]), "annotation");

        let dropped = f.commit("a", "two", "change");
        f.run(&["notes", "add", "-m", "dropped"]);
        f.commit("a", "one", "restore");
        f.run(&["notes", "add", "-m", "becomes empty"]);
        f.commit("b", "later", "later");
        f.run(&["notes", "add", "-m", "later note"]);
        f.session()
            .edit_history(Drop {
                oids: vec![dropped],
            })
            .unwrap();
        assert_eq!(f.run(&["notes", "show", "HEAD^"]), "annotation");
        assert_eq!(f.run(&["notes", "show"]), "later note");
    }

    #[test]
    fn empty_commit_hook_and_detached_head() {
        let f = Fixture::new();
        let root = f.commit("a", "a", "a");
        f.run(&["commit", "--allow-empty", "-m", "empty"]);
        f.run(&["checkout", "--detach"]);
        let oid = f.run(&["rev-parse", "HEAD"]);
        hook(&f, "commit-msg");
        f.write(
            ".git/hooks/commit-msg",
            "#!/bin/sh\necho Change-Id: added >> \"$1\"\n",
        );
        let s = f.session();
        let new = s
            .edit_history(Reword {
                oid: oid.clone(),
                message: "\nnew  \n# keep  \n\n".into(),
            })
            .unwrap()
            .unwrap();
        assert_eq!(f.run(&["rev-parse", "HEAD"]), new);
        assert_eq!(f.run(&["rev-parse", "HEAD^"]), root);
        assert_eq!(f.run(&["rev-parse", "main"]), oid);
        assert_eq!(
            f.run(&["show", "-s", "--format=%B"]),
            "new\n# keep\nChange-Id: added"
        );
        s.undo().unwrap();
        assert_eq!(f.run(&["rev-parse", "HEAD"]), oid);
    }

    #[test]
    fn pre_commit_rejection_keeps_staging() {
        let f = Fixture::new();
        let oid = f.commit("a", "a", "a");
        f.write("a", "staged");
        f.run(&["add", "a"]);
        hook(&f, "pre-commit");
        let s = f.session();
        let err = s.edit_history(Fixup { oid: oid.clone() }).unwrap_err();
        assert!(matches!(err,Error::Command{stderr,..} if stderr.contains("rejected")));
        assert_eq!(f.run(&["show", ":a"]), "staged");
        assert_eq!(f.run(&["rev-parse", "HEAD"]), oid);
        assert!(s.undo_state().undo.is_none());
    }

    #[test]
    fn drop_skips_newly_empty_commit() {
        let f = Fixture::new();
        let root = f.commit("a", "base", "base");
        let oid = f.commit("a", "change", "change");
        f.commit("a", "base", "restore");
        let out = f.session().edit_history(Drop { oids: vec![oid] }).unwrap();
        assert_eq!(out.as_ref(), Some(&root));
        assert_eq!(f.run(&["rev-parse", "HEAD"]), root);
    }

    #[test]
    fn replay_preserves_encoded_messages() {
        for fix in [false, true] {
            let f = Fixture::new();
            let a = f.commit("a", "base", "base\n\n# first");
            let b = f.commit("b", "b", "b");
            f.commit("c", "c", "later\n\n# later");
            let raw = b"caf\xe9\n\n# last\n";
            f.git
                .run_input(
                    f.path(),
                    [
                        "-c",
                        "i18n.commitEncoding=ISO-8859-1",
                        "commit",
                        "--allow-empty",
                        "--cleanup=verbatim",
                        "-F",
                        "-",
                    ],
                    Some(raw),
                )
                .unwrap();
            let edit = if fix {
                f.write("a", "fixed");
                f.run(&["add", "a"]);
                Fixup { oid: a }
            } else {
                Drop { oids: vec![b] }
            };
            f.session().edit_history(edit).unwrap();
            let bytes = f
                .git
                .run(f.path(), ["cat-file", "commit", "HEAD"])
                .unwrap()
                .stdout;
            assert!(bytes.ends_with(b"encoding ISO-8859-1\n\ncaf\xe9\n\n# last\n"));
            assert_eq!(
                f.run(&["show", "-s", "--format=%B", "HEAD^"]),
                "later\n\n# later"
            );
            assert_eq!(
                f.run(&[
                    "show",
                    "-s",
                    "--format=%B",
                    if fix { "HEAD~3" } else { "HEAD~2" }
                ]),
                "base\n\n# first"
            );
        }
    }

    #[test]
    fn staged_fixup_and_soft_undo() {
        let f = Fixture::new();
        let oid = f.commit("a", "one", "one");
        let head = f.commit("b", "two", "two");
        let s = f.session();
        let fix = || s.edit_history(Fixup { oid: oid.clone() });
        assert!(matches!(fix(), Err(Error::Refused(_))));
        f.write("a", "fixed");
        f.run(&["add", "a"]);
        f.write("b", "working");
        let status = f.run(&["status", "--porcelain"]);
        let out = fix().unwrap();
        assert_eq!(out.unwrap(), f.run(&["rev-parse", "HEAD~1"]));
        assert_eq!(f.run(&["show", "HEAD~1:a"]), "fixed");
        assert_eq!(f.run(&["log", "--format=%s"]), "two\none");
        assert_eq!(std::fs::read(f.path().join("b")).unwrap(), b"working");
        assert_eq!(s.undo().unwrap(), format!("Fix up {}", &oid[..7]));
        assert_eq!(f.run(&["rev-parse", "HEAD"]), head);
        assert_eq!(f.run(&["status", "--porcelain"]), status);
        assert_eq!(f.run(&["show", ":a"]), "fixed");
    }

    #[test]
    fn autosquash_reorders_fixup() {
        let f = Fixture::new();
        f.run(&["config", "sequence.editor", "true"]);
        let base = f.commit("base", "base", "base");
        f.commit("a", "a", "one");
        f.commit("b", "b", "two");
        f.commit("a", "fixed", "fixup! one");
        let out = f.session().rebase(&base, true, false, true).unwrap();
        assert!(!out.stopped);
        assert_eq!(f.run(&["log", "--format=%s"]), "two\none\nbase");
        assert_eq!(f.run(&["show", "HEAD~1:a"]), "fixed");
    }
}
