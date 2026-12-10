//! Pull requests, which GitLab calls merge requests.

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{Client, Provider, Result};

/// An open pull request.
#[derive(Debug, Clone, Serialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PullRequest {
    pub number: u32,
    pub title: String,
    pub author: String,
    pub draft: bool,
    pub url: String,
    pub head_oid: String,
    pub source_branch: String,
    pub target_branch: String,
    /// The source branch is in another repository.
    pub from_fork: bool,
}

#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct NewPullRequest {
    pub title: String,
    pub body: String,
    pub source_branch: String,
    pub target_branch: String,
    pub draft: bool,
}

#[derive(Deserialize)]
struct GitHubPull {
    number: u32,
    title: String,
    user: Option<GitHubUser>,
    #[serde(default)]
    draft: bool,
    html_url: String,
    head: GitHubRef,
    base: GitHubRef,
}

#[derive(Deserialize)]
struct GitHubUser {
    login: String,
}

#[derive(Deserialize)]
struct GitHubRef {
    r#ref: String,
    sha: String,
    /// `null` if the fork was deleted.
    repo: Option<GitHubRepo>,
}

#[derive(Deserialize)]
struct GitHubRepo {
    id: u64,
}

impl From<GitHubPull> for PullRequest {
    fn from(p: GitHubPull) -> Self {
        let id = |r: &GitHubRef| r.repo.as_ref().map(|r| r.id);
        Self {
            number: p.number,
            title: p.title,
            author: p.user.map_or_else(|| "ghost".into(), |u| u.login),
            draft: p.draft,
            url: p.html_url,
            from_fork: id(&p.head) != id(&p.base),
            head_oid: p.head.sha,
            source_branch: p.head.r#ref,
            target_branch: p.base.r#ref,
        }
    }
}

#[derive(Deserialize)]
struct GitLabMerge {
    iid: u32,
    title: String,
    author: GitLabUser,
    #[serde(default)]
    draft: bool,
    web_url: String,
    /// `null` until GitLab has processed a new merge request.
    sha: Option<String>,
    source_branch: String,
    target_branch: String,
    /// `null` if the fork was deleted.
    source_project_id: Option<u64>,
    target_project_id: u64,
}

#[derive(Deserialize)]
struct GitLabUser {
    username: String,
}

impl From<GitLabMerge> for PullRequest {
    fn from(m: GitLabMerge) -> Self {
        Self {
            number: m.iid,
            title: m.title,
            author: m.author.username,
            draft: m.draft,
            url: m.web_url,
            from_fork: m.source_project_id != Some(m.target_project_id),
            head_oid: m.sha.unwrap_or_default(),
            source_branch: m.source_branch,
            target_branch: m.target_branch,
        }
    }
}

/// GitLab takes the whole path as one URL segment.
pub(crate) fn project(path: &str) -> String {
    format!("projects/{}", path.replace('/', "%2F"))
}

impl Client {
    /// The 100 most recently updated open pull requests into `repo`.
    pub fn pull_requests(&self, repo: &str) -> Result<Vec<PullRequest>> {
        Ok(match self.provider {
            Provider::GitHub => self
                .get::<Vec<GitHubPull>>(
                    &format!("repos/{repo}/pulls"),
                    &[
                        ("state", "open"),
                        ("sort", "updated"),
                        ("direction", "desc"),
                        ("per_page", "100"),
                    ],
                )?
                .into_iter()
                .map(Into::into)
                .collect(),
            Provider::GitLab => self
                .get::<Vec<GitLabMerge>>(
                    &format!("{}/merge_requests", project(repo)),
                    &[
                        ("state", "opened"),
                        ("order_by", "updated_at"),
                        ("per_page", "100"),
                    ],
                )?
                .into_iter()
                .map(Into::into)
                .collect(),
        })
    }

    pub fn default_branch(&self, repo: &str) -> Result<String> {
        #[derive(Deserialize)]
        struct Repo {
            /// `null` for an empty GitLab project.
            default_branch: Option<String>,
        }
        let path = match self.provider {
            Provider::GitHub => format!("repos/{repo}"),
            Provider::GitLab => project(repo),
        };
        Ok(self
            .get::<Repo>(&path, &[])?
            .default_branch
            .unwrap_or_default())
    }

    /// Opens a pull request into `repo` from a branch of `source`, which is
    /// `repo` itself or a fork of it.
    pub fn create_pull_request(
        &self,
        repo: &str,
        source: &str,
        new: &NewPullRequest,
    ) -> Result<PullRequest> {
        let same = repo.eq_ignore_ascii_case(source);
        match self.provider {
            Provider::GitHub => {
                let (owner, name) = source.split_once('/').unwrap_or((source, ""));
                let mut body = json!({
                    "title": new.title,
                    "body": new.body,
                    "head": new.source_branch,
                    "base": new.target_branch,
                    "draft": new.draft,
                });
                if !same {
                    body["head"] = format!("{owner}:{}", new.source_branch).into();
                    // Tells apart forks within one organization.
                    body["head_repo"] = name.into();
                }
                Ok(self
                    .post::<GitHubPull>(&format!("repos/{repo}/pulls"), &body)?
                    .into())
            }
            Provider::GitLab => {
                #[derive(Deserialize)]
                struct Project {
                    id: u64,
                }
                let title = if new.draft {
                    format!("Draft: {}", new.title)
                } else {
                    new.title.clone()
                };
                let mut body = json!({
                    "title": title,
                    "description": new.body,
                    "source_branch": new.source_branch,
                    "target_branch": new.target_branch,
                });
                if !same {
                    body["target_project_id"] = self.get::<Project>(&project(repo), &[])?.id.into();
                }
                Ok(self
                    .post::<GitLabMerge>(&format!("{}/merge_requests", project(source)), &body)?
                    .into())
            }
        }
    }
}

impl Provider {
    /// The ref a server keeps for a pull request's newest commit, also when
    /// it comes from a fork.
    pub fn pull_request_ref(self, number: u32) -> String {
        match self {
            Self::GitHub => format!("refs/pull/{number}/head"),
            Self::GitLab => format!("refs/merge-requests/{number}/head"),
        }
    }
}
