//! Hosting accounts. The list is in the app settings; the tokens are in
//! Windows Credential Manager and never leave the backend.

use std::sync::{Mutex, MutexGuard};

use hosting::{Client, Provider, Token};
use keyring::v1::{Entry, Error};
use serde::{Deserialize, Serialize};

use crate::error::IpcError;

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    /// `login@host`
    pub id: String,
    pub provider: Provider,
    /// The server, such as `https://github.com`.
    pub url: String,
    pub login: String,
}

/// Held while changing stored tokens. Each refresh token works only once, and
/// signing out must not be undone by a refresh that finishes later.
static STORE: Mutex<()> = Mutex::new(());

fn lock() -> MutexGuard<'static, ()> {
    STORE.lock().unwrap_or_else(|e| e.into_inner())
}

fn entry(id: &str) -> Result<Entry, IpcError> {
    Entry::new("Trellis", id).map_err(store_error)
}

fn store_error(err: Error) -> IpcError {
    IpcError::internal(format!("Windows Credential Manager: {err}"))
}

fn save(id: &str, token: &Token) -> Result<(), IpcError> {
    let json = serde_json::to_vec(token).map_err(|e| IpcError::internal(e.to_string()))?;
    entry(id)?.set_secret(&json).map_err(store_error)
}

fn load(id: &str) -> Result<Token, IpcError> {
    match entry(id)?.get_secret() {
        // A damaged entry is as good as none.
        Ok(json) => serde_json::from_slice(&json).map_err(|_| hosting::Error::Unauthorized.into()),
        Err(Error::NoEntry) => Err(hosting::Error::Unauthorized.into()),
        Err(err) => Err(store_error(err)),
    }
}

/// Deletes the stored token, if there is one.
pub fn forget(id: &str) -> Result<(), IpcError> {
    let _guard = lock();
    match entry(id)?.delete_credential() {
        Ok(()) | Err(Error::NoEntry) => Ok(()),
        Err(err) => Err(store_error(err)),
    }
}

/// Finds out whose token it is and stores it.
pub fn sign_in(provider: Provider, url: String, token: &Token) -> Result<Account, IpcError> {
    let login = Client::new(provider, &url, token.access.clone())?
        .login()
        .map_err(|e| match e {
            hosting::Error::Unauthorized => {
                hosting::Error::Api("The server did not accept this token.".into())
            }
            e => e,
        })?;
    let host = url.split_once("://").map_or(url.as_str(), |(_, h)| h);
    let account = Account {
        id: format!("{login}@{host}"),
        provider,
        login,
        url,
    };
    let _guard = lock();
    save(&account.id, token)?;
    Ok(account)
}

/// An API client for `account`, with its token refreshed if needed.
pub fn client(account: &Account) -> Result<Client, IpcError> {
    let mut token = load(&account.id)?;
    if token.needs_refresh() {
        let _guard = lock();
        // Another call may have changed it while this one waited.
        token = load(&account.id)?;
        if let (true, Some(refresh)) = (token.needs_refresh(), &token.refresh) {
            let client_id =
                hosting::client_id(account.provider).ok_or(hosting::Error::Unauthorized)?;
            token = hosting::refresh(&account.url, client_id, refresh)?;
            save(&account.id, &token)?;
        }
    }
    Ok(Client::new(account.provider, &account.url, token.access)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_stored_and_forgotten() {
        let id = format!("trellis-test-{}@example.invalid", std::process::id());
        assert!(load(&id).is_err());
        let token = Token {
            access: "a".into(),
            refresh: Some("r".into()),
            expires: Some(5),
        };
        save(&id, &token).unwrap();
        assert!(load(&id).unwrap() == token);
        forget(&id).unwrap();
        forget(&id).unwrap();
        assert!(load(&id).is_err());
    }
}
