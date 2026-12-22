//! Watches a repository for changes made outside the app (editors, the
//! terminal, other git clients) and reports what kind of state changed.

use std::path::{Path, PathBuf};
use std::time::Duration;

use notify_debouncer_mini::notify::{RecommendedWatcher, RecursiveMode};
use notify_debouncer_mini::{DebounceEventResult, DebouncedEventBatch, Debouncer, new_debouncer};
use serde::Serialize;

use crate::error::{Error, Result};
use crate::undo;

const DEBOUNCE: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Copy, Default, Serialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RepoChange {
    /// Branches, tags, HEAD or stashes moved.
    pub refs: bool,
    /// Working tree or index changed, so status needs a refresh.
    pub worktree: bool,
}

impl RepoChange {
    fn any(self) -> bool {
        self.refs || self.worktree
    }
}

/// Stops watching when dropped.
pub struct RepoWatcher {
    _debouncer: Debouncer<RecommendedWatcher>,
}

impl RepoWatcher {
    pub fn start(
        repo: gix::ThreadSafeRepository,
        on_change: impl Fn(RepoChange) + Send + 'static,
    ) -> Result<Self> {
        let local = repo.to_thread_local();
        let git_dir = canonical(local.git_dir());
        let common_dir = canonical(local.common_dir());
        let workdir = local.workdir().map(canonical);
        drop(local);

        let roots = Roots {
            git_dir: git_dir.clone(),
            common_dir: common_dir.clone(),
            workdir: workdir.clone(),
        };
        let mut debouncer = new_debouncer(DEBOUNCE, move |res: DebounceEventResult| {
            let change = match res {
                Ok(DebouncedEventBatch::Events(events)) => {
                    let paths: Vec<PathBuf> = events.into_iter().map(|e| e.path).collect();
                    classify(&repo, &roots, &paths)
                }
                // Missed events: refresh everything.
                Ok(_) | Err(_) => RepoChange {
                    refs: true,
                    worktree: true,
                },
            };
            if change.any() {
                on_change(change);
            }
        })
        .map_err(Error::gix)?;

        let mut watched: Vec<PathBuf> = Vec::new();
        for dir in [workdir, Some(git_dir), Some(common_dir)]
            .into_iter()
            .flatten()
        {
            if watched.iter().any(|w| dir.starts_with(w)) {
                continue;
            }
            debouncer
                .watcher()
                .watch(&dir, RecursiveMode::Recursive)
                .map_err(Error::gix)?;
            watched.push(dir);
        }
        Ok(Self {
            _debouncer: debouncer,
        })
    }
}

struct Roots {
    git_dir: PathBuf,
    common_dir: PathBuf,
    workdir: Option<PathBuf>,
}

fn canonical(p: &Path) -> PathBuf {
    dunce_canonicalize(p).unwrap_or_else(|| p.to_owned())
}

/// `canonicalize` without Windows' `\\?\` prefix, so paths compare with the
/// ones `notify` reports.
fn dunce_canonicalize(p: &Path) -> Option<PathBuf> {
    let c = std::fs::canonicalize(p).ok()?;
    let s = c.to_string_lossy();
    Some(match s.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC") => PathBuf::from(rest),
        _ => c,
    })
}

fn classify(repo: &gix::ThreadSafeRepository, roots: &Roots, paths: &[PathBuf]) -> RepoChange {
    let mut change = RepoChange::default();
    let mut worktree_paths = Vec::new();
    for path in paths {
        let in_git = [&roots.git_dir, &roots.common_dir]
            .into_iter()
            .find_map(|root| path.strip_prefix(root).ok());
        match in_git {
            Some(rel) => {
                let c = classify_git_path(rel);
                change.refs |= c.refs;
                change.worktree |= c.worktree;
            }
            None => {
                if let Some(rel) = roots
                    .workdir
                    .as_ref()
                    .and_then(|w| path.strip_prefix(w).ok())
                {
                    worktree_paths.push(rel.to_owned());
                }
            }
        }
    }
    if !change.worktree && !worktree_paths.is_empty() {
        change.worktree = any_not_ignored(repo, &worktree_paths);
    }
    change
}

/// Whether any of `paths` is not ignored by git (checking parent directories
/// too, so `target/debug/x` counts as ignored under `target/`).
fn any_not_ignored(repo: &gix::ThreadSafeRepository, paths: &[PathBuf]) -> bool {
    let repo = repo.to_thread_local();
    let Ok(index) = repo.index_or_empty() else {
        return true;
    };
    let Ok(mut stack) = repo.excludes(
        &index,
        None,
        gix::worktree::stack::state::ignore::Source::WorktreeThenIdMappingIfNotSkipped,
    ) else {
        return true;
    };
    paths.iter().any(|rel| {
        let parts: Vec<_> = rel.components().collect();
        !(1..=parts.len()).any(|i| {
            let prefix: PathBuf = parts[..i].iter().collect();
            let mode = (i < parts.len()).then_some(gix::index::entry::Mode::DIR);
            stack
                .at_path(&prefix, mode)
                .is_ok_and(|platform| platform.is_excluded())
        })
    })
}

fn classify_git_path(rel: &Path) -> RepoChange {
    let name = rel.to_string_lossy().replace('\\', "/");
    if name.ends_with(".lock")
        || name.starts_with("objects/")
        || name.starts_with("logs/")
        || name.starts_with(undo::REF_PREFIX)
    {
        return RepoChange::default();
    }
    let first = name.split('/').next().unwrap_or("");
    match first {
        "index" => RepoChange {
            refs: false,
            worktree: true,
        },
        "HEAD" | "refs" | "packed-refs" | "ORIG_HEAD" | "FETCH_HEAD" => RepoChange {
            refs: true,
            worktree: false,
        },
        "MERGE_HEAD" | "CHERRY_PICK_HEAD" | "REVERT_HEAD" | "rebase-merge" | "rebase-apply" => {
            RepoChange {
                refs: true,
                worktree: true,
            }
        }
        // Other worktrees being added, removed, locked or switched.
        "worktrees" => {
            let mut rest = name.split('/').skip(2);
            let file = rest.next();
            RepoChange {
                refs: rest.next().is_none()
                    && matches!(file, None | Some("HEAD" | "gitdir" | "locked")),
                worktree: false,
            }
        }
        // A commit or checkout inside a submodule, whose name may have slashes.
        "modules" => RepoChange {
            refs: false,
            worktree: !name.contains("/logs/")
                && !name.contains("/objects/")
                && (name.ends_with("/HEAD")
                    || name.ends_with("/index")
                    || name.contains("/refs/heads/")),
        },
        _ => RepoChange::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_git_dir_paths() {
        let c = |p: &str| classify_git_path(Path::new(p));
        assert!(c("index").worktree);
        assert!(c("refs/heads/main").refs);
        assert!(c("HEAD").refs);
        assert!(!c("refs/trellis/undo/1/index").any());
        assert!(!c("index.lock").any());
        assert!(!c("objects/ab/cdef").any());
        assert!(!c("logs/HEAD").any());
        assert!(c("worktrees/x").refs);
        assert!(c("worktrees/x/HEAD").refs);
        assert!(!c("worktrees/x/index").any());
        assert!(!c("worktrees/x/logs/HEAD").any());
        assert!(c("modules/lib/a/HEAD").worktree);
        assert!(c("modules/a/refs/heads/main").worktree);
        assert!(!c("modules/a/logs/HEAD").any());
        assert!(!c("modules/a/index.lock").any());
        let rebase = c("rebase-merge/done");
        assert!(rebase.refs && rebase.worktree);
    }
}
