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
