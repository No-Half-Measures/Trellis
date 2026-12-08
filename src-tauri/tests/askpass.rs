use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use trellis_lib::askpass::{AskpassEvent, AskpassServer, PromptKind};

/// Runs `git credential fill` for example.com with prompts going to `server`.
fn credential_fill(server: &AskpassServer) -> std::process::Output {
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
    let server = AskpassServer::new();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (replier, log) = (server.clone(), seen.clone());
    server.serve(move |event| {
        if let AskpassEvent::Prompt(p) = event {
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
    let server = AskpassServer::new();
    let replier = server.clone();
    server.serve(move |event| {
        if let AskpassEvent::Prompt(p) = event {
            replier.reply(p.id, None);
        }
    });

    let out = credential_fill(&server);
    assert!(!out.status.success());
    assert!(!String::from_utf8_lossy(&out.stdout).contains("password="));
}

#[test]
fn requests_without_the_token_are_ignored() {
    let server = AskpassServer::new();
    let prompted = Arc::new(Mutex::new(false));
    let flag = prompted.clone();
    server.serve(move |_| *flag.lock().unwrap() = true);

    let mut config = server.config().unwrap();
    config.program = env!("CARGO_BIN_EXE_trellis").into();
    let out = Command::new(&config.program)
        .arg("Password: ")
        .envs(config.env)
        .env("TRELLIS_ASKPASS_TOKEN", "wrong")
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    assert!(!*prompted.lock().unwrap());
}
