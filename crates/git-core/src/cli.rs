use std::ffi::{OsStr, OsString};
use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use crate::error::{Error, Result};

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
        Ok(Self { path, version })
    }

    pub fn version(&self) -> GitVersion {
        self.version
    }

    /// A `git` command in `cwd` with Trellis' standard environment.
    pub(crate) fn command(&self, cwd: &Path) -> Command {
        let mut cmd = base_command(&self.path);
        cmd.current_dir(cwd);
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

    /// Runs git without checking its exit status.
    pub(crate) fn output(
        &self,
        cwd: &Path,
        args: &[OsString],
        input: Option<&[u8]>,
    ) -> Result<Output> {
        let mut cmd = self.command(cwd);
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
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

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
}
