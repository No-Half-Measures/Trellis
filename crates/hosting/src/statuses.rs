//! CI results by commit.

use std::collections::{HashMap, HashSet};
use std::fmt::Write;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::client::error_text;
use crate::pulls::project;
use crate::{Client, Error, Provider, Result};

/// How many commits one GitHub query asks for.
const BATCH: usize = 50;

#[derive(Debug, Clone, Copy, Serialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum CommitState {
    Success,
    Failure,
    Pending,
}

#[derive(Debug, Clone, Serialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CommitStatus {
    pub oid: String,
    pub state: CommitState,
    /// The web page with the results.
    pub url: String,
}

impl Client {
    /// The CI results of those `oids` that have any. On GitLab, only the
    /// project's 100 newest pipelines are considered.
    pub fn commit_statuses(&self, repo: &str, oids: &[String]) -> Result<Vec<CommitStatus>> {
        match self.provider {
            Provider::GitHub => {
                // They become part of the query.
                let oids: Vec<_> = oids
                    .iter()
                    .filter(|o| !o.is_empty() && o.bytes().all(|b| b.is_ascii_hexdigit()))
                    .collect();
                let mut found = Vec::new();
                for batch in oids.chunks(BATCH) {
                    found.extend(self.github_statuses(repo, batch)?);
                }
                Ok(found)
            }
            Provider::GitLab => self.gitlab_statuses(repo, oids),
        }
    }

    fn github_statuses(&self, repo: &str, oids: &[&String]) -> Result<Vec<CommitStatus>> {
        #[derive(Deserialize)]
        struct Commit {
            #[serde(rename = "statusCheckRollup")]
            rollup: Option<Rollup>,
        }
        #[derive(Deserialize)]
        struct Rollup {
            state: String,
        }

        let mut fields = String::new();
        for (i, oid) in oids.iter().enumerate() {
            let _ = write!(
                fields,
                r#" c{i}: object(oid: "{oid}") {{ ... on Commit {{ statusCheckRollup {{ state }} }} }}"#
            );
        }
        let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
        let mut answer: Value = self.graphql(&json!({
            "query": format!(
                "query($owner: String!, $name: String!) \
                 {{ repository(owner: $owner, name: $name) {{{fields} }} }}"
            ),
            "variables": { "owner": owner, "name": name },
        }))?;
        // Commits the server cannot answer for are null and add to `errors`.
        let Value::Object(mut commits) = answer["data"]["repository"].take() else {
            let text = error_text(&answer);
            return Err(Error::Api(text.unwrap_or_else(|| {
                "Unexpected answer from the server.".to_owned()
            })));
        };
        Ok(oids
            .iter()
            .enumerate()
            .filter_map(|(i, oid)| {
                let commit = commits.remove(&format!("c{i}"))?;
                let state = match serde_json::from_value::<Commit>(commit)
                    .ok()?
                    .rollup?
                    .state
                    .as_str()
                {
                    "SUCCESS" => CommitState::Success,
                    "FAILURE" | "ERROR" => CommitState::Failure,
                    "PENDING" | "EXPECTED" => CommitState::Pending,
                    _ => return None,
                };
                Some(CommitStatus {
                    oid: (*oid).clone(),
                    state,
                    url: format!("{}/{repo}/commit/{oid}/checks", self.server),
                })
            })
            .collect())
    }

    fn gitlab_statuses(&self, repo: &str, oids: &[String]) -> Result<Vec<CommitStatus>> {
        #[derive(Deserialize)]
        struct Pipeline {
            sha: String,
            status: String,
            web_url: String,
        }

        let pipelines: Vec<Pipeline> = self.get(
            &format!("{}/pipelines", project(repo)),
            &[("order_by", "id"), ("sort", "desc"), ("per_page", "100")],
        )?;
        let wanted: HashSet<_> = oids.iter().collect();
        let mut newest = HashMap::new();
        for p in pipelines {
            if !wanted.contains(&p.sha) {
                continue;
            }
            let state = match p.status.as_str() {
                "success" => CommitState::Success,
                "failed" => CommitState::Failure,
                // These say nothing about the commit.
                "skipped" | "canceled" | "canceling" | "manual" => continue,
                _ => CommitState::Pending,
            };
            newest.entry(p.sha.clone()).or_insert(CommitStatus {
                oid: p.sha,
                state,
                url: p.web_url,
            });
        }
        Ok(newest.into_values().collect())
    }
}
