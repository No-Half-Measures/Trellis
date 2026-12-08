//! Git engine for Trellis.
//!
//! Reads go through gitoxide (`gix`); writes and config-sensitive operations
//! go through the system `git` CLI. See `docs/ARCHITECTURE.md`.

mod cli;
mod error;
mod repo;

pub use cli::{Git, GitVersion, MIN_GIT_VERSION};
pub use error::{Error, Result};
pub use repo::{HeadInfo, RepoSummary, open_repo};
