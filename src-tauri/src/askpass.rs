//! Credential and passphrase prompts from git and ssh.
//!
//! Network commands run with `GIT_ASKPASS` and `SSH_ASKPASS` pointing at this
//! executable. Started that way, Trellis opens no window: it sends the prompt
//! to the running app over a named pipe, prints the answer for git, and exits.
//! The pipe name is random and requests must carry a random token, both
//! passed only in the environment of the git process.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::hash::{BuildHasher, Hasher};
use std::io::{self, BufRead, BufReader, Write};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
use tokio::sync::watch;

const PIPE_ENV: &str = "TRELLIS_ASKPASS_PIPE";
const TOKEN_ENV: &str = "TRELLIS_ASKPASS_TOKEN";
/// Longest request the server reads; prompts are one short line.
const MAX_REQUEST: u64 = 64 * 1024;

#[derive(Serialize, Deserialize)]
struct Request {
    token: String,
    prompt: String,
}

#[derive(Serialize, Deserialize)]
struct Reply {
    answer: Option<String>,
}

/// If this process was started as an askpass helper, answers the prompt and
/// returns the exit code.
pub fn helper_main() -> Option<i32> {
    let pipe = std::env::var_os(PIPE_ENV)?;
    let token = std::env::var(TOKEN_ENV).ok()?;
    // git and ssh pass the prompt as the only argument.
    let prompt = std::env::args().nth(1).unwrap_or_default();
    Some(match ask(&pipe, &token, &prompt) {
        Ok(Some(answer)) => {
            let mut out = io::stdout().lock();
            match writeln!(out, "{answer}").and_then(|_| out.flush()) {
                Ok(()) => 0,
                Err(_) => 1,
            }
        }
        // Cancelled, or the app is gone: git reports the failed authentication.
        _ => 1,
    })
}

fn ask(pipe: &OsStr, token: &str, prompt: &str) -> io::Result<Option<String>> {
    let mut file = connect(pipe)?;
    let mut request = serde_json::to_string(&Request {
        token: token.to_owned(),
        prompt: prompt.to_owned(),
    })?;
    request.push('\n');
    file.write_all(request.as_bytes())?;
    let mut line = String::new();
    BufReader::new(file).read_line(&mut line)?;
    Ok(serde_json::from_str::<Reply>(&line)?.answer)
}

fn connect(pipe: &OsStr) -> io::Result<std::fs::File> {
    const ERROR_PIPE_BUSY: i32 = 231;
    let mut tries = 0;
    loop {
        match std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(pipe)
        {
            // Busy: all instances are serving others. Not found: the app is
            // still starting its server.
            Err(e)
                if tries < 50
                    && (e.raw_os_error() == Some(ERROR_PIPE_BUSY)
                        || e.kind() == io::ErrorKind::NotFound) =>
            {
                tries += 1;
                std::thread::sleep(Duration::from_millis(100));
            }
            result => return result,
        }
    }
}

/// How the prompt should be answered.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum PromptKind {
    /// A password, token or passphrase: hide the input.
    Secret,
    /// A user name.
    Text,
    /// A yes/no question, such as ssh's unknown host key check.
    Confirm,
}

fn prompt_kind(prompt: &str) -> PromptKind {
    let p = prompt.to_lowercase();
    if p.contains("(yes/no") {
        PromptKind::Confirm
    } else if p.starts_with("username") {
        PromptKind::Text
    } else {
        // Unknown prompts are treated as secret, so nothing leaks on screen.
        PromptKind::Secret
    }
}

/// git or ssh is waiting for an answer to `prompt`; reply with `askpass_reply`.
#[derive(Clone, Debug, Serialize, specta::Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct AskpassPrompt {
    pub id: u32,
    pub prompt: String,
    pub kind: PromptKind,
}

/// The processes behind prompt `id` went away (e.g. the operation was cancelled).
#[derive(Clone, Debug, Serialize, specta::Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct AskpassClosed {
    pub id: u32,
}

pub enum AskpassEvent {
    Prompt(AskpassPrompt),
    Closed(AskpassClosed),
}

type OnEvent = Arc<dyn Fn(AskpassEvent) + Send + Sync>;
/// `None` until answered; then the answer, where `None` means cancelled.
type Answer = Option<Option<String>>;

/// A prompt shown to the user, possibly awaited by several helpers.
struct Pending {
    prompt: String,
    waiters: usize,
    answer: watch::Sender<Answer>,
}

/// The app side: a named-pipe server that turns helper requests into events.
pub struct AskpassServer {
    pipe: String,
    token: String,
    pending: Mutex<HashMap<u32, Pending>>,
    next_id: AtomicU32,
}

/// 128 random bits as hex, from the OS-seeded hasher keys.
fn random_hex() -> String {
    let word = || {
        std::collections::hash_map::RandomState::new()
            .build_hasher()
            .finish()
    };
    format!("{:016x}{:016x}", word(), word())
}

impl AskpassServer {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            pipe: format!(
                r"\\.\pipe\trellis-askpass-{}-{}",
                std::process::id(),
                random_hex()
            ),
            token: random_hex(),
            pending: Mutex::default(),
            next_id: AtomicU32::new(1),
        })
    }

    /// The git-core configuration that routes prompts to this server.
    pub fn config(&self) -> io::Result<git_core::Askpass> {
        Ok(git_core::Askpass {
            program: std::env::current_exe()?,
            env: vec![
                (PIPE_ENV.to_owned(), self.pipe.clone()),
                (TOKEN_ENV.to_owned(), self.token.clone()),
            ],
        })
    }

    /// Answers prompt `id`; `None` cancels it.
    pub fn reply(&self, id: u32, answer: Option<String>) {
        if let Some(p) = self.pending.lock().expect("askpass lock").remove(&id) {
            p.answer.send_replace(Some(answer));
        }
    }

    /// Starts accepting helper connections on the async runtime.
    pub fn serve(self: &Arc<Self>, on_event: impl Fn(AskpassEvent) + Send + Sync + 'static) {
        let this = self.clone();
        let on_event: OnEvent = Arc::new(on_event);
        tauri::async_runtime::spawn(async move {
            let create = |first| {
                ServerOptions::new()
                    .first_pipe_instance(first)
                    .reject_remote_clients(true)
                    .create(&this.pipe)
            };
            let mut server = match create(true) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("askpass: cannot create pipe: {e}");
                    return;
                }
            };
            loop {
                let connected = server.connect().await;
                // Always have an instance waiting before handling this one.
                let next = match create(false) {
                    Ok(s) => s,
                    Err(e) => {
                        eprintln!("askpass: cannot create pipe: {e}");
                        return;
                    }
                };
                let conn = std::mem::replace(&mut server, next);
                if connected.is_ok() {
                    tauri::async_runtime::spawn(this.clone().handle(conn, on_event.clone()));
                }
            }
        });
    }

    /// Registers a waiter for `prompt`. An identical prompt that is still
    /// unanswered is shared rather than shown twice: two fetches from the same
    /// host want the same password, and some antivirus products run a
    /// sandboxed copy of the helper alongside the real one.
    fn wait_for(&self, prompt: &str) -> (u32, watch::Receiver<Answer>, bool) {
        let mut pending = self.pending.lock().expect("askpass lock");
        if let Some((&id, p)) = pending.iter_mut().find(|(_, p)| p.prompt == prompt) {
            p.waiters += 1;
            return (id, p.answer.subscribe(), false);
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (answer, rx) = watch::channel(None);
        pending.insert(
            id,
            Pending {
                prompt: prompt.to_owned(),
                waiters: 1,
                answer,
            },
        );
        (id, rx, true)
    }

    /// A waiter went away; returns whether it was the last one.
    fn leave(&self, id: u32) -> bool {
        let mut pending = self.pending.lock().expect("askpass lock");
        let Some(p) = pending.get_mut(&id) else {
            return false;
        };
        p.waiters -= 1;
        if p.waiters > 0 {
            return false;
        }
        pending.remove(&id);
        true
    }

    async fn handle(self: Arc<Self>, conn: NamedPipeServer, on_event: OnEvent) {
        let (read, mut write) = tokio::io::split(conn);
        let mut reader = tokio::io::BufReader::new(read.take(MAX_REQUEST));
        let mut line = String::new();
        if reader.read_line(&mut line).await.is_err() {
            return;
        }
        let Ok(request) = serde_json::from_str::<Request>(&line) else {
            return;
        };
        if request.token != self.token {
            return;
        }

        let (id, mut rx, new) = self.wait_for(&request.prompt);
        if new {
            on_event(AskpassEvent::Prompt(AskpassPrompt {
                id,
                kind: prompt_kind(&request.prompt),
                prompt: request.prompt,
            }));
        }
        let answer = tokio::select! {
            answer = rx.wait_for(Option::is_some) => {
                answer.ok().and_then(|a| a.clone()).flatten()
            }
            // The helper sends nothing more, so a read only finishes when it exits.
            _ = reader.read_u8() => {
                if self.leave(id) {
                    on_event(AskpassEvent::Closed(AskpassClosed { id }));
                }
                return;
            }
        };
        let Ok(mut reply) = serde_json::to_string(&Reply { answer }) else {
            return;
        };
        reply.push('\n');
        let _ = write.write_all(reply.as_bytes()).await;
        let _ = write.flush().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_prompts() {
        assert_eq!(
            prompt_kind("Username for 'https://github.com': "),
            PromptKind::Text
        );
        assert_eq!(
            prompt_kind("Password for 'https://me@github.com': "),
            PromptKind::Secret
        );
        assert_eq!(
            prompt_kind("Enter passphrase for key '/c/Users/me/.ssh/id_ed25519': "),
            PromptKind::Secret
        );
        assert_eq!(
            prompt_kind("Are you sure you want to continue connecting (yes/no/[fingerprint])? "),
            PromptKind::Confirm
        );
    }

    #[test]
    fn identical_pending_prompts_are_shared() {
        let server = AskpassServer::new();
        let (a, _, new_a) = server.wait_for("Password: ");
        let (b, _, new_b) = server.wait_for("Password: ");
        let (c, _, new_c) = server.wait_for("Username: ");
        assert_eq!((a, new_a, new_b, new_c), (b, true, false, true));
        assert_ne!(a, c);
        assert!(!server.leave(a));
        assert!(server.leave(a));

        // Once answered, the same prompt (e.g. a retry) is asked again.
        let (d, rx, _) = server.wait_for("Username: ");
        server.reply(d, Some("me".into()));
        assert_eq!(*rx.borrow(), Some(Some("me".into())));
        let (_, _, again) = server.wait_for("Username: ");
        assert!(again);
    }
}
