use std::path::Path;

use git_core::{AiTool, Git, GraphOptions, Session, open_repo};

fn git(git: &Git, dir: &Path, args: &[&str]) -> String {
    let out = git.run(dir, args).expect("git command");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

fn init(git_cli: &Git) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    git(git_cli, dir.path(), &["init", "-q", "-b", "main"]);
    git(git_cli, dir.path(), &["config", "user.name", "Test"]);
    git(
        git_cli,
        dir.path(),
        &["config", "user.email", "test@example.invalid"],
    );
    git(git_cli, dir.path(), &["config", "commit.gpgsign", "false"]);
    dir
}

#[test]
fn unborn_branch() {
    let cli = Git::discover().unwrap();
    let dir = init(&cli);
    let summary = open_repo(dir.path()).unwrap();
    assert_eq!(summary.head.branch.as_deref(), Some("main"));
    assert_eq!(summary.head.oid, None);
}

#[test]
fn head_commit_from_subdirectory() {
    let cli = Git::discover().unwrap();
    let dir = init(&cli);
    git(
        &cli,
        dir.path(),
        &[
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "First commit\n\nBody",
        ],
    );
    let oid = git(&cli, dir.path(), &["rev-parse", "HEAD"]);
    std::fs::create_dir(dir.path().join("sub")).unwrap();

    let summary = open_repo(&dir.path().join("sub")).unwrap();
    assert_eq!(summary.head.oid.as_deref(), Some(oid.as_str()));
    assert_eq!(summary.head.summary.as_deref(), Some("First commit"));
}

#[test]
fn co_authors_in_history_and_details() {
    let cli = Git::discover().unwrap();
    let dir = init(&cli);
    let body = "Update tests\n\n\
                Co-authored-by: Codex <noreply@openai.com>\n\
                Co-authored-by: Claude <noreply@anthropic.com>\n\
                Co-authored-by: Codex <codex@example.org>";
    git(
        &cli,
        dir.path(),
        &["commit", "-q", "--allow-empty", "-m", "Subject", "-m", body],
    );
    let (session, _) = Session::open(cli, dir.path()).unwrap();
    session.load_graph(&GraphOptions::default()).unwrap();
    let rows = session.graph_rows(0, 1).unwrap();
    assert_eq!(rows[0].ai_tools, [AiTool::Codex, AiTool::Claude]);
    let details = session.commit_details(&rows[0].oid).unwrap();
    assert_eq!(details.co_authors.len(), 3);
    assert_eq!(details.co_authors[0].tool, Some(AiTool::Codex));
    assert_eq!(details.body, "Update tests");
}

#[test]
fn detached_head() {
    let cli = Git::discover().unwrap();
    let dir = init(&cli);
    git(
        &cli,
        dir.path(),
        &["commit", "-q", "--allow-empty", "-m", "c1"],
    );
    git(&cli, dir.path(), &["checkout", "-q", "--detach"]);
    assert_eq!(open_repo(dir.path()).unwrap().head.branch, None);
}

#[test]
fn not_a_repo() {
    let dir = tempfile::tempdir().unwrap();
    assert!(open_repo(dir.path()).is_err());
}
