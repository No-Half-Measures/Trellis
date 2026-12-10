//! In their own process because they let git clone submodules from local paths.

use std::path::{Path, PathBuf};
use std::sync::Once;

use git_core::{
    BlobContent, Cancel, DiffSide, Error, Git, MergeMode, Resolution, Session, SubmoduleState,
};

struct Fixture {
    _tmp: tempfile::TempDir,
    git: Git,
    /// The submodule's origin.
    lib: PathBuf,
    /// The repository that uses it, at `deps/lib`.
    app: PathBuf,
}

impl Fixture {
    fn run(&self, dir: &Path, args: &[&str]) -> String {
        let out = self.git.run(dir, args).unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    fn commit(&self, dir: &Path, name: &str) -> String {
        std::fs::write(dir.join(name), name).unwrap();
        self.run(dir, &["add", "--all"]);
        self.run(dir, &["commit", "-qm", name]);
        self.run(dir, &["rev-parse", "HEAD"])
    }

    fn identify(&self, dir: &Path) {
        self.run(dir, &["config", "user.name", "T"]);
        self.run(dir, &["config", "user.email", "t@example.com"]);
        self.run(dir, &["config", "commit.gpgsign", "false"]);
    }

    fn open(&self, dir: &Path) -> Session {
        Session::open(self.git.clone(), dir).unwrap().0
    }

    fn new() -> Self {
        static ALLOW: Once = Once::new();
        // SAFETY: setting variables is thread-safe on Windows.
        ALLOW.call_once(|| unsafe { std::env::set_var("GIT_ALLOW_PROTOCOL", "file") });
        let tmp = tempfile::tempdir().unwrap();
        let f = Self {
            git: Git::discover().unwrap(),
            lib: tmp.path().join("lib"),
            app: tmp.path().join("app"),
            _tmp: tmp,
        };
        for dir in [&f.lib, &f.app] {
            std::fs::create_dir(dir).unwrap();
            f.run(dir, &["init", "-q", "-b", "main"]);
            f.identify(dir);
            f.commit(dir, "first");
        }
        let url = f.lib.to_string_lossy().replace('\\', "/");
        f.open(&f.app)
            .add_submodule(&url, "deps/lib", &Cancel::default(), |_| {})
            .unwrap();
        f.run(&f.app, &["commit", "-qm", "add lib"]);
        f.identify(&f.sub());
        f
    }

    fn sub(&self) -> PathBuf {
        self.app.join("deps/lib")
    }
}

fn update(s: &Session, latest: bool) {
    s.update_submodules(&["deps/lib".into()], latest, &Cancel::default(), |_| {})
        .unwrap();
}

#[test]
fn clones_and_updates() {
    let f = Fixture::new();
    let first = f.run(&f.lib, &["rev-parse", "HEAD"]);
    let clone = f.app.with_file_name("clone");
    f.run(&f.app, &["clone", "-q", ".", clone.to_str().unwrap()]);
    let s = f.open(&clone);
    let state = || {
        let list = s.submodules().unwrap();
        assert_eq!(list.len(), 1);
        (list[0].state, list[0].head.clone())
    };
    assert_eq!(state(), (SubmoduleState::Uninitialized, None));
    update(&s, false);
    assert_eq!(state(), (SubmoduleState::UpToDate, Some(first.clone())));

    let second = f.commit(&f.lib, "second");
    update(&s, true);
    assert_eq!(state(), (SubmoduleState::Moved, Some(second)));
    update(&s, false);
    assert_eq!(state(), (SubmoduleState::UpToDate, Some(first)));
}

#[test]
fn opens_as_its_own_repository() {
    let f = Fixture::new();
    let (s, summary) = Session::open(f.git.clone(), &f.sub()).unwrap();
    assert_eq!(
        summary.workdir.unwrap().canonicalize().unwrap(),
        f.sub().canonicalize().unwrap()
    );
    std::fs::write(f.sub().join("first"), "changed").unwrap();
    assert_eq!(s.status().unwrap().unstaged[0].path, "first");
}

#[test]
fn moved_submodules_show_in_status_and_diffs() {
    let f = Fixture::new();
    let s = f.open(&f.app);
    let first = f.run(&f.sub(), &["rev-parse", "HEAD"]);

    std::fs::write(f.sub().join("untracked"), "x").unwrap();
    let st = s.status().unwrap();
    assert!(st.unstaged.is_empty());
    assert_eq!(st.dirty_submodules, ["deps/lib"]);

    let second = f.commit(&f.sub(), "second");
    let st = s.status().unwrap();
    assert!(st.unstaged[0].submodule && st.dirty_submodules.is_empty());
    let change = |side| {
        let d = s.working_diff(side, "deps/lib", None).unwrap();
        assert!(d.hunks.is_empty());
        d.submodule.map(|c| (c.old, c.new))
    };
    let moved = Some((Some(first.clone()), Some(second.clone())));
    assert_eq!(change(DiffSide::Unstaged), moved);
    s.stage(&["deps/lib".into()]).unwrap();
    assert_eq!(change(DiffSide::Staged), moved);
    f.run(&f.app, &["commit", "-qm", "bump"]);
    let diff = s.file_diff("HEAD", "deps/lib", None);
    assert!(diff.is_err(), "only full ids are accepted");
    let head = f.run(&f.app, &["rev-parse", "HEAD"]);
    let diff = s.file_diff(&head, "deps/lib", None).unwrap();
    let oid = |b| match b {
        BlobContent::Submodule { oid } => oid,
        other => panic!("{other:?}"),
    };
    assert_eq!((oid(diff.old), oid(diff.new)), (first, second));
}

#[test]
fn resolves_conflicts_to_one_side() {
    let f = Fixture::new();
    let s = f.open(&f.app);
    let first = f.run(&f.sub(), &["rev-parse", "HEAD"]);
    let bump = |branch: &str| {
        f.run(&f.app, &["checkout", "-q", "-B", branch, "main"]);
        f.run(&f.sub(), &["checkout", "-q", "-B", branch, &first]);
        let oid = f.commit(&f.sub(), branch);
        f.run(&f.app, &["commit", "-qam", branch]);
        oid
    };
    let theirs = bump("theirs");
    bump("ours");
    assert!(s.merge("theirs", MergeMode::Default).unwrap().conflicts);
    assert!(s.status().unwrap().conflicted[0].submodule);
    assert_eq!(s.submodules().unwrap()[0].state, SubmoduleState::Conflicted);
    let c = s.conflict_file("deps/lib").unwrap();
    assert!(c.has_ours && c.has_theirs && c.chunks.is_none());
    s.resolve_conflict("deps/lib", &Resolution::Theirs).unwrap();
    assert!(s.status().unwrap().conflicted.is_empty());
    assert_eq!(s.submodules().unwrap()[0].recorded, theirs);
}

#[test]
fn removes_only_without_local_changes() {
    let f = Fixture::new();
    let s = f.open(&f.app);
    std::fs::write(f.sub().join("first"), "changed").unwrap();
    assert!(matches!(
        s.remove_submodule("deps/lib"),
        Err(Error::Command { .. })
    ));
    assert!(f.sub().join("first").exists());
    f.run(&f.sub(), &["checkout", "-q", "."]);
    s.remove_submodule("deps/lib").unwrap();
    assert!(!f.sub().exists());
    assert!(s.submodules().unwrap().is_empty());
    assert!(!s.status().unwrap().staged.is_empty());
}

#[test]
fn gitmodules_cannot_point_at_other_paths() {
    let f = Fixture::new();
    std::fs::write(
        f.app.join(".gitmodules"),
        "[submodule \"x\"]\n\tpath = first\n\turl = x\n",
    )
    .unwrap();
    assert!(f.open(&f.app).submodules().unwrap().is_empty());
}
