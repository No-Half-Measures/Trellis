//! Answers git from the app: credential and passphrase prompts, and the
//! todo lists and messages that interactive commands open in an editor.
//!
//! Network commands run with `GIT_ASKPASS` and `SSH_ASKPASS` pointing at this
//! executable, and interactive ones with it as `GIT_EDITOR` (plus
//! `--trellis-edit`). Started that way, Trellis opens no window: it sends the
//! request to the running app over a named pipe, prints the answer or writes
//! the edited file for git, and exits. The pipe name is random and requests
//! must carry a random token, both passed only in the environment of the git
//! process.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::hash::{BuildHasher, Hasher};
use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
use tokio::sync::watch;

const PIPE_ENV: &str = "TRELLIS_HELPER_PIPE";
const TOKEN_ENV: &str = "TRELLIS_HELPER_TOKEN";
/// The argument that selects editor mode, followed by the file to edit.
const EDIT_FLAG: &str = "--trellis-edit";
/// Longest request the server reads; todo lists and messages are small.
const MAX_REQUEST: u64 = 16 * 1024 * 1024;
const EDIT_GRACE: Duration = Duration::from_secs(2);

#[derive(Serialize, Deserialize)]
struct Request {
    token: String,
    ask: Ask,
}

/// What the helper asks the user.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "type")]
enum Ask {
    Prompt {
        prompt: String,
    },
    Edit {
        purpose: EditPurpose,
        content: String,
        modified: Option<SystemTime>,
    },
}

/// What git opened the editor for.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum EditPurpose {
    /// An interactive rebase's todo list.
    Todo,
    /// A commit message.
    Message,
}

#[derive(Serialize, Deserialize)]
struct Reply {
    answer: Option<String>,
}

/// If git started this process as the helper, answers its request and
/// returns the exit code.
pub fn helper_main() -> Option<i32> {
    let pipe = std::env::var_os(PIPE_ENV)?;
    let token = std::env::var(TOKEN_ENV).ok()?;
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|a| a == EDIT_FLAG) {
        let path = Path::new(args.get(1)?);
        return Some(match edit(&pipe, &token, path) {
            Ok(()) => 0,
            // Cancelled, or the app is gone: git abandons the command.
            Err(_) => 1,
        });
    }
    // git and ssh pass the prompt as the only argument.
    let prompt = args
        .first()
        .map(|a| a.to_string_lossy().into_owned())
        .unwrap_or_default();
    Some(match ask(&pipe, &token, Ask::Prompt { prompt }) {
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

/// Lets the user edit `path` in the app and saves the result.
fn edit(pipe: &OsStr, token: &str, path: &Path) -> io::Result<()> {
    let content = String::from_utf8_lossy(&std::fs::read(path)?).into_owned();
    let purpose = if path.file_name().is_some_and(|n| n == "git-rebase-todo") {
        EditPurpose::Todo
    } else {
        EditPurpose::Message
    };
    let modified = path.metadata().and_then(|m| m.modified()).ok();
    let request = Ask::Edit {
        purpose,
        content,
        modified,
    };
    match ask(pipe, token, request)? {
        Some(text) => std::fs::write(path, text),
        None => Err(io::ErrorKind::Interrupted.into()),
    }
}

/// The shell command git runs as its editor: this executable in editor mode,
/// quoted for git's `sh`.
pub fn editor_command(exe: &Path) -> String {
    let exe = exe
        .to_string_lossy()
        .replace('\\', "/")
        .replace('\'', r"'\''");
    format!("'{exe}' {EDIT_FLAG}")
}

fn ask(pipe: &OsStr, token: &str, ask: Ask) -> io::Result<Option<String>> {
    let mut file = connect(pipe)?;
    let mut request = serde_json::to_string(&Request {
        token: token.to_owned(),
        ask,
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

/// git is waiting for the user to edit `content`; reply with the new text
/// via `helper_reply`.
#[derive(Clone, Debug, Serialize, specta::Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct EditRequest {
    pub id: u32,
    pub purpose: EditPurpose,
    pub content: String,
}

/// The processes behind request `id` went away (e.g. the operation was cancelled).
#[derive(Clone, Debug, Serialize, specta::Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct HelperClosed {
    pub id: u32,
}

pub enum HelperEvent {
    Prompt(AskpassPrompt),
    Edit(EditRequest),
    Closed(HelperClosed),
}

type OnEvent = Arc<dyn Fn(HelperEvent) + Send + Sync>;
/// `None` until answered; then the answer, where `None` means cancelled.
type Answer = Option<Option<String>>;

/// A request shown to the user, possibly awaited by several helpers.
struct Pending {
    ask: Ask,
    waiters: usize,
    close_at: Option<Instant>,
    answer: watch::Sender<Answer>,
}

/// The app side: a named-pipe server that turns helper requests into events.
pub struct HelperServer {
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

impl HelperServer {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            pipe: format!(
                r"\\.\pipe\trellis-helper-{}-{}",
                std::process::id(),
                random_hex()
            ),
            token: random_hex(),
            pending: Mutex::default(),
            next_id: AtomicU32::new(1),
        })
    }

    /// The git-core configuration that routes requests to this server.
    pub fn config(&self) -> io::Result<git_core::Helper> {
        let program = std::env::current_exe()?;
        Ok(git_core::Helper {
            editor: editor_command(&program),
            program,
            env: vec![
                (PIPE_ENV.to_owned(), self.pipe.clone()),
                (TOKEN_ENV.to_owned(), self.token.clone()),
            ],
        })
    }

    /// Answers request `id`; `None` cancels it.
    pub fn reply(&self, id: u32, answer: Option<String>) {
        let mut pending = self.pending.lock().expect("helper lock");
        if let Some(p) = pending.get(&id) {
            p.answer.send_replace(Some(answer));
            // Git rewrites the file for each edit. Without a timestamp we
            // can't distinguish a retry from a new edit. Never cache prompts.
            if !matches!(
                p.ask,
                Ask::Edit {
                    modified: Some(_),
                    ..
                }
            ) {
                pending.remove(&id);
            }
        }
    }

    /// Starts accepting helper connections on the async runtime.
    pub fn serve(self: &Arc<Self>, on_event: impl Fn(HelperEvent) + Send + Sync + 'static) {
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
                    eprintln!("helper: cannot create pipe: {e}");
                    return;
                }
            };
            loop {
                let connected = server.connect().await;
                // Always have an instance waiting before handling this one.
                let next = match create(false) {
                    Ok(s) => s,
                    Err(e) => {
                        eprintln!("helper: cannot create pipe: {e}");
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

    /// Identical requests share a dialog. A repeated edit can also reuse
    /// a recent answer if antivirus ran a sandboxed helper before the real one.
    fn wait_for(&self, ask: &Ask) -> (u32, watch::Receiver<Answer>, bool) {
        let mut pending = self.pending.lock().expect("helper lock");
        if let Some((&id, p)) = pending.iter_mut().find(|(_, p)| p.ask == *ask) {
            p.waiters += 1;
            p.close_at = None;
            return (id, p.answer.subscribe(), false);
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        pending.retain(|old, p| id.wrapping_sub(*old) < 16 || p.answer.borrow().is_none());
        let (answer, rx) = watch::channel(None);
        pending.insert(
            id,
            Pending {
                ask: ask.clone(),
                waiters: 1,
                close_at: None,
                answer,
            },
        );
        (id, rx, true)
    }

    /// Returns whether the last waiter left an unanswered request.
    fn leave(&self, id: u32) -> bool {
        let mut pending = self.pending.lock().expect("helper lock");
        let Some(p) = pending.get_mut(&id) else {
            return false;
        };
        p.waiters -= 1;
        if p.waiters > 0 || p.answer.borrow().is_some() {
            return false;
        }
        if matches!(p.ask, Ask::Edit { .. }) {
            p.close_at = Some(Instant::now() + EDIT_GRACE);
        } else {
            pending.remove(&id);
        }
        true
    }

    fn expire_edit(&self, id: u32, now: Instant) -> bool {
        let mut pending = self.pending.lock().expect("helper lock");
        let Some(p) = pending.get(&id) else {
            return false;
        };
        // A replacement helper may have joined and left again.
        if p.close_at.is_none_or(|deadline| deadline > now) || p.answer.borrow().is_some() {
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

        let (id, mut rx, new) = self.wait_for(&request.ask);
        let editing = matches!(request.ask, Ask::Edit { .. });
        if new {
            on_event(match request.ask {
                Ask::Prompt { prompt } => HelperEvent::Prompt(AskpassPrompt {
                    id,
                    kind: prompt_kind(&prompt),
                    prompt,
                }),
                Ask::Edit {
                    purpose, content, ..
                } => HelperEvent::Edit(EditRequest {
                    id,
                    purpose,
                    content,
                }),
            });
        }
        let answer = tokio::select! {
            answer = rx.wait_for(Option::is_some) => {
                answer.ok().and_then(|a| a.clone())
            }
            // The helper sends nothing more, so a read only finishes when it exits.
            _ = reader.read_u8() => None,
        };
        let Some(answer) = answer else {
            if !self.leave(id) {
                return;
            }
            if editing {
                tokio::time::sleep(EDIT_GRACE).await;
                if !self.expire_edit(id, Instant::now()) {
                    return;
                }
            }
            on_event(HelperEvent::Closed(HelperClosed { id }));
            return;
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

    fn prompt(text: &str) -> Ask {
        Ask::Prompt {
            prompt: text.into(),
        }
    }

    fn edit_request(modified: Option<SystemTime>) -> Ask {
        Ask::Edit {
            purpose: EditPurpose::Todo,
            content: "pick abc subject".into(),
            modified,
        }
    }

    #[test]
    fn repeated_edit_reuses_answer_or_cancellation() {
        for answer in [Some("edited".into()), None] {
            let server = HelperServer::new();
            let ask = edit_request(Some(SystemTime::UNIX_EPOCH));
            let (id, _, _) = server.wait_for(&ask);
            server.reply(id, answer.clone());
            assert!(!server.leave(id));
            let (again, rx, new) = server.wait_for(&ask);
            assert_eq!((again, new), (id, false));
            assert_eq!(*rx.borrow(), Some(answer));
        }
    }

    #[test]
    fn new_or_missing_modification_time_requires_another_answer() {
        let server = HelperServer::new();
        let time = SystemTime::UNIX_EPOCH;
        let (id, _, _) = server.wait_for(&edit_request(Some(time)));
        server.reply(id, Some("edited".into()));
        let rewritten = edit_request(Some(time + Duration::from_secs(1)));
        assert!(server.wait_for(&rewritten).2);

        let unknown = edit_request(None);
        let (id, _, _) = server.wait_for(&unknown);
        server.reply(id, Some("edited".into()));
        assert!(server.wait_for(&unknown).2);
    }

    #[test]
    fn replacement_helper_keeps_the_editor_open() {
        let server = HelperServer::new();
        let ask = edit_request(Some(SystemTime::UNIX_EPOCH));
        let (id, _, _) = server.wait_for(&ask);
        assert!(server.leave(id));
        let (again, _, new) = server.wait_for(&ask);
        assert_eq!((again, new), (id, false));
        assert!(!server.expire_edit(id, Instant::now() + EDIT_GRACE));
    }

    #[test]
    fn abandoned_edit_closes_once_after_grace() {
        let server = HelperServer::new();
        let (id, _, _) = server.wait_for(&edit_request(None));
        let before = Instant::now();
        assert!(server.leave(id));
        assert!(!server.expire_edit(id, before + EDIT_GRACE / 2));
        let after = Instant::now() + EDIT_GRACE;
        assert!(server.expire_edit(id, after));
        assert!(!server.expire_edit(id, after));
    }

    #[test]
    fn answer_during_grace_survives_expiry() {
        let server = HelperServer::new();
        let ask = edit_request(Some(SystemTime::UNIX_EPOCH));
        let (id, _, _) = server.wait_for(&ask);
        assert!(server.leave(id));
        server.reply(id, Some("edited".into()));
        assert!(!server.expire_edit(id, Instant::now() + EDIT_GRACE));
        let (_, rx, new) = server.wait_for(&ask);
        assert!(!new);
        assert_eq!(*rx.borrow(), Some(Some("edited".into())));
    }

    #[test]
    fn only_old_answered_edits_are_dropped() {
        let server = HelperServer::new();
        let open = edit_request(None);
        let (id, _, _) = server.wait_for(&open);
        let answered = edit_request(Some(SystemTime::UNIX_EPOCH));
        let (old, _, _) = server.wait_for(&answered);
        server.reply(old, None);
        for i in 1..=16 {
            server.wait_for(&prompt(&i.to_string()));
        }
        assert!(server.wait_for(&answered).2);
        let (again, _, new) = server.wait_for(&open);
        assert_eq!((again, new), (id, false));
    }

    #[test]
    fn quotes_the_editor_for_sh() {
        assert_eq!(
            editor_command(Path::new(r"C:\Users\O'Neil\trellis.exe")),
            r"'C:/Users/O'\''Neil/trellis.exe' --trellis-edit"
        );
    }

    #[test]
    fn identical_pending_prompts_are_shared() {
        let server = HelperServer::new();
        let (a, _, new_a) = server.wait_for(&prompt("Password: "));
        let (b, _, new_b) = server.wait_for(&prompt("Password: "));
        let (c, _, new_c) = server.wait_for(&prompt("Username: "));
        assert_eq!((a, new_a, new_b, new_c), (b, true, false, true));
        assert_ne!(a, c);
        assert!(!server.leave(a));
        assert!(server.leave(a));

        // Once answered, the same prompt (e.g. a retry) is asked again.
        let (d, rx, _) = server.wait_for(&prompt("Username: "));
        server.reply(d, Some("me".into()));
        assert_eq!(*rx.borrow(), Some(Some("me".into())));
        let (_, _, again) = server.wait_for(&prompt("Username: "));
        assert!(again);
    }
}
