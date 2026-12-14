//! The live read of the owner's issues (issue 128): GitHub's REST API, with the daemon's own GitHub token
//! (`[github] token_secret`), two GETs and nothing else.
//!
//! 1. `GET /user`: the token's own login, which is the owner's account. The author lock compares against it, so
//!    the lock is the account the token belongs to and no setting names it.
//! 2. `GET /repos/{owner}/{repo}/issues?state=open&labels=self-improvement&creator={login}`: GitHub's own filter by
//!    both locks. Its answer is checked again here, issue by issue ([`super::Issue::taken`]): a listing that holds
//!    any other issue (a stand-in that ignores the query, a change on GitHub's side) gives that issue nothing.
//!
//! No comment is ever fetched: the listing carries an issue's title and body, and its `comments` are a count and a
//! URL this code never follows. Redirects are not followed. The token goes in one header, marked sensitive, and no
//! error says it. The read runs on a thread of its own with a runtime of its own, so the night (a blocking section)
//! waits on it without holding the daemon's runtime.

use std::time::Duration;

use reqwest::header::{HeaderValue, ACCEPT, AUTHORIZATION};

use super::{Issue, Request};
use crate::secrets::Secret;

/// GitHub's API, when no stand-in is named (`[self_issues] endpoint`).
pub const API: &str = "https://api.github.com";

/// One request's longest wait.
const TIMEOUT: Duration = Duration::from_secs(20);

/// The token's login, when it is a GitHub login's shape: letters, digits and single hyphens, at most 39.
fn login_shape(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 39
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        && !s.starts_with('-')
}

/// The token's own login and the listing `request` names, read live from `endpoint`; or why not, in words that
/// never hold the token.
pub fn fetch(
    endpoint: &str,
    token: &Secret,
    request: &Request,
) -> Result<(String, Vec<Issue>), String> {
    let mut auth = HeaderValue::from_str(&format!("Bearer {}", token.expose()))
        .map_err(|_| "the GitHub token is not a header's value".to_string())?;
    auth.set_sensitive(true);
    let endpoint = endpoint.trim_end_matches('/').to_string();
    let request = request.clone();
    let run = std::thread::Builder::new()
        .name("self-issues".into())
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| format!("the issue read could not start: {e}"))?;
            rt.block_on(read(&endpoint, auth, &request))
        })
        .map_err(|e| format!("the issue read could not start: {e}"))?;
    run.join()
        .map_err(|_| "the issue read stopped unexpectedly".to_string())?
}

async fn read(
    endpoint: &str,
    auth: HeaderValue,
    request: &Request,
) -> Result<(String, Vec<Issue>), String> {
    let mut http = reqwest::Client::builder()
        .user_agent(format!("theseus/{}", crate::VERSION))
        .timeout(TIMEOUT)
        .redirect(reqwest::redirect::Policy::none());
    // A loopback stand-in is reached directly, whatever proxy the environment names.
    if endpoint != API {
        http = http.no_proxy();
    }
    let http = http
        .build()
        .map_err(|e| format!("the issue read could not start: {e}"))?;
    let get = |path: String| {
        http.get(format!("{endpoint}{path}"))
            .header(AUTHORIZATION, auth.clone())
            .header(ACCEPT, "application/vnd.github+json")
            .send()
    };
    let user = get("/user".into())
        .await
        .map_err(|e| format!("GitHub did not answer GET /user: {}", e.without_url()))?;
    if !user.status().is_success() {
        return Err(format!("GitHub answered GET /user with {}", user.status()));
    }
    let v: serde_json::Value = user
        .json()
        .await
        .map_err(|e| format!("GitHub's GET /user did not read: {}", e.without_url()))?;
    let login = v
        .get("login")
        .and_then(|l| l.as_str())
        .filter(|l| login_shape(l))
        .ok_or("GitHub's GET /user named no login")?
        .to_string();
    let path = request.path(&login);
    let listing = get(path.clone())
        .await
        .map_err(|e| format!("GitHub did not answer the issue read: {}", e.without_url()))?;
    if !listing.status().is_success() {
        return Err(format!(
            "GitHub answered the issue read of {}/{} with {}",
            request.owner,
            request.repo,
            listing.status()
        ));
    }
    let bytes = listing
        .bytes()
        .await
        .map_err(|e| format!("the issue read did not finish: {}", e.without_url()))?;
    Ok((login, super::parse(&bytes)?))
}

/// A stand-in for GitHub's REST API on a loopback port, on a thread of its own (the night is a blocking section,
/// so a stand-in on the test's runtime could not answer it): `GET /user` names `login`, and every other GET answers
/// `listing`, whatever its query. It keeps each request's method and path and whether it carried the token.
#[cfg(test)]
pub(crate) mod fake {
    use std::io::{BufRead, BufReader, Write};
    use std::sync::{Arc, Mutex};

    pub struct Fake {
        pub url: String,
        /// `METHOD /path?query`, and whether its Authorization header was `Bearer <token>`.
        pub seen: Arc<Mutex<Vec<(String, bool)>>>,
        /// What every GET but `/user` answers.
        pub listing: Arc<Mutex<String>>,
    }

    impl Fake {
        pub fn start(login: &str, listing: &str, token: &str) -> Self {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
            let seen = Arc::new(Mutex::new(Vec::new()));
            let listing = Arc::new(Mutex::new(listing.to_string()));
            let (s, answer, login, want) = (
                seen.clone(),
                listing.clone(),
                login.to_string(),
                format!("authorization: bearer {}", token.to_ascii_lowercase()),
            );
            std::thread::spawn(move || {
                for c in l.incoming() {
                    let Ok(mut c) = c else { return };
                    let mut r = BufReader::new(c.try_clone().unwrap());
                    let mut first = String::new();
                    if r.read_line(&mut first).is_err() {
                        continue;
                    }
                    let mut authed = false;
                    loop {
                        let mut h = String::new();
                        if r.read_line(&mut h).is_err() || h.trim().is_empty() {
                            break;
                        }
                        authed |= h.trim().to_ascii_lowercase() == want;
                    }
                    let line: Vec<&str> = first.split_whitespace().collect();
                    let req = format!(
                        "{} {}",
                        line.first().unwrap_or(&""),
                        line.get(1).unwrap_or(&"")
                    );
                    let body = if line.get(1) == Some(&"/user") {
                        format!("{{\"login\": \"{login}\"}}")
                    } else {
                        answer.lock().unwrap().clone()
                    };
                    s.lock().unwrap().push((req, authed));
                    let _ = write!(
                        c,
                        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                }
            });
            Self { url, seen, listing }
        }

        pub fn seen(&self) -> Vec<(String, bool)> {
            self.seen.lock().unwrap().clone()
        }

        /// What the listing answers from now on.
        pub fn set(&self, listing: &str) {
            *self.listing.lock().unwrap() = listing.to_string();
        }
    }
}
