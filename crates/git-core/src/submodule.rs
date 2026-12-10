//! Submodules: other repositories checked out at a recorded commit.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Serialize;

use crate::cli::{Cancel, Git, Progress};
use crate::error::Result;
use crate::worktree::safe_join;

#[derive(Debug, Clone, Serialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Submodule {
    /// Path relative to the repository root, with `/` separators.
    pub path: String,
    pub url: Option<String>,
    /// The commit the index records.
    pub recorded: String,
    /// The commit checked out in its folder.
    pub head: Option<String>,
    pub state: SubmoduleState,
}

#[derive(Debug, Clone, Copy, Serialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SubmoduleState {
    /// Not cloned yet.
    Uninitialized,
    UpToDate,
    /// Another commit than the recorded one is checked out.
    Moved,
    Conflicted,
}

pub(crate) fn list(git: &Git, dir: &Path) -> Result<Vec<Submodule>> {
    if !dir.join(".gitmodules").is_file() {
        return Ok(Vec::new());
    }
    let config = git.run(dir, ["config", "--file", ".gitmodules", "--null", "--list"])?;
    let urls = parse_gitmodules(&String::from_utf8_lossy(&config.stdout));
    if urls.is_empty() {
        return Ok(Vec::new());
    }
    let mut args = vec!["--literal-pathspecs", "ls-files", "--stage", "-z", "--"];
    args.extend(urls.keys().map(String::as_str));
    let index = git.run(dir, args)?;

    let mut list: Vec<Submodule> = Vec::new();
    // Only paths the index has as submodules count, whatever .gitmodules says.
    for entry in String::from_utf8_lossy(&index.stdout).split('\0') {
        let Some((info, path)) = entry.split_once('\t') else {
            continue;
        };
        let mut info = info.split(' ');
        let (Some("160000"), Some(oid), Some(stage)) = (info.next(), info.next(), info.next())
        else {
            continue;
        };
        if list.last().is_some_and(|s| s.path == path) {
            continue; // Another side of a conflict.
        }
        let folder = safe_join(dir, path)?;
        // Without its own .git, opening the folder would find this repository.
        let head = folder
            .join(".git")
            .exists()
            .then(|| {
                gix::open(&folder)
                    .ok()?
                    .head_id()
                    .ok()
                    .map(|id| id.to_string())
            })
            .flatten();
        let state = match &head {
            _ if stage != "0" => SubmoduleState::Conflicted,
            None => SubmoduleState::Uninitialized,
            Some(head) if head == oid => SubmoduleState::UpToDate,
            Some(_) => SubmoduleState::Moved,
        };
        list.push(Submodule {
            path: path.to_owned(),
            url: urls.get(path).cloned().flatten(),
            recorded: oid.to_owned(),
            head,
            state,
        });
    }
    Ok(list)
}

/// URLs by path, from `git config --null --list` output (`key\nvalue\0`).
fn parse_gitmodules(text: &str) -> BTreeMap<String, Option<String>> {
    let mut modules: BTreeMap<&str, (Option<&str>, Option<&str>)> = BTreeMap::new();
    for (key, value) in text.split('\0').filter_map(|e| e.split_once('\n')) {
        let Some((name, var)) = key
            .strip_prefix("submodule.")
            .and_then(|k| k.rsplit_once('.'))
        else {
            continue;
        };
        let module = modules.entry(name).or_default();
        match var {
            "path" => module.0 = Some(value),
            "url" => module.1 = Some(value),
            _ => {}
        }
    }
    modules
        .into_values()
        .filter_map(|(path, url)| Some((path?.to_owned(), url.map(str::to_owned))))
        .collect()
}

/// Clones missing submodules and checks out the recorded commits, or with
/// `latest` the newest commit of each one's remote branch. Empty `paths`
/// updates all.
pub(crate) fn update(
    git: &Git,
    dir: &Path,
    paths: &[String],
    latest: bool,
    cancel: &Cancel,
    on_progress: impl FnMut(Progress),
) -> Result<String> {
    let mut args = vec![
        "--literal-pathspecs",
        "submodule",
        "update",
        "--init",
        "--progress",
        // Nested submodules belong at the commits their parents record.
        if latest { "--remote" } else { "--recursive" },
        "--",
    ];
    args.extend(paths.iter().map(String::as_str));
    git.run_progress(dir, args, cancel, on_progress)
}

/// Clones `url` into `path` and stages it as a new submodule.
pub(crate) fn add(
    git: &Git,
    dir: &Path,
    url: &str,
    path: &str,
    cancel: &Cancel,
    on_progress: impl FnMut(Progress),
) -> Result<String> {
    safe_join(dir, path)?;
    let args = ["submodule", "add", "--progress", "--", url, path];
    git.run_progress(dir, args, cancel, on_progress)
}

/// Copies a URL changed in `.gitmodules` to where git fetches from.
pub(crate) fn sync(git: &Git, dir: &Path, path: &str) -> Result<()> {
    git.run(
        dir,
        [
            "--literal-pathspecs",
            "submodule",
            "sync",
            "--recursive",
            "--",
            path,
        ],
    )?;
    Ok(())
}

/// Deletes the submodule's folder and stages its removal. Git refuses if it
/// has local changes, and keeps its repository under `.git/modules`.
pub(crate) fn remove(git: &Git, dir: &Path, path: &str) -> Result<()> {
    let run = |args: &[&str]| {
        git.run(
            dir,
            [&["--literal-pathspecs"], args, &["--", path]].concat(),
        )
    };
    run(&["submodule", "deinit"])?;
    run(&["rm", "--quiet"])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gitmodules() {
        let text = "submodule.lib/a.b.path\nlib/a.b\0submodule.lib/a.b.url\n../a.git\0\
            submodule.x.path\nthird party/x\0submodule.x.branch\nmain\0submodule.nopath.url\nu\0";
        let m = parse_gitmodules(text);
        assert_eq!(m.len(), 2);
        assert_eq!(m["lib/a.b"].as_deref(), Some("../a.git"));
        assert_eq!(m["third party/x"], None);
    }
}
