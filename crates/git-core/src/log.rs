use std::collections::HashMap;
use std::path::Path;

use serde::Serialize;

use crate::cli::Git;
use crate::commit::{ChangeStatus, parse_oid};
use crate::error::Result;

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FileHistoryEntry {
    pub oid: String,
    pub summary: String,
    pub author_name: String,
    pub author_email: String,
    #[specta(type = i32)]
    pub time: i64,
    /// The file's path in this commit (it changes across renames).
    pub path: String,
    pub old_path: Option<String>,
    pub status: ChangeStatus,
}

/// Commits that changed `path`, newest first, following renames.
pub(crate) fn file_history(
    git: &Git,
    dir: &Path,
    rev: &str,
    path: &str,
) -> Result<Vec<FileHistoryEntry>> {
    parse_oid(rev)?;
    let out = git.run(
        dir,
        [
            "-c",
            "core.quotePath=false",
            "log",
            "--follow",
            "--name-status",
            "--format=%x1e%H%x1f%an%x1f%ae%x1f%at%x1f%s",
            rev,
            "--",
            path,
        ],
    )?;
    Ok(parse_file_history(&String::from_utf8_lossy(&out.stdout)))
}

fn parse_file_history(text: &str) -> Vec<FileHistoryEntry> {
    text.split('\x1e')
        .filter_map(|record| {
            let mut lines = record.lines();
            let mut f = lines.next()?.split('\x1f');
            let (oid, name, email, time, summary) = (
                f.next()?,
                f.next()?,
                f.next()?,
                f.next()?,
                f.next().unwrap_or(""),
            );
            let status_line = lines.find(|l| !l.trim().is_empty())?;
            let mut s = status_line.split('\t');
            let code = s.next()?;
            let (status, old_path, path) = match code.chars().next()? {
                'A' => (ChangeStatus::Added, None, s.next()?),
                'D' => (ChangeStatus::Deleted, None, s.next()?),
                'R' => (ChangeStatus::Renamed, Some(s.next()?.to_owned()), s.next()?),
                'C' => (ChangeStatus::Copied, Some(s.next()?.to_owned()), s.next()?),
                _ => (ChangeStatus::Modified, None, s.next()?),
            };
            Some(FileHistoryEntry {
                oid: oid.to_owned(),
                summary: summary.to_owned(),
                author_name: name.to_owned(),
                author_email: email.to_owned(),
                time: time.parse().unwrap_or(0),
                path: path.to_owned(),
                old_path,
                status,
            })
        })
        .collect()
}

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Blame {
    pub commits: Vec<BlameCommit>,
    pub lines: Vec<BlameLine>,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct BlameCommit {
    pub oid: String,
    pub author_name: String,
    #[specta(type = i32)]
    pub time: i64,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct BlameLine {
    /// Index into [`Blame::commits`].
    pub commit: u32,
    pub text: String,
}

pub(crate) fn blame(git: &Git, dir: &Path, rev: &str, path: &str) -> Result<Blame> {
    parse_oid(rev)?;
    let out = git.run(dir, ["blame", "--porcelain", rev, "--", path])?;
    Ok(parse_blame(&String::from_utf8_lossy(&out.stdout)))
}

fn parse_blame(text: &str) -> Blame {
    let mut commits: Vec<BlameCommit> = Vec::new();
    let mut index: HashMap<String, u32> = HashMap::new();
    let mut lines = Vec::new();
    let mut current: Option<u32> = None;
    for line in text.lines() {
        if let Some(content) = line.strip_prefix('\t') {
            if let Some(commit) = current {
                lines.push(BlameLine {
                    commit,
                    text: content.to_owned(),
                });
            }
            continue;
        }
        let (key, value) = line.split_once(' ').unwrap_or((line, ""));
        let is_header = key.len() >= 40 && key.bytes().all(|b| b.is_ascii_hexdigit());
        if is_header {
            let next = commits.len() as u32;
            let idx = *index.entry(key.to_owned()).or_insert_with(|| {
                commits.push(BlameCommit {
                    oid: key.to_owned(),
                    author_name: String::new(),
                    time: 0,
                    summary: String::new(),
                });
                next
            });
            current = Some(idx);
            continue;
        }
        let Some(c) = current.and_then(|i| commits.get_mut(i as usize)) else {
            continue;
        };
        match key {
            "author" => c.author_name = value.to_owned(),
            "author-time" => c.time = value.parse().unwrap_or(0),
            "summary" => c.summary = value.to_owned(),
            _ => {}
        }
    }
    Blame { commits, lines }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_history_with_rename() {
        let text = "\x1eaaa\x1fAnn\x1fann@x\x1f100\x1fMove it\n\nR092\told.rs\tnew.rs\n\x1ebbb\x1fBo\x1fbo@x\x1f50\x1fAdd\n\nA\told.rs\n";
        let h = parse_file_history(text);
        assert_eq!(h.len(), 2);
        assert_eq!(h[0].path, "new.rs");
        assert_eq!(h[0].old_path.as_deref(), Some("old.rs"));
        assert_eq!(h[0].status, ChangeStatus::Renamed);
        assert_eq!(h[1].status, ChangeStatus::Added);
    }

    #[test]
    fn parses_porcelain_blame() {
        let a = "a".repeat(40);
        let b = "b".repeat(40);
        let text = format!(
            "{a} 1 1 2\nauthor Ann\nauthor-time 10\nsummary First\nfilename f\n\tline one\n{a} 2 2\n\tline two\n{b} 3 3 1\nauthor Bo\nauthor-time 20\nsummary Second\nfilename f\n\tline three\n"
        );
        let blame = parse_blame(&text);
        assert_eq!(blame.commits.len(), 2);
        assert_eq!(blame.commits[1].author_name, "Bo");
        let idx: Vec<u32> = blame.lines.iter().map(|l| l.commit).collect();
        assert_eq!(idx, [0, 0, 1]);
        assert_eq!(blame.lines[2].text, "line three");
    }
}
