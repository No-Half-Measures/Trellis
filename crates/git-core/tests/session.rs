use std::path::Path;

use git_core::{BlobContent, ChangeStatus, Git, GraphOptions, RefKind, Session};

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
    git_core::clone_repo(&f.git, &url, &dest, |_| {}).unwrap();
    let s = Session::open(f.git.clone(), &dest).unwrap().0;
    assert_eq!(s.refs().unwrap().head_branch.as_deref(), Some("main"));

    let err = git_core::clone_repo(
        &f.git,
        "Z:/definitely/missing",
        &target.path().join("bad"),
        |_| {},
    );
    assert!(err.is_err());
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
