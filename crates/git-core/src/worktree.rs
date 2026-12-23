//! Mutating working-tree operations. All of them run the git CLI so hooks,
//! filters, signing and config apply exactly as on the command line.

use std::io::Write;
use std::path::{Component, Path};

use serde::{Deserialize, Serialize};

use crate::cli::Git;
use crate::error::{Error, Result};
use crate::status::{FileStatus, StatusFile};

fn has_head(git: &Git, dir: &Path) -> bool {
    git.run(dir, ["rev-parse", "--verify", "--quiet", "HEAD"])
        .is_ok()
}

fn with_paths<'a>(mut args: Vec<&'a str>, paths: &'a [String]) -> Vec<&'a str> {
    // Status rows name exact files, even when a name contains glob characters.
    if !paths.is_empty() {
        args.insert(0, "--literal-pathspecs");
    }
    args.push("--");
    args.extend(paths.iter().map(String::as_str));
    args
}

/// Stages whole files, including deletions and untracked files.
pub(crate) fn stage_files(git: &Git, dir: &Path, paths: &[String]) -> Result<()> {
    if paths.is_empty() {
        git.run(dir, ["add", "--all"])?;
    } else {
        git.run(dir, with_paths(vec!["add", "--all"], paths))?;
    }
    Ok(())
}

/// Moves staged changes back to the working tree.
pub(crate) fn unstage_files(git: &Git, dir: &Path, paths: &[String]) -> Result<()> {
    let all = [".".to_owned()];
    let paths = if paths.is_empty() { &all[..] } else { paths };
    if has_head(git, dir) {
        git.run(dir, with_paths(vec!["restore", "--staged"], paths))?;
    } else {
        // Nothing to restore from on an unborn branch: drop the entries instead.
        git.run(
            dir,
            with_paths(vec!["rm", "--cached", "-r", "--quiet"], paths),
        )?;
    }
    Ok(())
}

/// Throws away unstaged changes. Untracked files are deleted.
pub(crate) fn discard_files(git: &Git, dir: &Path, files: &[StatusFile]) -> Result<()> {
    let mut tracked = Vec::new();
    for f in files {
        if f.status == FileStatus::Untracked {
            let path = safe_join(dir, &f.path)?;
            std::fs::remove_file(&path)?;
            remove_empty_parents(dir, &path);
        } else {
            tracked.push(f.path.clone());
        }
    }
    if !tracked.is_empty() {
        git.run(dir, with_paths(vec!["restore", "--worktree"], &tracked))?;
    }
    Ok(())
}

pub(crate) fn check_inside(dir: &Path, file: &Path, path: &str) -> Result<()> {
    if !file.canonicalize()?.starts_with(dir.canonicalize()?) {
        return Err(Error::Refused(format!(
            "{path} points outside the working tree."
        )));
    }
    Ok(())
}

/// Joins a repo-relative path onto `dir`, refusing anything that escapes it.
pub(crate) fn safe_join(dir: &Path, rel: &str) -> Result<std::path::PathBuf> {
    let rel = Path::new(rel);
    if rel
        .components()
        .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return Err(Error::Gix(format!("refusing path {}", rel.display())));
    }
    Ok(dir.join(rel))
}

pub(crate) fn remove_empty_parents(root: &Path, file: &Path) {
    let mut dir = file.parent();
    while let Some(d) = dir {
        if d == root || std::fs::remove_dir(d).is_err() {
            break;
        }
        dir = d.parent();
    }
}

/// Appends `pattern` to the repository's root `.gitignore`.
pub(crate) fn ignore(dir: &Path, pattern: &str) -> Result<()> {
    let pattern = pattern.trim();
    if pattern.is_empty() || pattern.contains('\n') {
        return Err(Error::Gix("invalid ignore pattern".into()));
    }
    let file = dir.join(".gitignore");
    let existing = std::fs::read(&file).unwrap_or_default();
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&file)?;
    if !existing.is_empty() && !existing.ends_with(b"\n") {
        f.write_all(b"\n")?;
    }
    writeln!(f, "{pattern}")?;
    Ok(())
}

#[derive(Debug, Clone, Default, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", default)]
pub struct CommitOptions {
    pub amend: bool,
    pub signoff: bool,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CommitResult {
    pub oid: String,
    /// Output from git and any hooks.
    pub output: String,
}

pub(crate) fn commit(
    git: &Git,
    dir: &Path,
    message: &str,
    opts: &CommitOptions,
) -> Result<CommitResult> {
    if message.trim().is_empty() {
        return Err(Error::Gix("the commit message is empty".into()));
    }
    let mut args = vec!["commit", "--file=-"];
    if opts.amend {
        args.push("--amend");
    }
    if opts.signoff {
        args.push("--signoff");
    }
    let out = git.run_input(dir, args, Some(message.as_bytes()))?;
    let oid = String::from_utf8_lossy(&git.run(dir, ["rev-parse", "HEAD"])?.stdout)
        .trim()
        .to_owned();
    let mut output = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    let stderr = String::from_utf8_lossy(&out.stderr);
    if !stderr.trim().is_empty() {
        output.push('\n');
        output.push_str(stderr.trim());
    }
    Ok(CommitResult { oid, output })
}

/// HEAD's full message, for amending.
pub(crate) fn head_message(git: &Git, dir: &Path) -> Result<Option<String>> {
    if !has_head(git, dir) {
        return Ok(None);
    }
    let out = git.run(dir, ["log", "-1", "--format=%B", "HEAD"])?;
    Ok(Some(
        String::from_utf8_lossy(&out.stdout).trim_end().to_owned(),
    ))
}

#[derive(Debug, Clone, Default, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", default)]
pub struct StashOptions {
    pub message: Option<String>,
    pub include_untracked: bool,
    /// Stash only these paths; empty stashes everything.
    pub paths: Vec<String>,
}

pub(crate) fn stash_push(git: &Git, dir: &Path, opts: &StashOptions) -> Result<()> {
    let mut args = vec!["stash", "push"];
    if opts.include_untracked {
        args.push("--include-untracked");
    }
    let message = opts
        .message
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty());
    if let Some(m) = message {
        args.push("--message");
        args.push(m);
    }
    git.run(dir, with_paths(args, &opts.paths))?;
    Ok(())
}

#[derive(Debug, Clone, Copy, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum StashAction {
    Apply,
    Pop,
    Drop,
}

/// Applies, pops or drops `stash@{index}`, after checking it is still `oid`
/// (another stash push or drop shifts the indices).
pub(crate) fn stash_action(
    git: &Git,
    dir: &Path,
    index: u32,
    oid: &str,
    action: StashAction,
) -> Result<()> {
    let name = format!("stash@{{{index}}}");
    let current = git.run(dir, ["rev-parse", "--verify", "--quiet", &name]);
    let current = current
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_default();
    if current != oid {
        return Err(Error::Stale);
    }
    let verb = match action {
        StashAction::Apply => "apply",
        StashAction::Pop => "pop",
        StashAction::Drop => "drop",
    };
    git.run(dir, ["stash", verb, "--quiet", &name])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_join_rejects_escapes() {
        let root = Path::new("C:/repo");
        assert!(safe_join(root, "a/b.txt").is_ok());
        assert!(safe_join(root, "../x").is_err());
        assert!(safe_join(root, "C:/Windows/x").is_err());
    }
}
