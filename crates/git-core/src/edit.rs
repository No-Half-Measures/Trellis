use std::collections::{HashMap, HashSet};
use std::fs;

use serde::{Deserialize, Serialize};

use crate::commit::parse_oid;
use crate::error::{Error, Result};
use crate::sequence;
use crate::undo::{Ctx, short};

#[derive(Debug, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum HistoryEdit {
    Reword { oid: String, message: String },
    Squash { oids: Vec<String>, message: String },
    Drop { oids: Vec<String> },
    Fixup { oid: String },
}

#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct HistoryPlan {
    pub oids: Vec<String>,
    pub message: String,
    pub published: bool,
}

#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CommitLine {
    pub oid: String,
    pub summary: String,
}

struct Line {
    commits: Vec<String>,
    base: Option<String>,
    selected: HashSet<String>,
}

const NEIGHBOURS: &str = "Only commits next to each other can be squashed.";
const OUTSIDE: &str = "That commit is not in the current branch.";

fn line(ctx: &Ctx, oids: &[String], squash: bool) -> Result<Line> {
    sequence::ensure_idle(ctx.git_dir)?;
    let selected = oids
        .iter()
        .map(|s| Ok(parse_oid(s)?.to_string()))
        .collect::<Result<HashSet<_>>>()?;
    if squash && selected.len() < 2 {
        return Err(Error::Refused(NEIGHBOURS.into()));
    }
    if selected.is_empty() {
        return Err(Error::Refused("Choose at least one commit.".into()));
    }
    let mut id = ctx
        .repo
        .head_id()
        .map_err(|_| Error::Refused("This branch has no commits.".into()))?
        .detach();
    let mut commits = Vec::new();
    let mut remaining = selected.len();
    let base = loop {
        let commit = ctx.repo.find_commit(id).map_err(Error::gix)?;
        let mut parents = commit.parent_ids();
        let parent = parents.next();
        if parents.next().is_some() {
            return Err(Error::Refused(
                "This range includes a merge. Use an interactive rebase that keeps merges instead."
                    .into(),
            ));
        }
        let oid = id.to_string();
        if selected.contains(&oid) {
            remaining -= 1;
        }
        commits.push(oid);
        if remaining == 0 {
            break parent.map(|p| p.to_string());
        }
        id = parent
            .ok_or_else(|| Error::Refused(OUTSIDE.into()))?
            .detach();
    };
    commits.reverse();
    if squash
        && commits[..selected.len()]
            .iter()
            .any(|oid| !selected.contains(oid))
    {
        return Err(Error::Refused(NEIGHBOURS.into()));
    }
    Ok(Line {
        commits,
        base,
        selected,
    })
}

pub(crate) fn plan(ctx: &Ctx, oids: &[String]) -> Result<HistoryPlan> {
    let line = line(ctx, oids, oids.len() > 1)?;
    let published = !ctx
        .git
        .run(
            ctx.dir,
            [
                "for-each-ref",
                "--contains",
                &line.commits[0],
                "--count=1",
                "refs/remotes",
            ],
        )?
        .stdout
        .is_empty();
    let oids = line
        .commits
        .into_iter()
        .take(line.selected.len())
        .collect::<Vec<_>>();
    let mut messages = Vec::new();
    for oid in &oids {
        let commit = ctx.repo.find_commit(parse_oid(oid)?).map_err(Error::gix)?;
        messages.push(
            commit
                .message_raw()
                .map_err(Error::gix)?
                .to_string()
                .trim()
                .to_owned(),
        );
    }
    Ok(HistoryPlan {
        oids,
        message: messages.join("\n\n").trim().to_owned(),
        published,
    })
}

pub(crate) fn range(repo: &gix::Repository, from: &str, to: &str) -> Result<Vec<CommitLine>> {
    let (a, b) = (parse_oid(from)?, parse_oid(to)?);
    let mut paths = [(Some(a), b, Vec::new()), (Some(b), a, Vec::new())];
    for _ in 0..1000 {
        for (next, end, commits) in &mut paths {
            let Some(id) = *next else { continue };
            let commit = repo.find_commit(id).map_err(Error::gix)?;
            let raw = commit.message_raw().map_err(Error::gix)?;
            commits.push(CommitLine {
                oid: id.to_string(),
                summary: gix::objs::commit::MessageRef::from_bytes(raw)
                    .summary()
                    .to_string(),
            });
            if id == *end {
                commits.reverse();
                return Ok(std::mem::take(commits));
            }
            *next = commit.parent_ids().next().map(|p| p.detach());
        }
    }
    Err(Error::Refused(
        "Those commits are not on one line of history, or are more than 1000 commits apart.".into(),
    ))
}

fn stdout(out: std::process::Output) -> String {
    String::from_utf8_lossy(&out.stdout).trim_end().to_owned()
}

fn enabled(ctx: &Ctx, key: &str) -> Result<bool> {
    Ok(stdout(ctx.git.run(
        ctx.dir,
        ["config", "--bool", "--default=false", "--get", key],
    )?) == "true")
}

fn message(ctx: &Ctx, text: &str) -> Result<Vec<u8>> {
    let clean = |bytes: &[u8]| {
        let out = ctx.git.run_input(ctx.dir, ["stripspace"], Some(bytes))?;
        if String::from_utf8_lossy(&out.stdout).trim().is_empty() {
            return Err(Error::Refused("Enter a commit message.".into()));
        }
        Ok(out.stdout)
    };
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("COMMIT_EDITMSG");
    fs::write(&path, clean(text.as_bytes())?)?;
    ctx.git.run(
        ctx.dir,
        [
            "hook",
            "run",
            "--ignore-missing",
            "commit-msg",
            "--",
            &path.to_string_lossy(),
        ],
    )?;
    clean(&fs::read(path)?)
}

fn write_commit(
    ctx: &Ctx,
    original: &gix::Commit<'_>,
    tree: &str,
    parent: Option<&str>,
    message: Option<&[u8]>,
    sign: bool,
) -> Result<String> {
    let decoded = original.decode().map_err(Error::gix)?;
    let author = decoded.author().map_err(Error::gix)?;
    let date = format!("@{}", author.time);
    let name = author.name.to_string();
    let email = author.email.to_string();
    let encoding = if message.is_none() {
        decoded.encoding
    } else {
        None
    };
    let setting = format!(
        "i18n.commitEncoding={}",
        encoding.map_or_else(|| "UTF-8".into(), |e| e.to_string())
    );
    let mut args = vec!["-c", &setting, "commit-tree", tree];
    if let Some(parent) = parent {
        args.extend(["-p", parent]);
    }
    if sign {
        args.push("-S");
    }
    Ok(stdout(ctx.git.run_env(
        ctx.dir,
        &args,
        &[
            ("GIT_AUTHOR_NAME", name.as_ref()),
            ("GIT_AUTHOR_EMAIL", email.as_ref()),
            ("GIT_AUTHOR_DATE", date.as_ref()),
        ],
        Some(message.unwrap_or(decoded.message)),
    )?))
}

fn conflict(paths: &[&[u8]]) -> Error {
    let mut text = "Later commits change the same lines".to_owned();
    if !paths.is_empty() {
        let files = paths
            .iter()
            .take(3)
            .map(|p| String::from_utf8_lossy(p))
            .collect::<Vec<_>>();
        text.push_str(&format!(" in {}", files.join(", ")));
        if paths.len() > 3 {
            text.push_str(&format!(" and {} more", paths.len() - 3));
        }
    }
    Error::Refused(format!(
        "{text}. Use an interactive rebase to resolve that."
    ))
}

fn merge(ctx: &Ctx, base: &str, ours: &str, theirs: &str) -> Result<String> {
    let args = [
        "merge-tree",
        "--write-tree",
        "--name-only",
        "--no-messages",
        "-z",
        &format!("--merge-base={base}"),
        ours,
        theirs,
    ]
    .map(Into::into);
    let out = ctx.git.output(ctx.dir, &args, None)?;
    match out.status.code() {
        Some(0) => Ok(stdout(out).trim_end_matches('\0').to_owned()),
        Some(1) => {
            let paths = out
                .stdout
                .split(|b| *b == 0)
                .skip(1)
                .filter(|p| !p.is_empty())
                .collect::<Vec<_>>();
            Err(conflict(&paths))
        }
        _ => Err(crate::cli::command_error(&args, &out)),
    }
}

fn staged_tree(ctx: &Ctx, head_tree: &str) -> Result<String> {
    if !ctx
        .git
        .run(ctx.dir, ["ls-files", "--unmerged", "-z"])?
        .stdout
        .is_empty()
    {
        return Err(Error::Refused("Resolve the conflicts first.".into()));
    }
    let check = |tree: String| {
        if tree == head_tree {
            Err(Error::Refused("Stage the changes to add first.".into()))
        } else {
            Ok(tree)
        }
    };
    check(stdout(ctx.git.run(ctx.dir, ["write-tree"])?))?;
    ctx.git
        .run(ctx.dir, ["hook", "run", "--ignore-missing", "pre-commit"])?;
    check(stdout(ctx.git.run(ctx.dir, ["write-tree"])?))
}

fn rebasing(ctx: &Ctx) -> Result<HashSet<String>> {
    let common = ctx.repo.common_dir();
    let mut dirs = vec![common.to_owned()];
    let worktrees = common.join("worktrees");
    if worktrees.try_exists()? {
        for entry in fs::read_dir(worktrees)? {
            dirs.push(entry?.path());
        }
    }
    let mut branches = HashSet::new();
    for dir in dirs {
        for path in ["rebase-merge/head-name", "rebase-apply/head-name"] {
            let file = dir.join(path);
            if file.try_exists()? {
                branches.insert(fs::read_to_string(file)?.trim_end().to_owned());
            }
        }
    }
    Ok(branches)
}

const DIRTY: &str =
    "Your uncommitted changes are in files this would change. Commit or stash them first.";

fn check_drop(ctx: &Ctx, old: &str, new: &str) -> Result<()> {
    // A two-tree merge accepts staged entries matching the destination, but
    // the reverse merge would overwrite them if the ref transaction failed.
    let staged = ctx.git.run(
        ctx.dir,
        [
            "diff-index",
            "--cached",
            "--no-renames",
            "--name-only",
            "-z",
            old,
            "--",
        ],
    )?;
    let staged: HashSet<_> = staged.stdout.split(|b| *b == 0).collect();
    let changes = ctx.git.run(
        ctx.dir,
        [
            "diff-tree",
            "-r",
            "--no-renames",
            "--name-status",
            "-z",
            old,
            new,
            "--",
        ],
    )?;
    let mut fields = changes.stdout.split(|b| *b == 0);
    while let (Some(status), Some(path)) = (fields.next(), fields.next()) {
        if staged.contains(path) {
            return Err(Error::Refused(DIRTY.into()));
        }
        // read-tree can overwrite ignored files when a drop brings a path back.
        if status == b"A" {
            let name = std::str::from_utf8(path).map_err(|_| Error::Refused(DIRTY.into()))?;
            let file = crate::worktree::safe_join(ctx.dir, name)?;
            match fs::symlink_metadata(file) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                _ => return Err(Error::Refused(DIRTY.into())),
            }
        }
    }
    Ok(())
}

fn finish(
    ctx: &Ctx,
    old: &str,
    new: &str,
    label: &str,
    drop: bool,
    rewritten: &HashMap<&str, String>,
) -> Result<()> {
    let mut updates = format!("update HEAD {new} {old}\n");
    if enabled(ctx, "rebase.updateRefs")? {
        let busy = rebasing(ctx)?;
        let format = "--format=%(if)%(HEAD)%(worktreepath)%(symref)%(then)%(else)%(objectname) %(refname)%(end)";
        let branches = stdout(
            ctx.git
                .run(ctx.dir, ["for-each-ref", format, "refs/heads"])?,
        );
        for line in branches.lines() {
            if let Some((oid, name)) = line.split_once(' ')
                && let Some(target) = rewritten.get(oid)
                && !busy.contains(name)
            {
                updates.push_str(&format!("update {name} {target} {oid}\n"));
            }
        }
    }
    if ctx.repo.head_id().map_err(Error::gix)?.detach() != parse_oid(old)? {
        return Err(Error::Stale);
    }
    let checkout = |from: &str, to: &str| ctx.git.run(ctx.dir, ["read-tree", "-m", "-u", from, to]);
    if drop {
        check_drop(ctx, old, new)?;
        if let Err(err) = checkout(old, new) {
            if let Error::Command { stderr, .. } = &err {
                let output = stderr.to_ascii_lowercase();
                if [
                    "not uptodate",
                    "would be overwritten",
                    "untracked working tree file",
                    "would be removed",
                ]
                .iter()
                .any(|s| output.contains(s))
                {
                    return Err(Error::Refused(DIRTY.into()));
                }
            }
            return Err(err);
        }
    }
    if let Err(err) = ctx.git.run_input(
        ctx.dir,
        ["update-ref", "-m", label, "--stdin"],
        Some(updates.as_bytes()),
    ) {
        if drop {
            checkout(new, old)?;
        }
        return Err(err);
    }
    Ok(())
}

pub(crate) fn apply(ctx: &Ctx, edit: HistoryEdit) -> Result<(Option<String>, String)> {
    let oids = match &edit {
        HistoryEdit::Reword { oid, .. } | HistoryEdit::Fixup { oid } => std::slice::from_ref(oid),
        HistoryEdit::Squash { oids, .. } | HistoryEdit::Drop { oids } => oids,
    };
    let line = line(ctx, oids, matches!(edit, HistoryEdit::Squash { .. }))?;
    let first = &line.commits[0];
    let count = line.selected.len();
    let label = match &edit {
        HistoryEdit::Reword { .. } => format!("Reword {}", short(first)),
        HistoryEdit::Squash { .. } => format!("Squash {count} commits"),
        HistoryEdit::Drop { .. } if line.base.is_none() && count == line.commits.len() => {
            return Err(Error::Refused("A branch needs at least one commit.".into()));
        }
        HistoryEdit::Drop { .. } if count == 1 => format!("Drop {}", short(first)),
        HistoryEdit::Drop { .. } => format!("Drop {count} commits"),
        HistoryEdit::Fixup { .. } => format!("Fix up {}", short(first)),
    };
    let message = match &edit {
        HistoryEdit::Reword { message: text, .. } | HistoryEdit::Squash { message: text, .. } => {
            Some(message(ctx, text)?)
        }
        _ => None,
    };
    let head = line.commits.last().unwrap();
    let commit = |oid: &str| ctx.repo.find_commit(parse_oid(oid)?).map_err(Error::gix);
    let tree = |oid: &str| Ok::<_, Error>(commit(oid)?.tree_id().map_err(Error::gix)?.to_string());
    let staged = if matches!(edit, HistoryEdit::Fixup { .. }) {
        Some(staged_tree(ctx, &tree(head)?)?)
    } else {
        None
    };
    let sign = enabled(ctx, "commit.gpgsign")?;
    let mut parent = line.base.clone();
    let empty = gix::ObjectId::empty_tree(ctx.repo.object_hash()).to_string();
    let mut parent_tree = match &parent {
        Some(oid) => tree(oid)?,
        None => empty.clone(),
    };
    let mut old_tree = parent_tree.clone();
    let mut rewritten = HashMap::new();
    let mut notes = String::new();
    let mut selected = None;
    let mut i = 0;
    while i < line.commits.len() {
        let oid = &line.commits[i];
        let chosen = line.selected.contains(oid);
        let end = if i == 0 && matches!(edit, HistoryEdit::Squash { .. }) {
            count
        } else {
            i + 1
        };
        let original_tree = tree(&line.commits[end - 1])?;
        if !(chosen && matches!(edit, HistoryEdit::Drop { .. })) {
            let new_tree = if i == 0
                && let Some(index) = &staged
            {
                let temp = stdout(ctx.git.run(
                    ctx.dir,
                    ["commit-tree", index, "-p", head, "-m", "staged changes"],
                )?);
                merge(ctx, head, oid, &temp)?
            } else if old_tree == parent_tree {
                original_tree.clone()
            } else {
                // Git 2.40 needs a commit even for the empty side of a root replay.
                let temp;
                let ours = if let Some(p) = &parent {
                    p
                } else {
                    temp = stdout(
                        ctx.git
                            .run(ctx.dir, ["commit-tree", &empty, "-m", "empty tree"])?,
                    );
                    &temp
                };
                merge(ctx, &line.commits[i - 1], ours, oid)?
            };
            if new_tree != parent_tree || original_tree == old_tree {
                let msg = if i == 0 { message.as_deref() } else { None };
                let new =
                    write_commit(ctx, &commit(oid)?, &new_tree, parent.as_deref(), msg, sign)?;
                for old in &line.commits[i..end] {
                    notes.push_str(&format!("{old} {new}\n"));
                }
                parent = Some(new);
                parent_tree = new_tree;
            }
        }
        if chosen {
            selected = parent.clone();
        }
        if let Some(new) = &parent {
            for old in &line.commits[i..end] {
                rewritten.insert(old.as_str(), new.clone());
            }
        }
        old_tree = original_tree;
        i = end;
    }
    if staged.is_some_and(|index| index != parent_tree) {
        return Err(conflict(&[]));
    }
    let new = parent.ok_or_else(|| Error::Refused("A branch needs at least one commit.".into()))?;
    finish(
        ctx,
        head,
        &new,
        &label,
        matches!(edit, HistoryEdit::Drop { .. }),
        &rewritten,
    )?;
    if !notes.is_empty() {
        let _ = ctx.git.run_input(
            ctx.dir,
            ["notes", "copy", "--for-rewrite=rebase", "--stdin"],
            Some(notes.as_bytes()),
        );
    }
    Ok((selected, label))
}
