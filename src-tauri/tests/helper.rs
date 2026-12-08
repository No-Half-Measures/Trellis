use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use trellis_lib::helper::{EditPurpose, HelperEvent, HelperServer, PromptKind, editor_command};

/// Runs `git credential fill` for example.com with prompts going to `server`.
fn credential_fill(server: &HelperServer) -> std::process::Output {
    let mut config = server.config().unwrap();
    config.program = env!("CARGO_BIN_EXE_trellis").into();
    let mut child = Command::new("git")
        .args(["-c", "credential.helper=", "credential", "fill"])
        .env("GIT_ASKPASS", &config.program)
        .env("GIT_TERMINAL_PROMPT", "0")
        .envs(config.env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"protocol=https\nhost=example.com\n\n")
        .unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn git_gets_credentials_from_the_app() {
    let server = HelperServer::new();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (replier, log) = (server.clone(), seen.clone());
    server.serve(move |event| {
        if let HelperEvent::Prompt(p) = event {
            log.lock().unwrap().push((p.prompt.clone(), p.kind));
            let answer = if p.kind == PromptKind::Text {
                "alice"
            } else {
                "s3cret"
            };
            replier.reply(p.id, Some(answer.into()));
        }
    });

    let out = credential_fill(&server);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.contains("username=alice\n"), "{stdout}");
    assert!(stdout.contains("password=s3cret\n"), "{stdout}");
    // Antivirus sandboxes may run the helper twice, so expect at least these.
    let seen = seen.lock().unwrap();
    assert!(seen.contains(&(
        "Username for 'https://example.com': ".to_owned(),
        PromptKind::Text
    )));
    assert!(seen.contains(&(
        "Password for 'https://alice@example.com': ".to_owned(),
        PromptKind::Secret
    )));
}

#[test]
fn a_cancelled_prompt_fails_authentication() {
    let server = HelperServer::new();
    let replier = server.clone();
    server.serve(move |event| {
        if let HelperEvent::Prompt(p) = event {
            replier.reply(p.id, None);
        }
    });

    let out = credential_fill(&server);
    assert!(!out.status.success());
    assert!(!String::from_utf8_lossy(&out.stdout).contains("password="));
}

#[test]
fn requests_without_the_token_are_ignored() {
    let server = HelperServer::new();
    let prompted = Arc::new(Mutex::new(false));
    let flag = prompted.clone();
    server.serve(move |_| *flag.lock().unwrap() = true);

    let mut config = server.config().unwrap();
    config.program = env!("CARGO_BIN_EXE_trellis").into();
    let out = Command::new(&config.program)
        .arg("Password: ")
        .envs(config.env)
        .env("TRELLIS_HELPER_TOKEN", "wrong")
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    assert!(!*prompted.lock().unwrap());
}

/// Runs `git commit` with the editor going to `server`.
fn commit_with_editor(server: &HelperServer) -> (tempfile::TempDir, std::process::Output) {
    let dir = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        Command::new("git")
            .args(args)
            .current_dir(dir.path())
            .output()
            .unwrap()
    };
    git(&["init", "-q"]);
    git(&["config", "user.name", "Ann"]);
    git(&["config", "user.email", "ann@example.invalid"]);
    git(&["config", "commit.gpgsign", "false"]);
    let mut config = server.config().unwrap();
    config.program = env!("CARGO_BIN_EXE_trellis").into();
    config.editor = editor_command(&config.program);
    let out = Command::new("git")
        .args(["commit", "--allow-empty"])
        .current_dir(dir.path())
        .env("GIT_EDITOR", &config.editor)
        .envs(config.env)
        .output()
        .unwrap();
    (dir, out)
}

#[test]
fn git_edits_messages_in_the_app() {
    let server = HelperServer::new();
    let replier = server.clone();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    server.serve(move |event| {
        if let HelperEvent::Edit(e) = event {
            log.lock().unwrap().push((e.purpose, e.content.clone()));
            replier.reply(
                e.id,
                Some(
                    "from the app
"
                    .into(),
                ),
            );
        }
    });

    let (dir, out) = commit_with_editor(&server);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let msg = Command::new("git")
        .args(["log", "-1", "--format=%s"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&msg.stdout).trim(), "from the app");
    let seen = seen.lock().unwrap();
    assert_eq!(seen[0].0, EditPurpose::Message);
    assert!(seen[0].1.contains("Please enter the commit message"));
}

#[test]
fn a_cancelled_edit_aborts_the_command() {
    let server = HelperServer::new();
    let replier = server.clone();
    server.serve(move |event| {
        if let HelperEvent::Edit(e) = event {
            replier.reply(e.id, None);
        }
    });

    let (_dir, out) = commit_with_editor(&server);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("problem with the editor"));
}
