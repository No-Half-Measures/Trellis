use std::time::Duration;

use reqwest::blocking::{RequestBuilder, Response};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::{Error, Provider, Result};

pub(crate) fn http() -> Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder()
        .user_agent("Trellis")
        .timeout(Duration::from_secs(30))
        .build()?)
}

/// Calls one server's API as one user.
pub struct Client {
    http: reqwest::blocking::Client,
    pub(crate) provider: Provider,
    /// Where its web pages are.
    pub(crate) server: String,
    /// Such as `https://api.github.com` or `https://gitlab.com/api/v4`.
    api: String,
    token: String,
}

impl Client {
    /// `server` is a [`crate::server_url`].
    pub fn new(provider: Provider, server: &str, token: String) -> Result<Self> {
        let host = server.strip_prefix("https://").unwrap_or(server);
        let api = match provider {
            Provider::GitHub if host == "github.com" || host.ends_with(".ghe.com") => {
                format!("https://api.{host}")
            }
            Provider::GitHub => format!("{server}/api/v3"),
            Provider::GitLab => format!("{server}/api/v4"),
        };
        Ok(Self {
            http: http()?,
            provider,
            server: server.to_owned(),
            api,
            token,
        })
    }

    fn send<T: DeserializeOwned>(&self, request: RequestBuilder) -> Result<T> {
        // GitLab takes personal tokens this way too. Unlike its own header,
        // this one is dropped when a redirect leads to another host.
        let response = request.bearer_auth(&self.token).send()?;
        check(response)?.json().map_err(|e| {
            Error::Api(format!(
                "Unexpected answer from the server: {}",
                e.without_url()
            ))
        })
    }

    pub(crate) fn get<T: DeserializeOwned>(&self, path: &str, query: &[(&str, &str)]) -> Result<T> {
        self.send(self.http.get(format!("{}/{path}", self.api)).query(query))
    }

    pub(crate) fn post<T: DeserializeOwned>(&self, path: &str, body: &Value) -> Result<T> {
        self.send(self.http.post(format!("{}/{path}", self.api)).json(body))
    }

    /// GitHub only.
    pub(crate) fn graphql<T: DeserializeOwned>(&self, body: &Value) -> Result<T> {
        // `https://api.github.com/graphql`, or `/api/graphql` on other servers.
        let root = self.api.trim_end_matches("/v3");
        self.send(self.http.post(format!("{root}/graphql")).json(body))
    }

    /// The user name the token belongs to.
    pub fn login(&self) -> Result<String> {
        #[derive(Deserialize)]
        struct User {
            #[serde(alias = "username")]
            login: String,
        }
        Ok(self.get::<User>("user", &[])?.login)
    }
}

fn check(response: Response) -> Result<Response> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return Err(Error::Unauthorized);
    }
    let body: Value = response.json().unwrap_or_default();
    Err(Error::Api(match error_text(&body) {
        Some(text) => format!("{text} ({status})"),
        None => format!("The server answered with {status}."),
    }))
}

/// The messages in an error body: a string, a list, or lists by field, under
/// `message` and, on GitHub, `errors`.
pub(crate) fn error_text(body: &Value) -> Option<String> {
    fn collect(value: &Value, out: &mut Vec<String>) {
        match value {
            Value::String(s) => out.push(s.clone()),
            Value::Array(items) => items.iter().for_each(|v| collect(v, out)),
            Value::Object(map) => match map.get("message") {
                Some(message) => collect(message, out),
                None => map.iter().for_each(|(field, v)| {
                    let mut inner = Vec::new();
                    collect(v, &mut inner);
                    out.extend(inner.into_iter().map(|m| format!("{field} {m}")));
                }),
            },
            _ => {}
        }
    }
    let mut out = Vec::new();
    for key in ["message", "errors", "error_description", "error"] {
        collect(&body[key], &mut out);
    }
    (!out.is_empty()).then(|| out.join(": "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_error_messages() {
        let text = |v| error_text(&v);
        assert_eq!(
            text(json!({"message": "Validation Failed", "errors": [{"message": "No commits"}]})),
            Some("Validation Failed: No commits".into())
        );
        assert_eq!(
            text(json!({"message": ["Already exists"]})),
            Some("Already exists".into())
        );
        assert_eq!(
            text(json!({"message": {"title": ["is too long"]}})),
            Some("title is too long".into())
        );
        assert_eq!(text(Value::Null), None);
    }
}
