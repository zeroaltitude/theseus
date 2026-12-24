//! GitHub's GraphQL API, called by the daemon with the token it holds. The token is read from the
//! secrets board for each call and goes into one place, the `Authorization` header, marked
//! sensitive; it is in no argument, plan, row, log line or result. GitHub's own words in an error
//! are scrubbed of every secret value Theseus holds before anything keeps them.

use std::time::Duration;

use reqwest::header::{HeaderValue, ACCEPT, AUTHORIZATION};
use serde_json::{json, Value};

use super::Acts;
use crate::secrets::Waited;

/// How long a call waits for the token to resolve, as a turn waits for a secret.
const TOKEN_WAIT: Duration = Duration::from_secs(30);

/// Why a call did not go through: the words, and whether it may have reached GitHub.
#[derive(Debug)]
pub struct Failed {
    pub message: String,
    /// The request was sent and no answer read: whether it acted is not known.
    pub unknown: bool,
    /// GitHub said what the call named does not exist (`NOT_FOUND`). It says the same of what the
    /// token may not see, so this alone does not tell a wrong id from a token without access:
    /// [`super::run`] asks the repository to tell them apart.
    pub missing: bool,
    /// The message quotes GitHub: outside text. A failure of Theseus's own side (no token, no answer) is not.
    pub quotes: bool,
}

impl Failed {
    pub(crate) fn before(message: String) -> Self {
        Self {
            message,
            unknown: false,
            missing: false,
            quotes: false,
        }
    }

    /// What a failure's result is marked with: `at`, when it quotes GitHub.
    pub(crate) fn mark(&self, at: String) -> Option<String> {
        self.quotes.then_some(at)
    }
}

impl Acts {
    /// One GraphQL request; its `data`, or why not.
    pub async fn graphql(&self, query: &str, variables: Value) -> Result<Value, Failed> {
        let token = match self.board.wait(&self.token_secret, TOKEN_WAIT).await {
            Waited::Ready(t) => t,
            Waited::Failed(why) => {
                return Err(Failed::before(format!(
                    "the GitHub token ([secrets] {}) did not resolve: {}",
                    self.token_secret,
                    self.clean(&why)
                )))
            }
            Waited::Absent | Waited::Resolving => {
                return Err(Failed::before(format!(
                    "the GitHub token ([secrets] {}) is not available",
                    self.token_secret
                )))
            }
        };
        let mut auth = HeaderValue::from_str(&format!("Bearer {}", token.expose()))
            .map_err(|_| Failed::before("the GitHub token is not a header's value".into()))?;
        auth.set_sensitive(true);
        drop(token);
        let url = format!("{}/graphql", self.endpoint.trim_end_matches('/'));
        let sent = self
            .http
            .post(url)
            .header(AUTHORIZATION, auth)
            .header(ACCEPT, "application/vnd.github+json")
            .json(&json!({"query": query, "variables": variables}))
            .send()
            .await;
        let resp = match sent {
            Ok(r) => r,
            Err(e) => {
                // A connection never made did nothing; anything later may have.
                let unknown = !e.is_connect();
                return Err(Failed {
                    message: format!(
                        "GitHub did not answer: {}",
                        self.clean(&e.without_url().to_string())
                    ),
                    unknown,
                    ..Failed::before(String::new())
                });
            }
        };
        let status = resp.status();
        let body: Value = resp.json().await.map_err(|e| Failed {
            message: format!(
                "GitHub's answer ({status}) did not read: {}",
                self.clean(&e.to_string())
            ),
            unknown: true,
            ..Failed::before(String::new())
        })?;
        if let Some(errs) = body
            .get("errors")
            .and_then(Value::as_array)
            .filter(|e| !e.is_empty())
        {
            let said: Vec<String> = errs
                .iter()
                .filter_map(|e| e.get("message").and_then(Value::as_str))
                .take(3)
                .map(|m| crate::scrub::safe::head(&self.clean(m), 300).0.to_string())
                .collect();
            let message = format!("GitHub refused it ({status}): {}", said.join("; "));
            return Err(Failed {
                missing: errs.iter().any(not_found),
                quotes: true,
                ..Failed::before(message)
            });
        }
        if !status.is_success() {
            return Err(Failed::before(format!("GitHub answered {status}")));
        }
        Ok(body.get("data").cloned().unwrap_or(Value::Null))
    }

    /// Whether the token sees `repo` at all. An error that is not GitHub's "no such repository"
    /// (it did not answer, say) is returned as it is, and says nothing either way.
    pub async fn sees_repo(&self, repo: &str) -> Result<bool, Failed> {
        let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
        let found = self
            .graphql(REPO, json!({"o": owner, "n": name}))
            .await
            .map(|d| d["repository"]["id"].is_string());
        match found {
            Err(f) if f.missing => Ok(false),
            other => other,
        }
    }

    /// A pull request's node id and its author's login.
    pub async fn pull(&self, repo: &str, pr: u64) -> Result<(String, String), Failed> {
        let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
        let data = self
            .graphql(
                "query($o:String!,$n:String!,$p:Int!){repository(owner:$o,name:$n){pullRequest(number:$p){id author{login}}}}",
                json!({"o": owner, "n": name, "p": pr}),
            )
            .await?;
        let p = &data["repository"]["pullRequest"];
        match (p["id"].as_str(), p["author"]["login"].as_str()) {
            (Some(id), Some(login)) => Ok((id.into(), login.into())),
            _ => Err(Failed::before(format!(
                "{repo}#{pr} is not a pull request GitHub knows"
            ))),
        }
    }

    /// A pull request's author, asked once and kept.
    pub async fn author(&self, repo: &str, pr: u64) -> Result<String, Failed> {
        let key = (repo.to_ascii_lowercase(), pr);
        if let Some(a) = self.authors.lock().unwrap().get(&key) {
            return Ok(a.clone());
        }
        let (_, login) = self.pull(repo, pr).await?;
        self.authors.lock().unwrap().insert(key, login.clone());
        Ok(login)
    }

    /// The author already known for a pull request, with no call.
    pub fn known_author(&self, repo: &str, pr: u64) -> Option<String> {
        let key = (repo.to_ascii_lowercase(), pr);
        self.authors.lock().unwrap().get(&key).cloned()
    }
}

/// Whether the token sees a repository: its node id only.
const REPO: &str = "query($o:String!,$n:String!){repository(owner:$o,name:$n){id}}";

/// Whether one of GitHub's GraphQL errors says what was named does not exist: its `type`, or,
/// where an answer leaves the type out, its words.
fn not_found(e: &Value) -> bool {
    e.get("type").and_then(Value::as_str) == Some("NOT_FOUND")
        || e.get("message")
            .and_then(Value::as_str)
            .is_some_and(|m| m.starts_with("Could not resolve to a"))
}

/// A thread or comment's repository and pull request, as GitHub says: lower case and its number.
pub fn whose(node: &Value) -> Option<(String, u64)> {
    let p = &node["pullRequest"];
    Some((
        p["repository"]["nameWithOwner"]
            .as_str()?
            .to_ascii_lowercase(),
        p["number"].as_u64()?,
    ))
}
