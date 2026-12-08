use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

use crate::branch::{self, CheckoutTarget};
use crate::cli::{Cancel, Git, Progress};
use crate::commit::{self, BlobContent, CommitDetails, CommitStats, FileDiff};
use crate::conflict::{self, ConflictFile, Resolution};
use crate::error::{Error, Result};
use crate::history::{CommitGraph, GraphOptions, GraphRow, GraphSummary};
use crate::log::{self, Blame, FileHistoryEntry};
use crate::patch::{self, DiffSide, HunkSelection, LineAction, WorkingDiff};
use crate::refs::{self, RefList};
use crate::remote::{self, PullMode, PushOptions, Remote};
use crate::repo::{self, RepoSummary};
use crate::sequence::{self, MergeMode, OpControl, OpOutcome, OpState, ResetMode};
use crate::status::{self, StatusFile, WorkingStatus};
use crate::watcher::{RepoChange, RepoWatcher};
use crate::worktree::{self, CommitOptions, CommitResult, StashAction, StashOptions};

/// Maximum search hits returned at once.
const SEARCH_LIMIT: usize = 5000;

/// An open repository: read access via gix plus the cached commit graph.
pub struct Session {
    repo: gix::ThreadSafeRepository,
    git: Git,
    dir: PathBuf,
    graph: RwLock<Option<Arc<CommitGraph>>>,
    /// Held by every mutating operation so they run one at a time.
    write: Mutex<()>,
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
            git,
            dir,
            graph: RwLock::new(None),
            write: Mutex::new(()),
        };
        Ok((session, summary))
    }

    /// Working tree root, or the git dir for bare repositories.
    pub fn dir(&self) -> &Path {
        &self.dir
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
            .clone()
            .ok_or_else(|| Error::Gix("graph is not loaded".into()))
    }

    pub fn refs(&self) -> Result<RefList> {
        Ok(refs::resolve_refs(&self.repo(), &self.git, &self.dir)?.list)
    }

    /// Re-reads refs and rebuilds the graph.
    pub fn load_graph(&self, opts: &GraphOptions) -> Result<GraphSummary> {
        let repo = self.repo();
        let refs = refs::resolve_refs(&repo, &self.git, &self.dir)?;
        let graph = CommitGraph::load(&repo, &refs, opts)?;
        let summary = graph.summary();
        *self.graph.write().expect("graph lock") = Some(Arc::new(graph));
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

    /// Runs a mutating operation while holding the write lock.
    fn write<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        let _guard = self.write.lock().unwrap_or_else(|e| e.into_inner());
        f()
    }

    pub fn watch(&self, on_change: impl Fn(RepoChange) + Send + 'static) -> Result<RepoWatcher> {
        RepoWatcher::start(self.repo.clone(), on_change)
    }

    pub fn status(&self) -> Result<WorkingStatus> {
        status::status(&self.git, &self.dir)
    }

    pub fn working_diff(
        &self,
        side: DiffSide,
        path: &str,
        old_path: Option<&str>,
    ) -> Result<WorkingDiff> {
        patch::working_diff(&self.git, &self.dir, side, path, old_path)
    }

    pub fn apply_lines(
        &self,
        path: &str,
        old_path: Option<&str>,
        action: LineAction,
        selection: &[HunkSelection],
        diff_id: &str,
    ) -> Result<()> {
        self.write(|| {
            patch::apply_lines(
                &self.git, &self.dir, path, old_path, action, selection, diff_id,
            )
        })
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
        self.write(|| worktree::discard_files(&self.git, &self.dir, files))
    }

    pub fn ignore(&self, pattern: &str) -> Result<()> {
        self.write(|| worktree::ignore(&self.dir, pattern))
    }

    pub fn commit(&self, message: &str, opts: &CommitOptions) -> Result<CommitResult> {
        self.write(|| worktree::commit(&self.git, &self.dir, message, opts))
    }

    pub fn head_message(&self) -> Result<Option<String>> {
        worktree::head_message(&self.git, &self.dir)
    }

    pub fn stash_push(&self, opts: &StashOptions) -> Result<()> {
        self.write(|| worktree::stash_push(&self.git, &self.dir, opts))
    }

    pub fn stash_action(&self, index: u32, oid: &str, action: StashAction) -> Result<()> {
        self.write(|| worktree::stash_action(&self.git, &self.dir, index, oid, action))
    }

    fn git_dir(&self) -> PathBuf {
        self.repo.to_thread_local().git_dir().to_owned()
    }

    pub fn checkout(&self, target: &CheckoutTarget) -> Result<()> {
        self.write(|| branch::checkout(&self.git, &self.dir, target))
    }

    pub fn create_branch(&self, name: &str, start: &str, checkout: bool) -> Result<()> {
        self.write(|| branch::create_branch(&self.git, &self.dir, name, start, checkout))
    }

    pub fn rename_branch(&self, old: &str, new: &str) -> Result<()> {
        self.write(|| branch::rename_branch(&self.git, &self.dir, old, new))
    }

    pub fn delete_branch(&self, name: &str, force: bool) -> Result<()> {
        self.write(|| branch::delete_branch(&self.git, &self.dir, name, force))
    }

    pub fn set_upstream(&self, name: &str, upstream: Option<&str>) -> Result<()> {
        self.write(|| branch::set_upstream(&self.git, &self.dir, name, upstream))
    }

    pub fn create_tag(&self, name: &str, target: &str, message: Option<&str>) -> Result<()> {
        self.write(|| branch::create_tag(&self.git, &self.dir, name, target, message))
    }

    pub fn delete_tag(&self, name: &str) -> Result<()> {
        self.write(|| branch::delete_tag(&self.git, &self.dir, name))
    }

    pub fn op_state(&self) -> Option<OpState> {
        sequence::op_state(&self.git_dir())
    }

    pub fn merge(&self, rev: &str, mode: MergeMode) -> Result<OpOutcome> {
        self.write(|| sequence::merge(&self.git, &self.dir, &self.git_dir(), rev, mode))
    }

    /// Rebases HEAD onto `onto`; see [`sequence::rebase`].
    pub fn rebase(&self, onto: &str, interactive: bool, rebase_merges: bool) -> Result<OpOutcome> {
        self.write(|| {
            sequence::rebase(
                &self.git,
                &self.dir,
                &self.git_dir(),
                onto,
                interactive,
                rebase_merges,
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
        self.write(|| sequence::pick(&self.git, &self.dir, &self.git_dir(), oid, revert, is_merge))
    }

    pub fn reset(&self, oid: &str, mode: ResetMode) -> Result<()> {
        self.write(|| sequence::reset(&self.git, &self.dir, oid, mode))
    }

    pub fn op_control(&self, action: OpControl) -> Result<OpOutcome> {
        self.write(|| sequence::control(&self.git, &self.dir, &self.git_dir(), action))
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

    pub fn pull(
        &self,
        mode: PullMode,
        cancel: &Cancel,
        on_progress: impl FnMut(Progress),
    ) -> Result<OpOutcome> {
        self.write(|| {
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
