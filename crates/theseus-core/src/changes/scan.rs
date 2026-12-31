//! What the ledger and git's reflogs say together: which session's job wrote to which branch. A read of the last
//! [`WINDOW_MS`] of rows, once, and from there on by position; kept in memory and never written.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::Result;
use theseus_kernel::Kernel;
use theseus_protocol::LedgerKind;
use theseus_store::pages::ledger_kind;
use theseus_store::{kinds, Page};

use super::repo::{self, Lies};
use crate::ledger::LedgerRow;
use crate::store::Store;

/// How far back jobs are read.
pub const WINDOW_MS: u64 = 7 * 86_400_000;
/// A landing on the owner's word (`docs/design/direct-authority.md`), read by its name: the build that writes it may be
/// a later one.
pub const OWNER_LANDED: &str = "owner.landed";
pub const SELF_JOINED: &str = "self.joined";

/// A job, as its start row says it.
#[derive(Debug, Clone)]
pub struct Job {
    pub session: String,
    pub argv: Vec<String>,
    pub cwd: PathBuf,
}

/// A change that reached main through the daemon: its row.
#[derive(Debug, Clone)]
pub struct Landed {
    pub at_ms: u64,
    pub kind: String,
    pub head: String,
    pub merge: String,
    pub branch: String,
    pub title: Option<String>,
    pub item: Option<String>,
    pub session: Option<String>,
}

/// A branch of a repository.
pub type Lane = (PathBuf, String);

#[derive(Debug, Default)]
pub struct Seen {
    after: Option<u64>,
    /// Jobs not known to have ended.
    pub jobs: HashMap<String, Job>,
    /// The sessions whose jobs wrote to a branch, and when each first did.
    pub lanes: BTreeMap<Lane, BTreeMap<String, u64>>,
    /// Check tasks, by the session they check: the check's session and when it opened.
    pub checks: HashMap<String, Vec<(String, u64)>>,
    /// Each start of the daemon and its build's commit, oldest first.
    pub starts: Vec<(u64, Option<String>)>,
    pub landed: Vec<Landed>,
}

/// The git words that write a branch. A command with none of them ties nothing.
const WRITES: [&str; 9] = [
    "commit",
    "worktree",
    "cherry-pick",
    "rebase",
    "merge",
    "am",
    "switch",
    "checkout",
    "revert",
];

/// The words of a command line, quotes and separators taken off.
fn words(argv: &[String]) -> impl Iterator<Item = &str> {
    argv.iter().flat_map(|a| {
        a.split(|c: char| c.is_whitespace() || "'\"`;&|()<>=".contains(c))
            .filter(|w| !w.is_empty())
    })
}

/// Whether the command may write a branch.
fn may_write(argv: &[String]) -> bool {
    let is_git = |w: &str| w == "git" || w.ends_with("/git");
    words(argv).any(is_git) && words(argv).any(|w| WRITES.contains(&w))
}

/// The branches a command may have written: those of the worktrees it names or stands in, and those it makes (`-b`).
fn may_be(job: &Job, lies: &mut impl FnMut(&Path) -> Option<Lies>) -> HashSet<Lane> {
    let named = words(&job.argv)
        .filter(|w| w.starts_with('/'))
        .map(Path::new);
    let at: Vec<Lies> = named
        .chain([job.cwd.as_path()])
        .filter_map(&mut *lies)
        .collect();
    let all: Vec<&str> = words(&job.argv).collect();
    let made: Vec<&str> = all
        .windows(2)
        .filter(|w| matches!(w[0], "-b" | "-B" | "-c" | "-C"))
        .map(|w| w[1])
        .collect();
    let mut out = HashSet::new();
    for l in at {
        out.extend(made.iter().map(|b| (l.repo.clone(), (*b).to_string())));
        out.extend(l.branch.map(|b| (l.repo, b)));
    }
    out
}

/// Main is where changes go, and the loop's own branches are told by the loop.
fn is_lane(branch: &str) -> bool {
    !matches!(branch, "main" | "master")
        && !["self/", "asked/"].iter().any(|p| branch.starts_with(p))
}

/// Whether a job that builds is this branch's: it names it, or it names none and is a `task`'s, which has one work.
pub fn is_of(job: &Job, lane: &Lane, task: bool) -> bool {
    let named = may_be(job, &mut |p| repo::locate(p));
    named.contains(lane) || (task && !named.iter().any(|(_, b)| is_lane(b)))
}

fn s(v: &serde_json::Value, k: &str) -> Option<String> {
    v[k].as_str().filter(|s| !s.is_empty()).map(str::to_string)
}

impl Seen {
    /// Read on from where the last read ended. False while the store's index is still being built.
    pub fn read(&mut self, store: &Store, kernel: &Kernel, now_ms: u64) -> Result<bool> {
        let tags = [
            LedgerKind::ToolJobStarted.as_str(),
            LedgerKind::TaskCheckOpened.as_str(),
            LedgerKind::ServerStarted.as_str(),
            OWNER_LANDED,
            SELF_JOINED,
        ]
        .map(ledger_kind)
        .to_vec();
        loop {
            let page = Page {
                kind: kinds::LEDGER,
                tags: tags.clone(),
                after: Some(self.after.unwrap_or(0)),
                before: None,
                since_ms: Some(now_ms.saturating_sub(WINDOW_MS)),
                until_ms: None,
                limit: 512,
            };
            let Some(got) = store.ledger_page(&page)? else {
                return Ok(false);
            };
            for r in &got.records {
                if let Ok(row) = r.decode::<LedgerRow>() {
                    self.take(row);
                }
            }
            self.after = got.last.or(self.after);
            if !got.more || got.last.is_none() {
                break;
            }
        }
        self.tie(kernel, now_ms)?;
        Ok(true)
    }

    fn take(&mut self, row: LedgerRow) {
        let d = &row.data;
        match row.kind.as_str() {
            k if k == LedgerKind::ToolJobStarted.as_str() => {
                let (Some(id), Some(session)) = (s(d, "correlation_id"), row.session_id) else {
                    return;
                };
                let argv = d["argv"].as_array().into_iter().flatten();
                let job = Job {
                    session,
                    argv: argv.filter_map(|a| Some(a.as_str()?.into())).collect(),
                    cwd: s(d, "cwd").unwrap_or_default().into(),
                };
                self.jobs.insert(id, job);
            }
            k if k == LedgerKind::TaskCheckOpened.as_str() => {
                if let (Some(check), Some(of)) = (s(d, "task"), s(&d["basis"], "checked_task")) {
                    let of = self.checks.entry(of).or_default();
                    of.push((check, row.at_unix_ms));
                }
            }
            k if k == LedgerKind::ServerStarted.as_str() => {
                self.starts.push((row.at_unix_ms, s(&d["build"], "commit")));
            }
            kind => self.landed.extend(s(d, "merge").map(|merge| Landed {
                at_ms: row.at_unix_ms,
                kind: kind.into(),
                head: s(d, "head").unwrap_or_else(|| merge.clone()),
                merge,
                branch: s(d, "branch").unwrap_or_default(),
                title: s(d, "title"),
                item: s(d, "item"),
                session: s(d, "session"),
            })),
        }
    }

    /// Tie the sessions of the jobs to the branches they wrote, and forget the jobs that ended.
    fn tie(&mut self, kernel: &Kernel, now_ms: u64) -> Result<()> {
        let open: HashSet<String> = kernel
            .open_actions()?
            .into_iter()
            .map(|a| a.correlation_id)
            .collect();
        let mut at: HashMap<PathBuf, Option<Lies>> = HashMap::new();
        let mut lies = |p: &Path| {
            let known = at.entry(p.to_path_buf());
            known.or_insert_with(|| repo::locate(p)).clone()
        };
        let mut logs: HashMap<Lane, Vec<repo::Entry>> = HashMap::new();
        for (id, job) in &self.jobs {
            if !may_write(&job.argv) {
                continue;
            }
            let Some(a) = kernel.action(id)? else {
                continue;
            };
            // A reflog's clock counts whole seconds.
            let from = a.dispatched_at_ms.unwrap_or(a.planned_at_ms) / 1_000 * 1_000;
            let to = a.settled_at_ms.unwrap_or(now_ms) + 1_000;
            for lane in may_be(job, &mut lies) {
                let log = logs
                    .entry(lane.clone())
                    .or_insert_with(|| repo::reflog(&lane.0, &lane.1));
                let wrote = log.iter().find(|e| (from..=to).contains(&e.at_ms));
                if let Some(e) = wrote.filter(|_| is_lane(&lane.1)) {
                    let first = self.lanes.entry(lane).or_default();
                    let first = first.entry(job.session.clone()).or_insert(e.at_ms);
                    *first = e.at_ms.min(*first);
                }
            }
        }
        self.jobs.retain(|id, _| open.contains(id));
        Ok(())
    }

    /// What is older than the window goes: a daemon that runs for a month reads as one that began today.
    pub fn forget(&mut self, now_ms: u64) {
        let from = now_ms.saturating_sub(WINDOW_MS);
        self.landed.retain(|l| l.at_ms >= from);
        if let Some(last) = self.starts.iter().rposition(|(at, _)| *at < from) {
            // The one before the window says what ran as it began.
            self.starts.drain(..last);
        }
    }
}
