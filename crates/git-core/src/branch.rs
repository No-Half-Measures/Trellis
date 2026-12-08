//! Branch, tag and checkout operations, run through the git CLI.
//!
//! Names come from the UI, so every one is passed after `--end-of-options`
//! (or validated as a hex oid) and cannot be read as an option.

use std::path::Path;

use serde::Deserialize;

use crate::cli::Git;
use crate::commit::parse_oid;
use crate::error::Result;

/// What to check out.
#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CheckoutTarget {
    /// A local branch, by short name.
    Local { name: String },
    /// A remote-tracking branch such as `origin/feature`. Switches to the
    /// local branch of the same name, creating it to track the remote if it
    /// does not exist.
    Remote { name: String },
    /// Any commit, leaving HEAD detached.
    Detached { oid: String },
}

pub(crate) fn checkout(git: &Git, dir: &Path, target: &CheckoutTarget) -> Result<()> {
    match target {
        CheckoutTarget::Local { name } => {
            git.run(dir, ["switch", "--end-of-options", name])?;
        }
        CheckoutTarget::Remote { name } => {
            let local = name.split_once('/').map_or(name.as_str(), |(_, b)| b);
            let exists = git
                .run(
                    dir,
                    [
                        "show-ref",
                        "--verify",
                        "--quiet",
                        &format!("refs/heads/{local}"),
                    ],
                )
                .is_ok();
            if exists {
                git.run(dir, ["switch", "--end-of-options", local])?;
            } else {
                git.run(
                    dir,
                    ["switch", "-c", local, "--track", "--end-of-options", name],
                )?;
            }
        }
        CheckoutTarget::Detached { oid } => {
            parse_oid(oid)?;
            git.run(dir, ["switch", "--detach", oid])?;
        }
    }
    Ok(())
}

/// Creates `name` at `start` (a commit oid), optionally checking it out.
pub(crate) fn create_branch(
    git: &Git,
    dir: &Path,
    name: &str,
    start: &str,
    checkout: bool,
) -> Result<()> {
    parse_oid(start)?;
    if checkout {
        git.run(dir, ["switch", "-c", name, "--end-of-options", start])?;
    } else {
        git.run(dir, ["branch", "--end-of-options", name, start])?;
    }
    Ok(())
}

pub(crate) fn rename_branch(git: &Git, dir: &Path, old: &str, new: &str) -> Result<()> {
    git.run(dir, ["branch", "-m", "--end-of-options", old, new])?;
    Ok(())
}

/// Deletes a local branch; `force` deletes it even if it is not merged.
pub(crate) fn delete_branch(git: &Git, dir: &Path, name: &str, force: bool) -> Result<()> {
    let flag = if force { "-D" } else { "-d" };
    git.run(dir, ["branch", flag, "--end-of-options", name])?;
    Ok(())
}

/// Sets (or with `None`, removes) the upstream of local branch `name`.
pub(crate) fn set_upstream(
    git: &Git,
    dir: &Path,
    name: &str,
    upstream: Option<&str>,
) -> Result<()> {
    match upstream {
        Some(up) => git.run(
            dir,
            [
                "branch",
                &format!("--set-upstream-to={up}"),
                "--end-of-options",
                name,
            ],
        )?,
        None => git.run(
            dir,
            ["branch", "--unset-upstream", "--end-of-options", name],
        )?,
    };
    Ok(())
}

/// Creates tag `name` on `target`; annotated when `message` is non-empty.
pub(crate) fn create_tag(
    git: &Git,
    dir: &Path,
    name: &str,
    target: &str,
    message: Option<&str>,
) -> Result<()> {
    parse_oid(target)?;
    match message.map(str::trim).filter(|m| !m.is_empty()) {
        Some(m) => git.run_input(
            dir,
            ["tag", "-a", "--file=-", "--end-of-options", name, target],
            Some(m.as_bytes()),
        )?,
        None => git.run(dir, ["tag", "--end-of-options", name, target])?,
    };
    Ok(())
}

pub(crate) fn delete_tag(git: &Git, dir: &Path, name: &str) -> Result<()> {
    git.run(dir, ["tag", "-d", "--end-of-options", name])?;
    Ok(())
}
