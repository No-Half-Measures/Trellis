//! The client against a small local HTTP server with canned answers.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use hosting::{Client, CommitState, Error, NewPullRequest, Provider, Token, device_login, refresh};

/// Serves `answers` in order and records each request.
struct Server {
    url: String,
    requests: Arc<Mutex<Vec<Request>>>,
}

#[derive(Clone)]
struct Request {
    /// `GET /path?query`
    line: String,
    authorization: Option<String>,
    body: String,
}

impl Server {
    fn start(answers: &[(u16, &str)]) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = requests.clone();
        let mut answers: VecDeque<(u16, String)> =
            answers.iter().map(|(s, b)| (*s, (*b).to_owned())).collect();
        std::thread::spawn(move || {
            while let Some((status, answer)) = answers.pop_front() {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let (mut length, mut authorization) = (0, None);
                loop {
                    let mut header = String::new();
                    reader.read_line(&mut header).unwrap();
                    let Some((name, value)) = header.trim().split_once(": ") else {
                        break;
                    };
                    match name.to_ascii_lowercase().as_str() {
                        "content-length" => length = value.parse().unwrap(),
                        "authorization" => authorization = Some(value.to_owned()),
                        _ => {}
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                log.lock().unwrap().push(Request {
                    line: line.trim().trim_end_matches(" HTTP/1.1").to_owned(),
                    authorization,
                    body: String::from_utf8(body).unwrap(),
                });
                write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                    answer.len()
                )
                .unwrap();
            }
        });
        Self { url, requests }
    }

    fn client(&self, provider: Provider) -> Client {
        Client::new(provider, &self.url, "tok".into()).unwrap()
    }

    fn requests(&self) -> Vec<Request> {
        self.requests.lock().unwrap().clone()
    }
}

#[test]
fn finds_the_token_owner() {
    let s = Server::start(&[(200, r#"{"login":"ann"}"#), (200, r#"{"username":"bo"}"#)]);
    assert_eq!(s.client(Provider::GitHub).login().unwrap(), "ann");
    assert_eq!(s.client(Provider::GitLab).login().unwrap(), "bo");
    let requests = s.requests();
    assert_eq!(requests[0].line, "GET /api/v3/user");
    assert_eq!(requests[1].line, "GET /api/v4/user");
    assert_eq!(requests[1].authorization.as_deref(), Some("Bearer tok"));
}

#[test]
fn reports_rejections() {
    let s = Server::start(&[(401, "{}"), (403, r#"{"message":"No access"}"#)]);
    let c = s.client(Provider::GitHub);
    assert!(matches!(c.login(), Err(Error::Unauthorized)));
    assert_eq!(
        c.login().unwrap_err().to_string(),
        "No access (403 Forbidden)"
    );
}

const CODE: &str = r#"{"device_code":"dev","user_code":"AB-12",
    "verification_uri":"https://example.test/device","expires_in":60,"interval":0}"#;

#[test]
fn device_login_waits_for_approval() {
    let s = Server::start(&[
        (200, CODE),
        (200, r#"{"error":"authorization_pending"}"#),
        (400, r#"{"error":"authorization_pending"}"#),
        (
            200,
            r#"{"access_token":"a","refresh_token":"r","expires_in":7200}"#,
        ),
    ]);
    let mut shown = None;
    let token = device_login(
        Provider::GitLab,
        &s.url,
        "id",
        |code| shown = Some(code),
        || false,
    )
    .unwrap();
    assert_eq!(shown.unwrap().user_code, "AB-12");
    assert_eq!(
        (token.access.as_str(), token.refresh.as_deref()),
        ("a", Some("r"))
    );
    assert!(!token.needs_refresh());
    let requests = s.requests();
    assert_eq!(requests[0].line, "POST /oauth/authorize_device");
    assert!(requests[3].body.contains("device_code=dev"));
}

#[test]
fn device_login_stops_when_declined_or_cancelled() {
    let login = |s: &Server, cancelled| {
        device_login(Provider::GitHub, &s.url, "id", |_| {}, move || cancelled).err()
    };
    let s = Server::start(&[(200, CODE), (200, r#"{"error":"access_denied"}"#)]);
    assert!(matches!(login(&s, false), Some(Error::Api(_))));
    let s = Server::start(&[(200, CODE), (200, r#"{"access_token":"a"}"#)]);
    assert!(matches!(login(&s, true), Some(Error::Cancelled)));
    let s = Server::start(&[(
        401,
        r#"{"error":"invalid_client","error_description":"Unknown app"}"#,
    )]);
    assert_eq!(login(&s, false).unwrap().to_string(), "Unknown app");
}

#[test]
fn refreshes_tokens() {
    let s = Server::start(&[
        (
            200,
            r#"{"access_token":"new","refresh_token":"r2","expires_in":0}"#,
        ),
        (400, r#"{"error":"invalid_grant"}"#),
    ]);
    let token = refresh(&s.url, "id", "r1").unwrap();
    assert_eq!(token.refresh.as_deref(), Some("r2"));
    assert!(token.needs_refresh());
    assert!(matches!(
        refresh(&s.url, "id", "r1"),
        Err(Error::Unauthorized)
    ));
    assert!(!Token::personal("x".into()).needs_refresh());
}

fn new_pull(draft: bool) -> NewPullRequest {
    NewPullRequest {
        title: "T".into(),
        body: "B".into(),
        source_branch: "feat".into(),
        target_branch: "main".into(),
        draft,
    }
}

#[test]
fn github_pull_requests() {
    let pull = r#"{"number":7,"title":"T","user":null,"draft":true,"html_url":"u",
        "head":{"ref":"feat","sha":"abc","repo":null},"base":{"ref":"main","sha":"def","repo":{"id":1}}}"#;
    let list = format!("[{pull}]");
    let s = Server::start(&[
        (200, list.as_str()),
        (201, pull),
        (201, pull),
        (200, r#"{"default_branch":"trunk"}"#),
    ]);
    let c = s.client(Provider::GitHub);
    let pulls = c.pull_requests("o/r").unwrap();
    assert_eq!((pulls[0].number, pulls[0].author.as_str()), (7, "ghost"));
    assert!(pulls[0].from_fork && pulls[0].draft);
    c.create_pull_request("o/r", "O/R", &new_pull(false))
        .unwrap();
    c.create_pull_request("o/r", "me/fork", &new_pull(true))
        .unwrap();
    assert_eq!(c.default_branch("o/r").unwrap(), "trunk");
    let requests = s.requests();
    assert!(
        requests[0]
            .line
            .starts_with("GET /api/v3/repos/o/r/pulls?state=open")
    );
    assert!(requests[1].body.contains(r#""head":"feat""#));
    assert!(requests[2].body.contains(r#""head":"me:feat""#));
    assert!(requests[2].body.contains(r#""head_repo":"fork""#));
}

#[test]
fn gitlab_merge_requests() {
    let merge = r#"{"iid":3,"title":"Draft: T","author":{"username":"ann"},"draft":true,"web_url":"u",
        "sha":null,"source_branch":"feat","target_branch":"main","source_project_id":1,"target_project_id":1}"#;
    let list = format!("[{merge}]");
    let s = Server::start(&[(200, list.as_str()), (200, r#"{"id":9}"#), (201, merge)]);
    let c = s.client(Provider::GitLab);
    assert!(!c.pull_requests("g/sub/r").unwrap()[0].from_fork);
    c.create_pull_request("g/sub/r", "me/r", &new_pull(true))
        .unwrap();
    let requests = s.requests();
    assert!(
        requests[0]
            .line
            .starts_with("GET /api/v4/projects/g%2Fsub%2Fr/merge_requests?")
    );
    assert_eq!(
        requests[2].line,
        "POST /api/v4/projects/me%2Fr/merge_requests"
    );
    assert!(requests[2].body.contains(r#""target_project_id":9"#));
    assert!(requests[2].body.contains(r#""title":"Draft: T""#));
}

fn oids(list: &[&str]) -> Vec<String> {
    list.iter().map(|o| (*o).to_owned()).collect()
}

#[test]
fn github_commit_statuses() {
    let s = Server::start(&[
        (
            200,
            r#"{"data":{"repository":{
                "c0":{"statusCheckRollup":{"state":"ERROR"}},
                "c1":{"statusCheckRollup":null},
                "c2":null,
                "c3":{"statusCheckRollup":{"state":"EXPECTED"}}}},
                "errors":[{"message":"one commit is not available"}]}"#,
        ),
        (
            200,
            r#"{"data":{"repository":null},"errors":[{"message":"No such repository"}]}"#,
        ),
    ]);
    let c = s.client(Provider::GitHub);
    let found = c
        .commit_statuses("o/r", &oids(&["aa", "\") { id }", "bb", "cc", "dd"]))
        .unwrap();
    let states: Vec<_> = found.iter().map(|f| (f.oid.as_str(), f.state)).collect();
    assert_eq!(
        states,
        [("aa", CommitState::Failure), ("dd", CommitState::Pending)]
    );
    assert_eq!(found[0].url, format!("{}/o/r/commit/aa/checks", s.url));
    assert_eq!(
        c.commit_statuses("o/r", &oids(&["aa"]))
            .unwrap_err()
            .to_string(),
        "No such repository"
    );
    let requests = s.requests();
    assert_eq!(requests[0].line, "POST /api/graphql");
    assert!(!requests[0].body.contains("{ id }"));
}

#[test]
fn github_commit_statuses_are_batched() {
    let empty = r#"{"data":{"repository":{}}}"#;
    let s = Server::start(&[(200, empty), (200, empty)]);
    let many: Vec<_> = (0..60).map(|i| format!("{i:040x}")).collect();
    let c = s.client(Provider::GitHub);
    assert!(c.commit_statuses("o/r", &many).unwrap().is_empty());
    let sizes: Vec<_> = s
        .requests()
        .iter()
        .map(|r| r.body.matches("object(").count())
        .collect();
    assert_eq!(sizes, [50, 10]);
}

#[test]
fn gitlab_commit_statuses() {
    let s = Server::start(&[(
        200,
        r#"[{"sha":"aa","status":"skipped","web_url":"4"},
            {"sha":"aa","status":"success","web_url":"3"},
            {"sha":"aa","status":"failed","web_url":"2"},
            {"sha":"zz","status":"failed","web_url":"1"}]"#,
    )]);
    let found = s
        .client(Provider::GitLab)
        .commit_statuses("g/r", &oids(&["aa", "bb"]))
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(
        (found[0].state, found[0].url.as_str()),
        (CommitState::Success, "3")
    );
    assert!(
        s.requests()[0]
            .line
            .starts_with("GET /api/v4/projects/g%2Fr/pipelines?")
    );
}
