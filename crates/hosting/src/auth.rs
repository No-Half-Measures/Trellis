//! The OAuth device flow (RFC 8628): the user enters a code in the browser
//! while the app waits for the token.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::client::http;
use crate::{Error, Provider, Result};

/// What is stored for an account. Never sent to the frontend.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Token {
    pub access: String,
    /// Present when `access` expires.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh: Option<String>,
    /// Seconds since the Unix epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<u64>,
}

impl Token {
    /// A personal access token, which is used until the server rejects it.
    pub fn personal(access: String) -> Self {
        Self {
            access,
            refresh: None,
            expires: None,
        }
    }

    /// Whether it runs out within a minute and can be refreshed.
    pub fn needs_refresh(&self) -> bool {
        self.refresh.is_some() && self.expires.is_some_and(|t| t <= now() + 60)
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// What the user needs to finish signing in.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DeviceCode {
    pub user_code: String,
    pub url: String,
}

/// The id of Trellis's OAuth app on github.com or gitlab.com, set when
/// building. Such ids are public. Without one, only tokens work.
pub fn client_id(provider: Provider) -> Option<&'static str> {
    match provider {
        Provider::GitHub => option_env!("TRELLIS_GITHUB_CLIENT_ID"),
        Provider::GitLab => option_env!("TRELLIS_GITLAB_CLIENT_ID"),
    }
    .filter(|id| !id.is_empty())
}

#[derive(Deserialize)]
struct DeviceResponse {
    device_code: String,
    user_code: String,
    verification_uri: String,
    expires_in: u64,
    interval: Option<u64>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct TokenResponse {
    access_token: Option<String>,
    refresh_token: Option<String>,
    expires_in: Option<u64>,
    error: Option<String>,
    error_description: Option<String>,
}

impl TokenResponse {
    fn token(self) -> Result<Token> {
        match self.access_token {
            Some(access) => Ok(Token {
                access,
                refresh: self.refresh_token,
                expires: self.expires_in.map(|s| now() + s),
            }),
            None => Err(Error::Api(
                self.error_description
                    .or(self.error)
                    .unwrap_or_else(|| "The server sent no token.".into()),
            )),
        }
    }
}

fn post<T: serde::de::DeserializeOwned>(url: &str, form: &[(&str, &str)]) -> Result<T> {
    let response = http()?
        .post(url)
        .header("Accept", "application/json")
        .form(form)
        .send()?;
    let status = response.status();
    // OAuth errors are JSON too, on GitHub even with status 200.
    let body = response.bytes()?;
    serde_json::from_slice(&body).map_err(|_| {
        let error: TokenResponse = serde_json::from_slice(&body).unwrap_or_default();
        Error::Api(
            error
                .error_description
                .or(error.error)
                .unwrap_or_else(|| format!("The server answered with {status}.")),
        )
    })
}

/// Signs in to `server`. `on_code` gets what to show the user; then this
/// waits until they finish, the code expires or `cancelled` returns true.
pub fn device_login(
    provider: Provider,
    server: &str,
    client_id: &str,
    on_code: impl FnOnce(DeviceCode),
    cancelled: impl Fn() -> bool,
) -> Result<Token> {
    let (code_url, token_url, scope) = match provider {
        Provider::GitHub => ("login/device/code", "login/oauth/access_token", "repo"),
        Provider::GitLab => ("oauth/authorize_device", "oauth/token", "api"),
    };
    let device: DeviceResponse = post(
        &format!("{server}/{code_url}"),
        &[("client_id", client_id), ("scope", scope)],
    )?;
    on_code(DeviceCode {
        user_code: device.user_code,
        url: device.verification_uri,
    });

    let deadline = Instant::now() + Duration::from_secs(device.expires_in);
    let mut interval = device.interval.unwrap_or(5);
    loop {
        let next = Instant::now() + Duration::from_secs(interval);
        while Instant::now() < next {
            if cancelled() {
                return Err(Error::Cancelled);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        if Instant::now() > deadline {
            return Err(Error::Api("The code expired. Try again.".into()));
        }
        let answer: TokenResponse = match post(
            &format!("{server}/{token_url}"),
            &[
                ("client_id", client_id),
                ("device_code", &device.device_code),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ],
        ) {
            // The user may be offline for a moment while they sign in.
            Err(Error::Network(_)) => continue,
            answer => answer?,
        };
        match answer.error.as_deref() {
            Some("authorization_pending") => {}
            Some("slow_down") => interval += 5,
            Some("access_denied") => {
                return Err(Error::Api("The sign-in was declined.".into()));
            }
            Some("expired_token") => {
                return Err(Error::Api("The code expired. Try again.".into()));
            }
            _ if cancelled() => return Err(Error::Cancelled),
            _ => return answer.token(),
        }
    }
}

/// Exchanges an expiring GitLab token for a new one. The old one stops
/// working, so the result must be stored.
pub fn refresh(server: &str, client_id: &str, refresh_token: &str) -> Result<Token> {
    let answer: TokenResponse = post(
        &format!("{server}/oauth/token"),
        &[
            ("client_id", client_id),
            ("refresh_token", refresh_token),
            ("grant_type", "refresh_token"),
        ],
    )?;
    if answer.error.as_deref() == Some("invalid_grant") {
        return Err(Error::Unauthorized);
    }
    answer.token()
}
