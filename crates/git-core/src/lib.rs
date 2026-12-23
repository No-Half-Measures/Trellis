//! Git engine for Trellis.
//!
//! Reads go through gitoxide (`gix`); writes and config-sensitive operations
//! go through the system `git` CLI. See `docs/ARCHITECTURE.md`.

mod branch;
mod cli;
mod coauthor;
mod commit;
mod compare;
mod conflict;
mod edit;
mod error;
mod history;
mod identity;
mod lfs;
mod log;
mod ops;
mod patch;
mod refs;
mod remote;
mod repo;
mod sequence;
mod session;
mod status;
mod submodule;
mod undo;
mod watcher;
mod worktree;
mod worktrees;

pub use branch::CheckoutTarget;
pub use cli::{Cancel, Git, GitVersion, Helper, MIN_GIT_VERSION, Progress};
pub use coauthor::{AiTool, CoAuthor};
pub use commit::{
    BlobContent, ChangeStatus, CommitDetails, CommitStats, FileChange, FileDiff, FileStat,
    Signature,
};
pub use compare::Comparison;
pub use conflict::{ConflictFile, MergeChunk, Resolution};
pub use edit::{CommitLine, HistoryEdit, HistoryPlan};
pub use error::{Error, Result};
pub use history::{GraphEdge, GraphOptions, GraphRow, GraphSummary, RefKind, RefLabel};
pub use identity::{Identity, Signing, SigningFormat};
pub use lfs::{LfsFile, LfsInfo, LfsLock, LfsPattern};
pub use log::{Blame, BlameCommit, BlameLine, FileHistoryEntry};
pub use ops::{clone_repo, init_repo};
pub use patch::{
    DiffLine, DiffSide, Hunk, HunkSelection, LfsChange, LineAction, LineKind, SubmoduleChange,
    WorkingDiff, WorkingTexts,
};
pub use refs::{BranchRef, RefList, StashRef, Upstream};
pub use remote::{PullMode, PullRequestRef, PushOptions, Remote};
pub use repo::{HeadInfo, RepoSummary, open_repo};
pub use sequence::{MergeMode, OpControl, OpKind, OpOutcome, OpState, ResetMode};
pub use session::Session;
pub use status::{FileStatus, StatusFile, WorkingStatus};
pub use submodule::{Submodule, SubmoduleState};
pub use undo::{UndoEntry, UndoState};
pub use watcher::{RepoChange, RepoWatcher};
pub use worktree::{CommitOptions, CommitResult, StashAction, StashOptions};
pub use worktrees::{Worktree, WorktreeTarget};
