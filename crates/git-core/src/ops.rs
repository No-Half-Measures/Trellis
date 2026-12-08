use std::io::Read;
use std::path::Path;
use std::process::Stdio;

use serde::Serialize;

use crate::cli::Git;
use crate::error::{Error, Result};

#[derive(Debug, Clone, Serialize, specta::Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    /// e.g. `Receiving objects`.
    pub phase: String,
    pub percent: Option<u8>,
}

pub fn init_repo(git: &Git, path: &Path) -> Result<()> {
    std::fs::create_dir_all(path)?;
    git.run(path, ["init", "--quiet"])?;
    Ok(())
}

/// Clones `url` into `dest`, reporting git's progress output.
pub fn clone_repo(
    git: &Git,
    url: &str,
    dest: &Path,
    mut on_progress: impl FnMut(Progress),
) -> Result<()> {
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent)?;
    let mut child = git
        .command(parent)
        .args(["clone", "--progress", "--"])
        .arg(url)
        .arg(dest)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;

    let mut stderr = child.stderr.take().expect("piped stderr");
    let mut log = String::new();
    let mut line = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let n = stderr.read(&mut buf)?;
        if n == 0 {
            break;
        }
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
    let status = child.wait()?;
    if !status.success() {
        return Err(Error::Command {
            args: "clone".into(),
            status: status.to_string(),
            stderr: log.trim().to_owned(),
        });
    }
    Ok(())
}

/// Parses lines like `Receiving objects:  42% (420/1000), 1.2 MiB | 3 MiB/s`.
fn parse_progress(line: &str) -> Option<Progress> {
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

#[cfg(test)]
mod tests {
    use super::*;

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
