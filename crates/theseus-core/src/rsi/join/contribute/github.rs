//! GitHub, as contributing needs it (issue 160): whose key it is and what it may do, the fork, one pull request, one
//! issue. The key goes into one place, the `Authorization` header, marked sensitive; it is in no argument, log line,
//! error or result, and so are GitHub's own words of an error, which could quote it.

use std::time::Duration;

use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, AUTHORIZATION};
use reqwest::Method;
use serde_json::{json, Value};

use crate::secrets::Secret;

/// GitHub's API, when no stand-in is named.
pub const API: &str = "https://api.github.com";
/// Where git finds a repository, when no stand-in is named.
pub const GIT: &str = "https://github.com";
/// How a made-up key begins: the only kind a stand-in is ever sent.
pub const MADE_UP: &str = "ghp_stand_in_";
/// The one scope the key needs.
pub const SCOPE: &str = "public_repo";

/// Why a call did not go through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failed {
    pub message: String,
    /// GitHub's answer; none when it did not answer.
    pub status: Option<u16>,
    /// It was sent and no answer was read: whether it acted is not known.
    pub unknown: bool,
}

impl std::fmt::Display for Failed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Failed {}

/// Whose key it is, and what it may do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub login: String,
    pub id: u64,
    pub name: Option<String>,
    /// A classic key's scopes (`X-OAuth-Scopes`); none for a fine-grained key, which has no such list.
    pub scopes: Option<Vec<String>>,
    pub expires: Option<String>,
}

impl Account {
    /// The address GitHub gives every account for commits that should not show a real one.
    pub fn no_reply(&self) -> String {
        format!("{}+{}@users.noreply.github.com", self.id, self.login)
    }

    /// The scopes past the one that is needed.
    pub fn more_than_needed(&self) -> Vec<String> {
        let all = self.scopes.iter().flatten();
        all.filter(|s| *s != SCOPE).cloned().collect()
    }

    /// Whether the key can open a pull request on somebody else's public repository.
    pub fn can_propose(&self) -> bool {
        self.scopes
            .as_ref()
            .is_some_and(|s| s.iter().any(|s| s == SCOPE || s == "repo"))
    }
}

/// A repository, as far as it matters here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repo {
    pub full_name: String,
    pub private: bool,
    /// Whether this key's account may push to it.
    pub push: bool,
    /// The repository it was forked from.
    pub parent: Option<String>,
}

/// How a pull request stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pull {
    pub number: u64,
    pub url: String,
    pub open: bool,
    /// The commit its branch holds.
    pub head: String,
    /// The branch it is to come into.
    pub base: String,
    /// Where it comes from: `owner:branch`.
    pub from: String,
    /// When it was closed, as GitHub tells it: each closing is another.
    pub closed: String,
    /// The commit it was merged as.
    pub merged: Option<String>,
    /// Its text.
    pub text: String,
}

/// The entries of one page, and the most pages of one list that are read.
const PAGE: usize = 100;
const PAGES: usize = 10;

/// What a comment under a pull request is called.
pub const COMMENT: &str = "a comment";

/// Something that was written on a pull request, or a check of it that failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Word {
    /// It and what it says: another once it was edited.
    pub key: String,
    pub what: &'static str,
    pub id: u64,
    pub by: String,
    /// What the writer is to the repository, in GitHub's own word.
    pub standing: String,
    pub text: String,
}

impl Word {
    /// Written by one of the people who keep the repository.
    pub fn of_the_root(&self) -> bool {
        matches!(self.standing.as_str(), "OWNER" | "MEMBER" | "COLLABORATOR")
    }
}

/// GitHub with the person's key.
#[derive(Clone)]
pub struct GitHub {
    http: reqwest::Client,
    api: String,
    key: Secret,
}

impl GitHub {
    pub fn new(key: Secret, endpoint: Option<&str>) -> Result<Self, Failed> {
        if endpoint.is_some() && !key.expose().starts_with(MADE_UP) {
            return Err(before(
                "a stand-in for GitHub is named, and it is sent a made-up key only: this one was sent nowhere".into(),
            ));
        }
        let mut http = reqwest::Client::builder()
            .user_agent(format!("theseus/{}", crate::VERSION))
            .timeout(Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::none());
        // A stand-in on this machine is reached directly, whatever proxy the environment names.
        if endpoint.is_some() {
            http = http.no_proxy();
        }
        Ok(Self {
            http: http.build().map_err(|e| before(e.to_string()))?,
            api: endpoint.unwrap_or(API).trim_end_matches('/').to_string(),
            key,
        })
    }

    async fn call(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<(HeaderMap, Value), Failed> {
        let mut auth = HeaderValue::from_str(&format!("Bearer {}", self.key.expose()))
            .map_err(|_| before("the GitHub key holds a character no key has".into()))?;
        auth.set_sensitive(true);
        let mut req = self
            .http
            .request(method.clone(), format!("{}{path}", self.api))
            .header(AUTHORIZATION, auth)
            .header(ACCEPT, "application/vnd.github+json");
        if let Some(b) = &body {
            req = req.json(b);
        }
        let resp = req.send().await.map_err(|e| {
            // A connection never made did nothing; a read changes nothing.
            let unknown = method != Method::GET && !e.is_connect();
            Failed {
                message: format!("GitHub did not answer: {}", e.without_url()),
                status: None,
                unknown,
            }
        })?;
        let (status, headers) = (resp.status(), resp.headers().clone());
        let v = (resp.text().await.ok()).and_then(|t| serde_json::from_str::<Value>(&t).ok());
        if status.is_success() {
            // An answer that broke off says nothing: not even that there is nothing.
            return v.map(|v| (headers, v)).ok_or_else(|| Failed {
                message: "GitHub's answer could not be read".into(),
                status: None,
                unknown: method != Method::GET,
            });
        }
        // Never GitHub's own words: an answer may quote what it was sent.
        let code = status.as_u16();
        let why = match code {
            401 => "it does not know the key",
            403 => "the key may not do this",
            404 => "it knows no such place, or the key may not see it",
            422 => "it does not take this",
            429 => "too many requests",
            500..=599 => "it is not well just now",
            _ => "it refused",
        };
        Err(Failed {
            message: format!("GitHub answered {code}: {why}"),
            status: Some(code),
            // A gateway's answer says nothing of whether what stands behind it acted.
            unknown: method != Method::GET && status.is_server_error(),
        })
    }

    pub async fn account(&self) -> Result<Account, Failed> {
        let (h, v) = self.call(Method::GET, "/user", None).await?;
        let text = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).map(str::to_string);
        let (Some(login), Some(id)) = (v["login"].as_str(), v["id"].as_u64()) else {
            return Err(before("GitHub did not say whose key this is".into()));
        };
        Ok(Account {
            login: login.into(),
            id,
            name: v["name"].as_str().map(str::to_string),
            scopes: text("x-oauth-scopes").map(|s| {
                s.split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect()
            }),
            expires: text("github-authentication-token-expiration"),
        })
    }

    /// The repository; none when GitHub knows none of that name (or this key may not see it).
    pub async fn repo(&self, slug: &str) -> Result<Option<Repo>, Failed> {
        match self
            .call(Method::GET, &format!("/repos/{slug}"), None)
            .await
        {
            Ok((_, v)) => Ok(Some(repo_of(&v, slug))),
            Err(f) if f.status == Some(404) => Ok(None),
            Err(f) => Err(f),
        }
    }

    /// Ask GitHub to fork `root` into the key's account. It is made a little later; the answer names it.
    pub async fn fork(&self, root: &str) -> Result<Repo, Failed> {
        let body = json!({"default_branch_only": true});
        let (_, v) = self
            .call(Method::POST, &format!("/repos/{root}/forks"), Some(body))
            .await?;
        Ok(repo_of(&v, ""))
    }

    /// The pull request on `root` from `fork_owner`'s `branch`, whatever its state, newest first; none when there is
    /// none.
    pub async fn pull_from(
        &self,
        root: &str,
        fork_owner: &str,
        branch: &str,
    ) -> Result<Option<Pull>, Failed> {
        let path = format!("/repos/{root}/pulls?state=all&head={fork_owner}:{branch}&per_page=1");
        let (_, v) = self.call(Method::GET, &path, None).await?;
        let unread = || before("GitHub's list of pull requests could not be read".into());
        match v.as_array().ok_or_else(unread)?.first() {
            None => Ok(None),
            Some(p) => pull_of(p).map(Some).ok_or_else(unread),
        }
    }

    /// Open a pull request on `root`'s main from `fork_owner`'s `branch`.
    pub async fn open_pull(
        &self,
        root: &str,
        (fork_owner, branch): (&str, &str),
        title: &str,
        text: &str,
    ) -> Result<Pull, Failed> {
        let body = json!({
            "title": title, "body": text, "base": "main", "head": format!("{fork_owner}:{branch}"),
            "maintainer_can_modify": true,
        });
        let (_, v) = self
            .call(Method::POST, &format!("/repos/{root}/pulls"), Some(body))
            .await?;
        pull_of(&v).ok_or_else(|| Failed {
            unknown: true,
            ..before("GitHub's answer names no pull request".into())
        })
    }

    pub async fn pull(&self, root: &str, number: u64) -> Result<Pull, Failed> {
        let (_, v) = self
            .call(Method::GET, &format!("/repos/{root}/pulls/{number}"), None)
            .await?;
        pull_of(&v).ok_or_else(|| before("GitHub's answer names no pull request".into()))
    }

    /// Give a pull request its whole text, and open or close it (`open`; none leaves that as it is): one request, which
    /// asked twice leaves what it left the first time.
    pub async fn set_pull(
        &self,
        root: &str,
        number: u64,
        text: &str,
        open: Option<bool>,
    ) -> Result<Pull, Failed> {
        let mut body = json!({"body": text});
        if let Some(open) = open {
            body["state"] = json!(if open { "open" } else { "closed" });
        }
        let path = format!("/repos/{root}/pulls/{number}");
        let (_, v) = self.call(Method::PATCH, &path, Some(body)).await?;
        pull_of(&v).ok_or_else(|| before("GitHub's answer names no pull request".into()))
    }

    /// The list at `path`, whole, `pages` pages of it at most.
    async fn list(&self, path: &str, pages: usize) -> Result<Vec<Value>, Failed> {
        let mut all = vec![];
        for page in 1..=pages {
            let sep = if path.contains('?') { '&' } else { '?' };
            let path = format!("{path}{sep}per_page={PAGE}&page={page}");
            let (_, v) = self.call(Method::GET, &path, None).await?;
            // The checks come in an object.
            let got = v.as_array().or(v["check_runs"].as_array());
            let got = got.ok_or_else(|| before("GitHub's list could not be read".into()))?;
            all.extend(got.iter().cloned());
            if got.len() < PAGE {
                break;
            }
        }
        Ok(all)
    }

    /// Everything that was written on the pull request `number` of `root`, oldest first of its kind.
    pub async fn words(&self, root: &str, number: u64) -> Result<Vec<Word>, Failed> {
        let mut all = vec![];
        for (what, path) in [
            ("a review", format!("/repos/{root}/pulls/{number}/reviews")),
            (COMMENT, format!("/repos/{root}/issues/{number}/comments")),
            (
                "a comment on a line",
                format!("/repos/{root}/pulls/{number}/comments"),
            ),
        ] {
            let list = self.list(&path, PAGES).await?;
            all.extend(list.iter().filter_map(|v| word_of(what, v)));
        }
        Ok(all)
    }

    /// The checks of `commit` that failed, by their names: what each says of it, and its id.
    pub async fn failing(&self, root: &str, commit: &str) -> Result<Vec<Word>, Failed> {
        let path = format!("/repos/{root}/commits/{commit}/check-runs?filter=latest");
        let failed = |v: &&Value| {
            matches!(
                v["conclusion"].as_str(),
                Some("failure" | "timed_out" | "startup_failure")
            )
        };
        let of = |v: &Value| {
            let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
            let name = text(&v["name"]);
            Word {
                key: format!("check:{}@{commit}", v["id"]),
                what: "a check that failed",
                id: v["id"].as_u64().unwrap_or_default(),
                standing: String::new(),
                text: format!(
                    "{name}\n{}\n{}",
                    text(&v["output"]["title"]),
                    text(&v["output"]["summary"])
                ),
                by: name,
            }
        };
        let list = self.list(&path, PAGES).await?;
        Ok(list.iter().filter(failed).map(of).collect())
    }

    /// What the check `id` noted at places in the files.
    pub async fn notes_of(&self, root: &str, id: u64) -> Result<String, Failed> {
        let path = format!("/repos/{root}/check-runs/{id}/annotations");
        let list = self.list(&path, 1).await?;
        let line = |v: &Value| {
            format!(
                "{}: {}\n",
                v["path"].as_str().unwrap_or_default(),
                v["message"].as_str().unwrap_or_default()
            )
        };
        Ok(list.iter().map(line).collect())
    }

    /// Write `text` under the pull request `number`: the comment's id.
    pub async fn comment(&self, root: &str, number: u64, text: &str) -> Result<u64, Failed> {
        let path = format!("/repos/{root}/issues/{number}/comments");
        let (_, v) = self
            .call(Method::POST, &path, Some(json!({"body": text})))
            .await?;
        v["id"].as_u64().ok_or_else(|| Failed {
            unknown: true,
            ..before("GitHub's answer names no comment".into())
        })
    }

    /// The pull requests of `root` that are open, then `closed` of those closed unmerged, the last touched first: each with its title
    /// and its text.
    pub async fn offered(
        &self,
        root: &str,
        closed: usize,
    ) -> Result<Vec<(Pull, String, String)>, Failed> {
        let open = format!("/repos/{root}/pulls?state=open");
        let over = format!("/repos/{root}/pulls?state=closed&sort=updated&direction=desc");
        let of = |v: &Value| {
            let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
            Some((pull_of(v)?, text(&v["title"]), text(&v["body"])))
        };
        let mut all: Vec<_> = (self.list(&open, PAGES).await?.iter())
            .filter_map(of)
            .collect();
        let over = self.list(&over, 1).await?;
        let over = over.iter().filter_map(of);
        all.extend(over.filter(|(p, ..)| p.merged.is_none()).take(closed));
        Ok(all)
    }

    /// Open an issue on `root`: its number and address.
    pub async fn open_issue(
        &self,
        root: &str,
        title: &str,
        text: &str,
    ) -> Result<(u64, String), Failed> {
        let body = json!({"title": title, "body": text});
        let (_, v) = self
            .call(Method::POST, &format!("/repos/{root}/issues"), Some(body))
            .await?;
        match (v["number"].as_u64(), v["html_url"].as_str()) {
            (Some(n), Some(u)) => Ok((n, u.into())),
            _ => Err(Failed {
                unknown: true,
                ..before("GitHub's answer names no issue".into())
            }),
        }
    }
}

fn before(message: String) -> Failed {
    Failed {
        message,
        status: None,
        unknown: false,
    }
}

fn repo_of(v: &Value, asked: &str) -> Repo {
    Repo {
        full_name: v["full_name"].as_str().unwrap_or(asked).to_string(),
        private: v["private"].as_bool().unwrap_or(false),
        push: v["permissions"]["push"].as_bool().unwrap_or(false),
        parent: v["parent"]["full_name"].as_str().map(str::to_string),
    }
}

/// A pull request as GitHub tells of it; none when it lacks anything that is decided on.
fn pull_of(v: &Value) -> Option<Pull> {
    // A list names when it was merged; one asked by number says `merged` too.
    let merged = v["merged"].as_bool() == Some(true) || v["merged_at"].is_string();
    let text = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_string);
    Some(Pull {
        number: v["number"].as_u64()?,
        url: text(&v["html_url"])?,
        open: text(&v["state"])? == "open",
        head: text(&v["head"]["sha"])?,
        base: text(&v["base"]["ref"])?,
        from: text(&v["head"]["label"])?,
        closed: text(&v["closed_at"]).unwrap_or_default(),
        merged: match merged {
            true => Some(text(&v["merge_commit_sha"])?),
            false => None,
        },
        text: text(&v["body"]).unwrap_or_default(),
    })
}

/// `v`, an entry of one of a pull request's lists; none for one that says nothing, or that nobody but its writer sees.
fn word_of(what: &'static str, v: &Value) -> Option<Word> {
    use sha2::{Digest as _, Sha256};
    let text = |v: &Value| v.as_str().unwrap_or_default().trim().to_string();
    let (id, said) = (v["id"].as_u64()?, text(&v["body"]));
    let verdict = match v["state"].as_str() {
        Some("PENDING") => return None,
        Some("CHANGES_REQUESTED") => "(asks for changes) ",
        Some("APPROVED") => "(approves it) ",
        _ => "",
    };
    if verdict.is_empty() && said.is_empty() {
        return None;
    }
    let at = match v["path"].as_str() {
        Some(p) => format!("({p}, line {}) ", v["line"].as_u64().unwrap_or_default()),
        None => String::new(),
    };
    let digest = hex::encode(Sha256::digest(said.as_bytes()));
    Some(Word {
        // plain cut: a digest's first digits
        key: format!("{what}:{id}:{}", &digest[..12]),
        what,
        id,
        by: text(&v["user"]["login"]),
        standing: text(&v["author_association"]),
        text: format!("{verdict}{at}{said}"),
    })
}

/// The address git uses for `slug`.
pub fn git_url(base: Option<&str>, slug: &str) -> String {
    format!("{}/{slug}.git", base.unwrap_or(GIT).trim_end_matches('/'))
}

/// The page that makes the key, filled in.
pub fn key_page(what: &str) -> String {
    format!("https://github.com/settings/tokens/new?description={what}&scopes={SCOPE}")
}

/// GitHub's own page for a pull request, filled in: what a key that may not open one leaves to the person.
pub fn compare_page(root: &str, fork_owner: &str, branch: &str, title: &str, text: &str) -> String {
    let enc = |s: &str| {
        s.bytes().fold(String::new(), |mut o, b| {
            match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                    o.push(b as char)
                }
                _ => o.push_str(&format!("%{b:02X}")),
            }
            o
        })
    };
    format!(
        "https://github.com/{root}/compare/main...{fork_owner}:{branch}?expand=1&title={}&body={}",
        enc(title),
        enc(text)
    )
}

/// What one git process is given so that it can reach `base` with `key`: an extra header for that address alone, in
/// its environment, where no argument list, config file or remote's address shows it.
pub fn git_env(base: Option<&str>, key: &Secret) -> Vec<(String, String)> {
    use base64::Engine as _;
    let pair = zeroize::Zeroizing::new(format!("x-access-token:{}", key.expose()));
    let coded = base64::engine::general_purpose::STANDARD.encode(pair.as_bytes());
    let site = base.unwrap_or(GIT).trim_end_matches('/');
    vec![
        ("GIT_CONFIG_COUNT".into(), "2".into()),
        // An empty helper ends the list of helpers a config named: this push is the person's key's, or it fails.
        ("GIT_CONFIG_KEY_0".into(), "credential.helper".into()),
        ("GIT_CONFIG_VALUE_0".into(), String::new()),
        (
            "GIT_CONFIG_KEY_1".into(),
            format!("http.{site}/.extraHeader"),
        ),
        (
            "GIT_CONFIG_VALUE_1".into(),
            format!("Authorization: Basic {coded}"),
        ),
    ]
}
