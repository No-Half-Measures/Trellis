//! Reading and resolving conflicted files: the three index stages, a
//! line-level merge split into common text and conflicts, and resolutions.

use std::ffi::OsString;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::cli::Git;
use crate::error::{Error, Result};
use crate::lfs::Pointer;
use crate::worktree::safe_join;

const OURS: &str = "current";
const BASE: &str = "base";
const THEIRS: &str = "incoming";

/// A conflicted file. "Ours" is HEAD (during a rebase, the commits already
/// replayed); "theirs" is the commit being merged, picked or replayed.
#[derive(Debug, Clone, Serialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ConflictFile {
    pub path: String,
    pub has_base: bool,
    pub has_ours: bool,
    pub has_theirs: bool,
    /// The line-level merge, or `None` when a side deleted the file or it is
    /// not UTF-8 text (or is in LFS); then only a whole-file choice is possible.
    pub chunks: Option<Vec<MergeChunk>>,
}

#[derive(Debug, Clone, Serialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum MergeChunk {
    /// Text both sides agree on, including changes merged cleanly.
    Common { text: String },
    Conflict {
        ours: String,
        base: String,
        theirs: String,
    },
}

#[derive(Debug, Clone, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Resolution {
    /// Write `text` as the file's content.
    Text {
        text: String,
    },
    /// Take one side's whole file (deleting it if that side deleted it).
    Ours,
    Theirs,
    Delete,
}

enum Stage {
    Blob(Vec<u8>),
    /// A submodule at this commit, which is in another repository.
    Submodule(String),
}

impl Stage {
    /// `None` if merging it by line makes no sense.
    fn text(&self) -> Option<&str> {
        match self {
            Stage::Blob(blob) if !blob.contains(&0) && Pointer::parse(blob).is_none() => {
                std::str::from_utf8(blob).ok()
            }
            _ => None,
        }
    }
}

/// `path` at stages 1–3 (base, ours, theirs), by stage.
fn stages(git: &Git, dir: &Path, path: &str) -> Result<[Option<Stage>; 3]> {
    let out = git.run(
        dir,
        [
            "--literal-pathspecs",
            "ls-files",
            "--unmerged",
            "-z",
            "--",
            path,
        ],
    )?;
    let mut stages: [Option<Stage>; 3] = Default::default();
    let mut found = false;
    for entry in out.stdout.split(|&b| b == 0).filter(|e| !e.is_empty()) {
        // `<mode> <oid> <stage>\t<path>`
        let entry = String::from_utf8_lossy(entry);
        let Some((meta, entry_path)) = entry.split_once('\t') else {
            continue;
        };
        let mut fields = meta.split(' ');
        let (Some(mode), Some(oid), Some(stage)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        if entry_path != path {
            continue;
        }
        let Some(slot) = stage.parse::<usize>().ok().and_then(|s| s.checked_sub(1)) else {
            continue;
        };
        if slot < 3 {
            stages[slot] = Some(if mode == "160000" {
                Stage::Submodule(oid.to_owned())
            } else {
                Stage::Blob(git.run(dir, ["cat-file", "blob", oid])?.stdout)
            });
            found = true;
        }
    }
    if !found {
        // Resolved (or never conflicted) since the UI last looked.
        return Err(Error::Stale);
    }
    Ok(stages)
}

pub(crate) fn conflict_file(git: &Git, dir: &Path, path: &str) -> Result<ConflictFile> {
    let [base, ours, theirs] = stages(git, dir, path)?;
    let chunks = match (&ours, &theirs) {
        (Some(o), Some(t)) => {
            let b = base.as_ref().map_or(Some(""), Stage::text);
            match (o.text(), b, t.text()) {
                (Some(o), Some(b), Some(t)) => Some(merge(git, dir, o, b, t)?),
                _ => None,
            }
        }
        _ => None,
    };
    Ok(ConflictFile {
        path: path.to_owned(),
        has_base: base.is_some(),
        has_ours: ours.is_some(),
        has_theirs: theirs.is_some(),
        chunks,
    })
}

/// Runs `git merge-file --diff3` on the three versions and splits the result.
fn merge(git: &Git, dir: &Path, ours: &str, base: &str, theirs: &str) -> Result<Vec<MergeChunk>> {
    let tmp = tempfile::tempdir()?;
    let mut files = Vec::new();
    for (name, content) in [(OURS, ours), (BASE, base), (THEIRS, theirs)] {
        let file = tmp.path().join(name);
        std::fs::write(&file, content)?;
        files.push(file.into_os_string());
    }
    let mut args: Vec<OsString> = ["merge-file", "-p", "--diff3"]
        .into_iter()
        .map(OsString::from)
        .collect();
    for label in [OURS, BASE, THEIRS] {
        args.extend(["-L".into(), label.into()]);
    }
    args.extend(files);
    let out = git.output(dir, &args, None)?;
    // The exit code is the number of conflicts; errors are negative.
    if !out.status.code().is_some_and(|c| (0..128).contains(&c)) {
        return Err(Error::Gix(format!(
            "git merge-file failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(parse_merge(&String::from_utf8_lossy(&out.stdout)))
}

fn parse_merge(merged: &str) -> Vec<MergeChunk> {
    #[derive(PartialEq)]
    enum Part {
        Common,
        Ours,
        Base,
        Theirs,
    }
    let marker = |line: &str, sign: char, label: &str| {
        let line = line.trim_end_matches(['\r', '\n']);
        line.len() == 8 + label.len()
            && line[..7].chars().all(|c| c == sign)
            && line[7..].strip_prefix(' ') == Some(label)
    };
    let separator = |line: &str| line.trim_end_matches(['\r', '\n']) == "=======";

    let mut chunks = Vec::new();
    let (mut common, mut ours, mut base, mut theirs) =
        (String::new(), String::new(), String::new(), String::new());
    let mut part = Part::Common;
    for line in merged.split_inclusive('\n') {
        match part {
            Part::Common if marker(line, '<', OURS) => {
                if !common.is_empty() {
                    chunks.push(MergeChunk::Common {
                        text: std::mem::take(&mut common),
                    });
                }
                part = Part::Ours;
            }
            Part::Ours if marker(line, '|', BASE) => part = Part::Base,
            Part::Ours | Part::Base if separator(line) => part = Part::Theirs,
            Part::Theirs if marker(line, '>', THEIRS) => {
                chunks.push(MergeChunk::Conflict {
                    ours: std::mem::take(&mut ours),
                    base: std::mem::take(&mut base),
                    theirs: std::mem::take(&mut theirs),
                });
                part = Part::Common;
            }
            Part::Common => common.push_str(line),
            Part::Ours => ours.push_str(line),
            Part::Base => base.push_str(line),
            Part::Theirs => theirs.push_str(line),
        }
    }
    if !common.is_empty() {
        chunks.push(MergeChunk::Common { text: common });
    }
    chunks
}

/// Resolves `path` as chosen and stages the result.
pub(crate) fn resolve(git: &Git, dir: &Path, path: &str, resolution: &Resolution) -> Result<()> {
    let [_, ours, theirs] = stages(git, dir, path)?;
    let side = match resolution {
        Resolution::Text { text } => {
            std::fs::write(safe_join(dir, path)?, text)?;
            None
        }
        Resolution::Ours => Some(("--ours", ours.is_some())),
        Resolution::Theirs => Some(("--theirs", theirs.is_some())),
        Resolution::Delete => Some(("", false)),
    };
    let lp = "--literal-pathspecs";
    let chosen = match resolution {
        Resolution::Ours => &ours,
        Resolution::Theirs => &theirs,
        _ => &None,
    };
    if let Some(Stage::Submodule(oid)) = chosen {
        let entry = format!("160000,{oid},{path}");
        git.run(dir, ["update-index", "--cacheinfo", &entry])?;
        return Ok(());
    }
    match side {
        Some((_, false)) => {
            git.run(dir, [lp, "rm", "--quiet", "--", path])?;
            return Ok(());
        }
        Some((flag, true)) => {
            git.run(dir, [lp, "checkout", flag, "--", path])?;
        }
        None => {}
    }
    git.run(dir, [lp, "add", "--", path])?;
    Ok(())
}

/// Opens `path` in the user's configured merge tool and waits for it.
pub(crate) fn merge_tool(git: &Git, dir: &Path, path: &str) -> Result<()> {
    stages(git, dir, path)?;
    let tool = git
        .run(dir, ["config", "--get", "merge.tool"])
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_default();
    if tool.is_empty() {
        return Err(Error::Gix(
            "No merge tool is configured. Set one with \
             `git config --global merge.tool <tool>`, e.g. vscode or kdiff3."
                .into(),
        ));
    }
    git.run(
        dir,
        [
            "--literal-pathspecs",
            "-c",
            "mergetool.keepBackup=false",
            "mergetool",
            "--no-prompt",
            "--",
            path,
        ],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_diff3_output() {
        let merged =
            "a\n<<<<<<< current\no1\no2\n||||||| base\nb\n=======\nt\n>>>>>>> incoming\nz\n";
        assert_eq!(
            parse_merge(merged),
            [
                MergeChunk::Common { text: "a\n".into() },
                MergeChunk::Conflict {
                    ours: "o1\no2\n".into(),
                    base: "b\n".into(),
                    theirs: "t\n".into(),
                },
                MergeChunk::Common { text: "z\n".into() },
            ]
        );
    }

    #[test]
    fn marker_lookalikes_stay_text() {
        let text = "<<<<<<< other\n=======\n>>>>>>> incoming\n";
        assert_eq!(
            parse_merge(text),
            [MergeChunk::Common { text: text.into() }]
        );
    }
}
