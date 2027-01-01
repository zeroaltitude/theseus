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

use crate::landing::{book, git, remote_of, tool, Place};
use crate::owner_proof::door::{self, Guarded};
use crate::rpc::Core;
use crate::task_graph::of_session;

/// How long one git may take, and after how long a "no", or no answer, is asked again: somebody may have pushed main by hand.
const GIT: Duration = Duration::from_secs(10);
const AGAIN_MS: u64 = 3_600_000;
/// Nothing is told for so long after its end: Jev may be judging still what it read last.
const SETTLES_MS: u64 = 60_000;
/// What ended longer ago is not told.
const TOLD_MS: u64 = 14 * 86_400_000;
/// What a checkout of his own source has.
const SOURCE: &str = "crates/theseusd/Cargo.toml";

/// The checkouts that a run edited, each with its last edit.
type Trees = BTreeMap<PathBuf, u64>;

/// Work that is not landed: its commit, and what his press for it would pass.
#[derive(Debug, Clone)]
struct Left {
    commit: String,
    /// Something read for it may be trying to steer Theseus, or could not be judged.
    steered: bool,
    guarded: Vec<String>,
}

/// What was found of a worktree (landed, or what is left; none where that could not be told), when it was asked, and the commits that were
/// being landed then.
type Asked = (Option<Option<Left>>, u64, Vec<String>);

/// What is kept of it in memory.
#[derive(Debug, Default)]
pub struct Board {
    /// Of the runs that have ended, as each was last touched.
    trees: Mutex<HashMap<(String, u64), Trees>>,
    /// By the worktree and when its run was last touched: one that he wrote to again is looked at again.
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
        // Every run that changed it: what an earlier one read is in the commit too.
        let mut by: HashMap<PathBuf, Vec<String>> = HashMap::new();
        for t in tasks.iter().filter(|t| now < t.updated_at_ms + TOLD_MS) {
            for (tree, at) in self.trees_of(t) {
                by.entry(tree.clone())
                    .or_default()
                    .push(t.execution_id.clone());
                let was = newest.entry(tree).or_insert((at, t));
                *was = std::cmp::max_by_key(*was, (at, t), |w| w.0);
            }
        }
        newest.retain(|tree, (_, t)| ended(t, tasks, plans, now) && tree.join(SOURCE).is_file());
        let book = book::read(&self.store).unwrap_or_default().into_iter();
        let landing: Vec<String> = book.filter(|l| l.goes_on()).map(|l| l.commit).collect();
        let asked = self.unlanded.asked.clone();
        let (mut kept, mut ask, mut out) = (asked.lock().unwrap(), vec![], vec![]);
        for (tree, (at, t)) in newest {
            let key = (tree, t.updated_at_ms);
            let (found, when, of) = kept.entry(key.clone()).or_default();
            // A yes stands, unless it was that of a landing.
            let yes = matches!(found, Some(None)) && of.is_empty();
            if !yes && (*of != landing || now >= *when + AGAIN_MS) {
                (*when, *of) = (now, landing.clone());
                ask.push((key.clone(), by.remove(&key.0).unwrap_or_default()));
            }
            if let Some(Some(f)) = found {
                let clean = |t: &str| self.tools.scrubber.scrub(t).0;
                out.push(AtWork {
                    id: t.task_id.clone(),
                    session: t.task_id.clone(),
                    pill: Pill::NotLanded,
                    title: Some(clean(t.title.as_deref().unwrap_or("A task with no title"))),
                    beside: Some(clean(&key.0.to_string_lossy())),
                    since_ms: Some(at),
                    commit: Some(f.commit.clone()),
                    steered: f.steered,
                    guarded: f.guarded.iter().map(|g| clean(g)).collect(),
                });
            }
        }
        drop(kept);
        let remote = remote_of(&self.cfg).to_string();
        let (store, kernel) = (self.store.clone(), self.kernel.clone());
        std::thread::spawn(move || {
            for (key, runs) in ask {
                let steered = || {
                    runs.iter().try_fold(false, |is, r| {
                        Ok(is || tool::steered(&store, &kernel, r, true)?)
                    })
                };
                let found = look(&place, &remote, &key.0, &landing, steered);
                let mut kept = asked.lock().unwrap();
                kept.insert(key, (found, now, landing.clone()));
            }
        });
        Some(out)
    }

    fn trees_of(&self, t: &TaskInfo) -> Trees {
        let mut kept = self.unlanded.trees.lock().unwrap();
        if let Some(all) = kept.get(&(t.task_id.clone(), t.updated_at_ms)) {
            return all.clone();
        }
        let mut all = Trees::new();
        for (_, p) in crate::rewind::rows(&self.store, &t.task_id).unwrap_or_default() {
            if let Some(tree) = theseus_tools::worktree::checkout_of(p.path.as_ref()) {
                all.insert(tree, p.at_ms);
            }
        }
        if over(t) {
            kept.insert((t.task_id.clone(), t.updated_at_ms), all.clone());
        }
        all
    }
}

/// Whether `t` ended well a while ago with nothing above it still open, and he has not settled it.
fn ended(t: &TaskInfo, tasks: &[TaskInfo], records: &[TaskRecord], now: u64) -> bool {
    let above = |t: &TaskInfo| tasks.iter().find(|p| p.task_id == t.parent_session_id);
    let record = |id: &str| records.iter().find(|r| r.id == id);
    let plan = record(&of_session(&t.task_id)).and_then(|r| record(r.parent.as_deref()?));
    t.state == "complete"
        && now >= t.updated_at_ms + SETTLES_MS
        && t.cleared_at_ms.is_none()
        && !theseus_protocol::sent_back(t.ended_reason.as_deref())
        && std::iter::successors(above(t), |p| above(p)).all(over)
        // Theseus closes the planned task of a run that ended well: what is open goes on, and what he closed or dropped is settled.
        && plan.filter(|p| p.session.is_none() && p.kind == TaskKind::Item).is_none_or(|p| {
            p.state == TaskState::Done && p.evidence.last().is_some_and(|e| e.by == "Theseus")
        })
}

/// What is found of `tree`; none where anything of it could not be told.
fn look(
    place: &Place,
    remote: &str,
    tree: &Path,
    landing: &[String],
    steered: impl Fn() -> anyhow::Result<bool>,
) -> Option<Option<Left>> {
    let mut at = place.clone();
    at.repo = tree.into();
    let commit = at.git_ok(tree, &["rev-parse", "HEAD"]).ok()?;
    let main = git::main_of(place, remote).ok()?;
    let mut mains = vec![main.clone(), format!("{remote}/main")];
    mains.extend_from_slice(landing);
    if held(&at, &commit, &mains)? {
        return Some(None);
    }
    let (Guarded::Files(guarded) | Guarded::Signature(guarded)) =
        door::guarded(&at, &main, &commit).ok()?;
    let steered = steered().ok()?;
    Some(Some(Left {
        commit,
        steered,
        guarded,
    }))
}

/// Whether all of `commit` is in one of `mains`: the landing clone's main, that of the worktree's own clone, and what is being landed. A
/// change counts where the same one is there under another commit. None where no yes was heard and one of them gave no answer.
fn held(at: &Place, commit: &str, mains: &[String]) -> Option<bool> {
    let said = mains.iter().map(|main| {
        let ask = format!("rev-list -n1 --cherry-pick --right-only --no-merges {main}...{commit}");
        let args: Vec<&str> = ask.split(' ').collect();
        let out = git::limited(at.git_command(&at.repo, &args).ok()?, GIT).ok()?;
        out.status.success().then_some(out.stdout.is_empty())
    });
    let said: Vec<Option<bool>> = said.collect();
    let yes = said.contains(&Some(true));
    (yes || !said.contains(&None)).then_some(yes)
}

#[cfg(test)]
#[path = "tests_unlanded.rs"]
mod tests;
