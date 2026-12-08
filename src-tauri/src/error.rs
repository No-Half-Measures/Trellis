use serde::Serialize;

/// Error shape sent to the frontend for every failed command.
#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct IpcError {
    pub kind: ErrorKind,
    pub message: String,
    /// Git's stderr, when a git subprocess failed.
    pub stderr: Option<String>,
}

#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ErrorKind {
    GitNotFound,
    GitTooOld,
    NotARepo,
    Command,
    Internal,
}

impl From<git_core::Error> for IpcError {
    fn from(err: git_core::Error) -> Self {
        use git_core::Error as E;
        let message = err.to_string();
        let (kind, stderr) = match err {
            E::GitNotFound => (ErrorKind::GitNotFound, None),
            E::GitTooOld { .. } => (ErrorKind::GitTooOld, None),
            E::NotARepo(_) => (ErrorKind::NotARepo, None),
            E::Command { stderr, .. } => (ErrorKind::Command, Some(stderr)),
            E::BadVersion(_) | E::Io(_) | E::Gix(_) => (ErrorKind::Internal, None),
        };
        Self {
            kind,
            message,
            stderr,
        }
    }
}
