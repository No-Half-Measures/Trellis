//! Remotes and the network operations: fetch, pull and push.
//!
//! These run with `--progress` through [`Git::run_progress`], so the UI
//! can show progress and cancel them. Credentials come from the user's
//! credential helper (Git Credential Manager) or the askpass prompt.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::cli::{Cancel, Git, Progress};
use crate::error::{Error, Result};
use crate::sequence::{OpOutcome, ensure_idle, op_state};

#[derive(Debug, Clone, Serialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Remote {
    pub name: String,
    pub fetch_url: Option<String>,
    /// Set only when it differs from the fetch URL.
    pub push_url: Option<String>,
}

pub(crate) fn list_remotes(git: &Git, dir: &Path) -> Result<Vec<Remote>> {
    // `git remote` lists remotes in config order, including URL-less ones.
    let names = git.run(dir, ["remote"])?;
    let urls = git
        .run(
            dir,
            ["config", "--get-regexp", r"^remote\..*\.(url|pushurl)$"],
        )
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        // Exit 1 means no matching keys.
        .unwrap_or_default();
    Ok(String::from_utf8_lossy(&names.stdout)
        .lines()
        .filter(|n| !n.is_empty())
        .map(|name| {
            let get = |key: &str| {
                let prefix = format!("remote.{name}.{key} ");
                urls.lines()
                    .find_map(|l| l.strip_prefix(&prefix))
                    .map(str::to_owned)
            };
            Remote {
                name: name.to_owned(),
                fetch_url: get("url"),
                push_url: get("pushurl"),
            }
        })
        .collect())
}

/// Git accepts remote names that later commands would read as options or
/// split on whitespace; refuse those up front.
fn check_remote_name(name: &str) -> Result<()> {
    if name.is_empty() || name.starts_with('-') || name.contains(char::is_whitespace) {
        return Err(Error::Gix(format!("invalid remote name: {name:?}")));
    }
    Ok(())
}

pub(crate) fn add_remote(git: &Git, dir: &Path, name: &str, url: &str) -> Result<()> {
    check_remote_name(name)?;
    git.run(dir, ["remote", "add", "--end-of-options", name, url])?;
    Ok(())
}

pub(crate) fn remove_remote(git: &Git, dir: &Path, name: &str) -> Result<()> {
    git.run(dir, ["remote", "remove", "--end-of-options", name])?;
    Ok(())
}

pub(crate) fn rename_remote(git: &Git, dir: &Path, old: &str, new: &str) -> Result<()> {
    check_remote_name(new)?;
    git.run(dir, ["remote", "rename", "--end-of-options", old, new])?;
    Ok(())
}

pub(crate) fn set_remote_url(git: &Git, dir: &Path, name: &str, url: &str) -> Result<()> {
    git.run(dir, ["remote", "set-url", "--end-of-options", name, url])?;
    Ok(())
}

/// Fetches `remote`, or every remote when `None`, pruning deleted branches.
pub(crate) fn fetch(
    git: &Git,
    dir: &Path,
    remote: Option<&str>,
    cancel: &Cancel,
    on_progress: impl FnMut(Progress),
) -> Result<String> {
    let mut args = vec!["fetch", "--progress", "--prune"];
    match remote {
        Some(r) => args.extend(["--end-of-options", r]),
        None => args.push("--all"),
    }
    git.run_progress(dir, args, cancel, on_progress)
}

#[derive(Debug, Clone, Copy, Default, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum PullMode {
    /// Only fast-forward; fail if the branches have diverged.
    #[default]
    FastForwardOnly,
    Merge,
    Rebase,
}

/// Pulls the current branch's upstream. Conflicts are reported as an
/// outcome, as for merge.
pub(crate) fn pull(
    git: &Git,
    dir: &Path,
    git_dir: &Path,
    mode: PullMode,
    cancel: &Cancel,
    on_progress: impl FnMut(Progress),
) -> Result<OpOutcome> {
    ensure_idle(git_dir)?;
    let flag = match mode {
        PullMode::FastForwardOnly => "--ff-only",
        PullMode::Merge => "--no-rebase",
        PullMode::Rebase => "--rebase",
    };
    match git.run_progress(
        dir,
        ["pull", "--progress", "--no-edit", flag],
        cancel,
        on_progress,
    ) {
        Ok(output) => Ok(OpOutcome {
            conflicts: false,
            output,
        }),
        Err(Error::Command { stderr, .. }) if op_state(git_dir).is_some() => Ok(OpOutcome {
            conflicts: true,
            output: stderr,
        }),
        Err(e) => Err(e),
    }
}

#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PushOptions {
    pub remote: String,
    /// Local branch to push.
    pub branch: String,
    /// Branch name on the remote; defaults to `branch`.
    pub remote_branch: Option<String>,
    /// Make the pushed branch the local branch's upstream.
    #[serde(default)]
    pub set_upstream: bool,
    /// Overwrite the remote branch, but only if it is where we last saw it
    /// (`--force-with-lease --force-if-includes`).
    #[serde(default)]
    pub force: bool,
}

/// Ref names cannot contain `:` or start with `-`, but the UI's input is
/// checked anyway, as it is placed into a refspec.
fn check_name(name: &str) -> Result<()> {
    if name.is_empty() || name.contains(':') || name.starts_with(['-', '+']) {
        return Err(Error::Gix(format!("invalid ref name: {name}")));
    }
    Ok(())
}

pub(crate) fn push(
    git: &Git,
    dir: &Path,
    opts: &PushOptions,
    cancel: &Cancel,
    on_progress: impl FnMut(Progress),
) -> Result<String> {
    let target = opts.remote_branch.as_deref().unwrap_or(&opts.branch);
    check_name(&opts.branch)?;
    check_name(target)?;
    let refspec = format!("refs/heads/{}:refs/heads/{target}", opts.branch);
    let mut args = vec!["push", "--progress"];
    if opts.force {
        args.extend(["--force-with-lease", "--force-if-includes"]);
    }
    if opts.set_upstream {
        args.push("--set-upstream");
    }
    args.extend(["--end-of-options", &opts.remote, &refspec]);
    git.run_progress(dir, args, cancel, on_progress)
}

/// Pushes a tag or branch (`refs/tags/v1`, `refs/heads/x`), or with
/// `delete`, deletes it on the remote.
pub(crate) fn push_ref(
    git: &Git,
    dir: &Path,
    remote: &str,
    full_name: &str,
    delete: bool,
    cancel: &Cancel,
    on_progress: impl FnMut(Progress),
) -> Result<String> {
    let short = full_name
        .strip_prefix("refs/tags/")
        .or_else(|| full_name.strip_prefix("refs/heads/"))
        .ok_or_else(|| Error::Gix(format!("not a branch or tag: {full_name}")))?;
    check_name(short)?;
    let refspec = if delete {
        format!(":{full_name}")
    } else {
        full_name.to_owned()
    };
    git.run_progress(
        dir,
        ["push", "--progress", "--end-of-options", remote, &refspec],
        cancel,
        on_progress,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_refspec_injection() {
        assert!(check_name("feature/x").is_ok());
        for bad in ["", "a:b", "-f", "+main"] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
    }
}
