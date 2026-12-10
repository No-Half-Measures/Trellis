//! GitHub and GitLab: sign-in and the API calls Trellis makes.
//!
//! Everything here blocks. Tokens are only ever sent to the server of the
//! account they belong to.

mod auth;
mod client;
mod pulls;
mod remote;
mod statuses;

use serde::{Deserialize, Serialize};

pub use auth::{DeviceCode, Token, client_id, device_login, refresh};
pub use client::Client;
pub use pulls::{NewPullRequest, PullRequest};
pub use remote::{RemoteRepo, parse_remote, server_url};
pub use statuses::{CommitState, CommitStatus};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Provider {
    GitHub,
    GitLab,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The server does not accept the token (any more).
    #[error("The server rejected the sign-in. Sign in again under Hosting accounts.")]
    Unauthorized,
    /// The server refused the request; the message is its own.
    #[error("{0}")]
    Api(String),
    #[error("Could not reach the server: {0}")]
    Network(String),
    #[error("cancelled")]
    Cancelled,
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

impl From<reqwest::Error> for Error {
    fn from(err: reqwest::Error) -> Self {
        use std::error::Error as _;
        // The innermost cause says what went wrong, such as a bad certificate.
        let err = err.without_url();
        let mut message = err.to_string();
        let mut source = err.source();
        while let Some(cause) = source {
            message = cause.to_string();
            source = cause.source();
        }
        Self::Network(message)
    }
}
