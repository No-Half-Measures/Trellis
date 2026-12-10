//! Who commits are made as, applied per command or written to `.git/config`.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::cli::Git;
use crate::error::{Error, Result};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Identity {
    pub name: String,
    pub email: String,
    /// Signs every commit. `None` leaves signing to git's own config.
    pub signing: Option<Signing>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Signing {
    /// A GPG key id, or the path of an SSH key.
    pub key: String,
    pub format: SigningFormat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum SigningFormat {
    Gpg,
    Ssh,
}

const SIGNING_KEYS: [&str; 3] = ["user.signingkey", "gpg.format", "commit.gpgsign"];

impl Identity {
    fn signing_config(&self) -> Option<[(&'static str, &str); 3]> {
        let s = self.signing.as_ref()?;
        let format = match s.format {
            SigningFormat::Gpg => "openpgp",
            SigningFormat::Ssh => "ssh",
        };
        let [key, gpg_format, sign] = SIGNING_KEYS;
        Some([(key, s.key.as_str()), (gpg_format, format), (sign, "true")])
    }

    /// `key=value` settings for `git -c`. `author.*` and `committer.*` are
    /// included because they win over `user.*`.
    pub(crate) fn overrides(&self) -> Vec<String> {
        let mut out = Vec::new();
        for section in ["user", "author", "committer"] {
            out.push(format!("{section}.name={}", self.name));
            out.push(format!("{section}.email={}", self.email));
        }
        for (key, value) in self.signing_config().into_iter().flatten() {
            out.push(format!("{key}={value}"));
        }
        out
    }
}

/// The `Name <email>` new commits get, if git knows one.
pub(crate) fn current(git: &Git, dir: &Path) -> Option<String> {
    let out = git.run(dir, ["var", "GIT_AUTHOR_IDENT"]).ok()?;
    let ident = String::from_utf8_lossy(&out.stdout);
    let end = ident.rfind('>')?;
    Some(ident[..=end].to_owned())
}

/// Stores `identity` in the repository's own config, replacing its signing
/// settings too.
pub(crate) fn write_config(git: &Git, dir: &Path, identity: &Identity) -> Result<()> {
    let set = |key: &str, value: &str| {
        git.run(
            dir,
            [
                "config",
                "--local",
                "--replace-all",
                "--end-of-options",
                key,
                value,
            ],
        )
    };
    set("user.name", &identity.name)?;
    set("user.email", &identity.email)?;
    match identity.signing_config() {
        Some(config) => {
            for (key, value) in config {
                set(key, value)?;
            }
        }
        None => {
            for key in SIGNING_KEYS {
                match git.run(dir, ["config", "--local", "--unset-all", key]) {
                    // Exit code 5: the key was not set.
                    Err(Error::Command { status, .. }) if status.ends_with(": 5") => {}
                    other => {
                        other?;
                    }
                }
            }
        }
    }
    Ok(())
}
