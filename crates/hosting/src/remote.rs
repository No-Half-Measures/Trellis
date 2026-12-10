use reqwest::Url;

use crate::{Error, Result};

/// A repository on a hosting server, from a remote's URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteRepo {
    pub host: String,
    /// The web port, if the URL has one.
    port: Option<u16>,
    /// `owner/repo`, or `group/subgroup/repo` on GitLab.
    pub path: String,
}

impl RemoteRepo {
    /// Whether it is on the server at `server`, a [`server_url`].
    pub fn is_on(&self, server: &str) -> bool {
        Url::parse(server).is_ok_and(|url| {
            url.host_str()
                .is_some_and(|h| h.eq_ignore_ascii_case(&self.host))
                && (self.port.is_none() || self.port == url.port())
        })
    }
}

/// Parses `https://host/owner/repo.git`, `ssh://git@host/owner/repo` and
/// `git@host:owner/repo`. Local paths and other schemes give `None`.
pub fn parse_remote(url: &str) -> Option<RemoteRepo> {
    let url = url.trim();
    let (host, port, path) = if url.contains("://") {
        let url = Url::parse(url).ok()?;
        let port = match url.scheme() {
            "https" | "http" => url.port(),
            // An SSH port says nothing about the web server.
            "ssh" | "git+ssh" => None,
            _ => return None,
        };
        (url.host_str()?.to_owned(), port, url.path().to_owned())
    } else {
        let (host, path) = url.split_once(':')?;
        let host = host.rsplit('@').next()?;
        // One letter is a Windows drive.
        if host.len() < 2 || host.contains(['/', '\\']) {
            return None;
        }
        (host.to_owned(), None, path.to_owned())
    };
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    // The path becomes part of API URLs; both providers allow only these.
    let valid = |part: &str| {
        !matches!(part, "" | "." | "..")
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    if !path.split('/').all(valid) || !path.contains('/') {
        return None;
    }
    let host = match host.to_ascii_lowercase().as_str() {
        // These serve SSH on port 443.
        "ssh.github.com" | "www.github.com" => "github.com".to_owned(),
        "altssh.gitlab.com" => "gitlab.com".to_owned(),
        other => other.to_owned(),
    };
    Some(RemoteRepo {
        host,
        port,
        path: path.to_owned(),
    })
}

/// Normalizes a server address typed by the user to `https://host[:port]`.
/// Plain HTTP, which would expose the token, is only allowed to this computer.
pub fn server_url(input: &str) -> Result<String> {
    let input = input.trim();
    let invalid = || Error::Api(format!("{input:?} is not a server address"));
    let url = if input.contains("://") {
        Url::parse(input)
    } else {
        Url::parse(&format!("https://{input}"))
    }
    .map_err(|_| invalid())?;
    let host = url.host_str().ok_or_else(invalid)?;
    let local = matches!(host, "localhost" | "127.0.0.1" | "[::1]");
    if url.scheme() != "https" && !(local && url.scheme() == "http") {
        return Err(Error::Api("The server address must use https.".into()));
    }
    Ok(url.origin().ascii_serialization())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_remote_urls() {
        for url in [
            "https://github.com/Owner/repo.git",
            "https://user:secret@github.com/Owner/repo",
            "git@github.com:Owner/repo.git",
            "ssh://git@github.com:22/Owner/repo.git/",
            "ssh://git@ssh.github.com:443/Owner/repo.git",
            "GitHub.com:/Owner/repo",
        ] {
            let r = parse_remote(url).unwrap_or_else(|| panic!("{url}"));
            assert_eq!(
                (r.host.as_str(), r.path.as_str()),
                ("github.com", "Owner/repo")
            );
            assert!(r.is_on("https://github.com"));
        }
        let nested = parse_remote("git@gitlab.com:group/sub/repo.git").unwrap();
        assert_eq!(nested.path, "group/sub/repo");
        for url in [
            "C:/repos/a/b",
            r"C:\repos\a",
            "../a/b",
            "/srv/git:x/y",
            "file:///srv/a/b",
            "https://github.com/only-owner",
            "https://github.com/a//b",
            "git@host:../../x",
            "git@github.com:a/b?c=d",
            "https://github.com/a/b%2Fc",
        ] {
            assert_eq!(parse_remote(url), None, "{url}");
        }
    }

    #[test]
    fn matches_servers_by_host_and_web_port() {
        let server = "https://git.example.com:8443";
        let on = |url: &str| parse_remote(url).unwrap().is_on(server);
        assert!(on("https://git.example.com:8443/a/b"));
        assert!(on("ssh://git@git.example.com:2222/a/b"));
        assert!(!on("https://git.example.com:9000/a/b"));
        assert!(!on("https://git.example.com.evil.test/a/b"));
    }

    #[test]
    fn normalizes_server_addresses() {
        let ok = |s| server_url(s).unwrap();
        assert_eq!(ok("gitlab.example.com"), "https://gitlab.example.com");
        assert_eq!(
            ok("https://Git.Example.com:8443/x/"),
            "https://git.example.com:8443"
        );
        assert_eq!(ok("http://localhost:3000"), "http://localhost:3000");
        assert!(server_url("http://gitlab.example.com").is_err());
        assert!(server_url("").is_err());
    }
}
