use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::cli::Git;
use crate::error::Result;

#[derive(Debug, Clone, Default, Serialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkingStatus {
    /// Checked-out branch; `None` when detached.
    pub branch: Option<String>,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    /// Changes in the index relative to HEAD.
    pub staged: Vec<StatusFile>,
    /// Changes in the working tree relative to the index, plus untracked files.
    pub unstaged: Vec<StatusFile>,
    /// Paths with unresolved merge conflicts.
    pub conflicted: Vec<StatusFile>,
    /// Submodules with uncommitted changes inside them, which this repository
    /// cannot stage.
    pub dirty_submodules: Vec<String>,
}

impl WorkingStatus {
    pub fn is_clean(&self) -> bool {
        self.staged.is_empty() && self.unstaged.is_empty() && self.conflicted.is_empty()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StatusFile {
    pub path: String,
    /// Source path of a rename or copy.
    pub old_path: Option<String>,
    pub status: FileStatus,
    pub submodule: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum FileStatus {
    Added,
    Modified,
    Deleted,
    Renamed,
    Copied,
    TypeChanged,
    Untracked,
    Conflicted,
}

fn file_status(code: u8) -> Option<FileStatus> {
    Some(match code {
        b'A' => FileStatus::Added,
        b'M' => FileStatus::Modified,
        b'D' => FileStatus::Deleted,
        b'R' => FileStatus::Renamed,
        b'C' => FileStatus::Copied,
        b'T' => FileStatus::TypeChanged,
        _ => return None,
    })
}

pub(crate) fn status(git: &Git, dir: &Path) -> Result<WorkingStatus> {
    // Background refreshes must not take index.lock away from the user's own git.
    let out = git.run(
        dir,
        [
            "--no-optional-locks",
            "-c",
            "core.quotePath=false",
            "status",
            "--porcelain=v2",
            "-z",
            "--branch",
            "--untracked-files=all",
        ],
    )?;
    Ok(parse_status(&String::from_utf8_lossy(&out.stdout)))
}

/// Parses `git status --porcelain=v2 -z --branch` output.
fn parse_status(text: &str) -> WorkingStatus {
    let mut st = WorkingStatus::default();
    let mut records = text.split('\0').filter(|r| !r.is_empty());
    while let Some(rec) = records.next() {
        let fields: Vec<&str> = rec.splitn(2, ' ').collect();
        let (kind, rest) = (fields[0], fields.get(1).copied().unwrap_or(""));
        match kind {
            "#" => {
                let (key, value) = rest.split_once(' ').unwrap_or((rest, ""));
                match key {
                    "branch.head" if value != "(detached)" => st.branch = Some(value.to_owned()),
                    "branch.upstream" => st.upstream = Some(value.to_owned()),
                    "branch.ab" => {
                        for part in value.split(' ') {
                            if let Some(n) = part.strip_prefix('+') {
                                st.ahead = n.parse().unwrap_or(0);
                            } else if let Some(n) = part.strip_prefix('-') {
                                st.behind = n.parse().unwrap_or(0);
                            }
                        }
                    }
                    _ => {}
                }
            }
            // 1 XY sub mH mI mW hH hI path
            "1" => {
                let f: Vec<&str> = rest.splitn(8, ' ').collect();
                if let [xy, sub, .., path] = f.as_slice() {
                    push_changes(&mut st, xy.as_bytes(), sub, path, None);
                }
            }
            // 2 XY sub mH mI mW hH hI Xscore path NUL origPath
            "2" => {
                let f: Vec<&str> = rest.splitn(9, ' ').collect();
                let orig = records.next();
                if let [xy, sub, .., path] = f.as_slice() {
                    push_changes(&mut st, xy.as_bytes(), sub, path, orig);
                }
            }
            // u XY sub m1 m2 m3 mW h1 h2 h3 path
            "u" => {
                let f: Vec<&str> = rest.splitn(10, ' ').collect();
                if let [_, sub, .., path] = f.as_slice()
                    && f.len() == 10
                {
                    st.conflicted.push(StatusFile {
                        path: (*path).to_owned(),
                        old_path: None,
                        status: FileStatus::Conflicted,
                        submodule: sub.starts_with('S'),
                    });
                }
            }
            "?" => st.unstaged.push(StatusFile {
                path: rest.to_owned(),
                old_path: None,
                status: FileStatus::Untracked,
                submodule: false,
            }),
            _ => {}
        }
    }
    st
}

/// `sub` is `N...`, or `S<c><m><u>` for a submodule with another commit
/// checked out, modified files or untracked files.
fn push_changes(st: &mut WorkingStatus, xy: &[u8], sub: &str, path: &str, orig: Option<&str>) {
    let submodule = sub.starts_with('S');
    if submodule && (sub.contains('M') || sub.contains('U')) {
        st.dirty_submodules.push(path.to_owned());
    }
    if let Some(status) = xy.first().copied().and_then(file_status) {
        st.staged.push(StatusFile {
            path: path.to_owned(),
            old_path: orig.map(str::to_owned),
            status,
            submodule,
        });
    }
    if let Some(status) = xy.get(1).copied().and_then(file_status)
        && !(submodule && status == FileStatus::Modified && !sub.contains('C'))
    {
        st.unstaged.push(StatusFile {
            path: path.to_owned(),
            old_path: None,
            status,
            submodule,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_porcelain_v2() {
        let text = [
            "# branch.oid 1234",
            "# branch.head main",
            "# branch.upstream origin/main",
            "# branch.ab +2 -1",
            "1 M. N... 100644 100644 100644 aaa bbb staged.txt",
            "1 .M N... 100644 100644 100644 aaa bbb dir/with space.txt",
            "1 MD N... 100644 100644 000000 aaa bbb both.txt",
            "2 R. N... 100644 100644 100644 aaa bbb R100 new name.txt",
            "old name.txt",
            "u UU N... 100644 100644 100644 100644 a b c conflict.txt",
            "? untracked.txt",
            "",
        ]
        .join("\0");
        let st = parse_status(&text);
        assert_eq!(st.branch.as_deref(), Some("main"));
        assert_eq!(st.upstream.as_deref(), Some("origin/main"));
        assert_eq!((st.ahead, st.behind), (2, 1));
        let paths = |v: &[StatusFile]| v.iter().map(|f| f.path.clone()).collect::<Vec<_>>();
        assert_eq!(
            paths(&st.staged),
            ["staged.txt", "both.txt", "new name.txt"]
        );
        assert_eq!(st.staged[2].old_path.as_deref(), Some("old name.txt"));
        assert_eq!(st.staged[2].status, FileStatus::Renamed);
        assert_eq!(
            paths(&st.unstaged),
            ["dir/with space.txt", "both.txt", "untracked.txt"]
        );
        assert_eq!(st.unstaged[1].status, FileStatus::Deleted);
        assert_eq!(paths(&st.conflicted), ["conflict.txt"]);
    }

    #[test]
    fn separates_moved_and_dirty_submodules() {
        let st = parse_status(
            &[
                "1 .M SC.. 160000 160000 160000 aaa bbb moved",
                "1 .M S.MU 160000 160000 160000 aaa bbb dirty",
                "1 AM SCM. 000000 160000 160000 aaa bbb both",
            ]
            .join("\0"),
        );
        let paths = |v: &[StatusFile]| v.iter().map(|f| f.path.clone()).collect::<Vec<_>>();
        assert_eq!(paths(&st.unstaged), ["moved", "both"]);
        assert_eq!(paths(&st.staged), ["both"]);
        assert!(st.unstaged.iter().all(|f| f.submodule));
        assert_eq!(st.dirty_submodules, ["dirty", "both"]);
    }

    #[test]
    fn detached_head_has_no_branch() {
        let st = parse_status("# branch.oid abc\0# branch.head (detached)\0");
        assert_eq!(st.branch, None);
        assert!(st.is_clean());
    }
}
