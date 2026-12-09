use std::path::PathBuf;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("git executable not found on PATH")]
    GitNotFound,
    #[error("git {found} is too old; {required} or newer is required")]
    GitTooOld { found: String, required: String },
    #[error("unrecognized `git --version` output: {0}")]
    BadVersion(String),
    #[error("`git {args}` failed with {status}: {stderr}")]
    Command {
        args: String,
        status: String,
        stderr: String,
    },
    #[error("the file or stash changed since it was shown; refresh and try again")]
    Stale,
    /// An action was refused; the message says why.
    #[error("{0}")]
    Refused(String),
    #[error("cancelled")]
    Cancelled,
    #[error("not a git repository: {}", .0.display())]
    NotARepo(PathBuf),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Gix(String),
}

impl Error {
    pub(crate) fn gix(err: impl std::fmt::Display) -> Self {
        Self::Gix(err.to_string())
    }
}
