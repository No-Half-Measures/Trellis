use base64::Engine;
use gix::ObjectId;
use gix::bstr::ByteSlice;
use gix::object::tree::diff::ChangeDetached;
use serde::Serialize;

use std::path::Path;

use crate::cli::Git;
use crate::coauthor::{CoAuthor, co_authors, strip_co_authors};
use crate::error::{Error, Result};
use crate::lfs::Pointer;

/// Where blob reads fall back to the CLI, which can fetch objects missing
/// from a partial clone.
pub(crate) struct BlobSource<'a> {
    pub repo: &'a gix::Repository,
    pub git: &'a Git,
    pub dir: &'a Path,
}

/// Larger blobs are not sent to the UI.
pub(crate) const MAX_BLOB_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CommitDetails {
    pub oid: String,
    pub parents: Vec<String>,
    pub author: Signature,
    pub co_authors: Vec<CoAuthor>,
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
    /// A submodule, recorded at commit `oid`.
    Submodule {
        oid: String,
    },
    /// An LFS file whose contents are not downloaded.
    LfsPointer {
        #[specta(type = i32)]
        size: u64,
    },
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
    let raw = commit.message_raw().map_err(Error::gix)?;
    let message = gix::objs::commit::MessageRef::from_bytes(raw);
    let summary = message.summary().to_string();
    let body = message
        .body
        .map(|b| strip_co_authors(b.to_string().trim()))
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
        co_authors: co_authors(&raw.to_str_lossy()),
        committer: signature(commit.committer().map_err(Error::gix)?),
        summary,
        body,
        files,
    })
}

/// Lines added and removed by a commit, against its first parent.
#[derive(Debug, Clone, Default, Serialize, specta::Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CommitStats {
    pub added: u32,
    pub removed: u32,
    pub files: Vec<FileStat>,
}

#[derive(Debug, Clone, Serialize, specta::Type, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FileStat {
    pub path: String,
    /// `None` for binary files.
    pub added: Option<u32>,
    pub removed: Option<u32>,
}

/// Line counts for commit `oid`. Computed with git rather than in
/// [`commit_details`] so that large commits do not delay the file list.
pub(crate) fn commit_stats(
    git: &Git,
    dir: &Path,
    repo: &gix::Repository,
    oid: &str,
) -> Result<CommitStats> {
    let commit = repo.find_commit(parse_oid(oid)?).map_err(Error::gix)?;
    let oid = commit.id.to_string();
    let out = match commit.parent_ids().next() {
        Some(parent) => {
            let parent = parent.to_string();
            git.run(
                dir,
                [
                    "diff",
                    "--numstat",
                    "-z",
                    "-M",
                    "--no-ext-diff",
                    parent.as_str(),
                    oid.as_str(),
                    "--",
                ],
            )?
        }
        None => git.run(
            dir,
            [
                "diff-tree",
                "--root",
                "-r",
                "--numstat",
                "-z",
                "-M",
                "--no-commit-id",
                oid.as_str(),
            ],
        )?,
    };
    Ok(parse_numstat(&out.stdout))
}

/// Parses `--numstat -z`: `added\tremoved\tpath\0`, or for a rename
/// `added\tremoved\t\0old\0new\0`; binary files count as `-`.
pub(crate) fn parse_numstat(data: &[u8]) -> CommitStats {
    let text = String::from_utf8_lossy(data);
    let mut fields = text.split('\0');
    let mut stats = CommitStats::default();
    while let Some(record) = fields.next() {
        let mut parts = record.splitn(3, '\t');
        let (Some(added), Some(removed), Some(path)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let path = if path.is_empty() {
            fields.next();
            fields.next().unwrap_or_default()
        } else {
            path
        };
        let added = added.parse::<u32>().ok();
        let removed = removed.parse::<u32>().ok();
        stats.added = stats.added.saturating_add(added.unwrap_or(0));
        stats.removed = stats.removed.saturating_add(removed.unwrap_or(0));
        stats.files.push(FileStat {
            path: path.to_owned(),
            added,
            removed,
        });
    }
    stats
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
    if entry.mode().is_commit() {
        return Ok(BlobContent::Submodule {
            oid: entry.object_id().to_string(),
        });
    }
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
    content(src.repo, path, &data)
}

pub(crate) fn content(repo: &gix::Repository, path: &str, data: &[u8]) -> Result<BlobContent> {
    let Some(pointer) = Pointer::parse(data) else {
        return Ok(classify(path, data));
    };
    let object = pointer.object(repo);
    let size = pointer.size;
    Ok(if !object.is_file() {
        BlobContent::LfsPointer { size }
    } else if size > MAX_BLOB_BYTES as u64 {
        BlobContent::TooLarge { size }
    } else {
        classify(path, &std::fs::read(object)?)
    })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_numstat() {
        let out = b"3\t1\ta.txt\0-\t-\timg.png\x000\t2\t\0old name.txt\0new name.txt\0";
        let st = parse_numstat(out);
        assert_eq!((st.added, st.removed), (3, 3));
        let paths: Vec<_> = st.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["a.txt", "img.png", "new name.txt"]);
        assert_eq!(st.files[1].added, None);
        assert_eq!(parse_numstat(b""), CommitStats::default());
    }
}
