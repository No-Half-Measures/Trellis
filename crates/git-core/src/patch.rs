//! Working-tree diffs from `git diff`, and patches built from a selection of
//! their lines for partial staging, unstaging and discarding.
//!
//! The UI only ever sends hunk/line indices plus the id of the diff it saw.
//! Patches are rebuilt here from git's raw output, so file bytes (encodings,
//! CRLF, trailing whitespace) never round-trip through the frontend.

use std::ffi::OsString;
use std::hash::{Hash, Hasher};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::cli::{Git, command_error};
use crate::error::{Error, Result};
use crate::lfs::Pointer;

/// Diffs with more lines than this are sent without hunks.
const MAX_DIFF_LINES: usize = 20_000;

/// Which side of the index a diff compares.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum DiffSide {
    /// Working tree vs. index (`git diff`).
    Unstaged,
    /// Index vs. HEAD (`git diff --cached`).
    Staged,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct WorkingDiff {
    /// Identifies this exact diff; line operations are refused if it changed.
    pub diff_id: String,
    pub binary: bool,
    /// Set when the diff is too large to show line by line.
    pub too_large: bool,
    /// The file is untracked (shown as all-added).
    pub untracked: bool,
    /// Set for a submodule, which is staged as a whole.
    pub submodule: Option<SubmoduleChange>,
    /// Set for an LFS file, which is staged as a whole because git only has
    /// its pointer.
    pub lfs: Option<LfsChange>,
    pub hunks: Vec<Hunk>,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct WorkingTexts {
    pub old: String,
    pub new: String,
}

/// Sizes of an LFS file's contents; `None` where it is not in LFS.
#[derive(Debug, Clone, Serialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LfsChange {
    #[specta(type = Option<i32>)]
    pub old_size: Option<u64>,
    #[specta(type = Option<i32>)]
    pub new_size: Option<u64>,
}

/// The commits a submodule moved between; `None` where it does not exist.
#[derive(Debug, Clone, Serialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SubmoduleChange {
    pub old: Option<String>,
    pub new: Option<String>,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Hunk {
    /// The `@@ … @@` line.
    pub header: String,
    pub lines: Vec<DiffLine>,
}

#[derive(Debug, Clone, Copy, Serialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum LineKind {
    Context,
    Added,
    Removed,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DiffLine {
    pub kind: LineKind,
    pub old_line: Option<u32>,
    pub new_line: Option<u32>,
    pub text: String,
    /// The line has no trailing newline (`\ No newline at end of file`).
    pub no_newline: bool,
}

/// Lines chosen in one hunk. `lines: None` selects the whole hunk.
#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct HunkSelection {
    pub hunk: u32,
    pub lines: Option<Vec<u32>>,
}

/// What to do with the selected lines.
#[derive(Debug, Clone, Copy, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum LineAction {
    /// Unstaged → index.
    Stage,
    /// Index → back to unstaged.
    Unstage,
    /// Remove unstaged changes from the working tree.
    Discard,
}

/// `git diff` output split into the file header and hunks of raw lines.
#[derive(Debug)]
struct RawDiff {
    header: Vec<Vec<u8>>,
    hunks: Vec<RawHunk>,
    binary: bool,
}

#[derive(Debug)]
struct RawHunk {
    old_start: u32,
    new_start: u32,
    /// Text after the second `@@` (function context), including the newline.
    section: Vec<u8>,
    /// Lines with their prefix (` `, `+`, `-`, `\`) and line ending.
    lines: Vec<Vec<u8>>,
}

fn diff_args(side: DiffSide, path: &str, old_path: Option<&str>, context: usize) -> Vec<OsString> {
    let mut args: Vec<OsString> = [
        "-c",
        "core.quotePath=false",
        "diff",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--src-prefix=a/",
        "--dst-prefix=b/",
        &format!("-U{context}"),
        "--submodule=short",
        "--ignore-submodules=dirty",
    ]
    .map(OsString::from)
    .to_vec();
    if side == DiffSide::Staged {
        args.push("--cached".into());
        args.push("-M".into());
    }
    args.push("--".into());
    if let Some(old) = old_path {
        args.push(old.into());
    }
    args.push(path.into());
    args
}

/// Raw `git diff` bytes for one file, with `untracked` set when the file is
/// not in the index (shown as an addition via `--no-index`).
fn raw_diff(
    git: &Git,
    dir: &Path,
    side: DiffSide,
    path: &str,
    old_path: Option<&str>,
    context: usize,
) -> Result<(Vec<u8>, bool)> {
    let out = git.run(dir, diff_args(side, path, old_path, context))?;
    if !out.stdout.is_empty() || side == DiffSide::Staged {
        return Ok((out.stdout, false));
    }
    let tracked = git
        .run(dir, ["ls-files", "--error-unmatch", "--", path])
        .is_ok();
    if tracked {
        return Ok((Vec::new(), false));
    }
    // `--no-index` exits 1 when the files differ, so check the status by hand.
    let args: Vec<OsString> = [
        "-c",
        "core.quotePath=false",
        "diff",
        "--no-index",
        "--no-color",
        "--no-ext-diff",
        "--src-prefix=a/",
        "--dst-prefix=b/",
        "--",
        "/dev/null",
        path,
    ]
    .map(OsString::from)
    .to_vec();
    let out = git.output(dir, &args, None)?;
    if out.status.code() != Some(1) && !out.status.success() {
        return Err(command_error(&args, &out));
    }
    Ok((out.stdout, true))
}

fn diff_id(raw: &[u8]) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    raw.hash(&mut h);
    format!("{:016x}", h.finish())
}

pub(crate) fn working_diff(
    git: &Git,
    dir: &Path,
    side: DiffSide,
    path: &str,
    old_path: Option<&str>,
) -> Result<WorkingDiff> {
    let (raw, untracked) = raw_diff(git, dir, side, path, old_path, 3)?;
    let parsed = parse(&raw);
    let line_count: usize = parsed.hunks.iter().map(|h| h.lines.len()).sum();
    let too_large = line_count > MAX_DIFF_LINES;
    let submodule = submodule_change(&parsed);
    let lfs = lfs_change(&parsed);
    Ok(WorkingDiff {
        diff_id: diff_id(&raw),
        binary: parsed.binary,
        too_large,
        untracked,
        hunks: if too_large || submodule.is_some() || lfs.is_some() {
            Vec::new()
        } else {
            display_hunks(&parsed)
        },
        submodule,
        lfs,
    })
}

pub(crate) fn working_texts(
    git: &Git,
    dir: &Path,
    side: DiffSide,
    path: &str,
    old_path: Option<&str>,
) -> Result<Option<WorkingTexts>> {
    const MAX_BYTES: usize = 512 * 1024;
    let (raw, _) = raw_diff(git, dir, side, path, old_path, 1_000_000)?;
    if raw.len() > MAX_BYTES {
        return Ok(None);
    }
    let diff = parse(&raw);
    if diff.binary
        || diff.hunks.is_empty()
        || submodule_change(&diff).is_some()
        || lfs_change(&diff).is_some()
    {
        return Ok(None);
    }
    let text = |sign| {
        diff.hunks
            .iter()
            .flat_map(|h| &h.lines)
            .filter(|line| line[0] == b' ' || line[0] == sign)
            .map(|line| display_text(line))
            .collect::<Vec<_>>()
            .join("\n")
    };
    Ok(Some(WorkingTexts {
        old: text(b'-'),
        new: text(b'+'),
    }))
}

/// Recognizes a diff whose only content is `Subproject commit` lines of a
/// submodule (mode 160000).
fn submodule_change(diff: &RawDiff) -> Option<SubmoduleChange> {
    let is_link = diff.header.iter().any(|l| {
        let l = l.trim_ascii_end();
        (l.starts_with(b"index ") || l.starts_with(b"new file") || l.starts_with(b"deleted file"))
            && l.ends_with(b" 160000")
    });
    let [hunk] = diff.hunks.as_slice() else {
        return None;
    };
    let commit = |sign: &str| {
        hunk.lines.iter().find_map(|l| {
            let line = std::str::from_utf8(l).ok()?;
            let oid = line
                .strip_prefix(sign)?
                .strip_prefix("Subproject commit ")?;
            Some(oid.trim_end().to_owned())
        })
    };
    is_link.then(|| SubmoduleChange {
        old: commit("-"),
        new: commit("+"),
    })
}

/// Recognizes a diff where either side is an LFS pointer. Pointers are so
/// short that the hunk has all of them.
fn lfs_change(diff: &RawDiff) -> Option<LfsChange> {
    let [hunk] = diff.hunks.as_slice() else {
        return None;
    };
    let size = |sign: u8| {
        let side: Vec<u8> = hunk
            .lines
            .iter()
            .filter(|l| l[0] == b' ' || l[0] == sign)
            .flat_map(|l| l[1..].iter().copied())
            .collect();
        Pointer::parse(&side).map(|p| p.size)
    };
    let change = LfsChange {
        old_size: size(b'-'),
        new_size: size(b'+'),
    };
    (change.old_size.is_some() || change.new_size.is_some()).then_some(change)
}

/// Splits on `\n`, keeping it, so CRLF and missing final newlines survive.
fn split_lines(raw: &[u8]) -> Vec<&[u8]> {
    raw.split_inclusive(|&b| b == b'\n').collect()
}

fn parse(raw: &[u8]) -> RawDiff {
    let mut diff = RawDiff {
        header: Vec::new(),
        hunks: Vec::new(),
        binary: false,
    };
    for line in split_lines(raw) {
        if line.starts_with(b"@@ ")
            && let Some(h) = parse_hunk_header(line)
        {
            diff.hunks.push(h);
            continue;
        }
        match diff.hunks.last_mut() {
            Some(h) if matches!(line.first(), Some(b' ' | b'+' | b'-' | b'\\')) => {
                h.lines.push(line.to_vec());
            }
            _ => {
                if line.starts_with(b"Binary files ") || line.starts_with(b"GIT binary patch") {
                    diff.binary = true;
                }
                diff.header.push(line.to_vec());
            }
        }
    }
    diff
}

/// Parses `@@ -12,3 +12,4 @@ fn x()`.
fn parse_hunk_header(line: &[u8]) -> Option<RawHunk> {
    let text = std::str::from_utf8(line).ok()?;
    let rest = text.strip_prefix("@@ -")?;
    let (ranges, section) = rest.split_once(" @@")?;
    let (old, new) = ranges.split_once(" +")?;
    let start = |r: &str| r.split(',').next()?.parse::<u32>().ok();
    Some(RawHunk {
        old_start: start(old)?,
        new_start: start(new)?,
        section: section.as_bytes().to_vec(),
        lines: Vec::new(),
    })
}

fn display_text(raw: &[u8]) -> String {
    String::from_utf8_lossy(&raw[1..])
        .trim_end_matches(['\n', '\r'])
        .to_owned()
}

fn display_hunks(diff: &RawDiff) -> Vec<Hunk> {
    diff.hunks
        .iter()
        .map(|h| {
            let (mut old, mut new) = (h.old_start, h.new_start);
            let mut lines: Vec<DiffLine> = Vec::with_capacity(h.lines.len());
            for raw in &h.lines {
                let text = display_text(raw);
                let kind = match raw[0] {
                    b'+' => LineKind::Added,
                    b'-' => LineKind::Removed,
                    b'\\' => {
                        if let Some(prev) = lines.last_mut() {
                            prev.no_newline = true;
                        }
                        continue;
                    }
                    _ => LineKind::Context,
                };
                let (o, n) = match kind {
                    LineKind::Context => (Some(old), Some(new)),
                    LineKind::Removed => (Some(old), None),
                    LineKind::Added => (None, Some(new)),
                };
                if o.is_some() {
                    old += 1;
                }
                if n.is_some() {
                    new += 1;
                }
                lines.push(DiffLine {
                    kind,
                    old_line: o,
                    new_line: n,
                    text,
                    no_newline: false,
                });
            }
            let header = format!(
                "@@ -{} +{} @@{}",
                h.old_start,
                h.new_start,
                String::from_utf8_lossy(&h.section).trim_end()
            );
            Hunk { header, lines }
        })
        .collect()
}

/// Maps display line indices (which skip `\ No newline` markers) to raw ones.
fn raw_index(h: &RawHunk, display: u32) -> Option<usize> {
    h.lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l[0] != b'\\')
        .nth(display as usize)
        .map(|(i, _)| i)
}

/// Builds a patch containing only the selected changes.
///
/// For forward application (staging), unselected removals become context and
/// unselected additions are dropped. For reverse application (unstaging,
/// discarding) git undoes `+` lines and restores `-` lines, so unselected
/// additions become context and unselected removals are dropped.
fn build_patch(diff: &RawDiff, selection: &[HunkSelection], reverse: bool) -> Result<Vec<u8>> {
    let mut out: Vec<u8> = diff.header.concat();
    let mut any_change = false;
    for sel in selection {
        let h = diff
            .hunks
            .get(sel.hunk as usize)
            .ok_or_else(|| Error::Gix(format!("no hunk {}", sel.hunk)))?;
        let chosen: Option<Vec<usize>> = match &sel.lines {
            None => None,
            Some(lines) => Some(
                lines
                    .iter()
                    .map(|&l| raw_index(h, l).ok_or_else(|| Error::Gix(format!("no line {l}"))))
                    .collect::<Result<_>>()?,
            ),
        };
        let is_chosen = |i: usize| chosen.as_ref().is_none_or(|c| c.contains(&i));

        let mut body: Vec<u8> = Vec::new();
        let (mut old_count, mut new_count) = (0u32, 0u32);
        let mut prev_kept = false;
        for (i, line) in h.lines.iter().enumerate() {
            let (prefix, rest) = (line[0], &line[1..]);
            let emitted = match prefix {
                b' ' => Some(b' '),
                b'\\' => {
                    if prev_kept {
                        body.extend_from_slice(line);
                    }
                    continue;
                }
                b'+' | b'-' if is_chosen(i) => {
                    any_change = true;
                    Some(prefix)
                }
                // Unselected change: becomes context on the side the patch applies to.
                b'+' if reverse => Some(b' '),
                b'-' if !reverse => Some(b' '),
                _ => None,
            };
            prev_kept = emitted.is_some();
            if let Some(p) = emitted {
                body.push(p);
                body.extend_from_slice(rest);
                if p != b'+' {
                    old_count += 1;
                }
                if p != b'-' {
                    new_count += 1;
                }
            }
        }
        out.extend_from_slice(
            format!(
                "@@ -{},{} +{},{} @@",
                h.old_start, old_count, h.new_start, new_count
            )
            .as_bytes(),
        );
        out.extend_from_slice(&h.section);
        out.extend_from_slice(&body);
    }
    if !any_change {
        return Err(Error::Gix("no changed lines selected".into()));
    }
    Ok(out)
}

/// Applies `action` to the selected lines of `path`'s diff, which must still
/// match `diff_id`.
pub(crate) fn apply_lines(
    git: &Git,
    dir: &Path,
    path: &str,
    old_path: Option<&str>,
    action: LineAction,
    selection: &[HunkSelection],
    expected_id: &str,
) -> Result<()> {
    let side = match action {
        LineAction::Stage | LineAction::Discard => DiffSide::Unstaged,
        LineAction::Unstage => DiffSide::Staged,
    };
    let (raw, untracked) = raw_diff(git, dir, side, path, old_path, 3)?;
    if diff_id(&raw) != expected_id {
        return Err(Error::Stale);
    }
    if untracked && action == LineAction::Discard {
        return Err(Error::Gix(
            "discard whole untracked files instead of lines".into(),
        ));
    }
    let reverse = action != LineAction::Stage;
    let patch = build_patch(&parse(&raw), selection, reverse)?;
    let mut args = vec!["apply", "--recount", "--whitespace=nowarn"];
    if action != LineAction::Discard {
        args.push("--cached");
    }
    if reverse {
        args.push("--reverse");
    }
    args.push("-");
    git.run_input(dir, args, Some(&patch))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIFF: &[u8] = b"diff --git a/f.txt b/f.txt\nindex 111..222 100644\n--- a/f.txt\n+++ b/f.txt\n@@ -1,4 +1,4 @@ ctx\n one\n-two\n+TWO\n three\n-four\n+FOUR\n";

    #[test]
    fn parses_hunks_with_line_numbers() {
        let d = parse(DIFF);
        assert_eq!(d.hunks.len(), 1);
        let shown = display_hunks(&d);
        let h = &shown[0];
        assert_eq!(h.header, "@@ -1 +1 @@ ctx");
        let kinds: Vec<_> = h.lines.iter().map(|l| l.kind).collect();
        use LineKind::*;
        assert_eq!(kinds, [Context, Removed, Added, Context, Removed, Added]);
        assert_eq!(h.lines[2].new_line, Some(2));
        assert_eq!(h.lines[4].old_line, Some(4));
    }

    #[test]
    fn forward_patch_keeps_only_selected_lines() {
        let d = parse(DIFF);
        // Select the "-two" / "+TWO" pair only.
        let sel = [HunkSelection {
            hunk: 0,
            lines: Some(vec![1, 2]),
        }];
        let patch = String::from_utf8(build_patch(&d, &sel, false).unwrap()).unwrap();
        assert!(patch.ends_with("@@ -1,4 +1,4 @@ ctx\n one\n-two\n+TWO\n three\n four\n"));
    }

    #[test]
    fn reverse_patch_keeps_unselected_additions_as_context() {
        let d = parse(DIFF);
        let sel = [HunkSelection {
            hunk: 0,
            lines: Some(vec![4, 5]),
        }];
        let patch = String::from_utf8(build_patch(&d, &sel, true).unwrap()).unwrap();
        assert!(patch.ends_with("@@ -1,4 +1,4 @@ ctx\n one\n TWO\n three\n-four\n+FOUR\n"));
    }

    #[test]
    fn keeps_crlf_and_no_newline_markers() {
        let raw = b"--- a/f\n+++ b/f\n@@ -1 +1 @@\n-old\r\n+new\n\\ No newline at end of file\n";
        let d = parse(raw);
        let shown = display_hunks(&d);
        assert_eq!(shown[0].lines.len(), 2);
        assert!(shown[0].lines[1].no_newline);
        assert_eq!(shown[0].lines[0].text, "old");
        let sel = [HunkSelection {
            hunk: 0,
            lines: None,
        }];
        let patch = build_patch(&d, &sel, false).unwrap();
        assert!(patch.ends_with(b"-old\r\n+new\n\\ No newline at end of file\n"));
    }

    #[test]
    fn rejects_empty_selection() {
        let d = parse(DIFF);
        let sel = [HunkSelection {
            hunk: 0,
            lines: Some(vec![0]),
        }];
        assert!(build_patch(&d, &sel, false).is_err());
    }
}
