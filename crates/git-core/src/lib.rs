//! Git engine for Trellis.
//!
//! Reads go through gitoxide (`gix`); writes and config-sensitive operations
//! go through the system `git` CLI. See `docs/ARCHITECTURE.md`.

mod cli;
mod commit;
mod error;
mod history;
mod log;
mod ops;
mod refs;
mod repo;
mod session;

pub use cli::{Git, GitVersion, MIN_GIT_VERSION};
pub use commit::{BlobContent, ChangeStatus, CommitDetails, FileChange, FileDiff, Signature};
pub use error::{Error, Result};
pub use history::{GraphEdge, GraphOptions, GraphRow, GraphSummary, RefKind, RefLabel};
pub use log::{Blame, BlameCommit, BlameLine, FileHistoryEntry};
pub use ops::{Progress, clone_repo, init_repo};
pub use refs::{BranchRef, RefList, StashRef};
pub use repo::{HeadInfo, RepoSummary, open_repo};
pub use session::Session;
