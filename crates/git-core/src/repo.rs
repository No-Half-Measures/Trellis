use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::error::{Error, Result};

#[derive(Debug, Clone, Serialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RepoSummary {
    /// The `.git` directory.
    pub git_dir: PathBuf,
    /// The working tree root; `None` for bare repositories.
    pub workdir: Option<PathBuf>,
    pub head: HeadInfo,
}

#[derive(Debug, Clone, Serialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HeadInfo {
    /// Short branch name; `None` when HEAD is detached.
    pub branch: Option<String>,
    /// HEAD commit id; `None` on an unborn branch.
    pub oid: Option<String>,
    pub summary: Option<String>,
}

/// Opens the repository containing `path` and summarizes its HEAD.
pub fn open_repo(path: &Path) -> Result<RepoSummary> {
    let repo = gix::discover(path).map_err(|_| Error::NotARepo(path.to_owned()))?;

    let branch = repo
        .head_name()
        .map_err(Error::gix)?
        .map(|name| name.shorten().to_string());

    let (oid, summary) = match repo.head_commit() {
        Ok(commit) => {
            let summary = commit.message().map_err(Error::gix)?.summary().to_string();
            (Some(commit.id.to_string()), Some(summary))
        }
        Err(_) if repo.head().map_err(Error::gix)?.is_unborn() => (None, None),
        Err(err) => return Err(Error::gix(err)),
    };

    Ok(RepoSummary {
        git_dir: repo.git_dir().to_owned(),
        workdir: repo.workdir().map(Path::to_owned),
        head: HeadInfo {
            branch,
            oid,
            summary,
        },
    })
}
