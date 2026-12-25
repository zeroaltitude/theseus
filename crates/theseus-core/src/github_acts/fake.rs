//! A stand-in for GitHub's GraphQL API on a loopback port, with state: pull requests, review
//! threads and comments, which the acts change as GitHub would. It keeps every request's
//! `Authorization` header and body, so a test can say where the token went, and it can add a
//! planted text to every text it echoes, or echo the token in its errors.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[derive(Debug, Clone)]
pub struct Thread {
    pub repo: String,
    pub pr: u64,
    pub resolved: bool,
    pub comments: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Comment {
    pub repo: String,
    pub pr: u64,
    pub body: String,
    pub mine: bool,
    pub review: bool,
    /// A review reply's thread's first comment, as GitHub's `replyTo` names it.
    pub reply_to: Option<String>,
}

#[derive(Default)]
pub struct State {
    /// (repo, number) → (node id, author).
    pub prs: BTreeMap<(String, u64), (String, String)>,
    pub threads: BTreeMap<String, Thread>,
    pub comments: BTreeMap<String, Comment>,
    /// Every request's Authorization header, and its body.
    pub auth: Vec<String>,
    pub bodies: Vec<String>,
    /// Added to every text it echoes back.
    pub plant: String,
    /// Its errors say the Authorization header they were sent.
    pub echo_auth: bool,
    next: u64,
}

pub struct Fake {
    pub url: String,
    pub state: Arc<Mutex<State>>,
}

impl Fake {
    pub async fn start() -> Self {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
        let state = Arc::new(Mutex::new(State::default()));
        let s = state.clone();
        tokio::spawn(async move {
            while let Ok((mut c, _)) = l.accept().await {
                let s = s.clone();
                tokio::spawn(async move {
                    let Some((auth, body)) = read(&mut c).await else {
                        return;
                    };
                    let out = s.lock().unwrap().answer(auth, &body).to_string();
                    let head = format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                        out.len()
                    );
                    let _ = c.write_all(head.as_bytes()).await;
                    let _ = c.write_all(out.as_bytes()).await;
                });
            }
        });
        Self { url, state }
    }

    pub fn st(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    /// A pull request, with its node id `PR_<number>`.
    pub fn pr(&self, repo: &str, pr: u64, author: &str) {
        let v = (format!("PR_{pr}"), author.to_string());
        self.st().prs.insert((repo.to_string(), pr), v);
    }

    /// A review thread a reviewer began, with its first comment `<thread>_c0`.
    pub fn thread(&self, repo: &str, pr: u64, id: &str) {
        let first = format!("{id}_c0");
        let mut st = self.st();
        st.comments.insert(
            first.clone(),
            comment(repo, pr, "Please rename it.", false, true, None),
        );
        st.threads.insert(
            id.into(),
            Thread {
                repo: repo.into(),
                pr,
                resolved: false,
                comments: vec![first],
            },
        );
    }

    /// A comment of the owner's, a review reply in `thread` or else on the conversation.
    pub fn mine(&self, repo: &str, pr: u64, id: &str, body: &str, thread: Option<&str>) {
        let mut st = self.st();
        let root = thread
            .and_then(|t| st.threads.get(t))
            .map(|t| t.comments[0].clone());
        st.comments.insert(
            id.into(),
            comment(repo, pr, body, true, thread.is_some(), root),
        );
        if let Some(t) = thread.and_then(|t| st.threads.get_mut(t)) {
            t.comments.push(id.into());
        }
    }
}

fn comment(
    repo: &str,
    pr: u64,
    body: &str,
    mine: bool,
    review: bool,
    reply_to: Option<String>,
) -> Comment {
    Comment {
        reply_to,
        repo: repo.into(),
        pr,
        body: body.into(),
        mine,
        review,
    }
}

/// One request: its Authorization header and its body.
async fn read(c: &mut tokio::net::TcpStream) -> Option<(String, Vec<u8>)> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let end = loop {
        let n = c.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
    };
    let head = String::from_utf8_lossy(&buf[..end]).to_string();
    let field = |name: &str| {
        head.lines().find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim()
                .eq_ignore_ascii_case(name)
                .then(|| v.trim().to_string())
        })
    };
    let len: usize = field("content-length")?.parse().ok()?;
    while buf.len() < end + len {
        let n = c.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    Some((
        field("authorization").unwrap_or_default(),
        buf[end..end + len].to_vec(),
    ))
}

impl State {
    fn answer(&mut self, auth: String, body: &[u8]) -> Value {
        self.bodies.push(String::from_utf8_lossy(body).into_owned());
        let req: Value = serde_json::from_slice(body).unwrap_or_default();
        let q = req["query"].as_str().unwrap_or("").to_string();
        let v = &req["variables"];
        let said = |m: String| match m.starts_with("Could not resolve to a") {
            true => json!({"errors": [{"type": "NOT_FOUND", "message": m}]}),
            false => json!({"errors": [{"message": m}]}),
        };
        let echo = if self.echo_auth {
            format!(" (sent {auth})")
        } else {
            String::new()
        };
        self.auth.push(auth);
        let data = match self.data(&q, v) {
            Ok(d) => d,
            Err(m) => return said(format!("{m}{echo}")),
        };
        json!({"data": data})
    }

    fn data(&mut self, q: &str, v: &Value) -> Result<Value, String> {
        let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
        if q.starts_with("mutation") {
            return self.mutation(q, v);
        }
        if q.contains("issueOrPullRequest(number") {
            let repo = format!("{}/{}", s("o"), s("n"));
            let n = v["p"].as_u64().unwrap_or(0);
            let Some((_, author)) = self.prs.get(&(repo.clone(), n)) else {
                return Ok(json!({"repository": {"issueOrPullRequest": null}}));
            };
            let said = |c: &String| json!({"id": c, "body": format!("{}{}", self.comments[c].body, self.plant), "author": {"login": "reviewer"}});
            let threads: Vec<Value> = (self.threads.iter())
                .filter(|(_, t)| t.repo == repo && t.pr == n)
                .map(|(id, t)| {
                    json!({"id": id, "isResolved": t.resolved, "path": "src/tide.rs", "line": 7,
                    "comments": {"nodes": t.comments.iter().map(said).collect::<Vec<_>>()}})
                })
                .collect();
            return Ok(json!({"repository": {"issueOrPullRequest": {
                "__typename": "PullRequest", "title": "Tides", "state": "OPEN", "body": "Adds the tides.",
                "author": {"login": author}, "reviewThreads": {"totalCount": 9, "nodes": threads}}}}));
        }
        if q.contains("pullRequest(number") {
            let key = (
                format!("{}/{}", s("o"), s("n")),
                v["p"].as_u64().unwrap_or(0),
            );
            let p = self
                .prs
                .get(&key)
                .map(|(id, a)| json!({"id": id, "author": {"login": a}}));
            return Ok(json!({"repository": {"pullRequest": p}}));
        }
        // A repository it holds nothing of is one the token may not see: GitHub answers that it
        // does not exist, as it answers for every node in it.
        if q.contains("repository(owner") {
            let repo = format!("{}/{}", s("o"), s("n"));
            let known = self.prs.keys().any(|(r, _)| *r == repo)
                || self.threads.values().any(|t| t.repo == repo);
            if !known {
                return Err(format!(
                    "Could not resolve to a Repository with the name '{repo}'."
                ));
            }
            return Ok(json!({"repository": {"id": format!("R_{repo}")}}));
        }
        if q.contains("on PullRequestReviewThread") {
            let id = s("t");
            let node = match self.threads.get(&id) {
                Some(t) => json!({
                    "__typename": "PullRequestReviewThread",
                    "isResolved": t.resolved,
                    "pullRequest": {"number": t.pr, "repository": {"nameWithOwner": t.repo}},
                    "comments": {"nodes": t.comments.iter().map(|c| json!({"id": c})).collect::<Vec<_>>()},
                }),
                None if self.comments.contains_key(&id) => json!({"__typename": "IssueComment"}),
                None => {
                    return Err(format!(
                        "Could not resolve to a node with the global id of '{id}'"
                    ))
                }
            };
            return Ok(json!({"node": node}));
        }
        if q.contains("on IssueComment") {
            let id = s("c");
            let c = self.comments.get(&id).ok_or(format!(
                "Could not resolve to a node with the global id of '{id}'"
            ))?;
            return Ok(json!({"node": {
                "__typename": if c.review { "PullRequestReviewComment" } else { "IssueComment" },
                "body": c.body,
                "viewerDidAuthor": c.mine,
                "replyTo": c.reply_to.as_ref().map(|r| json!({"id": r})),
                "pullRequest": {"number": c.pr, "repository": {"nameWithOwner": c.repo}},
            }}));
        }
        Err("unknown query".into())
    }

    fn mutation(&mut self, q: &str, v: &Value) -> Result<Value, String> {
        let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
        if q.contains("unresolveReviewThread") || q.contains("resolveReviewThread") {
            let to = !q.contains("unresolveReviewThread");
            let t = self.threads.get_mut(&s("t")).ok_or("no such thread")?;
            t.resolved = to;
            let f = if to {
                "resolveReviewThread"
            } else {
                "unresolveReviewThread"
            };
            return Ok(json!({f: {"thread": {"isResolved": to}}}));
        }
        if q.contains("addPullRequestReviewThreadReply") {
            let t = self.threads.get(&s("t")).cloned().ok_or("no such thread")?;
            let id = self.new_id("PRRC");
            self.comments.insert(
                id.clone(),
                comment(
                    &t.repo,
                    t.pr,
                    &s("b"),
                    true,
                    true,
                    t.comments.first().cloned(),
                ),
            );
            self.threads
                .get_mut(&s("t"))
                .unwrap()
                .comments
                .push(id.clone());
            return Ok(json!({"addPullRequestReviewThreadReply": {"comment": self.shown(&id)}}));
        }
        if q.contains("addComment") {
            let subject = s("s");
            let (repo, pr) = self
                .prs
                .iter()
                .find(|(_, (id, _))| *id == subject)
                .map(|(k, _)| k.clone())
                .ok_or("no such subject")?;
            let id = self.new_id("IC");
            self.comments
                .insert(id.clone(), comment(&repo, pr, &s("b"), true, false, None));
            return Ok(json!({"addComment": {"commentEdge": {"node": self.shown(&id)}}}));
        }
        if q.contains("deleteIssueComment") || q.contains("deletePullRequestReviewComment") {
            let id = s("c");
            self.comments.remove(&id).ok_or("no such comment")?;
            for t in self.threads.values_mut() {
                t.comments.retain(|c| *c != id);
            }
            return Ok(json!({"x": {"clientMutationId": null}}));
        }
        Err("unknown mutation".into())
    }

    fn new_id(&mut self, prefix: &str) -> String {
        self.next += 1;
        format!("{prefix}_new{}", self.next)
    }

    /// A comment as a mutation returns it, with the planted text after its body.
    fn shown(&self, id: &str) -> Value {
        let c = &self.comments[id];
        json!({
            "id": id,
            "url": format!("https://github.example/{}/pull/{}#{id}", c.repo, c.pr),
            "body": format!("{}{}", c.body, self.plant),
        })
    }
}
