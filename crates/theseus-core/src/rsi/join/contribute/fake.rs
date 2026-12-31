//! A stand-in for GitHub's REST API on a loopback port, over bare repositories in a folder (`<owner>/<name>.git`):
//! whose key it is, a repository, a fork (a bare clone, as GitHub's is), pull requests and issues. It writes down
//! every request, so a test can say what was asked and with which key. Shared by theseusd's tests of the setup.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::{json, Value};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

/// Made up, and begins as a made-up one must (`github::MADE_UP`).
pub const KEY: &str = "ghp_stand_in_key_0123456789abcdef";

pub struct State {
    pub root: PathBuf,
    pub login: String,
    /// The key's scopes; none for a fine-grained key.
    pub scopes: Option<String>,
    /// Repositories that are forks, and of what.
    pub forks: Vec<(String, String)>,
    pub pulls: Vec<Value>,
    pub issues: Vec<Value>,
    /// What was written on pull requests: each with its `number` and its `list` (`reviews`, `comments`, `lines`).
    pub words: Vec<Value>,
    /// Checks: each with the commit (or the branch) it is `of`.
    pub checks: Vec<Value>,
    /// Runs of the public checks, each with its `jobs`.
    pub runs: Vec<Value>,
    /// Who put a thumb up under what.
    pub thumbs: Vec<(String, u64)>,
    /// Every request: `METHOD path body`.
    pub asked: Vec<String>,
    /// Repositories the key may write to beside its account's own.
    pub writes: Vec<String>,
    /// The next change of a pull request is made, and its answer is lost.
    pub lose_patch: bool,
    /// The same of the next pull request that is opened.
    pub lose_post: bool,
    /// The next pull request is not opened, and nobody knows.
    pub fail_post: bool,
    /// The next change of a pull request is refused.
    pub fail_patch: bool,
    /// No comment is taken any more.
    pub locked: bool,
    /// Pull requests may not be opened with this key.
    pub no_pulls: bool,
    /// It answers nothing: each connection is closed.
    pub down: bool,
    /// Done each time a request comes that begins so.
    pub at: Option<(String, Arc<dyn Fn() + Send + Sync>)>,
    /// Done each time a repository is asked about.
    pub at_repo: Option<Arc<dyn Fn() + Send + Sync>>,
}

pub struct Fake {
    pub url: String,
    /// For a hook to change while the loop runs; else [`Self::st`].
    pub state: Arc<Mutex<State>>,
}

impl Fake {
    /// Over the bare repositories in `root`.
    pub async fn start(root: &Path) -> Self {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
        let state = Arc::new(Mutex::new(State {
            root: root.to_path_buf(),
            login: "sailor".into(),
            scopes: Some("public_repo".into()),
            forks: vec![],
            pulls: vec![],
            issues: vec![],
            words: vec![],
            checks: vec![],
            runs: vec![],
            thumbs: vec![],
            asked: vec![],
            writes: vec![],
            lose_patch: false,
            lose_post: false,
            fail_post: false,
            fail_patch: false,
            locked: false,
            no_pulls: false,
            down: false,
            at: None,
            at_repo: None,
        }));
        let s = state.clone();
        tokio::spawn(async move {
            while let Ok((mut c, _)) = l.accept().await {
                let s = s.clone();
                tokio::spawn(async move {
                    let Some((line, auth, body)) = read(&mut c).await else {
                        return;
                    };
                    let (status, headers, out) = {
                        let mut st = s.lock().unwrap();
                        if st.down {
                            return;
                        }
                        let answer = st.answer(&line, &auth, &body);
                        let lost = match line.split(' ').next() {
                            Some("PATCH") => std::mem::take(&mut st.lose_patch),
                            Some("POST") => std::mem::take(&mut st.lose_post),
                            _ => false,
                        };
                        if lost {
                            return;
                        }
                        answer
                    };
                    let out = out.to_string();
                    let head = format!(
                        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\n{headers}connection: \
                         close\r\n\r\n",
                        out.len()
                    );
                    let _ = c.write_all(head.as_bytes()).await;
                    let _ = c.write_all(out.as_bytes()).await;
                });
            }
        });
        Self { url, state }
    }

    pub fn st(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }
}

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let o = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .ok()?;
    o.status
        .success()
        .then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

impl State {
    fn bare(&self, slug: &str) -> PathBuf {
        self.root.join(format!("{slug}.git"))
    }

    /// `by`, who is `standing` to the repository, writes `text` on the pull request `number`: its id.
    pub fn writes_word(&mut self, number: u64, by: &str, standing: &str, text: &str) -> u64 {
        let id = self.words.len() as u64 + 900;
        // GitHub's time of it is the comment's id here: a later one is a larger one.
        let at = format!("t{id:06}");
        for e in self.pulls.iter_mut().chain(&mut self.issues) {
            if e["number"] == number {
                e["updated_at"] = json!(at);
            }
        }
        self.words.push(
            json!({"id": id, "number": number, "list": "comments", "user": {"login": by}, "created_at": at,
                   "author_association": standing, "body": text}),
        );
        id
    }

    fn repo(&self, slug: &str) -> Option<Value> {
        if let Some(at) = &self.at_repo {
            at();
        }
        self.bare(slug).is_dir().then(|| {
            let own = slug.starts_with(&format!("{}/", self.login));
            let mine = own || self.writes.iter().any(|w| w == slug);
            let parent = self.forks.iter().find(|(f, _)| f == slug).map(|(_, p)| p);
            json!({"full_name": slug, "private": false, "permissions": {"push": mine},
                   "parent": parent.map(|p| json!({"full_name": p}))})
        })
    }

    /// What GitHub does by itself: a pull request whose commit the root's main holds shows as merged, and one whose branch
    /// went before that as closed.
    fn follow(&mut self) {
        for i in 0..self.pulls.len() {
            let p = self.pulls[i].clone();
            if p["state"] != "open" {
                continue;
            }
            let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
            let (root, sha) = (text(&p["root"]), text(&p["head"]["sha"]));
            let from = text(&p["from"]);
            let (owner, branch) = from.split_once(':').unwrap_or_default();
            let name = root.split_once('/').unwrap_or_default().1;
            let main = git(&self.bare(&root), &["rev-parse", "refs/heads/main"]);
            let held = git(
                &self.bare(&root),
                &["merge-base", "--is-ancestor", &sha, "refs/heads/main"],
            );
            // One of somebody else's is in a fork that is not here: the root keeps its commit.
            let (at, name) = match p["theirs"] == true {
                true => (self.bare(&root), format!("refs/pull/{}/head", p["number"])),
                false => (
                    self.bare(&format!("{owner}/{name}")),
                    format!("refs/heads/{branch}"),
                ),
            };
            let there = git(&at, &["rev-parse", "--verify", &name]);
            let p = &mut self.pulls[i];
            if held.is_some() {
                p["state"] = json!("closed");
                p["merged"] = json!(true);
                p["merge_commit_sha"] = json!(main);
            } else if there.is_none() {
                p["state"] = json!("closed");
            } else if there.is_some() {
                p["head"]["sha"] = json!(there);
            }
        }
    }

    /// `PATCH` of a pull request: its text, and whether it is open.
    fn patch(&mut self, root: &str, number: &str, sent: &Value) -> (u16, String, Value) {
        let at = |p: &Value| {
            p["root"] == root && number.parse() == Ok(p["number"].as_u64().unwrap_or(0))
        };
        let Some(i) = self.pulls.iter().position(at) else {
            return (404, String::new(), json!({"message": "Not Found"}));
        };
        let p = self.pulls[i].clone();
        let from = p["from"].as_str().unwrap_or_default();
        let (owner, branch) = from.split_once(':').unwrap_or_default();
        let name = p["root"]
            .as_str()
            .and_then(|r| r.split_once('/'))
            .unwrap_or_default()
            .1;
        let there = git(
            &self.bare(&format!("{owner}/{name}")),
            &["rev-parse", "--verify", &format!("refs/heads/{branch}")],
        );
        let opens = sent["state"] == "open" && p["state"] != "open";
        let shut = p["merged"] == true || p["locked"] == true;
        if opens && (shut || there.as_deref() != p["head"]["sha"].as_str()) {
            return (422, String::new(), json!({"message": "Validation Failed"}));
        }
        if sent["state"] == "closed" && p["state"] == "open" {
            self.pulls[i]["closed_at"] = json!(format!("the {}th request", self.asked.len()));
        }
        for k in ["state", "body", "title"] {
            if sent[k].is_string() {
                self.pulls[i][k] = sent[k].clone();
            }
        }
        (200, String::new(), self.pulls[i].clone())
    }

    /// What others offered: the lists of it, its files and commits, the runs of the public checks, a close and a thumb.
    fn theirs(
        &mut self,
        method: &str,
        parts: &[&str],
        query: &str,
        sent: &Value,
    ) -> Option<(u16, String, Value)> {
        let of = |q: &str| {
            let found = query
                .split('&')
                .find_map(|x| x.strip_prefix(q)?.strip_prefix('='));
            found.map(str::to_string)
        };
        let ok = |v: Value| Some((200, String::new(), v));
        match (method, parts) {
            ("POST", ["repos", o, n, "issues"]) => {
                let number = self.issues.len() + 1;
                let i = json!({"number": number, "title": sent["title"], "body": sent["body"], "state": "open",
                               "user": {"login": self.login}, "author_association": "NONE",
                               "html_url": format!("https://github.com/{o}/{n}/issues/{number}")});
                self.issues.push(i.clone());
                Some((201, String::new(), i))
            }
            ("GET", ["repos", _, _, "issues"]) => {
                let open: Vec<&Value> = self
                    .issues
                    .iter()
                    .filter(|i| i["state"] == "open")
                    .collect();
                ok(json!(open))
            }
            ("GET", ["repos", _, _, "issues", n]) => {
                let one = self
                    .issues
                    .iter()
                    .find(|i| i["number"].as_u64() == n.parse().ok())?;
                ok(one.clone())
            }
            ("GET", ["repos", _, _, "compare", spec]) => {
                let sha = spec.strip_prefix("main...")?;
                let p = self.pulls.iter().find(|p| p["head"]["sha"] == sha)?;
                let commits = p["commits"].as_array().map_or(0, Vec::len);
                ok(json!({"files": p["files"], "commits": p["commits"], "total_commits": commits}))
            }
            ("GET", ["repos", _, _, "actions", "runs"]) => {
                let (sha, on) = (of("head_sha"), of("event"));
                let is = |r: &&Value| {
                    r["head_sha"].as_str() == sha.as_deref() && r["event"].as_str() == on.as_deref()
                };
                let all: Vec<&Value> = self.runs.iter().filter(is).collect();
                ok(json!({"workflow_runs": all}))
            }
            ("GET", ["repos", _, _, "actions", "runs", id, "jobs"]) => {
                let run = self
                    .runs
                    .iter()
                    .find(|r| r["id"].as_u64() == id.parse().ok())?;
                ok(json!({"jobs": run["jobs"]}))
            }
            ("PATCH", ["repos", _, _, "issues", n]) => {
                let one = self
                    .issues
                    .iter_mut()
                    .find(|i| i["number"].as_u64() == n.parse().ok())?;
                one["state"] = sent["state"].clone();
                one["state_reason"] = sent["state_reason"].clone();
                ok(one.clone())
            }
            ("POST", ["repos", _, _, "issues", n, "reactions"]) => {
                let one = (self.login.clone(), n.parse().ok()?);
                if !self.thumbs.contains(&one) {
                    self.thumbs.push(one);
                }
                ok(json!({"id": 1}))
            }
            _ => None,
        }
    }

    /// What was written on a pull request, and its checks.
    fn said(
        &mut self,
        method: &str,
        parts: &[&str],
        query: &str,
        sent: &Value,
    ) -> Option<(u16, String, Value)> {
        Some(match (method, parts) {
            ("GET", ["repos", _, _, "pulls" | "issues", n, list @ ("reviews" | "comments")]) => {
                let list = match (parts[3], *list) {
                    ("pulls", "comments") => "lines",
                    (_, l) => l,
                };
                let n: u64 = n.parse().unwrap();
                let since = query.split('&').find_map(|q| q.strip_prefix("since="));
                let since = since.filter(|s| s.starts_with('t')).unwrap_or_default();
                let on = |w: &&Value| {
                    let at = w["created_at"].as_str().unwrap_or_default();
                    w["number"] == n && w["list"] == list && at >= since
                };
                let all: Vec<&Value> = self.words.iter().filter(on).collect();
                (200, String::new(), json!(all))
            }
            ("POST", ["repos", _, _, "issues", _, "comments"]) if self.locked => {
                (403, String::new(), json!({"message": "This is locked"}))
            }
            ("POST", ["repos", _, _, "issues", n, "comments"]) => {
                let (by, text) = (
                    self.login.clone(),
                    sent["body"].as_str().unwrap().to_string(),
                );
                let id = self.writes_word(n.parse().unwrap(), &by, "CONTRIBUTOR", &text);
                let at = self.words.last().unwrap()["created_at"].clone();
                (201, String::new(), json!({"id": id, "created_at": at}))
            }
            ("GET", ["repos", _, _, "commits", at, "check-runs"]) => {
                let of = |c: &&Value| c["of"] == *at;
                let all: Vec<&Value> = self.checks.iter().filter(of).collect();
                (200, String::new(), json!({"check_runs": all}))
            }
            ("GET", ["repos", _, _, "check-runs", _, "annotations"]) => (
                200,
                String::new(),
                json!([{"path": "fix.sh", "message": "the ropes are not coiled"}]),
            ),
            _ => return None,
        })
    }

    fn answer(&mut self, line: &str, auth: &str, body: &str) -> (u16, String, Value) {
        self.asked.push(format!("{line} {body}"));
        if let Some((_, at)) = self.at.as_ref().filter(|(of, _)| line.starts_with(of)) {
            at();
        }
        self.follow();
        let no = |status: u16, why: &str| (status, String::new(), json!({"message": why}));
        if auth != format!("Bearer {KEY}") {
            return no(401, "Bad credentials");
        }
        let (method, path) = line.split_once(' ').unwrap_or((line, ""));
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
        let sent: Value = serde_json::from_str(body).unwrap_or_default();
        let said = self.said(method, &parts, query, &sent);
        if let Some(said) = said.or_else(|| self.theirs(method, &parts, query, &sent)) {
            return said;
        }
        match (method, parts.as_slice()) {
            ("GET", ["user"]) => {
                let scopes = (self.scopes.as_ref())
                    .map(|s| format!("x-oauth-scopes: {s}\r\n"))
                    .unwrap_or_default();
                (
                    200,
                    scopes,
                    json!({"login": self.login, "id": 4242, "name": "A Sailor"}),
                )
            }
            ("GET", ["repos", o, n]) => match self.repo(&format!("{o}/{n}")) {
                Some(r) => (200, String::new(), r),
                None => no(404, "Not Found"),
            },
            ("POST", ["repos", o, n, "forks"]) => {
                let (from, to) = (format!("{o}/{n}"), format!("{}/{n}", self.login));
                let (a, b) = (self.bare(&from), self.bare(&to));
                std::fs::create_dir_all(b.parent().unwrap()).unwrap();
                git(
                    &self.root,
                    &[
                        "clone",
                        "-q",
                        "--bare",
                        a.to_str().unwrap(),
                        b.to_str().unwrap(),
                    ],
                );
                self.forks.push((to.clone(), from));
                (202, String::new(), self.repo(&to).unwrap_or_default())
            }
            ("GET", ["repos", o, n, "pulls"]) => {
                let root = format!("{o}/{n}");
                let head = query.split('&').find_map(|q| q.strip_prefix("head="));
                let state = query.split('&').find_map(|q| q.strip_prefix("state="));
                let all: Vec<&Value> = (self.pulls.iter().rev())
                    .filter(|p| p["root"] == root)
                    .filter(|p| head.is_none_or(|h| p["from"] == h))
                    .filter(|p| state.is_none_or(|s| s == "all" || p["state"] == s))
                    .collect();
                (200, String::new(), json!(all))
            }
            ("POST", ["repos", _, _, "pulls"]) if std::mem::take(&mut self.fail_post) => {
                no(502, "Bad Gateway")
            }
            ("POST", ["repos", _, _, "pulls"]) if self.no_pulls => {
                no(403, "Resource not accessible by personal access token")
            }
            ("POST", ["repos", o, n, "pulls"]) => {
                let from = sent["head"].as_str().unwrap_or("").to_string();
                let (owner, branch) = from.split_once(':').unwrap_or(("", ""));
                let at = self.bare(&format!("{owner}/{n}"));
                let Some(sha) = git(
                    &at,
                    &["rev-parse", "--verify", &format!("refs/heads/{branch}")],
                ) else {
                    return no(422, "Validation Failed");
                };
                let root = format!("{o}/{n}");
                let number = self.pulls.iter().filter(|p| p["root"] == root).count() + 7;
                let p = json!({"root": format!("{o}/{n}"), "from": from, "number": number, "state": "open",
                               "html_url": format!("https://github.com/{o}/{n}/pull/{number}"), "merged": false,
                               "head": {"sha": sha, "label": sent["head"]}, "base": {"ref": sent["base"]}, "title": sent["title"],
                               "body": sent["body"]});
                self.pulls.push(p.clone());
                (201, String::new(), p)
            }
            ("PATCH", ["repos", _, _, "pulls", _]) if std::mem::take(&mut self.fail_patch) => {
                no(502, "Bad Gateway")
            }
            ("PATCH", ["repos", o, n, "pulls", number]) => {
                self.patch(&format!("{o}/{n}"), number, &sent)
            }
            ("GET", ["repos", o, n, "pulls", number]) => {
                let root = format!("{o}/{n}");
                let found = self.pulls.iter().find(|p| {
                    p["root"] == root && number.parse() == Ok(p["number"].as_u64().unwrap_or(0))
                });
                match found {
                    Some(p) => (200, String::new(), p.clone()),
                    None => no(404, "Not Found"),
                }
            }
            _ => no(404, "Not Found"),
        }
    }
}

/// One request: `METHOD path`, its Authorization header, its body.
async fn read(c: &mut tokio::net::TcpStream) -> Option<(String, String, String)> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let n = c.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        let text = String::from_utf8_lossy(&buf).into_owned();
        let Some((head, body)) = text.split_once("\r\n\r\n") else {
            continue;
        };
        let of = |name: &str| {
            head.lines().find_map(|l| {
                let (k, v) = l.split_once(':')?;
                k.eq_ignore_ascii_case(name).then(|| v.trim().to_string())
            })
        };
        let want: usize = of("content-length")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        if body.len() < want {
            continue;
        }
        let first = head.lines().next()?;
        let mut it = first.split(' ');
        let line = format!("{} {}", it.next()?, it.next()?);
        return Some((
            line,
            of("authorization").unwrap_or_default(),
            body.to_string(),
        ));
    }
}
