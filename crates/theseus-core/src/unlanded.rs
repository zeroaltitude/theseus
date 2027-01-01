//! Finished work on Theseus himself that nobody landed: "Not landed", until it is landed, looked at by him, or dropped.
//!
//! Git alone says whether it was landed: a landing merges the worktree's commit, so main holds it, whoever called for the landing. Git is
//! asked beside the read. **Where something cannot be told, nothing is said:** a worktree that is gone, a git with no answer.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use theseus_protocol::stage::{AtWork, Pill};
use theseus_protocol::tasks::{TaskKind, TaskRecord, TaskState};
use theseus_protocol::TaskInfo;

use crate::landing::{book, git, remote_of, Place};
use crate::rpc::Core;
use crate::task_graph::of_session;

/// How long one git may take, and after how long a "no", or no answer, is asked again: somebody may have pushed main by hand.
const GIT: Duration = Duration::from_secs(10);
const AGAIN_MS: u64 = 3_600_000;
/// What ended longer ago is not told.
const TOLD_MS: u64 = 14 * 86_400_000;
/// What a checkout of his own source has.
const SOURCE: &str = "crates/theseusd/Cargo.toml";

/// The checkouts that a run edited, each with its last edit.
type Trees = BTreeMap<PathBuf, u64>;

/// Git's answer for a worktree: whether its commit is landed, when that was asked, and the commits that were being landed then.
type Asked = (Option<bool>, u64, Vec<String>);

/// What is kept of it in memory.
#[derive(Debug, Default)]
pub struct Board {
    /// Of the runs that have ended.
    trees: Mutex<HashMap<String, Trees>>,
    /// By the worktree and its last edit.
    asked: Arc<Mutex<HashMap<(PathBuf, u64), Asked>>>,
}

fn over(t: &TaskInfo) -> bool {
    !matches!(t.state.as_str(), "queued" | "running" | "waiting")
}

impl Core {
    /// The newest run in each worktree of his source, where that has ended well and is not landed, with the worktree as `beside`. `tasks`
    /// is every task; none where nothing of his lands. No read waits for git: one thread asks it, and the next read hears the answer.
    pub fn not_landed(&self, tasks: &[TaskInfo], plans: &[TaskRecord]) -> Option<Vec<AtWork>> {
        let (place, now) = (self.landing_place().ok()?, self.kernel.now_ms());
        let mut newest: BTreeMap<PathBuf, (u64, &TaskInfo)> = BTreeMap::new();
        for t in tasks.iter().filter(|t| now < t.updated_at_ms + TOLD_MS) {
            for (tree, at) in self.trees_of(t) {
                let was = newest.entry(tree).or_insert((at, t));
                *was = std::cmp::max_by_key(*was, (at, t), |w| w.0);
            }
        }
        newest.retain(|tree, (_, t)| ended(t, tasks, plans) && tree.join(SOURCE).is_file());
        let book = book::read(&self.store).unwrap_or_default().into_iter();
        let landing: Vec<String> = book.filter(|l| l.goes_on()).map(|l| l.commit).collect();
        let asked = self.unlanded.asked.clone();
        let (mut kept, mut ask, mut out) = (asked.lock().unwrap(), vec![], vec![]);
        for (tree, (at, t)) in newest {
            let key = (tree, at);
            let (held, when, of) = kept.entry(key.clone()).or_default();
            // A yes stands, unless it was that of a landing.
            let yes = *held == Some(true) && of.is_empty();
            if !yes && (*of != landing || now >= *when + AGAIN_MS) {
                (*when, *of) = (now, landing.clone());
                ask.push(key.clone());
            }
            if *held == Some(false) {
                let clean = |t: &str| Some(self.tools.scrubber.scrub(t).0);
                out.push(AtWork {
                    id: t.task_id.clone(),
                    session: t.task_id.clone(),
                    pill: Pill::NotLanded,
                    title: clean(t.title.as_deref().unwrap_or("A task with no title")),
                    beside: clean(&key.0.to_string_lossy()),
                    since_ms: Some(at),
                });
            }
        }
        drop(kept);
        let remote = remote_of(&self.cfg).to_string();
        std::thread::spawn(move || {
            for key in ask {
                let held = held(&place, &remote, &key.0, &landing);
                let mut kept = asked.lock().unwrap();
                kept.insert(key, (held, now, landing.clone()));
            }
        });
        Some(out)
    }

    fn trees_of(&self, t: &TaskInfo) -> Trees {
        let mut kept = self.unlanded.trees.lock().unwrap();
        if let Some(all) = kept.get(&t.task_id) {
            return all.clone();
        }
        let mut all = Trees::new();
        for (_, p) in crate::rewind::rows(&self.store, &t.task_id).unwrap_or_default() {
            if let Some(tree) = theseus_tools::worktree::checkout_of(p.path.as_ref()) {
                all.insert(tree, p.at_ms);
            }
        }
        if over(t) {
            kept.insert(t.task_id.clone(), all.clone());
        }
        all
    }
}

/// Whether `t` has ended well with nothing above it still open, and he has not settled it.
fn ended(t: &TaskInfo, tasks: &[TaskInfo], records: &[TaskRecord]) -> bool {
    let above = |t: &TaskInfo| tasks.iter().find(|p| p.task_id == t.parent_session_id);
    let record = |id: &str| records.iter().find(|r| r.id == id);
    let plan = record(&of_session(&t.task_id)).and_then(|r| record(r.parent.as_deref()?));
    t.state == "complete"
        && t.cleared_at_ms.is_none()
        && !theseus_protocol::sent_back(t.ended_reason.as_deref())
        && std::iter::successors(above(t), |p| above(p)).all(over)
        // Theseus closes the planned task of a run that ended well: what is open goes on, and what he closed or dropped is settled.
        && plan.filter(|p| p.session.is_none() && p.kind == TaskKind::Item).is_none_or(|p| {
            p.state == TaskState::Done && p.evidence.last().is_some_and(|e| e.by == "Theseus")
        })
}

/// Whether all that is committed in `tree` is in one of: the landing clone's main, its own clone's, and what is being `landing`. A change
/// counts where the same one is there under another commit. None where no yes was heard and one of them gave no answer.
fn held(place: &Place, remote: &str, tree: &Path, landing: &[String]) -> Option<bool> {
    let at = Place {
        repo: tree.into(),
        ..place.clone()
    };
    let mut mains = vec![git::main_of(place, remote).ok()?, format!("{remote}/main")];
    mains.extend_from_slice(landing);
    let said = mains.iter().map(|main| {
        let ask = format!("rev-list -n1 --cherry-pick --right-only --no-merges {main}...HEAD");
        let args: Vec<&str> = ask.split(' ').collect();
        let out = git::limited(at.git_command(tree, &args).ok()?, GIT).ok()?;
        out.status.success().then_some(out.stdout.is_empty())
    });
    let said: Vec<Option<bool>> = said.collect();
    let yes = said.contains(&Some(true));
    (yes || !said.contains(&None)).then_some(yes)
}

#[cfg(test)]
#[path = "tests_unlanded.rs"]
mod tests;
