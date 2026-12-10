#![cfg(windows)]

use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use pty::{Event, Shell, Terminal, shells};

const TIMEOUT: Duration = Duration::from_secs(20);

fn cmd() -> Shell {
    shells().into_iter().find(|s| s.id == "cmd").unwrap()
}

fn spawn(dir: &std::path::Path) -> (Terminal, Receiver<Event>) {
    let (tx, rx) = channel();
    let term = Terminal::spawn(&cmd(), dir, 100, 30, move |e| {
        let _ = tx.send(e);
    })
    .unwrap();
    // ConPTY waits for the cursor position it asks the terminal for.
    term.write("\x1b[1;1R".into());
    (term, rx)
}

/// Collects output until `needle` appears.
fn wait_for(term: &Terminal, rx: &Receiver<Event>, needle: &str) -> String {
    let mut text = String::new();
    while !text.contains(needle) {
        match rx.recv_timeout(TIMEOUT) {
            Ok(Event::Output(s)) => {
                text.push_str(&s);
                term.ack(1);
            }
            other => panic!("{other:?} before {needle:?} in {text:?}"),
        }
    }
    text
}

#[test]
fn runs_commands_in_the_folder_and_reports_the_exit_code() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("marker.txt"), "").unwrap();
    let (term, rx) = spawn(dir.path());
    term.write("dir /b\r".into());
    wait_for(&term, &rx, "marker.txt");
    term.resize(60, 20).unwrap();
    term.write("exit 3\r".into());
    let code = loop {
        match rx.recv_timeout(TIMEOUT).unwrap() {
            Event::Exit(code) => break code,
            Event::Output(_) => term.ack(1),
        }
    };
    assert_eq!(code, 3);
    term.write("ignored".into());
    term.resize(80, 20).unwrap();
}

#[test]
fn pauses_until_output_is_acknowledged() {
    let dir = tempfile::tempdir().unwrap();
    let (term, rx) = spawn(dir.path());
    term.write("for /L %i in (1,1,100000) do @echo line %i\r".into());
    let start = Instant::now();
    let mut chunks = 0;
    while rx.recv_timeout(Duration::from_secs(3)).is_ok() {
        chunks += 1;
        assert!(start.elapsed() < TIMEOUT, "never paused");
    }
    assert_eq!(chunks, 64);
    term.ack(64);
    assert!(matches!(rx.recv_timeout(TIMEOUT), Ok(Event::Output(_))));
}

#[test]
fn dropping_ends_a_busy_shell() {
    let dir = tempfile::tempdir().unwrap();
    let (term, rx) = spawn(dir.path());
    term.write("for /L %i in (1,0,2) do @echo busy\r".into());
    wait_for(&term, &rx, "busy");
    drop(term);
    let start = Instant::now();
    while !matches!(rx.recv_timeout(TIMEOUT).unwrap(), Event::Exit(_)) {
        assert!(start.elapsed() < TIMEOUT);
    }
}

#[test]
fn ctrl_c_interrupts_the_running_command() {
    let dir = tempfile::tempdir().unwrap();
    let (term, rx) = spawn(dir.path());
    term.write("ping -n 60 127.0.0.1\r".into());
    wait_for(&term, &rx, "TTL=");
    let start = Instant::now();
    term.write("\x03".into());
    term.write("echo inter^rupted\r".into());
    wait_for(&term, &rx, "interrupted");
    assert!(start.elapsed() < TIMEOUT, "ping ran to its end");
}
