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
    /// The data the action was based on changed; refresh and retry.
    Stale,
    /// The action was refused; the message explains why.
    Refused,
    /// The user cancelled the operation.
    Cancelled,
    Internal,
}

impl IpcError {
    pub fn internal(message: impl Into<String>) -> Self {
        Self {
            kind: ErrorKind::Internal,
            message: message.into(),
            stderr: None,
        }
    }

    /// Git was missing or too old at startup; `message` says which.
    pub fn git_unavailable(message: String) -> Self {
        Self {
            kind: ErrorKind::GitNotFound,
            message,
            stderr: None,
        }
    }
}

impl From<std::io::Error> for IpcError {
    fn from(err: std::io::Error) -> Self {
        Self::internal(err.to_string())
    }
}

impl From<hosting::Error> for IpcError {
    fn from(err: hosting::Error) -> Self {
        let mut ipc = Self::internal(err.to_string());
        if matches!(err, hosting::Error::Cancelled) {
            ipc.kind = ErrorKind::Cancelled;
        }
        ipc
    }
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
            E::Stale => (ErrorKind::Stale, None),
            E::Cancelled => (ErrorKind::Cancelled, None),
            E::Refused(_) => (ErrorKind::Refused, None),
            E::BadVersion(_) | E::Io(_) | E::Gix(_) => (ErrorKind::Internal, None),
        };
        Self {
            kind,
            message,
            stderr,
        }
    }
}
