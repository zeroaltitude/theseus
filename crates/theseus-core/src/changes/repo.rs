//! What git says of a branch: its reflog, its last commit, and whether another commit contains it. Every git runs
//! through [`Place`], hardened as the self loop's is. Nothing is fetched here.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::rsi::tree::Place;

/// Where a path lies: its repository's root, and the branch its worktree is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lies {
    pub repo: PathBuf,
    pub branch: Option<String>,
}

/// The repository `path` is in, by the first `.git` at or above it.
pub fn locate(path: &Path) -> Option<Lies> {
    let (top, dot) = path
        .ancestors()
        .map(|d| (d, d.join(".git")))
        .find(|(_, g)| g.exists())?;
    let (repo, dir) = if dot.is_dir() {
        (top.to_path_buf(), dot)
    } else {
        let said = std::fs::read_to_string(&dot).ok()?;
        let dir = top.join(said.strip_prefix("gitdir:")?.trim());
        // `<repo>/.git/worktrees/<name>`
        let common = dir.parent()?.parent()?;
        (common.file_name()? == ".git").then_some(())?;
        (common.parent()?.to_path_buf(), dir)
    };
    let head = std::fs::read_to_string(dir.join("HEAD")).unwrap_or_default();
    let branch = head
        .trim()
        .strip_prefix("ref: refs/heads/")
        .map(str::to_string);
    Some(Lies { repo, branch })
}

/// One entry of a branch's reflog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub at_ms: u64,
    pub to: String,
    pub what: String,
}

impl Entry {
    /// The subject, for a commit made on the branch: not a merge, a reset, or the branch's start.
    pub fn own(&self) -> Option<&str> {
        let (verb, subject) = self.what.split_once(": ")?;
        let commit = verb.starts_with("commit") && !verb.contains("merge");
        (commit || verb.starts_with("cherry-pick") || verb == "am").then_some(subject)
    }
}

impl Entry {
    /// The branch this entry merged in, where it was not main.
    pub fn merged(&self) -> Option<&str> {
        let name = self.what.strip_prefix("merge ")?.split(": ").next()?;
        let last = name.rsplit('/').next();
        (last != Some("main") && last != Some("master")).then_some(name)
    }
}

/// Whether a branch with this log is a bundle of changes: two others or more were merged into it, or one was and it has
/// no commit of its own. A change that took one other in, to build on it, is a change.
pub fn is_bundle(log: &[Entry]) -> bool {
    let in_it: HashSet<&str> = log.iter().filter_map(Entry::merged).collect();
    in_it.len() > 1 || (in_it.len() == 1 && !log.iter().any(|e| e.own().is_some()))
}

/// The branch's reflog, oldest first; empty when git kept none.
pub fn reflog(repo: &Path, branch: &str) -> Vec<Entry> {
    // A name from a command line leads nowhere but to a branch's log.
    if branch.is_empty() || branch.starts_with('/') || branch.split('/').any(|p| p == "..") {
        return Vec::new();
    }
    let log = repo.join(".git/logs/refs/heads").join(branch);
    let text = std::fs::read(log).unwrap_or_default();
    String::from_utf8_lossy(&text)
        .lines()
        .filter_map(|l| {
            let (who, what) = l.split_once('\t').unwrap_or((l, ""));
            let at: u64 = who.rsplit(' ').nth(1)?.parse().ok()?;
            Some(Entry {
                at_ms: at * 1_000,
                to: who.split(' ').nth(1)?.to_string(),
                what: what.to_string(),
            })
        })
        .collect()
}

fn asked(p: &Place, args: &[&str]) -> Option<String> {
    let o = p.git(&p.repo, args).ok()?;
    let said = String::from_utf8_lossy(&o.stdout).trim().to_string();
    o.status.success().then_some(said)
}

/// Every branch's last commit.
pub fn tips(p: &Place) -> HashMap<String, String> {
    let said = asked(
        p,
        &[
            "for-each-ref",
            "--format=%(objectname) %(refname:lstrip=2)",
            "refs/heads",
        ],
    );
    said.unwrap_or_default()
        .lines()
        .filter_map(|l| l.split_once(' '))
        .map(|(c, b)| (b.to_string(), c.to_string()))
        .collect()
}

/// Main as `remote` last gave it, or as it is here where the repository has no such remote.
pub fn main_of(p: &Place, remote: &str) -> Option<String> {
    [
        format!("refs/remotes/{remote}/main"),
        "refs/heads/main".into(),
    ]
    .iter()
    .find_map(|r| {
        let c = asked(
            p,
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("{r}^{{commit}}"),
            ],
        );
        c.filter(|c| !c.is_empty())
    })
}

/// Whether the repository has the commit.
pub fn has(p: &Place, commit: &str) -> bool {
    let hex = commit.len() >= 7 && commit.bytes().all(|b| b.is_ascii_hexdigit());
    hex && asked(p, &["cat-file", "-e", &format!("{commit}^{{commit}}")]).is_some()
}

/// A commit's id, in its own bytes.
type Id = [u8; 20];

fn id(hex: &str) -> Option<Id> {
    let mut out = [0; 20];
    (hex.len() == 40 && hex.is_ascii()).then_some(())?;
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

/// How many commits' histories are kept: main's, the running build's, and the bundles'.
const KEPT: usize = 32;

/// What a commit contains, asked of git once a commit: one question a branch would be a quarter of a second each in a
/// repository of this size, and history does not change.
type Histories = HashMap<(PathBuf, String), Arc<HashSet<Id>>>;

#[derive(Debug, Default)]
pub struct Known {
    inside: Mutex<Histories>,
    since: Mutex<HashMap<(PathBuf, String, String), Option<u64>>>,
}

impl Known {
    fn history(&self, p: &Place, whole: &str) -> Option<Arc<HashSet<Id>>> {
        let key = (p.repo.clone(), whole.to_string());
        if let Some(known) = self.inside.lock().ok()?.get(&key) {
            return Some(known.clone());
        }
        has(p, whole).then_some(())?;
        let said = asked(p, &["rev-list", whole])?;
        let all: Arc<HashSet<Id>> = Arc::new(said.lines().filter_map(id).collect());
        let mut kept = self.inside.lock().ok()?;
        if kept.len() >= KEPT {
            kept.clear();
        }
        kept.insert(key, all.clone());
        Some(all)
    }

    /// Whether `whole` contains `part`; none when git cannot say (a commit the repository lacks).
    pub fn contains(&self, p: &Place, whole: &str, part: &str) -> Option<bool> {
        if whole == part {
            return Some(true);
        }
        let inside = self.history(p, whole)?.contains(&id(part)?);
        // No is an answer only of a commit that is here.
        (inside || has(p, part)).then_some(inside)
    }

    /// When `main` came to contain `part`: the time of the first commit of main's own line that has it.
    pub fn merged_at(&self, p: &Place, main: &str, part: &str) -> Option<u64> {
        let key = (p.repo.clone(), main.to_string(), part.to_string());
        if let Some(known) = self.since.lock().ok()?.get(&key) {
            return *known;
        }
        let range = format!("{part}..{main}");
        let line = asked(p, &["rev-list", "--first-parent", "--reverse", &range])?;
        let has = asked(p, &["rev-list", "--ancestry-path", &range])?;
        let has: HashSet<&str> = has.lines().collect();
        let first = line.lines().find(|c| has.contains(c)).unwrap_or(part);
        let at = asked(p, &["show", "-s", "--format=%ct", first])
            .and_then(|t| t.parse::<u64>().ok())
            .map(|s| s * 1_000);
        self.since.lock().ok()?.insert(key, at);
        at
    }
}
