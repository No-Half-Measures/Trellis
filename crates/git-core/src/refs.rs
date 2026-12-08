use std::path::Path;

use gix::ObjectId;
use serde::Serialize;

use crate::cli::Git;
use crate::error::{Error, Result};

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
                },
                commit.id,
            ));
        }
        Ok::<_, Error>(refs)
    };
    let local = collect(platform.local_branches().map_err(Error::gix)?, false)?;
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
