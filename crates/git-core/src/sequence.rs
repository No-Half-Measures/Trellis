//! Merge, rebase, cherry-pick, revert and reset, plus detection and control
//! of an operation that stopped part-way (on conflicts, or at an `edit` step).

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::cli::Git;
use crate::commit::parse_oid;
use crate::error::{Error, Result};

#[derive(Debug, Clone, Copy, Serialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum OpKind {
    Merge,
    Rebase,
    CherryPick,
    Revert,
    Bisect,
}

/// An operation in progress, which the UI shows as a banner.
#[derive(Debug, Clone, Serialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OpState {
    pub kind: OpKind,
    /// Current step and total, for rebases.
    pub step: Option<(u32, u32)>,
}

/// Reads the operation state from marker files in `git_dir` (the worktree's
/// own git directory, where these files live).
pub(crate) fn op_state(git_dir: &Path) -> Option<OpState> {
    let read_num =
        |p: &Path| -> Option<u32> { std::fs::read_to_string(p).ok()?.trim().parse().ok() };
    for (sub, cur, end) in [
        ("rebase-merge", "msgnum", "end"),
        ("rebase-apply", "next", "last"),
    ] {
        let d = git_dir.join(sub);
        if d.is_dir() {
            let step = read_num(&d.join(cur)).zip(read_num(&d.join(end)));
            return Some(OpState {
                kind: OpKind::Rebase,
                step,
            });
        }
    }
    let kind = if git_dir.join("MERGE_HEAD").exists() {
        OpKind::Merge
    } else if git_dir.join("CHERRY_PICK_HEAD").exists() {
        OpKind::CherryPick
    } else if git_dir.join("REVERT_HEAD").exists() {
        OpKind::Revert
    } else if git_dir.join("BISECT_LOG").exists() {
        OpKind::Bisect
    } else {
        return None;
    };
    Some(OpState { kind, step: None })
}

/// How an operation that may stop part-way ended.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct OpOutcome {
    /// It stopped and is now in progress (see [`OpState`]).
    pub stopped: bool,
    /// The working tree has unresolved conflicts.
    pub conflicts: bool,
    pub output: String,
}

impl OpOutcome {
    /// The outcome of a command that finished with `output`, reading whether
    /// it left an operation in progress or conflicts behind.
    pub(crate) fn after(git: &Git, dir: &Path, git_dir: &Path, output: String) -> Self {
        let conflicts = git
            .run(dir, ["ls-files", "--unmerged", "-z"])
            .is_ok_and(|o| !o.stdout.is_empty());
        Self {
            stopped: op_state(git_dir).is_some(),
            conflicts,
            output,
        }
    }
}

/// Refuses to start an operation while another is in progress, which would
/// otherwise be misreported as conflicts.
pub(crate) fn ensure_idle(git_dir: &Path) -> Result<()> {
    match op_state(git_dir) {
        Some(_) => Err(Error::Gix(
            "another operation is in progress; continue or abort it first".into(),
        )),
        None => Ok(()),
    }
}

/// Runs an operation that may stop part-way. A failure that leaves an
/// operation in progress is reported as stopped rather than an error. With
/// `interactive`, git's editors open in the app (see [`Git::run_interactive`]).
fn run_stoppable(
    git: &Git,
    dir: &Path,
    git_dir: &Path,
    args: &[&str],
    interactive: bool,
) -> Result<OpOutcome> {
    let result = if interactive {
        git.run_interactive(dir, args)
    } else {
        git.run(dir, args)
    };
    match result {
        Ok(out) => {
            let mut output = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            // A rebase reports where it stopped on stderr.
            let stderr = String::from_utf8_lossy(&out.stderr);
            if output.is_empty() {
                output = stderr.trim().to_owned();
            }
            Ok(OpOutcome::after(git, dir, git_dir, output))
        }
        Err(Error::Command { stderr, .. }) if op_state(git_dir).is_some() => {
            Ok(OpOutcome::after(git, dir, git_dir, stderr))
        }
        Err(Error::Command { stderr, .. }) if stderr.contains("problem with the editor") => {
            Err(Error::Cancelled)
        }
        Err(e) => Err(e),
    }
}

#[derive(Debug, Clone, Copy, Default, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum MergeMode {
    /// Fast-forward when possible, otherwise create a merge commit.
    #[default]
    Default,
    /// Always create a merge commit.
    NoFastForward,
    /// Fail unless a fast-forward is possible.
    FastForwardOnly,
    /// Stage the combined changes without committing.
    Squash,
}

/// Merges `rev` (a full ref name such as `refs/heads/feature`, or an oid)
/// into HEAD.
pub(crate) fn merge(
    git: &Git,
    dir: &Path,
    git_dir: &Path,
    rev: &str,
    mode: MergeMode,
) -> Result<OpOutcome> {
    ensure_idle(git_dir)?;
    let rev = short_ref(git, dir, rev);
    let mut args = vec!["merge", "--no-edit"];
    match mode {
        MergeMode::Default => {}
        MergeMode::NoFastForward => args.push("--no-ff"),
        MergeMode::FastForwardOnly => args.push("--ff-only"),
        MergeMode::Squash => args.push("--squash"),
    }
    args.extend(["--end-of-options", &rev]);
    run_stoppable(git, dir, git_dir, &args, false)
}

/// Rebases HEAD onto `onto` (a full ref name or an oid). With `interactive`,
/// the todo list opens in the editor first; `rebase_merges` recreates merge
/// commits instead of flattening them.
pub(crate) fn rebase(
    git: &Git,
    dir: &Path,
    git_dir: &Path,
    onto: &str,
    interactive: bool,
    rebase_merges: bool,
    autosquash: bool,
) -> Result<OpOutcome> {
    ensure_idle(git_dir)?;
    let mut args = vec!["rebase"];
    if interactive {
        args.push("--interactive");
    }
    if rebase_merges {
        args.push("--rebase-merges");
    }
    if autosquash {
        args.push("--autosquash");
    }
    args.extend(["--end-of-options", onto]);
    run_stoppable(git, dir, git_dir, &args, interactive)
}

/// `feature` for `refs/heads/feature` (or `origin/x` for a remote branch),
/// so the merge message reads naturally, unless the short name would resolve
/// to a different ref, such as a tag of the same name.
fn short_ref(git: &Git, dir: &Path, rev: &str) -> String {
    let Some(short) = rev
        .strip_prefix("refs/heads/")
        .or_else(|| rev.strip_prefix("refs/remotes/"))
    else {
        return rev.to_owned();
    };
    // rev-parse does not support `--end-of-options`; ref names never start
    // with `-`, but refuse anything that could be read as an option anyway.
    if short.starts_with('-') {
        return rev.to_owned();
    }
    let resolved = git
        .run(
            dir,
            ["rev-parse", "--verify", "--symbolic-full-name", short],
        )
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned());
    match resolved {
        Ok(full) if full == rev => short.to_owned(),
        _ => rev.to_owned(),
    }
}

/// Cherry-picks or reverts `oid`. Merge commits are applied relative to
/// their first parent.
pub(crate) fn pick(
    git: &Git,
    dir: &Path,
    git_dir: &Path,
    oid: &str,
    revert: bool,
    is_merge: bool,
) -> Result<OpOutcome> {
    parse_oid(oid)?;
    ensure_idle(git_dir)?;
    let mut args = if revert {
        vec!["revert", "--no-edit"]
    } else {
        vec!["cherry-pick"]
    };
    if is_merge {
        args.extend(["-m", "1"]);
    }
    args.push(oid);
    run_stoppable(git, dir, git_dir, &args, false)
}

#[derive(Debug, Clone, Copy, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ResetMode {
    /// Move the branch only; changes stay staged.
    Soft,
    /// Move the branch and reset the index; changes stay in the working tree.
    Mixed,
    /// Move the branch and discard all changes.
    Hard,
}

pub(crate) fn reset(git: &Git, dir: &Path, oid: &str, mode: ResetMode) -> Result<()> {
    parse_oid(oid)?;
    let flag = match mode {
        ResetMode::Soft => "--soft",
        ResetMode::Mixed => "--mixed",
        ResetMode::Hard => "--hard",
    };
    git.run(dir, ["reset", "--quiet", flag, oid, "--"])?;
    Ok(())
}

#[derive(Debug, Clone, Copy, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum OpControl {
    Continue,
    Skip,
    Abort,
}

/// Continues, skips or aborts the operation in progress.
pub(crate) fn control(
    git: &Git,
    dir: &Path,
    git_dir: &Path,
    action: OpControl,
) -> Result<OpOutcome> {
    let Some(state) = op_state(git_dir) else {
        return Err(Error::Stale);
    };
    let verb = match state.kind {
        OpKind::Merge => "merge",
        OpKind::Rebase => "rebase",
        OpKind::CherryPick => "cherry-pick",
        OpKind::Revert => "revert",
        OpKind::Bisect => {
            return match action {
                OpControl::Abort => {
                    git.run(dir, ["bisect", "reset"])?;
                    Ok(OpOutcome {
                        stopped: false,
                        conflicts: false,
                        output: String::new(),
                    })
                }
                _ => Err(Error::Gix("bisect can only be ended here".into())),
            };
        }
    };
    let flag = match action {
        OpControl::Continue => "--continue",
        OpControl::Skip if state.kind == OpKind::Merge => {
            return Err(Error::Gix("a merge cannot be skipped".into()));
        }
        OpControl::Skip => "--skip",
        OpControl::Abort => "--abort",
    };
    if state.kind == OpKind::Rebase {
        // Later steps may reword or squash, which needs the editor.
        return run_stoppable(git, dir, git_dir, &[verb, flag], true);
    }
    // Continue would open an editor for the message; accept git's default.
    run_stoppable(
        git,
        dir,
        git_dir,
        &["-c", "core.editor=true", verb, flag],
        false,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_rebase_steps() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(op_state(dir.path()), None);
        let rb = dir.path().join("rebase-merge");
        std::fs::create_dir(&rb).unwrap();
        std::fs::write(rb.join("msgnum"), "2\n").unwrap();
        std::fs::write(rb.join("end"), "5\n").unwrap();
        assert_eq!(
            op_state(dir.path()),
            Some(OpState {
                kind: OpKind::Rebase,
                step: Some((2, 5))
            })
        );
    }

    #[test]
    fn detects_merge() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("MERGE_HEAD"), "x").unwrap();
        assert_eq!(op_state(dir.path()).map(|s| s.kind), Some(OpKind::Merge));
    }
}
