use base64::Engine;
use gix::ObjectId;
use gix::object::tree::diff::ChangeDetached;
use serde::Serialize;

use std::path::Path;

use crate::cli::Git;
use crate::error::{Error, Result};

/// Where blob reads fall back to the CLI, which can fetch objects missing
/// from a partial clone.
pub(crate) struct BlobSource<'a> {
    pub repo: &'a gix::Repository,
    pub git: &'a Git,
    pub dir: &'a Path,
}

/// Larger blobs are not sent to the UI.
const MAX_BLOB_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CommitDetails {
    pub oid: String,
    pub parents: Vec<String>,
    pub author: Signature,
    pub committer: Signature,
    pub summary: String,
    pub body: String,
    /// Changes against the first parent (or the empty tree for a root commit).
    pub files: Vec<FileChange>,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Signature {
    pub name: String,
    pub email: String,
    /// Seconds since the Unix epoch.
    #[specta(type = i32)]
    pub time: i64,
}

#[derive(Debug, Clone, Copy, Serialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ChangeStatus {
    Added,
    Modified,
    Deleted,
    Renamed,
    Copied,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FileChange {
    pub path: String,
    /// Source path for renames and copies.
    pub old_path: Option<String>,
    pub status: ChangeStatus,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum BlobContent {
    /// The file does not exist on this side.
    Missing,
    Text {
        text: String,
    },
    Image {
        data_url: String,
        #[specta(type = i32)]
        size: u64,
    },
    Binary {
        #[specta(type = i32)]
        size: u64,
    },
    TooLarge {
        #[specta(type = i32)]
        size: u64,
    },
}

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FileDiff {
    pub old: BlobContent,
    pub new: BlobContent,
}

fn signature(sig: gix::actor::SignatureRef<'_>) -> Signature {
    let sig = sig.trim();
    Signature {
        name: sig.name.to_string(),
        email: sig.email.to_string(),
        time: sig.seconds(),
    }
}

pub(crate) fn parse_oid(oid: &str) -> Result<ObjectId> {
    oid.parse()
        .map_err(|_| Error::Gix(format!("invalid object id: {oid}")))
}

pub(crate) fn commit_details(repo: &gix::Repository, oid: &str) -> Result<CommitDetails> {
    let commit = repo.find_commit(parse_oid(oid)?).map_err(Error::gix)?;
    let message = commit.message().map_err(Error::gix)?;
    let summary = message.summary().to_string();
    let body = message
        .body
        .map(|b| b.to_string().trim().to_owned())
        .unwrap_or_default();
    let parents: Vec<ObjectId> = commit.parent_ids().map(|p| p.detach()).collect();

    let tree = commit.tree().map_err(Error::gix)?;
    let parent_tree = match parents.first() {
        Some(p) => Some(
            repo.find_commit(*p)
                .map_err(Error::gix)?
                .tree()
                .map_err(Error::gix)?,
        ),
        None => None,
    };
    let changes = repo
        .diff_tree_to_tree(parent_tree.as_ref(), &tree, None)
        .map_err(Error::gix)?;

    let mut files: Vec<FileChange> = changes
        .into_iter()
        .filter_map(|change| {
            let (path, old_path, status, mode) = match change {
                ChangeDetached::Addition {
                    location,
                    entry_mode,
                    ..
                } => (location, None, ChangeStatus::Added, entry_mode),
                ChangeDetached::Deletion {
                    location,
                    entry_mode,
                    ..
                } => (location, None, ChangeStatus::Deleted, entry_mode),
                ChangeDetached::Modification {
                    location,
                    entry_mode,
                    ..
                } => (location, None, ChangeStatus::Modified, entry_mode),
                ChangeDetached::Rewrite {
                    source_location,
                    location,
                    copy,
                    entry_mode,
                    ..
                } => (
                    location,
                    Some(source_location.to_string()),
                    if copy {
                        ChangeStatus::Copied
                    } else {
                        ChangeStatus::Renamed
                    },
                    entry_mode,
                ),
            };
            (!mode.is_tree()).then(|| FileChange {
                path: path.to_string(),
                old_path,
                status,
            })
        })
        .collect();
    files.sort_by(|a, b| a.path.cmp(&b.path));

    Ok(CommitDetails {
        oid: commit.id.to_string(),
        parents: parents.iter().map(ToString::to_string).collect(),
        author: signature(commit.author().map_err(Error::gix)?),
        committer: signature(commit.committer().map_err(Error::gix)?),
        summary,
        body,
        files,
    })
}

/// Contents of `path` in commit `oid` and of `old_path` (or `path`) in its first parent.
pub(crate) fn file_diff(
    src: &BlobSource<'_>,
    oid: &str,
    path: &str,
    old_path: Option<&str>,
) -> Result<FileDiff> {
    let commit = src.repo.find_commit(parse_oid(oid)?).map_err(Error::gix)?;
    let new = blob_at(src, &commit, path)?;
    let old = match commit.parent_ids().next() {
        Some(parent) => {
            let parent = src.repo.find_commit(parent.detach()).map_err(Error::gix)?;
            blob_at(src, &parent, old_path.unwrap_or(path))?
        }
        None => BlobContent::Missing,
    };
    Ok(FileDiff { old, new })
}

/// Contents of `path` at commit `oid`.
pub(crate) fn file_at(src: &BlobSource<'_>, oid: &str, path: &str) -> Result<BlobContent> {
    let commit = src.repo.find_commit(parse_oid(oid)?).map_err(Error::gix)?;
    blob_at(src, &commit, path)
}

fn blob_at(src: &BlobSource<'_>, commit: &gix::Commit<'_>, path: &str) -> Result<BlobContent> {
    let tree = commit.tree().map_err(Error::gix)?;
    let Some(entry) = tree.lookup_entry_by_path(path).map_err(Error::gix)? else {
        return Ok(BlobContent::Missing);
    };
    if !entry.mode().is_blob_or_symlink() {
        return Ok(BlobContent::Missing);
    }
    let id = entry.object_id();
    let data = match src.repo.find_blob(id) {
        Ok(blob) => blob.detach().data,
        Err(_) => {
            let hex = id.to_string();
            src.git
                .run(src.dir, ["cat-file", "blob", hex.as_str()])?
                .stdout
        }
    };
    Ok(classify(path, &data))
}

fn classify(path: &str, data: &[u8]) -> BlobContent {
    let size = data.len() as u64;
    if data.len() > MAX_BLOB_BYTES {
        return BlobContent::TooLarge { size };
    }
    let ext = path
        .rsplit('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let mime = match ext.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "bmp" => Some("image/bmp"),
        "ico" => Some("image/x-icon"),
        _ => None,
    };
    if let Some(mime) = mime {
        let b64 = base64::engine::general_purpose::STANDARD.encode(data);
        return BlobContent::Image {
            data_url: format!("data:{mime};base64,{b64}"),
            size,
        };
    }
    if data[..data.len().min(8000)].contains(&0) {
        return BlobContent::Binary { size };
    }
    BlobContent::Text {
        text: String::from_utf8_lossy(data).into_owned(),
    }
}
