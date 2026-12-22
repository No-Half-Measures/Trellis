use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;

use gix::ObjectId;
use serde::Serialize;

use crate::cli::Git;
use crate::error::{Error, Result};
use crate::undo;

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RefList {
    /// Short name of the checked-out branch; `None` when detached.
    pub head_branch: Option<String>,
    /// HEAD commit; `None` on an unborn branch.
    pub head_oid: Option<String>,
    pub local: Vec<BranchRef>,
    pub remote: Vec<BranchRef>,
    pub tags: Vec<BranchRef>,
    pub stashes: Vec<StashRef>,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct BranchRef {
    /// Short name, e.g. `main`, `origin/main` or `v1.0`.
    pub name: String,
    /// Full name, e.g. `refs/heads/main`.
    pub full_name: String,
    /// The commit this ref points to (tags are peeled).
    pub target: String,
    /// The tracked branch, for local branches that have one.
    pub upstream: Option<Upstream>,
}

#[derive(Debug, Clone, Serialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Upstream {
    /// Short name, e.g. `origin/main`.
    pub name: String,
    pub ahead: u32,
    pub behind: u32,
    /// The upstream branch no longer exists.
    pub gone: bool,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct StashRef {
    pub index: u32,
    pub message: String,
    pub oid: String,
    /// The commit the stash was made on.
    pub base: String,
}

pub(crate) struct ResolvedRefs {
    pub list: RefList,
    pub head: Option<ObjectId>,
    pub local: Vec<ObjectId>,
    pub remote: Vec<ObjectId>,
    pub tags: Vec<ObjectId>,
    pub stashes: Vec<(ObjectId, ObjectId)>,
}

pub(crate) fn resolve_refs(repo: &gix::Repository, git: &Git, dir: &Path) -> Result<ResolvedRefs> {
    let platform = repo.references().map_err(Error::gix)?;
    let collect = |iter: gix::reference::iter::Iter<'_, '_>, skip_symbolic: bool| {
        let mut refs = Vec::new();
        for r in iter {
            let mut r = r.map_err(Error::gix)?;
            if skip_symbolic && matches!(r.target(), gix::refs::TargetRef::Symbolic(_)) {
                continue;
            }
            let Ok(commit) = r.peel_to_commit() else {
                continue; // Tags of trees or blobs have no place in the graph.
            };
            refs.push((
                BranchRef {
                    name: r.name().shorten().to_string(),
                    full_name: r.name().as_bstr().to_string(),
                    target: commit.id.to_string(),
                    upstream: None,
                },
                commit.id,
            ));
        }
        Ok::<_, Error>(refs)
    };
    let mut local = collect(platform.local_branches().map_err(Error::gix)?, false)?;
    let upstreams = list_upstreams(git, dir)?;
    for (b, _) in &mut local {
        b.upstream = upstreams
            .iter()
            .find(|(full, _)| *full == b.full_name)
            .map(|(_, u)| u.clone());
    }
    let remote = collect(platform.remote_branches().map_err(Error::gix)?, true)?;
    let tags = collect(platform.tags().map_err(Error::gix)?, false)?;

    let head_branch = repo
        .head_name()
        .map_err(Error::gix)?
        .map(|n| n.shorten().to_string());
    let head = repo.head_id().ok().map(|id| id.detach());
    let stashes = list_stashes(git, dir)?;

    let (local_refs, local_ids) = local.into_iter().unzip();
    let (remote_refs, remote_ids) = remote.into_iter().unzip();
    let (tag_refs, tag_ids) = tags.into_iter().unzip();
    let stash_ids = stashes
        .iter()
        .filter_map(|s| Some((s.oid.parse().ok()?, s.base.parse().ok()?)))
        .collect();
    Ok(ResolvedRefs {
        list: RefList {
            head_branch,
            head_oid: head.map(|h| h.to_string()),
            local: local_refs,
            remote: remote_refs,
            tags: tag_refs,
            stashes,
        },
        head,
        local: local_ids,
        remote: remote_ids,
        tags: tag_ids,
        stashes: stash_ids,
    })
}

/// A value that changes whenever refs, HEAD, stashes, remotes, upstreams or
/// linked worktrees do. Starts no process, so it is cheap to compare before
/// reloading them. Only comparable within one run of the app.
pub(crate) fn refs_state(repo: &gix::Repository) -> Result<String> {
    let mut hash = DefaultHasher::new();
    let platform = repo.references().map_err(Error::gix)?;
    for r in platform.all().map_err(Error::gix)? {
        let r = r.map_err(Error::gix)?;
        let name = r.name().as_bstr();
        if !name.starts_with(undo::REF_PREFIX.as_bytes()) {
            name.hash(&mut hash);
            r.target().hash(&mut hash);
        }
    }

    let (git_dir, common_dir) = (repo.git_dir(), repo.common_dir());
    for file in [
        git_dir.join("HEAD"),
        git_dir.join("config.worktree"),
        common_dir.join("HEAD"),
        common_dir.join("config"),
        common_dir.join("shallow"),
        // Dropping an older stash leaves `refs/stash` as it is.
        common_dir.join("logs/refs/stash"),
    ] {
        std::fs::read(file).ok().hash(&mut hash);
    }

    let mut worktrees: Vec<_> = std::fs::read_dir(common_dir.join("worktrees"))
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .collect();
    worktrees.sort();
    for dir in worktrees {
        dir.hash(&mut hash);
        for file in ["HEAD", "gitdir", "locked"] {
            std::fs::read(dir.join(file)).ok().hash(&mut hash);
        }
        // The worktree's folder may have been deleted.
        std::fs::read_to_string(dir.join("gitdir"))
            .is_ok_and(|path| dir.join(path.trim()).exists())
            .hash(&mut hash);
    }
    Ok(format!("{:016x}", hash.finish()))
}

/// Upstream and ahead/behind counts of each local branch that has one.
fn list_upstreams(git: &Git, dir: &Path) -> Result<Vec<(String, Upstream)>> {
    let out = git.run(
        dir,
        [
            "for-each-ref",
            "--format=%(refname)%1f%(upstream:short)%1f%(upstream:track,nobracket)",
            "refs/heads",
        ],
    )?;
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(parse_upstream)
        .collect())
}

fn parse_upstream(line: &str) -> Option<(String, Upstream)> {
    let mut f = line.splitn(3, '');
    let full = f.next()?.to_owned();
    let name = f.next().filter(|n| !n.is_empty())?.to_owned();
    let track = f.next().unwrap_or_default();
    let count = |key: &str| {
        track
            .split(", ")
            .find_map(|part| part.strip_prefix(key)?.trim().parse().ok())
            .unwrap_or(0)
    };
    Some((
        full,
        Upstream {
            name,
            ahead: count("ahead "),
            behind: count("behind "),
            gone: track == "gone",
        },
    ))
}

fn list_stashes(git: &Git, dir: &Path) -> Result<Vec<StashRef>> {
    let out = git.run(dir, ["stash", "list", "--format=%H%x1f%P%x1f%gs"])?;
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .enumerate()
        .filter_map(|(i, line)| {
            let mut f = line.splitn(3, '\x1f');
            let oid = f.next()?.to_owned();
            let base = f.next()?.split(' ').next()?.to_owned();
            Some(StashRef {
                index: i as u32,
                oid,
                base,
                message: f.next().unwrap_or_default().to_owned(),
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_upstream_tracking() {
        let (full, up) = parse_upstream("refs/heads/mainorigin/mainahead 2, behind 1").unwrap();
        assert_eq!(full, "refs/heads/main");
        assert_eq!(
            (up.name.as_str(), up.ahead, up.behind, up.gone),
            ("origin/main", 2, 1, false)
        );
        let (_, up) = parse_upstream("refs/heads/xorigin/xgone").unwrap();
        assert!(up.gone);
        let (_, up) = parse_upstream("refs/heads/yorigin/y").unwrap();
        assert_eq!((up.ahead, up.behind), (0, 0));
        assert!(parse_upstream("refs/heads/z").is_none());
    }
}
