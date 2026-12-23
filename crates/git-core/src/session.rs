use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock, TryLockError};

use crate::branch::{self, CheckoutTarget};
use crate::cli::{Cancel, Git, Progress};
use crate::commit::{self, BlobContent, CommitDetails, CommitStats, FileDiff};
use crate::compare::{self, Comparison};
use crate::conflict::{self, ConflictFile, Resolution};
use crate::edit::{self, CommitLine, HistoryEdit, HistoryPlan};
use crate::error::{Error, Result};
use crate::history::{CommitGraph, GraphOptions, GraphRow, GraphSummary};
use crate::identity::{self, Identity};
use crate::lfs::{self, LfsInfo, LfsLock};
use crate::log::{self, Blame, FileHistoryEntry};
use crate::patch::{self, DiffSide, HunkSelection, LineAction, WorkingDiff, WorkingTexts};
use crate::refs::{self, RefList};
use crate::remote::{self, PullMode, PullRequestRef, PushOptions, Remote};
use crate::repo::{self, RepoSummary};
use crate::sequence::{self, MergeMode, OpControl, OpOutcome, OpState, ResetMode};
use crate::status::{self, StatusFile, WorkingStatus};
use crate::submodule::{self, Submodule};
use crate::undo::{self, Move, Scope, State, UndoState};
use crate::watcher::{RepoChange, RepoWatcher};
use crate::worktree::{self, CommitOptions, CommitResult, StashAction, StashOptions};
use crate::worktrees::{self, Worktree, WorktreeTarget};

/// Maximum search hits returned at once.
const SEARCH_LIMIT: usize = 5000;

/// An open repository: read access via gix plus the cached commit graph.
pub struct Session {
    repo: gix::ThreadSafeRepository,
    git: Git,
    dir: PathBuf,
    /// The newest graph and its generation.
    graph: RwLock<Option<(u32, Arc<CommitGraph>)>>,
    graph_loads: AtomicU32,
    /// Held by every mutating operation so they run one at a time.
    write: Mutex<()>,
    /// See [`Session::filtered`].
    filter: Mutex<()>,
    /// A merge, rebase, cherry-pick or revert that stopped part-way, recorded
    /// for undo once it finishes.
    pending: Mutex<Option<(String, State)>>,
}

impl Session {
    pub fn open(git: Git, path: &Path) -> Result<(Self, RepoSummary)> {
        let summary = repo::open_repo(path)?;
        let dir = summary
            .workdir
            .clone()
            .unwrap_or_else(|| summary.git_dir.clone());
        let repo = gix::ThreadSafeRepository::open(&summary.git_dir).map_err(Error::gix)?;
        let session = Self {
            repo,
            git: git.detached(),
            dir,
            graph: RwLock::new(None),
            graph_loads: AtomicU32::new(0),
            write: Mutex::new(()),
            filter: Mutex::new(()),
            pending: Mutex::new(None),
        };
        Ok((session, summary))
    }

    /// Working tree root, or the git dir for bare repositories.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn working_file(&self, path: &str) -> Result<PathBuf> {
        if path.is_empty() || self.repo.work_dir().is_none() {
            return Err(Error::Refused("No working tree path to open.".into()));
        }
        #[cfg(windows)]
        let path = &path.replace('/', "\\");
        let file = std::path::absolute(worktree::safe_join(&self.dir, path)?)?;
        worktree::check_inside(&self.dir, &file, path).map_err(|e| {
            if matches!(&e, Error::Io(err) if err.kind() == std::io::ErrorKind::NotFound) {
                Error::Refused(format!("{path} is not in the working tree any more."))
            } else {
                e
            }
        })?;
        Ok(file)
    }

    /// Makes commits as `identity`, or as configured in git with `None`.
    pub fn set_identity(&self, identity: Option<Identity>) {
        self.git.set_identity(identity);
    }

    /// The `Name <email>` new commits get, if git knows one.
    pub fn current_identity(&self) -> Option<String> {
        identity::current(&self.git, &self.dir)
    }

    /// Stores the identity set with [`Session::set_identity`] in the
    /// repository's config, so other git tools use it too.
    pub fn write_identity(&self) -> Result<()> {
        let identity = self
            .git
            .identity()
            .ok_or_else(|| Error::Refused("No profile is selected.".into()))?;
        self.write(|| identity::write_config(&self.git, &self.dir, &identity))
    }

    fn repo(&self) -> gix::Repository {
        let mut repo = self.repo.to_thread_local();
        repo.object_cache_size_if_unset(64 * 1024 * 1024);
        repo
    }

    fn blobs<'a>(&'a self, repo: &'a gix::Repository) -> commit::BlobSource<'a> {
        commit::BlobSource {
            repo,
            git: &self.git,
            dir: &self.dir,
        }
    }

    fn graph(&self) -> Result<Arc<CommitGraph>> {
        self.graph
            .read()
            .expect("graph lock")
            .as_ref()
            .map(|(_, graph)| graph.clone())
            .ok_or_else(|| Error::Gix("graph is not loaded".into()))
    }

    pub fn refs(&self) -> Result<RefList> {
        Ok(refs::resolve_refs(&self.repo(), &self.git, &self.dir)?.list)
    }

    /// See [`refs::refs_state`].
    pub fn refs_state(&self) -> Result<String> {
        refs::refs_state(&self.repo())
    }

    /// Re-reads refs and rebuilds the graph.
    pub fn load_graph(&self, opts: &GraphOptions) -> Result<GraphSummary> {
        let generation = self.graph_loads.fetch_add(1, Ordering::Relaxed) + 1;
        let repo = self.repo();
        let refs = refs::resolve_refs(&repo, &self.git, &self.dir)?;
        let graph = CommitGraph::load(&repo, &refs, opts)?;
        let summary = graph.summary(generation);
        let mut current = self.graph.write().expect("graph lock");
        // A slow load must not replace the graph of one that started later.
        if current.as_ref().is_none_or(|(g, _)| *g < generation) {
            *current = Some((generation, Arc::new(graph)));
        }
        Ok(summary)
    }

    pub fn graph_rows(&self, start: u32, count: u32) -> Result<Vec<GraphRow>> {
        self.graph()?.rows(&self.repo(), start, count)
    }

    pub fn row_of(&self, oid: &str) -> Result<Option<u32>> {
        Ok(self.graph()?.row_of(oid))
    }

    pub fn search(&self, query: &str) -> Result<Vec<u32>> {
        self.graph()?
            .search(&self.repo(), &self.git, &self.dir, query, SEARCH_LIMIT)
    }

    pub fn commit_details(&self, oid: &str) -> Result<CommitDetails> {
        commit::commit_details(&self.repo(), oid)
    }

    pub fn commit_stats(&self, oid: &str) -> Result<CommitStats> {
        commit::commit_stats(&self.git, &self.dir, &self.repo(), oid)
    }

    pub fn file_diff(&self, oid: &str, path: &str, old_path: Option<&str>) -> Result<FileDiff> {
        let repo = self.repo();
        commit::file_diff(&self.blobs(&repo), oid, path, old_path)
    }

    fn comparison<T>(
        &self,
        to: Option<&str>,
        read: impl FnOnce(&commit::BlobSource<'_>) -> Result<T>,
    ) -> Result<T> {
        let repo = self.repo();
        let src = self.blobs(&repo);
        if to.is_some() {
            return read(&src);
        }
        if self.repo.work_dir().is_none() {
            return Err(Error::Refused(
                "A bare repository has no working tree to compare.".into(),
            ));
        }
        self.filtered(|| read(&src))
    }

    pub fn compare(&self, from: &str, to: Option<&str>, since_split: bool) -> Result<Comparison> {
        self.comparison(to, |src| compare::compare(src, from, to, since_split))
    }

    pub fn compare_stats(&self, base: &str, to: Option<&str>) -> Result<CommitStats> {
        self.comparison(to, |src| compare::stats(src, base, to))
    }

    pub fn compare_file(
        &self,
        base: &str,
        to: Option<&str>,
        path: &str,
        old_path: Option<&str>,
    ) -> Result<FileDiff> {
        self.comparison(to, |src| compare::file(src, base, to, path, old_path))
    }

    pub fn file_at(&self, oid: &str, path: &str) -> Result<BlobContent> {
        let repo = self.repo();
        commit::file_at(&self.blobs(&repo), oid, path)
    }

    pub fn file_history(&self, oid: &str, path: &str) -> Result<Vec<FileHistoryEntry>> {
        log::file_history(&self.git, &self.dir, oid, path)
    }

    pub fn blame(&self, oid: &str, path: &str) -> Result<Blame> {
        log::blame(&self.git, &self.dir, oid, path)
    }

    /// Keeps the repository from being changed through this session until
    /// dropped; `None` if something is changing it now.
    pub fn pause(&self) -> Option<MutexGuard<'_, ()>> {
        match self.write.try_lock() {
            Ok(guard) => Some(guard),
            Err(TryLockError::Poisoned(e)) => Some(e.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        }
    }

    /// Runs a mutating operation while holding the write lock.
    fn write<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        let _guard = self.write.lock().unwrap_or_else(|e| e.into_inner());
        f()
    }

    /// Runs a read that compares files in the working tree. With LFS these run
    /// one at a time: its filter stores new contents as it reads them, and on
    /// Windows fails if another process is storing the same file.
    fn filtered<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        let _guard = self
            .uses_lfs()
            .then(|| self.filter.lock().unwrap_or_else(|e| e.into_inner()));
        f()
    }

    fn undo_log<T>(&self, f: impl FnOnce(&undo::Ctx) -> Result<T>) -> Result<T> {
        let repo = self.repo();
        let git_dir = self.git_dir();
        f(&undo::Ctx {
            git: &self.git,
            repo: &repo,
            dir: &self.dir,
            git_dir: &git_dir,
        })
    }

    /// Runs a mutating action and records it for undo.
    fn tracked<T>(
        &self,
        label: impl Into<String>,
        scope: Scope,
        f: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        self.write(|| {
            // An action whose state cannot be captured (say, mid-conflict)
            // still runs; it just cannot be undone.
            let before = self.undo_log(|c| c.capture(scope)).ok();
            let out = f()?;
            if let Some(before) = before {
                self.record(label.into(), scope, before);
            }
            Ok(out)
        })
    }

    /// Like [`Session::tracked`] for actions that can stop part-way, which
    /// are recorded when they finish.
    fn tracked_op(
        &self,
        label: impl Into<String>,
        f: impl FnOnce() -> Result<OpOutcome>,
    ) -> Result<OpOutcome> {
        self.write(|| {
            let before = self.undo_log(|c| c.capture(Scope::REFS)).ok();
            let out = f()?;
            if let Some(before) = before {
                if out.stopped {
                    *self.pending.lock().unwrap_or_else(|e| e.into_inner()) =
                        Some((label.into(), before));
                } else {
                    self.record(label.into(), Scope::REFS, before);
                }
            }
            Ok(out)
        })
    }

    fn record(&self, label: String, scope: Scope, before: State) {
        // Failing to log must not fail an action that already happened.
        let _ = self.undo_log(|c| {
            let after = c.capture(scope)?;
            c.record(label, scope.mov, before, after)
        });
    }

    pub fn undo_state(&self) -> UndoState {
        self.undo_log(|c| Ok(c.state())).unwrap_or_default()
    }

    /// Undoes the latest recorded action and returns its label.
    pub fn undo(&self) -> Result<String> {
        self.write(|| self.undo_log(|c| c.step(false)))
    }

    /// Repeats the latest undone action and returns its label.
    pub fn redo(&self) -> Result<String> {
        self.write(|| self.undo_log(|c| c.step(true)))
    }

    pub fn watch(&self, on_change: impl Fn(RepoChange) + Send + 'static) -> Result<RepoWatcher> {
        RepoWatcher::start(self.repo.clone(), on_change)
    }

    pub fn status(&self) -> Result<WorkingStatus> {
        self.filtered(|| status::status(&self.git, &self.dir))
    }

    pub fn working_diff(
        &self,
        side: DiffSide,
        path: &str,
        old_path: Option<&str>,
    ) -> Result<WorkingDiff> {
        self.filtered(|| patch::working_diff(&self.git, &self.dir, side, path, old_path))
    }

    pub fn working_texts(
        &self,
        side: DiffSide,
        path: &str,
        old_path: Option<&str>,
    ) -> Result<Option<WorkingTexts>> {
        self.filtered(|| patch::working_texts(&self.git, &self.dir, side, path, old_path))
    }

    pub fn apply_lines(
        &self,
        path: &str,
        old_path: Option<&str>,
        action: LineAction,
        selection: &[HunkSelection],
        diff_id: &str,
    ) -> Result<()> {
        let apply = || {
            patch::apply_lines(
                &self.git, &self.dir, path, old_path, action, selection, diff_id,
            )
        };
        if action == LineAction::Discard {
            self.tracked(format!("Discard lines in {path}"), Scope::FILES, apply)
        } else {
            self.write(apply)
        }
    }

    /// Stages `paths`, or everything when empty.
    pub fn stage(&self, paths: &[String]) -> Result<()> {
        self.write(|| worktree::stage_files(&self.git, &self.dir, paths))
    }

    /// Unstages `paths`, or everything when empty.
    pub fn unstage(&self, paths: &[String]) -> Result<()> {
        self.write(|| worktree::unstage_files(&self.git, &self.dir, paths))
    }

    pub fn discard(&self, files: &[StatusFile]) -> Result<()> {
        let label = match files {
            [f] => format!("Discard changes to {}", f.path),
            _ => format!("Discard changes to {} files", files.len()),
        };
        self.tracked(label, Scope::FILES, || {
            worktree::discard_files(&self.git, &self.dir, files)
        })
    }

    pub fn ignore(&self, pattern: &str) -> Result<()> {
        self.write(|| worktree::ignore(&self.dir, pattern))
    }

    pub fn commit(&self, message: &str, opts: &CommitOptions) -> Result<CommitResult> {
        let label = if opts.amend {
            "Amend commit".to_owned()
        } else {
            let subject: String = message
                .trim()
                .lines()
                .next()
                .unwrap_or("")
                .chars()
                .take(50)
                .collect();
            format!("Commit \u{201c}{subject}\u{201d}")
        };
        self.tracked(label, Scope::moving(Move::Soft), || {
            worktree::commit(&self.git, &self.dir, message, opts)
        })
    }

    pub fn head_message(&self) -> Result<Option<String>> {
        worktree::head_message(&self.git, &self.dir)
    }

    pub fn stash_push(&self, opts: &StashOptions) -> Result<()> {
        self.tracked("Stash changes", Scope::STASH, || {
            worktree::stash_push(&self.git, &self.dir, opts)
        })
    }

    pub fn stash_action(&self, index: u32, oid: &str, action: StashAction) -> Result<()> {
        let label = match action {
            StashAction::Apply => "Apply stash",
            StashAction::Pop => "Pop stash",
            StashAction::Drop => "Drop stash",
        };
        self.tracked(label, Scope::STASH, || {
            worktree::stash_action(&self.git, &self.dir, index, oid, action)
        })
    }

    fn git_dir(&self) -> PathBuf {
        self.repo.to_thread_local().git_dir().to_owned()
    }

    pub fn checkout(&self, target: &CheckoutTarget) -> Result<()> {
        let label = match target {
            CheckoutTarget::Local { name } | CheckoutTarget::Remote { name } => {
                format!("Check out {name}")
            }
            CheckoutTarget::Detached { oid } => format!("Check out {}", undo::short(oid)),
        };
        self.tracked(label, Scope::REFS, || {
            branch::checkout(&self.git, &self.dir, target)
        })
    }

    pub fn create_branch(&self, name: &str, start: &str, checkout: bool) -> Result<()> {
        let label = if checkout {
            format!("Create and check out {name}")
        } else {
            format!("Create branch {name}")
        };
        self.tracked(label, Scope::REFS, || {
            branch::create_branch(&self.git, &self.dir, name, start, checkout)
        })
    }

    pub fn rename_branch(&self, old: &str, new: &str) -> Result<()> {
        self.tracked(format!("Rename {old} to {new}"), Scope::REFS, || {
            branch::rename_branch(&self.git, &self.dir, old, new)
        })
    }

    pub fn delete_branch(&self, name: &str, force: bool) -> Result<()> {
        self.tracked(format!("Delete branch {name}"), Scope::REFS, || {
            branch::delete_branch(&self.git, &self.dir, name, force)
        })
    }

    pub fn set_upstream(&self, name: &str, upstream: Option<&str>) -> Result<()> {
        self.write(|| branch::set_upstream(&self.git, &self.dir, name, upstream))
    }

    pub fn create_tag(&self, name: &str, target: &str, message: Option<&str>) -> Result<()> {
        self.tracked(format!("Create tag {name}"), Scope::REFS, || {
            branch::create_tag(&self.git, &self.dir, name, target, message)
        })
    }

    pub fn delete_tag(&self, name: &str) -> Result<()> {
        self.tracked(format!("Delete tag {name}"), Scope::REFS, || {
            branch::delete_tag(&self.git, &self.dir, name)
        })
    }

    pub fn op_state(&self) -> Option<OpState> {
        sequence::op_state(&self.git_dir())
    }

    pub fn merge(&self, rev: &str, mode: MergeMode) -> Result<OpOutcome> {
        self.tracked_op(format!("Merge {}", undo::short(rev)), || {
            sequence::merge(&self.git, &self.dir, &self.git_dir(), rev, mode)
        })
    }

    pub fn history_plan(&self, oids: Vec<String>) -> Result<HistoryPlan> {
        self.undo_log(|ctx| edit::plan(ctx, &oids))
    }

    pub fn commit_range(&self, from: String, to: String) -> Result<Vec<CommitLine>> {
        edit::range(&self.repo(), &from, &to)
    }

    pub fn edit_history(&self, edit: HistoryEdit) -> Result<Option<String>> {
        self.write(|| {
            let scope = match edit {
                HistoryEdit::Drop { .. } => Scope::REFS,
                _ => Scope::moving(Move::Soft),
            };
            let before = self.undo_log(|ctx| ctx.capture(scope))?;
            let (result, label) = self.undo_log(|ctx| edit::apply(ctx, edit))?;
            self.record(label, scope, before);
            Ok(result)
        })
    }

    /// Rebases HEAD onto `onto`; see [`sequence::rebase`].
    pub fn rebase(
        &self,
        onto: &str,
        interactive: bool,
        rebase_merges: bool,
        autosquash: bool,
    ) -> Result<OpOutcome> {
        self.tracked_op(format!("Rebase onto {}", undo::short(onto)), || {
            sequence::rebase(
                &self.git,
                &self.dir,
                &self.git_dir(),
                onto,
                interactive,
                rebase_merges,
                autosquash,
            )
        })
    }

    /// Cherry-picks (or with `revert`, reverts) commit `oid`.
    pub fn pick(&self, oid: &str, revert: bool) -> Result<OpOutcome> {
        let is_merge = self
            .repo()
            .find_commit(commit::parse_oid(oid)?)
            .map_err(Error::gix)?
            .parent_ids()
            .count()
            > 1;
        let verb = if revert { "Revert" } else { "Cherry-pick" };
        self.tracked_op(format!("{verb} {}", undo::short(oid)), || {
            sequence::pick(&self.git, &self.dir, &self.git_dir(), oid, revert, is_merge)
        })
    }

    pub fn reset(&self, oid: &str, mode: ResetMode) -> Result<()> {
        let (name, scope) = match mode {
            ResetMode::Soft => ("soft", Scope::moving(Move::Soft)),
            ResetMode::Mixed => ("mixed", Scope::moving(Move::Mixed)),
            ResetMode::Hard => ("hard", Scope::FILES),
        };
        self.tracked(
            format!("Reset to {} ({name})", undo::short(oid)),
            scope,
            || sequence::reset(&self.git, &self.dir, oid, mode),
        )
    }

    pub fn op_control(&self, action: OpControl) -> Result<OpOutcome> {
        self.write(|| {
            let out = sequence::control(&self.git, &self.dir, &self.git_dir(), action)?;
            if !out.stopped {
                let pending = self
                    .pending
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .take();
                if let Some((label, before)) = pending.filter(|_| action != OpControl::Abort) {
                    self.record(label, Scope::REFS, before);
                }
            }
            Ok(out)
        })
    }

    pub fn conflict_file(&self, path: &str) -> Result<ConflictFile> {
        conflict::conflict_file(&self.git, &self.dir, path)
    }

    /// Resolves conflicted `path` and stages it.
    pub fn resolve_conflict(&self, path: &str, resolution: &Resolution) -> Result<()> {
        self.write(|| conflict::resolve(&self.git, &self.dir, path, resolution))
    }

    /// Resolves `path` in the configured external merge tool.
    pub fn merge_tool(&self, path: &str) -> Result<()> {
        self.write(|| conflict::merge_tool(&self.git, &self.dir, path))
    }

    pub fn remotes(&self) -> Result<Vec<Remote>> {
        remote::list_remotes(&self.git, &self.dir)
    }

    pub fn add_remote(&self, name: &str, url: &str) -> Result<()> {
        self.write(|| remote::add_remote(&self.git, &self.dir, name, url))
    }

    pub fn remove_remote(&self, name: &str) -> Result<()> {
        self.write(|| remote::remove_remote(&self.git, &self.dir, name))
    }

    pub fn rename_remote(&self, old: &str, new: &str) -> Result<()> {
        self.write(|| remote::rename_remote(&self.git, &self.dir, old, new))
    }

    pub fn set_remote_url(&self, name: &str, url: &str) -> Result<()> {
        self.write(|| remote::set_remote_url(&self.git, &self.dir, name, url))
    }

    pub fn worktrees(&self) -> Result<Vec<Worktree>> {
        worktrees::list(&self.git, &self.dir)
    }

    /// Creates a worktree in the new folder `path`. Not recorded for undo,
    /// which must not delete a branch that is checked out.
    pub fn add_worktree(&self, path: &Path, target: &WorktreeTarget) -> Result<()> {
        self.write(|| worktrees::add(&self.git, &self.dir, path, target))
    }

    pub fn remove_worktree(&self, path: &Path, force: bool) -> Result<()> {
        self.write(|| worktrees::remove(&self.git, &self.dir, path, force))
    }

    pub fn lock_worktree(&self, path: &Path, locked: bool) -> Result<()> {
        self.write(|| worktrees::set_locked(&self.git, &self.dir, path, locked))
    }

    pub fn prune_worktrees(&self) -> Result<()> {
        self.write(|| worktrees::prune(&self.git, &self.dir))
    }

    pub fn submodules(&self) -> Result<Vec<Submodule>> {
        submodule::list(&self.git, &self.dir)
    }

    /// See [`submodule::update`].
    pub fn update_submodules(
        &self,
        paths: &[String],
        latest: bool,
        cancel: &Cancel,
        on_progress: impl FnMut(Progress),
    ) -> Result<String> {
        self.write(|| submodule::update(&self.git, &self.dir, paths, latest, cancel, on_progress))
    }

    pub fn add_submodule(
        &self,
        url: &str,
        path: &str,
        cancel: &Cancel,
        on_progress: impl FnMut(Progress),
    ) -> Result<String> {
        self.write(|| submodule::add(&self.git, &self.dir, url, path, cancel, on_progress))
    }

    pub fn sync_submodule(&self, path: &str) -> Result<()> {
        self.write(|| submodule::sync(&self.git, &self.dir, path))
    }

    pub fn remove_submodule(&self, path: &str) -> Result<()> {
        self.write(|| submodule::remove(&self.git, &self.dir, path))
    }

    /// Whether the repository seems to use Git LFS.
    pub fn uses_lfs(&self) -> bool {
        lfs::in_use(&self.dir, self.repo.to_thread_local().common_dir())
    }

    pub fn lfs_info(&self) -> Result<LfsInfo> {
        lfs::info(&self.git, &self.dir)
    }

    pub fn lfs_install(&self) -> Result<()> {
        self.write(|| lfs::install(&self.git, &self.dir))
    }

    pub fn lfs_track(&self, pattern: &str, lockable: bool) -> Result<()> {
        self.write(|| lfs::track(&self.git, &self.dir, pattern, lockable))
    }

    pub fn lfs_untrack(&self, pattern: &str) -> Result<()> {
        self.write(|| lfs::untrack(&self.git, &self.dir, pattern))
    }

    pub fn lfs_pull(&self, cancel: &Cancel, on_progress: impl FnMut(Progress)) -> Result<String> {
        self.write(|| lfs::pull(&self.git, &self.dir, cancel, on_progress))
    }

    pub fn lfs_locks(
        &self,
        cancel: &Cancel,
        on_progress: impl FnMut(Progress),
    ) -> Result<Vec<LfsLock>> {
        lfs::locks(&self.git, &self.dir, cancel, on_progress)
    }

    pub fn lfs_lock(
        &self,
        path: &str,
        cancel: &Cancel,
        on_progress: impl FnMut(Progress),
    ) -> Result<String> {
        lfs::lock(&self.git, &self.dir, path, cancel, on_progress)
    }

    pub fn lfs_unlock(
        &self,
        id: &str,
        force: bool,
        cancel: &Cancel,
        on_progress: impl FnMut(Progress),
    ) -> Result<String> {
        lfs::unlock(&self.git, &self.dir, id, force, cancel, on_progress)
    }

    // Fetch and push only touch remote-tracking refs and the remote, so they
    // do not take the write lock and never block local work.

    pub fn fetch(
        &self,
        remote: Option<&str>,
        cancel: &Cancel,
        on_progress: impl FnMut(Progress),
    ) -> Result<String> {
        remote::fetch(&self.git, &self.dir, remote, cancel, on_progress)
    }

    pub fn push(
        &self,
        opts: &PushOptions,
        cancel: &Cancel,
        on_progress: impl FnMut(Progress),
    ) -> Result<String> {
        remote::push(&self.git, &self.dir, opts, cancel, on_progress)
    }

    pub fn push_ref(
        &self,
        remote: &str,
        full_name: &str,
        delete: bool,
        cancel: &Cancel,
        on_progress: impl FnMut(Progress),
    ) -> Result<String> {
        remote::push_ref(
            &self.git,
            &self.dir,
            remote,
            full_name,
            delete,
            cancel,
            on_progress,
        )
    }

    /// See [`remote::checkout_pull_request`].
    pub fn checkout_pull_request(
        &self,
        pull: &PullRequestRef<'_>,
        cancel: &Cancel,
        on_progress: impl FnMut(Progress),
    ) -> Result<String> {
        let label = format!("Check out pull request {}", pull.number);
        self.tracked(label, Scope::REFS, || {
            remote::checkout_pull_request(&self.git, &self.dir, pull, cancel, on_progress)
        })
    }

    pub fn pull(
        &self,
        mode: PullMode,
        cancel: &Cancel,
        on_progress: impl FnMut(Progress),
    ) -> Result<OpOutcome> {
        self.tracked_op("Pull", || {
            remote::pull(
                &self.git,
                &self.dir,
                &self.git_dir(),
                mode,
                cancel,
                on_progress,
            )
        })
    }
}
