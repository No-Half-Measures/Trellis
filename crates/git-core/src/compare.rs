use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;

use serde::Serialize;

use crate::cli::command_error;
use crate::commit::{self, BlobSource, MAX_BLOB_BYTES};
use crate::{
    BlobContent, ChangeStatus, CommitStats, Error, FileChange, FileDiff, Result, worktree,
};

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Comparison {
    pub from: String,
    pub to: Option<String>,
    pub base: String,
    pub merge_base: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub files: Vec<FileChange>,
}

fn resolve(src: &BlobSource<'_>, rev: &str) -> Result<String> {
    let refused = || Error::Refused(format!("No commit found for “{rev}”."));
    if rev.is_empty() || rev.starts_with('-') || rev.contains('\0') {
        return Err(refused());
    }
    let out = src
        .git
        .run(
            src.dir,
            [
                "rev-parse",
                "--verify",
                "--quiet",
                "--end-of-options",
                &format!("{rev}^{{commit}}"),
            ],
        )
        .map_err(|_| refused())?;
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

pub(crate) fn compare(
    src: &BlobSource<'_>,
    from: &str,
    to: Option<&str>,
    since_split: bool,
) -> Result<Comparison> {
    let from = resolve(src, from)?;
    let counterpart = resolve(src, to.unwrap_or("HEAD"))?;
    let args = [
        "merge-base".into(),
        from.clone().into(),
        counterpart.clone().into(),
    ];
    let out = src.git.output(src.dir, &args, None)?;
    let merge_base = match out.status.code() {
        Some(0) => Some(String::from_utf8_lossy(&out.stdout).trim().to_owned()),
        Some(1) => None,
        _ => return Err(command_error(&args, &out)),
    };
    let counts = src.git.run(
        src.dir,
        [
            "rev-list",
            "--left-right",
            "--count",
            &format!("{from}...{counterpart}"),
            "--",
        ],
    )?;
    let counts = String::from_utf8_lossy(&counts.stdout);
    let mut counts = counts.split_whitespace();
    let mut count = || {
        counts
            .next()
            .and_then(|n| n.parse().ok())
            .ok_or_else(|| Error::Gix("Invalid rev-list count".into()))
    };
    let behind = count()?;
    let ahead = count()?;
    let to = to.map(|_| counterpart);
    let base = merge_base
        .as_ref()
        .filter(|_| since_split)
        .unwrap_or(&from)
        .clone();
    let files = changes(&diff(src, &base, to.as_deref(), "--name-status")?);
    Ok(Comparison {
        from,
        to,
        base,
        merge_base,
        ahead,
        behind,
        files,
    })
}

fn changes(data: &[u8]) -> Vec<FileChange> {
    use ChangeStatus::*;
    let text = String::from_utf8_lossy(data);
    let mut fields = text.split_terminator('\0');
    let mut files = BTreeMap::new();
    while let Some(code) = fields.next() {
        let status = match code.as_bytes().first() {
            Some(b'A') => Added,
            Some(b'D') => Deleted,
            Some(b'R') => Renamed,
            Some(b'C') => Copied,
            _ => Modified,
        };
        let old_path = if matches!(status, Renamed | Copied) {
            fields.next().map(str::to_owned)
        } else {
            None
        };
        let Some(path) = fields.next() else { break };
        if code != "U" || !files.contains_key(path) {
            files.insert(
                path,
                FileChange {
                    path: path.into(),
                    old_path,
                    status,
                },
            );
        }
    }
    files.into_values().collect()
}

pub(crate) fn stats(src: &BlobSource<'_>, base: &str, to: Option<&str>) -> Result<CommitStats> {
    commit::parse_oid(base)?;
    to.map(commit::parse_oid).transpose()?;
    Ok(commit::parse_numstat(&diff(src, base, to, "--numstat")?))
}

fn diff(src: &BlobSource<'_>, base: &str, to: Option<&str>, format: &str) -> Result<Vec<u8>> {
    let mut args = vec![
        "diff",
        format,
        "-z",
        "-M",
        "--no-ext-diff",
        "--ignore-submodules=dirty",
        base,
    ];
    args.extend(to);
    args.push("--");
    if to.is_some() {
        return Ok(src.git.run(src.dir, args)?.stdout);
    }

    let temp = tempfile::tempdir()?;
    let index = std::path::absolute(temp.path().join("index"))?;
    match fs::copy(src.repo.git_dir().join("index"), &index) {
        Err(e) if e.kind() != ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    let env = [("GIT_INDEX_FILE", index.as_os_str())];
    let add_untracked = || -> Result<()> {
        let out = src.git.run_env(
            src.dir,
            &["ls-files", "-z", "--others", "--exclude-standard"],
            &env,
            None,
        )?;
        let paths: Vec<u8> = out
            .stdout
            .split_inclusive(|&b| b == 0)
            .filter(|p| !p.ends_with(b"/\0"))
            .flatten()
            .copied()
            .collect();
        if !paths.is_empty() {
            src.git.run_env(
                src.dir,
                &[
                    "--literal-pathspecs",
                    "add",
                    "--intent-to-add",
                    "--pathspec-from-file=-",
                    "--pathspec-file-nul",
                ],
                &env,
                Some(&paths),
            )?;
        }
        Ok(())
    };
    // A path may disappear between ls-files and add.
    add_untracked().or_else(|_| add_untracked())?;
    Ok(src.git.run_env(src.dir, &args, &env, None)?.stdout)
}

pub(crate) fn file(
    src: &BlobSource<'_>,
    base: &str,
    to: Option<&str>,
    path: &str,
    old_path: Option<&str>,
) -> Result<FileDiff> {
    let old = commit::file_at(src, base, old_path.unwrap_or(path))?;
    let new = match to {
        Some(oid) => commit::file_at(src, oid, path)?,
        None => match disk(src, path) {
            Err(Error::Io(e))
                if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) =>
            {
                BlobContent::Missing
            }
            other => other?,
        },
    };
    Ok(FileDiff { old, new })
}

fn disk(src: &BlobSource<'_>, path: &str) -> Result<BlobContent> {
    let file = worktree::safe_join(src.dir, path)
        .map_err(|_| Error::Refused("Invalid working tree path.".into()))?;
    let Some(parent) = file.parent() else {
        return Ok(BlobContent::Missing);
    };
    worktree::check_inside(src.dir, parent, path)?;
    let meta = fs::symlink_metadata(&file)?;
    if meta.is_symlink() {
        return Ok(BlobContent::Text {
            text: fs::read_link(file)?.to_string_lossy().into_owned(),
        });
    }
    if meta.is_dir() {
        worktree::check_inside(src.dir, &file, path)?;
        let index = src.git.run(
            src.dir,
            [
                "--literal-pathspecs",
                "ls-files",
                "--stage",
                "-z",
                "--",
                path,
            ],
        )?;
        if index.stdout.starts_with(b"160000 ")
            && file.join(".git").exists()
            && let Ok(repo) = gix::open(&file)
            && let Ok(id) = repo.head_id()
        {
            return Ok(BlobContent::Submodule {
                oid: id.to_string(),
            });
        }
        return Ok(BlobContent::Missing);
    }
    if !meta.is_file() {
        return Ok(BlobContent::Missing);
    }
    if meta.len() > MAX_BLOB_BYTES as u64 {
        return Ok(BlobContent::TooLarge { size: meta.len() });
    }
    commit::content(src.repo, path, &fs::read(file)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unmerged_records_yield_to_specific_changes_in_either_order() {
        let files = changes(b"U\0a\0D\0a\0C100\0src\0b\0U\0b\0U\0c\0T\0d\0");
        assert_eq!(files.len(), 4);
        assert_eq!(files[0].status, ChangeStatus::Deleted);
        assert_eq!(files[1].status, ChangeStatus::Copied);
        assert_eq!(files[1].old_path.as_deref(), Some("src"));
        assert_eq!(files[2].status, ChangeStatus::Modified);
        assert_eq!(files[3].status, ChangeStatus::Modified);
    }
}
