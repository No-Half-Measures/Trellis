//! Linked worktrees: extra folders with another branch checked out.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::cli::Git;
use crate::error::{Error, Result};

#[derive(Debug, Clone, Default, Serialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Worktree {
    pub path: PathBuf,
    /// Short branch name; `None` when detached or bare.
    pub branch: Option<String>,
    pub head: Option<String>,
    pub bare: bool,
    /// The repository's original folder, which cannot be removed.
    pub main: bool,
    /// The folder this session has open.
    pub current: bool,
    /// Why it is locked (possibly empty); `None` when not locked.
    pub locked: Option<String>,
    /// Its folder is gone, so `prune` would forget it.
    pub missing: bool,
}

/// What a new worktree checks out.
#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum WorktreeTarget {
    /// An existing local branch.
    Branch { name: String },
    /// A new branch `name` at `start`; it tracks `start` if that is a
    /// remote-tracking branch.
    NewBranch { name: String, start: String },
    /// A commit, without a branch.
    Detached { oid: String },
}

pub(crate) fn list(git: &Git, dir: &Path) -> Result<Vec<Worktree>> {
    let out = git.run(dir, ["worktree", "list", "--porcelain", "-z"])?;
    let mut list = parse(&String::from_utf8_lossy(&out.stdout));
    let here = dir.canonicalize().ok();
    for w in &mut list {
        w.current = here.is_some() && w.path.canonicalize().ok() == here;
    }
    Ok(list)
}

/// Parses `git worktree list --porcelain -z`: attributes end with NUL, and
/// records with an empty attribute. The main worktree comes first.
fn parse(text: &str) -> Vec<Worktree> {
    let mut list: Vec<Worktree> = Vec::new();
    for attr in text.split('\0') {
        let (key, value) = attr.split_once(' ').unwrap_or((attr, ""));
        if key == "worktree" {
            list.push(Worktree {
                path: PathBuf::from(value),
                main: list.is_empty(),
                ..Worktree::default()
            });
            continue;
        }
        let Some(w) = list.last_mut() else { continue };
        match key {
            "HEAD" if value.bytes().any(|b| b != b'0') => w.head = Some(value.to_owned()),
            "branch" => {
                w.branch = Some(
                    value
                        .strip_prefix("refs/heads/")
                        .unwrap_or(value)
                        .to_owned(),
                );
            }
            "bare" => w.bare = true,
            "locked" => w.locked = Some(value.to_owned()),
            "prunable" => w.missing = true,
            _ => {}
        }
    }
    list
}

pub(crate) fn add(git: &Git, dir: &Path, path: &Path, target: &WorktreeTarget) -> Result<()> {
    if !path.is_absolute() {
        return Err(Error::Refused(
            "Enter the full path of the new folder.".into(),
        ));
    }
    let mut args: Vec<&std::ffi::OsStr> = vec!["worktree".as_ref(), "add".as_ref()];
    let rev = match target {
        WorktreeTarget::Branch { name } => name,
        WorktreeTarget::NewBranch { name, start } => {
            args.push("-b".as_ref());
            args.push(name.as_ref());
            start
        }
        WorktreeTarget::Detached { oid } => {
            args.push("--detach".as_ref());
            oid
        }
    };
    args.push("--".as_ref());
    args.push(path.as_os_str());
    args.push(rev.as_ref());
    git.run(dir, args)?;
    Ok(())
}

/// Deletes the worktree's folder. Without `force`, git refuses if it has
/// changed or untracked files.
pub(crate) fn remove(git: &Git, dir: &Path, path: &Path, force: bool) -> Result<()> {
    let mut args: Vec<&std::ffi::OsStr> = vec!["worktree".as_ref(), "remove".as_ref()];
    if force {
        args.push("--force".as_ref());
    }
    args.extend(["--".as_ref(), path.as_os_str()]);
    git.run(dir, args)?;
    Ok(())
}

/// A locked worktree is not pruned or removed, e.g. one on a removable drive.
pub(crate) fn set_locked(git: &Git, dir: &Path, path: &Path, locked: bool) -> Result<()> {
    let verb = if locked { "lock" } else { "unlock" };
    let args: [&std::ffi::OsStr; 4] = [
        "worktree".as_ref(),
        verb.as_ref(),
        "--".as_ref(),
        path.as_os_str(),
    ];
    git.run(dir, args)?;
    Ok(())
}

/// Forgets worktrees whose folders no longer exist.
pub(crate) fn prune(git: &Git, dir: &Path) -> Result<()> {
    git.run(dir, ["worktree", "prune"])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_porcelain_list() {
        let text = "worktree C:/r\0HEAD abc\0branch refs/heads/main\0\0\
            worktree C:/my tree\0HEAD def\0detached\0locked on a USB stick\0\0\
            worktree C:/gone\0HEAD 000\0branch refs/heads/feat/x\0locked\0prunable gitdir file\0\0";
        let l = parse(text);
        assert_eq!(l.len(), 3);
        assert!(l[0].main && !l[1].main);
        assert_eq!(l[0].branch.as_deref(), Some("main"));
        assert_eq!(l[1].path, PathBuf::from("C:/my tree"));
        assert_eq!(
            (l[1].branch.as_deref(), l[1].head.as_deref()),
            (None, Some("def"))
        );
        assert_eq!(l[1].locked.as_deref(), Some("on a USB stick"));
        assert_eq!(l[2].branch.as_deref(), Some("feat/x"));
        assert_eq!(
            (l[2].head.as_deref(), l[2].locked.as_deref()),
            (None, Some(""))
        );
        assert!(l[2].missing && !l[1].missing);
    }
}
