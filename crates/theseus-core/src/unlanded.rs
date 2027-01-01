//! Finished work on Theseus himself that nobody landed: "Not landed", until it is landed, looked at by him, or dropped.
//!
//! The newest run that left a worktree of his own source changed answers for it, once it has ended well. What is on record says
//! whether it was landed (the landings' book: from that worktree, or by what the run is part of); where it does not, git is asked once,
//! beside the read, whether main or a landing holds that worktree's commit. **Where something cannot be told, nothing is said:** a
//! worktree that is gone, work older than the book, a git with no answer.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use theseus_protocol::stage::{AtWork, Pill};
use theseus_protocol::tasks::{TaskRecord, TaskState};
use theseus_protocol::TaskInfo;

use crate::landing::book::{self, Landing, Step};
use crate::landing::{git, remote_of, tree_git, Place};
use crate::rpc::Core;
use crate::task_graph::of_session;

/// How long git may take, and after how long one that said "no", or nothing, is asked again: somebody may have pushed main by hand.
const GIT: Duration = Duration::from_secs(10);
const AGAIN_MS: u64 = 3_600_000;
/// What the checkout of his own source has.
const SOURCE: &str = "crates/theseusd/Cargo.toml";

/// The worktrees of his source that a run left changed, each with its last edit.
type Trees = Arc<Vec<(PathBuf, u64)>>;
/// Git's answers, by the worktree and its last edit: whether its commit is on main or landed, and when that was asked.
type Asked = Arc<Mutex<HashMap<(PathBuf, u64), (Option<bool>, u64)>>>;

/// What is kept of it in memory.
#[derive(Debug, Default)]
pub struct Board {
    /// Of the runs that have ended.
    trees: Mutex<HashMap<String, Trees>>,
    asked: Asked,
}

/// The checkout that `path` is in, by its one name on the disk.
pub(crate) fn tree_of(path: &Path) -> Option<PathBuf> {
    theseus_tools::worktree::checkout_of(path).map(|d| std::fs::canonicalize(&d).unwrap_or(d))
}

fn over(t: &TaskInfo) -> bool {
    !matches!(t.state.as_str(), "queued" | "running" | "waiting")
}

impl Core {
    /// Those runs among `tasks`, which is every task, newest first: the worktree of each is `beside`.
    pub(crate) fn not_landed(&self, tasks: &[TaskInfo], records: &[TaskRecord]) -> Vec<AtWork> {
        let all = book::read(&self.store).unwrap_or_default();
        // The oldest that is over: those before it have left the book.
        let first = all.iter().find(|l| !l.goes_on()).or(all.first());
        let Some(since) = first.map(|l| l.at_ms) else {
            return vec![];
        };
        let mut newest: BTreeMap<PathBuf, (u64, &TaskInfo)> = BTreeMap::new();
        for t in tasks.iter().filter(|t| t.updated_at_ms >= since) {
            for (tree, at) in self.trees_of(t).iter() {
                if newest.get(tree).is_none_or(|(was, _)| at > was) {
                    newest.insert(tree.clone(), (*at, t));
                }
            }
        }
        let by: HashMap<&str, &TaskInfo> = tasks.iter().map(|t| (t.task_id.as_str(), t)).collect();
        let rec: HashMap<&str, &TaskRecord> = records.iter().map(|r| (r.id.as_str(), r)).collect();
        let waits = |tree: &Path, at: u64, t: &TaskInfo| {
            let above = |s: &str| {
                let up = by.get(s).map(|p| p.parent_session_id.as_str());
                up.filter(|s| !s.is_empty())
            };
            let ups: Vec<&str> =
                std::iter::successors(Some(t.task_id.as_str()), |s| above(s)).collect();
            let planned = |s: &str| {
                let of = rec.get(of_session(s).as_str())?.parent.as_deref();
                rec.get(of?).filter(|p| p.session.is_none())
            };
            let task = planned(&t.task_id);
            // By Theseus's engine: what he closed or dropped himself, he has settled.
            let settled = task.is_some_and(|p| {
                p.state != TaskState::Done || p.evidence.last().is_none_or(|e| e.by != "Theseus")
            });
            let part_of = |l: &Landing| {
                let same = task.is_some_and(|a| planned(&l.session).is_some_and(|b| a.id == b.id));
                // A conversation lands the work of many: git says whether this was in it, but for a record from before `tree`.
                let many = !by.contains_key(l.session.as_str()) && !l.tree.is_empty();
                same || (ups.contains(&l.session.as_str()) && !many)
            };
            let landed = |l: &&Landing| {
                !matches!(l.step, Step::Stopped(_))
                    && l.at_ms >= at
                    && (Path::new(&l.tree) == tree || part_of(l))
            };
            t.state == "complete"
                && at >= since
                && t.cleared_at_ms.is_none()
                && !settled
                && !theseus_protocol::sent_back(t.ended_reason.as_deref())
                && ups[1..].iter().all(|s| by.get(s).is_none_or(|p| over(p)))
                && !all.iter().any(|l| landed(&l))
                && self.git_holds(tree, at, &all) == Some(false)
        };
        let clean = |t: &str| self.tools.scrubber.scrub(t).0;
        let mut out: Vec<AtWork> = (newest.iter())
            .filter(|(tree, (at, t))| waits(tree, *at, t))
            .map(|(tree, (at, t))| AtWork {
                id: t.task_id.clone(),
                session: t.task_id.clone(),
                pill: Pill::NotLanded,
                title: Some(clean(t.title.as_deref().unwrap_or("A task with no title"))),
                beside: Some(clean(&tree.to_string_lossy())),
                since_ms: Some(*at),
            })
            .collect();
        out.sort_by_key(|w| std::cmp::Reverse(w.since_ms));
        let mut seen = HashSet::new();
        out.retain(|w| seen.insert(w.id.clone()));
        out
    }

    /// The worktrees of his source that `t` left changed: none of a check's, which reads. Kept once it has ended.
    fn trees_of(&self, t: &TaskInfo) -> Trees {
        let mut kept = (self.unlanded.trees.lock()).unwrap_or_else(PoisonError::into_inner);
        if let Some(all) = kept.get(&t.task_id) {
            return all.clone();
        }
        let left = match t.check.is_some() {
            true => vec![],
            false => self.files_changed(&t.task_id),
        };
        let mut all: BTreeMap<PathBuf, u64> = BTreeMap::new();
        for (_, p) in crate::rewind::rows(&self.store, &t.task_id).unwrap_or_default() {
            let own = tree_of(p.path.as_ref())
                .filter(|d| left.contains(&p.path) && d.join(SOURCE).is_file());
            if let Some(tree) = own {
                let at = all.entry(tree).or_default();
                *at = p.at_ms.max(*at);
            }
        }
        let all: Trees = Arc::new(all.into_iter().collect());
        if over(t) {
            kept.insert(t.task_id.clone(), all.clone());
        }
        all
    }

    /// Whether main, or what was landed, holds the commit of `tree`; none while it is not known. Git is asked by a thread of its own, so
    /// no read waits for it, and a yes stands.
    fn git_holds(&self, tree: &Path, at: u64, all: &[Landing]) -> Option<bool> {
        if !tree.join(".git").exists() {
            return None;
        }
        let (key, now) = ((tree.to_path_buf(), at), self.kernel.now_ms());
        let asked = Arc::clone(&self.unlanded.asked);
        let mut kept = asked.lock().unwrap_or_else(PoisonError::into_inner);
        let was = kept.get(&key).copied();
        // What was called to be landed since may hold it.
        let last = all.iter().map(|l| l.at_ms).max().unwrap_or_default();
        if was.is_some_and(|(said, when)| {
            said == Some(true) || (now < when + AGAIN_MS && last <= when)
        }) {
            return was?.0;
        }
        let said = was.and_then(|(said, _)| said);
        kept.insert(key.clone(), (said, now));
        drop(kept);
        // A pattern, since one that matches nothing is no error; and what a clone does not have is passed over.
        let main = format!("--remotes={}/mai[n]", remote_of(&self.cfg));
        let mut args = [
            "rev-list",
            "-n1",
            "--ignore-missing",
            "HEAD",
            "--not",
            &main,
        ]
        .map(str::to_string)
        .to_vec();
        let landed = all.iter().filter(|l| !matches!(l.step, Step::Stopped(_)));
        args.extend(landed.map(|l| l.commit.clone()).filter(|c| !c.is_empty()));
        let repo = tree_git::common_dir(tree).and_then(|d| Some(d.parent()?.to_path_buf()));
        let p = Place::of(&self.cfg, &repo?);
        std::thread::spawn(move || {
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            let out = (p.git_command(&key.0, &args)).and_then(|mut c| {
                c.env("GIT_NO_LAZY_FETCH", "1");
                git::limited(c, GIT)
            });
            let said = out
                .ok()
                .filter(|o| o.status.success())
                .map(|o| o.stdout.is_empty());
            let mut kept = asked.lock().unwrap_or_else(PoisonError::into_inner);
            kept.insert(key, (said, now));
        });
        said
    }
}

#[cfg(test)]
#[path = "tests_unlanded.rs"]
mod tests;
