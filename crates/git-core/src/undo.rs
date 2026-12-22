//! Undo and redo of local git actions through an operation log.
//!
//! Each recorded action stores the branches, tags and HEAD it changed and,
//! for actions that rewrite files, snapshots of the index and working tree.
//! Undo moves everything back only if it is still exactly as the action left
//! it, so nothing done since is overwritten. See docs/ARCHITECTURE.md.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::cli::Git;
use crate::error::{Error, Result};
use crate::sequence::OpKind;
use crate::worktree::safe_join;

const MAX_ENTRIES: usize = 100;
/// Refs that belong to the app rather than the user.
pub(crate) const REF_PREFIX: &str = "refs/trellis/";
const PIN_PREFIX: &str = "refs/trellis/undo/";

/// How undo moves HEAD's commit back when an action changed it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Move {
    /// Keep the index and files (undoing a commit leaves its changes staged).
    Soft,
    /// Reset the index, keep the files.
    Mixed,
    /// Like `reset --keep`: refuse rather than overwrite local changes.
    Keep,
}

/// What to capture around an action.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Scope {
    pub mov: Move,
    /// Snapshot the index and working tree (for actions that rewrite files).
    pub files: bool,
    /// Track stash entries pushed or dropped.
    pub stash: bool,
}

impl Scope {
    pub const REFS: Self = Self::moving(Move::Keep);

    pub const fn moving(mov: Move) -> Self {
        Self {
            mov,
            files: false,
            stash: false,
        }
    }

    pub const FILES: Self = Self {
        mov: Move::Soft,
        files: true,
        stash: false,
    };

    pub const STASH: Self = Self {
        mov: Move::Soft,
        files: true,
        stash: true,
    };
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Head {
    /// `name` is the full ref; `oid` is `None` on an unborn branch.
    Branch {
        name: String,
        oid: Option<String>,
    },
    Detached {
        oid: String,
    },
}

impl Head {
    fn oid(&self) -> Option<&str> {
        match self {
            Self::Branch { oid, .. } => oid.as_deref(),
            Self::Detached { oid } => Some(oid),
        }
    }

    fn branch(&self) -> Option<&str> {
        match self {
            Self::Branch { name, .. } => Some(name),
            Self::Detached { .. } => None,
        }
    }
}

/// Tree ids of the index and of every non-ignored file in the working tree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Files {
    index: String,
    worktree: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct StashEntry {
    oid: String,
    message: String,
}

/// Repository state around an action.
pub(crate) struct State {
    head: Head,
    refs: BTreeMap<String, String>,
    files: Option<Files>,
    stash: Option<Vec<StashEntry>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RefChange {
    name: String,
    before: Option<String>,
    after: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StashChange {
    entry: StashEntry,
    /// The action pushed this entry (otherwise it dropped it).
    pushed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    id: u64,
    label: String,
    /// Unix time in milliseconds.
    at: u64,
    #[serde(rename = "move")]
    mov: Move,
    head_before: Head,
    head_after: Head,
    refs: Vec<RefChange>,
    files_before: Option<Files>,
    files_after: Option<Files>,
    stash: Option<StashChange>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Log {
    undo: Vec<Record>,
    redo: Vec<Record>,
}

/// The actions undo and redo would reverse or repeat.
#[derive(Debug, Clone, Default, Serialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UndoState {
    pub undo: Option<UndoEntry>,
    pub redo: Option<UndoEntry>,
}

#[derive(Debug, Clone, Serialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UndoEntry {
    /// Increases with each recorded action (a decimal number).
    pub id: String,
    pub label: String,
}

impl From<&Record> for UndoEntry {
    fn from(r: &Record) -> Self {
        Self {
            id: r.id.to_string(),
            label: r.label.clone(),
        }
    }
}

/// Paths and handles the log works with.
pub(crate) struct Ctx<'a> {
    pub git: &'a Git,
    pub repo: &'a gix::Repository,
    pub dir: &'a Path,
    pub git_dir: &'a Path,
}

impl Ctx<'_> {
    fn run(&self, args: &[&str]) -> Result<String> {
        let out = self.git.run(self.dir, args)?;
        Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_owned())
    }

    fn trellis_dir(&self) -> Result<PathBuf> {
        let dir = self.git_dir.join("trellis");
        std::fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    pub fn capture(&self, scope: Scope) -> Result<State> {
        let oid = self.repo.head_id().ok().map(|id| id.to_string());
        let head = match self.repo.head_name().map_err(Error::gix)? {
            Some(name) => Head::Branch {
                name: name.as_bstr().to_string(),
                oid,
            },
            None => Head::Detached {
                oid: oid.ok_or_else(|| Error::Gix("HEAD is not readable".into()))?,
            },
        };
        let platform = self.repo.references().map_err(Error::gix)?;
        let mut refs = BTreeMap::new();
        let iters = [
            platform.local_branches().map_err(Error::gix)?,
            platform.tags().map_err(Error::gix)?,
        ];
        for iter in iters {
            for r in iter {
                let r = r.map_err(Error::gix)?;
                if let Some(id) = r.target().try_id() {
                    refs.insert(r.name().as_bstr().to_string(), id.to_string());
                }
            }
        }
        Ok(State {
            head,
            refs,
            files: scope.files.then(|| self.snapshot()).transpose()?,
            stash: scope.stash.then(|| self.stash_list()).transpose()?,
        })
    }

    /// Writes the index and working tree as trees, without touching either.
    fn snapshot(&self) -> Result<Files> {
        // Fails while files are conflicted; such actions are not recorded.
        let index = self.run(&["write-tree"])?;
        let tmp = self.trellis_dir()?.join("snapshot.index");
        match std::fs::copy(self.git_dir.join("index"), &tmp) {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let _ = std::fs::remove_file(&tmp);
            }
            Err(e) => return Err(e.into()),
        }
        let result = (|| {
            self.run_with_index(&tmp, &["add", "--all", "--", ":/"], None)?;
            self.run_with_index(&tmp, &["write-tree"], None)
        })();
        let _ = std::fs::remove_file(&tmp);
        Ok(Files {
            index,
            worktree: result?,
        })
    }

    fn run_with_index(&self, index: &Path, args: &[&str], input: Option<&[u8]>) -> Result<String> {
        let out = self.git.run_env(
            self.dir,
            args,
            &[("GIT_INDEX_FILE", index.as_os_str())],
            input,
        )?;
        Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_owned())
    }

    fn stash_list(&self) -> Result<Vec<StashEntry>> {
        let out = self.git.output(
            self.dir,
            &[
                "log",
                "--walk-reflogs",
                "--format=%H%x00%gs",
                "refs/stash",
                "--",
            ]
            .map(Into::into),
            None,
        )?;
        // No stash yet: git fails, and the list is empty.
        Ok(String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| l.split_once('\0'))
            .map(|(oid, message)| StashEntry {
                oid: oid.to_owned(),
                message: message.to_owned(),
            })
            .collect())
    }

    /// Records `label` if the action changed anything undo can restore.
    pub fn record(&self, label: String, mov: Move, before: State, after: State) -> Result<()> {
        let mut names: Vec<&String> = before.refs.keys().chain(after.refs.keys()).collect();
        names.sort();
        names.dedup();
        let refs: Vec<RefChange> = names
            .into_iter()
            .filter(|n| before.refs.get(*n) != after.refs.get(*n))
            .map(|n| RefChange {
                name: n.clone(),
                before: before.refs.get(n).cloned(),
                after: after.refs.get(n).cloned(),
            })
            .collect();
        let stash = match (&before.stash, &after.stash) {
            (Some(b), Some(a)) => {
                let pushed = a.iter().find(|e| !b.contains(e));
                let dropped = b.iter().find(|e| !a.contains(e));
                match (pushed, dropped) {
                    (Some(e), None) => Some(StashChange {
                        entry: e.clone(),
                        pushed: true,
                    }),
                    (None, Some(e)) => Some(StashChange {
                        entry: e.clone(),
                        pushed: false,
                    }),
                    _ => None,
                }
            }
            _ => None,
        };
        let files_changed = before.files != after.files;
        if refs.is_empty() && before.head == after.head && !files_changed && stash.is_none() {
            return Ok(());
        }
        let mut log = self.load();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        let last = log.undo.iter().chain(&log.redo).map(|r| r.id).max();
        let record = Record {
            id: last.map_or(now, |l| now.max(l + 1)),
            label,
            at: now,
            mov,
            head_before: before.head,
            head_after: after.head,
            refs,
            files_before: before.files.filter(|_| files_changed),
            files_after: after.files.filter(|_| files_changed),
            stash,
        };
        self.pin(&record)?;
        for old in std::mem::take(&mut log.redo) {
            self.unpin(&old);
        }
        log.undo.push(record);
        while log.undo.len() > MAX_ENTRIES {
            let old = log.undo.remove(0);
            self.unpin(&old);
        }
        self.save(&log)
    }

    pub fn state(&self) -> UndoState {
        let log = self.load();
        UndoState {
            undo: log.undo.last().map(Into::into),
            redo: log.redo.last().map(Into::into),
        }
    }

    /// Undoes (or with `redo`, repeats) the latest action; returns its label.
    pub fn step(&self, redo: bool) -> Result<String> {
        let mut log = self.load();
        let (from, to) = if redo {
            (&mut log.redo, &mut log.undo)
        } else {
            (&mut log.undo, &mut log.redo)
        };
        let Some(record) = from.pop() else {
            return Err(Error::Refused(format!(
                "There is nothing to {}.",
                if redo { "redo" } else { "undo" }
            )));
        };
        let verb = if redo { "redo" } else { "undo" };
        self.apply(&record, redo).map_err(|e| match e {
            Error::Refused(why) => Error::Refused(format!(
                "Can't {verb} \u{201c}{}\u{201d}: {why}",
                record.label
            )),
            other => other,
        })?;
        let label = record.label.clone();
        to.push(record);
        self.save(&log)?;
        Ok(label)
    }

    fn apply(&self, rec: &Record, redo: bool) -> Result<()> {
        let (from_head, to_head) = pick(redo, &rec.head_before, &rec.head_after);
        let (from_files, to_files) = pick(redo, &rec.files_before, &rec.files_after);
        let changes: Vec<(&str, Option<&str>, Option<&str>)> = rec
            .refs
            .iter()
            .map(|c| {
                let (from, to) = pick(redo, &c.before, &c.after);
                (c.name.as_str(), from.as_deref(), to.as_deref())
            })
            .collect();

        if let Some(op) = crate::sequence::op_state(self.git_dir) {
            return Err(Error::Refused(format!(
                "finish or abort the {} in progress first.",
                match op.kind {
                    OpKind::Merge => "merge",
                    OpKind::Rebase => "rebase",
                    OpKind::CherryPick => "cherry-pick",
                    OpKind::Revert => "revert",
                    OpKind::Bisect => "bisect",
                }
            )));
        }
        let cur = self.capture(Scope {
            mov: rec.mov,
            files: from_files.is_some(),
            stash: rec.stash.is_some(),
        })?;
        for (name, from, _) in &changes {
            if cur.refs.get(*name).map(String::as_str) != *from {
                return Err(Error::Refused(format!(
                    "{} has changed since.",
                    describe_ref(name)
                )));
            }
        }
        if from_head != to_head && cur.head != *from_head {
            return Err(Error::Refused("HEAD has moved since.".into()));
        }
        if from_files.is_some() && cur.files != *from_files {
            return Err(Error::Refused(
                "files have changed since, and would be overwritten.".into(),
            ));
        }
        // Undoing a push or redoing a drop removes the entry.
        let remove_stash = rec.stash.as_ref().map(|s| s.pushed != redo);
        if let (Some(s), Some(list)) = (&rec.stash, &cur.stash)
            && remove_stash == Some(true)
            && !list.contains(&s.entry)
        {
            return Err(Error::Refused("the stash entry is gone.".into()));
        }

        let current = from_head.branch();
        let (others, own): (Vec<_>, Vec<_>) =
            changes.into_iter().partition(|(n, ..)| Some(*n) != current);
        self.update_refs(&others)?;
        let move_head = || -> Result<()> {
            let same_place = match (from_head, to_head) {
                (Head::Branch { name: a, .. }, Head::Branch { name: b, .. }) => a == b,
                (Head::Detached { .. }, Head::Detached { .. }) => true,
                _ => false,
            };
            if same_place {
                if from_head.oid() != to_head.oid() {
                    match (current, from_head.oid(), to_head.oid()) {
                        // To or from an unborn branch: move the ref, keep the files.
                        (Some(branch), from, None) | (Some(branch), from @ None, _) => {
                            self.update_refs(&[(branch, from, to_head.oid())])?;
                        }
                        (_, _, Some(to)) => {
                            let flag = match (to_files.is_some(), rec.mov) {
                                (true, _) | (_, Move::Soft) => "--soft",
                                (_, Move::Mixed) => "--mixed",
                                (_, Move::Keep) => "--keep",
                            };
                            self.run(&["reset", "--quiet", flag, to, "--"])?;
                        }
                        (None, _, None) => unreachable!("a detached HEAD has a commit"),
                    }
                }
            } else {
                match to_head {
                    Head::Branch { name, oid: Some(_) } => {
                        let short = name.strip_prefix("refs/heads/").unwrap_or(name);
                        self.run(&["switch", "--quiet", "--end-of-options", short])?;
                    }
                    Head::Detached { oid } => {
                        self.run(&["switch", "--quiet", "--detach", oid])?;
                    }
                    Head::Branch { oid: None, .. } => {
                        return Err(Error::Refused("the branch has no commits.".into()));
                    }
                }
                self.update_refs(&own)?;
            }
            Ok(())
        };
        if let Err(e) = move_head() {
            // Put back the refs already moved, so the log still matches.
            let back: Vec<_> = others.iter().map(|&(n, from, to)| (n, to, from)).collect();
            let _ = self.update_refs(&back);
            return Err(e);
        }
        if let (Some(from), Some(to)) = (&cur.files, to_files) {
            self.restore_files(from, to)?;
        }
        if let (Some(s), Some(list)) = (&rec.stash, &cur.stash) {
            if remove_stash == Some(true) {
                let index = list.iter().position(|e| *e == s.entry).unwrap_or(0);
                self.run(&["stash", "drop", "--quiet", &format!("stash@{{{index}}}")])?;
            } else {
                self.run(&[
                    "stash",
                    "store",
                    "--message",
                    &s.entry.message,
                    &s.entry.oid,
                ])?;
            }
        }
        Ok(())
    }

    /// Moves refs from their expected old values in one transaction.
    fn update_refs(&self, changes: &[(&str, Option<&str>, Option<&str>)]) -> Result<()> {
        let mut input = String::new();
        for (name, from, to) in changes {
            let line = match (from, to) {
                (Some(f), Some(t)) => format!("update {name} {t} {f}\n"),
                (None, Some(t)) => format!("create {name} {t}\n"),
                (Some(f), None) => format!("delete {name} {f}\n"),
                (None, None) => continue,
            };
            input.push_str(&line);
        }
        if !input.is_empty() {
            self.git
                .run_input(self.dir, ["update-ref", "--stdin"], Some(input.as_bytes()))?;
        }
        Ok(())
    }

    /// Makes the index and working tree match `to`, given they match `from`.
    fn restore_files(&self, from: &Files, to: &Files) -> Result<()> {
        if from.worktree != to.worktree {
            let out = self.git.run(
                self.dir,
                [
                    "diff-tree",
                    "-r",
                    "-z",
                    "--no-renames",
                    "--name-status",
                    &from.worktree,
                    &to.worktree,
                ],
            )?;
            let text = String::from_utf8_lossy(&out.stdout);
            let mut parts = text.split('\0');
            let mut write = String::new();
            while let (Some(status), Some(path)) = (parts.next(), parts.next()) {
                if status == "D" {
                    let file = safe_join(self.dir, path)?;
                    match std::fs::remove_file(&file) {
                        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                            return Err(e.into());
                        }
                        _ => crate::worktree::remove_empty_parents(self.dir, &file),
                    }
                } else {
                    write.push_str(path);
                    write.push('\0');
                }
            }
            if !write.is_empty() {
                let tmp = self.trellis_dir()?.join("restore.index");
                let result = self
                    .run_with_index(&tmp, &["read-tree", &to.worktree], None)
                    .and_then(|_| {
                        self.run_with_index(
                            &tmp,
                            &["checkout-index", "--force", "-z", "--stdin"],
                            Some(write.as_bytes()),
                        )
                    });
                let _ = std::fs::remove_file(&tmp);
                result?;
            }
        }
        if from.index != to.index || from.worktree != to.worktree {
            self.run(&["read-tree", &to.index])?;
            // Refresh stat data so the restored files are not all re-read.
            let _ = self.git.output(
                self.dir,
                &["update-index", "-q", "--refresh"].map(Into::into),
                None,
            );
        }
        Ok(())
    }

    fn pins(rec: &Record) -> Vec<(String, String)> {
        let mut oids: Vec<&str> = Vec::new();
        for c in &rec.refs {
            oids.extend(c.before.as_deref());
            oids.extend(c.after.as_deref());
        }
        oids.extend(rec.head_before.oid());
        oids.extend(rec.head_after.oid());
        for f in [&rec.files_before, &rec.files_after].into_iter().flatten() {
            oids.push(&f.index);
            oids.push(&f.worktree);
        }
        oids.extend(rec.stash.as_ref().map(|s| s.entry.oid.as_str()));
        oids.sort_unstable();
        oids.dedup();
        oids.into_iter()
            .enumerate()
            .map(|(i, oid)| (format!("{PIN_PREFIX}{}/{i}", rec.id), oid.to_owned()))
            .collect()
    }

    /// Keeps everything a record needs safe from garbage collection.
    fn pin(&self, rec: &Record) -> Result<()> {
        let input: String = Self::pins(rec)
            .iter()
            .map(|(name, oid)| format!("update {name} {oid}\n"))
            .collect();
        self.git
            .run_input(self.dir, ["update-ref", "--stdin"], Some(input.as_bytes()))?;
        Ok(())
    }

    fn unpin(&self, rec: &Record) {
        let input: String = Self::pins(rec)
            .iter()
            .map(|(name, _)| format!("delete {name}\n"))
            .collect();
        let _ = self
            .git
            .run_input(self.dir, ["update-ref", "--stdin"], Some(input.as_bytes()));
    }

    fn log_path(&self) -> PathBuf {
        self.git_dir.join("trellis").join("oplog.json")
    }

    fn load(&self) -> Log {
        std::fs::read(self.log_path())
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default()
    }

    fn save(&self, log: &Log) -> Result<()> {
        let path = self.log_path();
        let tmp = self.trellis_dir()?.join("oplog.json.tmp");
        let data = serde_json::to_vec(log).map_err(|e| Error::Gix(e.to_string()))?;
        std::fs::write(&tmp, data)?;
        std::fs::rename(&tmp, &path)?;
        Ok(())
    }
}

/// `(from, to)`: undo goes from after to before, redo the other way.
fn pick<T>(redo: bool, before: T, after: T) -> (T, T) {
    if redo {
        (before, after)
    } else {
        (after, before)
    }
}

fn describe_ref(name: &str) -> String {
    if let Some(b) = name.strip_prefix("refs/heads/") {
        format!("branch {b}")
    } else if let Some(t) = name.strip_prefix("refs/tags/") {
        format!("tag {t}")
    } else {
        name.to_owned()
    }
}

/// A revision as labels show it: a short oid or a ref without its prefix.
pub(crate) fn short(rev: &str) -> &str {
    if rev.len() >= 40 && rev.bytes().all(|b| b.is_ascii_hexdigit()) {
        &rev[..7]
    } else {
        rev.strip_prefix("refs/heads/")
            .or_else(|| rev.strip_prefix("refs/remotes/"))
            .or_else(|| rev.strip_prefix("refs/tags/"))
            .unwrap_or(rev)
    }
}
