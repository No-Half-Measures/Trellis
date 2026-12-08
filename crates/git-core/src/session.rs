use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use crate::cli::Git;
use crate::commit::{self, BlobContent, CommitDetails, FileDiff};
use crate::error::{Error, Result};
use crate::history::{CommitGraph, GraphOptions, GraphRow, GraphSummary};
use crate::log::{self, Blame, FileHistoryEntry};
use crate::refs::{self, RefList};
use crate::repo::{self, RepoSummary};

/// Maximum search hits returned at once.
const SEARCH_LIMIT: usize = 5000;

/// An open repository: read access via gix plus the cached commit graph.
pub struct Session {
    repo: gix::ThreadSafeRepository,
    git: Git,
    dir: PathBuf,
    graph: RwLock<Option<Arc<CommitGraph>>>,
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
}
