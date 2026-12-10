use std::ffi::{OsStr, OsString};
use std::fmt;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex, RwLock};

use serde::Serialize;

use crate::error::{Error, Result};
use crate::identity::Identity;

pub const MIN_GIT_VERSION: GitVersion = GitVersion(2, 40, 0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
pub struct GitVersion(pub u32, pub u32, pub u32);

impl GitVersion {
    /// Parses `git --version` output, e.g. `git version 2.56.0.windows.2`.
    pub fn parse(output: &str) -> Option<Self> {
        let rest = output.trim().strip_prefix("git version ")?;
        let mut parts = rest.split(['.', ' ']).map(|p| p.parse::<u32>());
        Some(Self(
            parts.next()?.ok()?,
            parts.next()?.ok()?,
            parts.next().and_then(|p| p.ok()).unwrap_or(0),
        ))
    }
}

impl fmt::Display for GitVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// Handle to the system `git` executable.
#[derive(Debug, Clone)]
pub struct Git {
    path: PathBuf,
    version: GitVersion,
    helper: Option<Arc<Helper>>,
    /// Overrides the configured identity. Shared by clones, except that each
    /// session has its own.
    identity: Arc<RwLock<Option<Identity>>>,
}

/// A program that lets the user answer git from the app: credential and
/// passphrase prompts during network commands (`GIT_ASKPASS` /
/// `SSH_ASKPASS`), and the todo list and messages of interactive commands
/// (`GIT_SEQUENCE_EDITOR` / `GIT_EDITOR`).
#[derive(Debug, Clone)]
pub struct Helper {
    pub program: PathBuf,
    /// Shell command git runs as the editor, with the file appended.
    pub editor: String,
    /// Extra environment the program needs, e.g. how to reach the app.
    pub env: Vec<(String, String)>,
}

impl Git {
    /// Finds `git` on PATH and checks it meets [`MIN_GIT_VERSION`].
    pub fn discover() -> Result<Self> {
        let path = which::which("git").map_err(|_| Error::GitNotFound)?;
        let out = base_command(&path).arg("--version").output()?;
        let text = String::from_utf8_lossy(&out.stdout);
        let version = GitVersion::parse(&text).ok_or_else(|| Error::BadVersion(text.into()))?;
        if version < MIN_GIT_VERSION {
            return Err(Error::GitTooOld {
                found: version.to_string(),
                required: MIN_GIT_VERSION.to_string(),
            });
        }
        Ok(Self {
            path,
            version,
            helper: None,
            identity: Arc::default(),
        })
    }

    /// Sends prompts and editor requests to `helper`.
    pub fn with_helper(mut self, helper: Helper) -> Self {
        self.helper = Some(Arc::new(helper));
        self
    }

    /// A handle whose identity is independent of this one's.
    pub(crate) fn detached(mut self) -> Self {
        self.identity = Arc::default();
        self
    }

    pub(crate) fn identity(&self) -> Option<Identity> {
        self.identity
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub(crate) fn set_identity(&self, identity: Option<Identity>) {
        *self.identity.write().unwrap_or_else(|e| e.into_inner()) = identity;
    }

    pub fn version(&self) -> GitVersion {
        self.version
    }

    /// A `git` command in `cwd` with Trellis' standard environment.
    pub(crate) fn command(&self, cwd: &Path) -> Command {
        let mut cmd = base_command(&self.path);
        cmd.current_dir(cwd);
        if let Some(identity) = self.identity() {
            for setting in identity.overrides() {
                cmd.arg("-c").arg(setting);
            }
            // These would win over the settings.
            for var in [
                "GIT_AUTHOR_NAME",
                "GIT_AUTHOR_EMAIL",
                "GIT_COMMITTER_NAME",
                "GIT_COMMITTER_EMAIL",
            ] {
                cmd.env_remove(var);
            }
        }
        cmd
    }

    /// Runs git in `cwd` with `args` passed as argv (never via a shell).
    /// Callers must place user-supplied values after `--end-of-options` or `--`.
    pub fn run<I, S>(&self, cwd: &Path, args: I) -> Result<Output>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.run_input(cwd, args, None)
    }

    /// Like [`Git::run`], writing `input` to git's stdin.
    pub fn run_input<I, S>(&self, cwd: &Path, args: I, input: Option<&[u8]>) -> Result<Output>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let args: Vec<OsString> = args.into_iter().map(|a| a.as_ref().to_owned()).collect();
        let out = self.output(cwd, &args, input)?;
        if !out.status.success() {
            return Err(command_error(&args, &out));
        }
        Ok(out)
    }

    /// Like [`Git::run_input`], with extra environment variables.
    pub(crate) fn run_env(
        &self,
        cwd: &Path,
        args: &[&str],
        env: &[(&str, &OsStr)],
        input: Option<&[u8]>,
    ) -> Result<Output> {
        let args: Vec<OsString> = args.iter().map(OsString::from).collect();
        let mut cmd = self.command(cwd);
        cmd.envs(env.iter().copied());
        let out = spawn_output(cmd, &args, input)?;
        if !out.status.success() {
            return Err(command_error(&args, &out));
        }
        Ok(out)
    }

    /// Like [`Git::run`], but git's editors open in the app via the helper.
    /// Without a helper, git uses the editors configured in the repository.
    pub(crate) fn run_interactive(&self, cwd: &Path, args: &[&str]) -> Result<Output> {
        let args: Vec<OsString> = args.iter().map(OsString::from).collect();
        let mut cmd = self.command(cwd);
        match &self.helper {
            Some(helper) => {
                cmd.env("GIT_EDITOR", &helper.editor)
                    .env("GIT_SEQUENCE_EDITOR", &helper.editor)
                    .envs(helper.env.iter().map(|(k, v)| (k, v)));
            }
            None => {
                cmd.env_remove("GIT_EDITOR")
                    .env_remove("GIT_SEQUENCE_EDITOR");
            }
        }
        let out = spawn_output(cmd, &args, None)?;
        if !out.status.success() {
            return Err(command_error(&args, &out));
        }
        Ok(out)
    }

    /// Runs git without checking its exit status.
    pub(crate) fn output(
        &self,
        cwd: &Path,
        args: &[OsString],
        input: Option<&[u8]>,
    ) -> Result<Output> {
        spawn_output(self.command(cwd), args, input)
    }
}

fn spawn_output(mut cmd: Command, args: &[OsString], input: Option<&[u8]>) -> Result<Output> {
    cmd.args(args)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn()?;
    let writer = input.map(|data| {
        let mut stdin = child.stdin.take().expect("piped stdin");
        let data = data.to_vec();
        std::thread::spawn(move || stdin.write_all(&data))
    });
    let out = child.wait_with_output()?;
    if let Some(w) = writer {
        // A write error means git exited early; its status reports why.
        let _ = w.join();
    }
    Ok(out)
}

/// Progress of a long-running command, parsed from git's `--progress` output.
#[derive(Debug, Clone, Serialize, specta::Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    /// e.g. `Receiving objects`.
    pub phase: String,
    pub percent: Option<u8>,
}

/// Cancels a running command (and its child processes, such as
/// `git-remote-https` or `ssh`). Cloning shares the same token.
#[derive(Debug, Clone, Default)]
pub struct Cancel {
    state: Arc<Mutex<CancelState>>,
    quiet: bool,
}

#[derive(Debug, Default)]
struct CancelState {
    cancelled: bool,
    pid: Option<u32>,
}

impl Cancel {
    /// A token for a background command, which must fail rather than ask the
    /// user for credentials.
    pub fn quiet() -> Self {
        Self {
            quiet: true,
            ..Self::default()
        }
    }

    pub fn cancel(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.cancelled = true;
        if let Some(pid) = state.pid {
            kill_tree(pid);
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .cancelled
    }

    fn set_pid(&self, pid: Option<u32>) -> bool {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.pid = pid;
        !state.cancelled
    }
}

/// Kills `pid` and every process it started.
fn kill_tree(pid: u32) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("taskkill")
            .args(["/T", "/F", "/PID", &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("kill").arg(pid.to_string()).status();
    }
}

impl Git {
    /// Runs a long command with `--progress` output, reporting progress lines
    /// and returning the other stderr lines (e.g. push results). Stops with
    /// [`Error::Cancelled`] when `cancel` fires.
    pub(crate) fn run_progress<I, S>(
        &self,
        cwd: &Path,
        args: I,
        cancel: &Cancel,
        mut on_progress: impl FnMut(Progress),
    ) -> Result<String>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let args: Vec<OsString> = args.into_iter().map(|a| a.as_ref().to_owned()).collect();
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let mut cmd = self.command(cwd);
        if cancel.quiet {
            // Git Credential Manager would otherwise show its sign-in window.
            cmd.env("GCM_INTERACTIVE", "never");
        } else if let Some(helper) = &self.helper {
            cmd.env("GIT_ASKPASS", &helper.program)
                .env("SSH_ASKPASS", &helper.program)
                .env("SSH_ASKPASS_REQUIRE", "force")
                .envs(helper.env.iter().map(|(k, v)| (k, v)));
        }
        let mut child = cmd
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        if !cancel.set_pid(Some(child.id())) {
            kill_tree(child.id());
        }
        let mut stdout = child.stdout.take().expect("piped stdout");
        let reader = std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = stdout.read_to_end(&mut buf);
            buf
        });

        let mut stderr = child.stderr.take().expect("piped stderr");
        let mut log = String::new();
        let mut line = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let n = match stderr.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            for &b in &buf[..n] {
                if b == b'\r' || b == b'\n' {
                    let text = String::from_utf8_lossy(&line).into_owned();
                    if let Some(p) = parse_progress(&text) {
                        on_progress(p);
                    } else if !text.trim().is_empty() {
                        log.push_str(&text);
                        log.push('\n');
                    }
                    line.clear();
                } else {
                    line.push(b);
                }
            }
        }
        if !line.is_empty() {
            log.push_str(&String::from_utf8_lossy(&line));
        }
        let status = child.wait()?;
        cancel.set_pid(None);
        let stdout = reader.join().unwrap_or_default();
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let mut output = String::from_utf8_lossy(&stdout).trim().to_owned();
        if !log.trim().is_empty() {
            if !output.is_empty() {
                output.push('\n');
            }
            output.push_str(log.trim());
        }
        if !status.success() {
            return Err(Error::Command {
                args: args
                    .iter()
                    .map(|a| a.to_string_lossy())
                    .collect::<Vec<_>>()
                    .join(" "),
                status: status.to_string(),
                stderr: output,
            });
        }
        Ok(output)
    }
}

/// Parses lines like `Receiving objects:  42% (420/1000), 1.2 MiB | 3 MiB/s`.
pub(crate) fn parse_progress(line: &str) -> Option<Progress> {
    let line = line.strip_prefix("remote: ").unwrap_or(line);
    let (phase, rest) = line.split_once(':')?;
    if phase.is_empty() || !phase.chars().all(|c| c.is_ascii_alphabetic() || c == ' ') {
        return None;
    }
    let percent = rest
        .trim_start()
        .split_once('%')
        .and_then(|(p, _)| p.trim().parse().ok());
    percent.map(|p| Progress {
        phase: phase.trim().to_owned(),
        percent: Some(p),
    })
}

/// Error for a failed git invocation. Some commands (e.g. `commit` with
/// nothing staged) explain themselves on stdout, so fall back to it.
pub(crate) fn command_error(args: &[OsString], out: &Output) -> Error {
    let mut message = String::from_utf8_lossy(&out.stderr).trim().to_owned();
    if message.is_empty() {
        message = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    }
    Error::Command {
        args: args
            .iter()
            .map(|a| a.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" "),
        status: out.status.to_string(),
        stderr: message,
    }
}

fn base_command(path: &Path) -> Command {
    let mut cmd = Command::new(path);
    cmd.env("GIT_TERMINAL_PROMPT", "0").env("LC_ALL", "C");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_versions() {
        assert_eq!(
            GitVersion::parse("git version 2.56.0.windows.2"),
            Some(GitVersion(2, 56, 0))
        );
        assert_eq!(
            GitVersion::parse("git version 2.39.5 (Apple Git-154)\n"),
            Some(GitVersion(2, 39, 5))
        );
        assert_eq!(
            GitVersion::parse("git version 2.45"),
            Some(GitVersion(2, 45, 0))
        );
        assert_eq!(GitVersion::parse("nope"), None);
    }

    #[test]
    fn parses_progress_lines() {
        assert_eq!(
            parse_progress("Receiving objects:  42% (420/1000), 1.2 MiB | 3 MiB/s"),
            Some(Progress {
                phase: "Receiving objects".into(),
                percent: Some(42)
            })
        );
        assert_eq!(
            parse_progress("remote: Counting objects: 100% (5/5), done.").map(|p| p.phase),
            Some("Counting objects".into())
        );
        assert_eq!(parse_progress("Cloning into 'x'..."), None);
        assert_eq!(parse_progress("fatal: repository not found"), None);
    }
}
