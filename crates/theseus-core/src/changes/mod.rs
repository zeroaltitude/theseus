//! `work.changes`: every change to Theseus in flight or finished in the last day, and the stage it is at
//! (`docs/design/change-stages.md`). A read, made when a page asks, on the blocking pool: nothing of it runs at the
//! daemon's start, nothing is written, and nothing is fetched.
//!
//! - `scan`: which sessions wrote to which branch, from the jobs' rows and git's reflogs;
//! - `repo`: what git says of a branch and of the commits that contain it;
//! - `stage`: the stage, from what was found (pure);
//! - `asked`: which of them wait for the owner, by the one list of what does;
//! - `looped`: the self loop's own changes, from its queues, and the landings on the owner's word that have no branch
//!   here.

mod asked;
mod looped;
mod repo;
mod scan;
mod stage;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_stage;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::Result;
use theseus_protocol::work::changes::{ChangeRow, WorkChangesResult};
use theseus_protocol::SessionKind;

use self::asked::Asked;
use self::repo::Known;
use self::scan::{Lane, Seen};
use self::stage::{Bundle, Found, Held, Placed, Review, Running, Worker};
use crate::rpc::Core;
use crate::rsi::pipeline::installing::InstallState;
use crate::rsi::tree::Place;
use crate::session::SessionRecord;
use crate::toolrun::build_hold;
use crate::verdict_form::{self, Owed};

/// How long a finished change is shown.
const SHOWN_MS: u64 = 86_400_000;

/// What the reads keep between them, in memory: a restart reads it again.
#[derive(Debug, Default)]
pub struct Board {
    seen: Mutex<Seen>,
    known: Known,
    /// What a review that ended said, which does not change.
    verdicts: Mutex<HashMap<String, Option<bool>>>,
}

/// One read: what every change is asked against.
struct Read<'a> {
    core: &'a Core,
    running: Option<String>,
    install: Option<(String, u64)>,
    starts: Vec<(u64, Option<String>)>,
    repos: Mutex<HashMap<PathBuf, Arc<Repo>>>,
}

/// A repository, as this read found it.
struct Repo {
    place: Place,
    /// It is of Theseus's own.
    ours: bool,
    tips: HashMap<String, String>,
    main: Option<String>,
}

fn short(c: &str) -> &str {
    // plain cut: a commit id is git's own hex, never a secret
    c.get(..12).unwrap_or(c)
}

impl Read<'_> {
    fn known(&self) -> &Known {
        &self.core.changes.known
    }

    fn repo(&self, root: &Path) -> Arc<Repo> {
        let mut all = self.repos.lock().unwrap_or_else(PoisonError::into_inner);
        let made = || {
            let place = self.core.tools.self_pr.place(&root.to_string_lossy());
            let own = self.core.cfg.self_improve.repo.as_deref();
            let own = own.map(crate::config::expand).is_some_and(|r| r == root);
            let ours = own
                || self
                    .running
                    .as_deref()
                    .is_some_and(|c| repo::has(&place, c));
            Arc::new(Repo {
                ours,
                tips: repo::tips(&place),
                main: repo::main_of(&place, &crate::rsi::join::remote_of(&self.core.cfg)),
                place,
            })
        };
        all.entry(root.to_path_buf()).or_insert_with(made).clone()
    }

    /// Whether the running build contains `commit`, and since which start.
    fn live(&self, r: &Repo, commit: &str) -> Held {
        let Some(running) = &self.running else {
            return Held::Unknown("the running build does not name its commit".into());
        };
        match self.known().contains(&r.place, running, commit) {
            Some(false) => Held::No,
            None => Held::Unknown(format!(
                "the repository does not have the running build's commit, {}",
                short(running)
            )),
            Some(true) => {
                let has = |c: &Option<String>| {
                    let c = c.as_deref()?;
                    self.known().contains(&r.place, c, commit)
                };
                let held = self.starts.iter().rev();
                let first = held.take_while(|(_, c)| has(c) == Some(true)).last();
                Held::Yes(first.map(|(at, _)| *at))
            }
        }
    }

    fn main(&self, r: &Repo, commit: &str) -> Held {
        let Some(main) = &r.main else {
            return Held::Unknown("its repository has no main here".into());
        };
        match self.known().contains(&r.place, main, commit) {
            Some(true) => Held::Yes(self.known().merged_at(&r.place, main, commit)),
            Some(false) => Held::No,
            None => Held::Unknown("git could not compare it with main".into()),
        }
    }

    /// Since when an install of a commit that contains it runs.
    fn installing(&self, r: &Repo, commit: &str) -> Option<Option<u64>> {
        let (merge, since) = self.install.as_ref()?;
        let inside = self.known().contains(&r.place, merge, commit)?;
        inside.then_some(Some(*since).filter(|t| *t > 0))
    }

    /// The session as a worker, and its title where it is a task.
    fn worker(&self, session: &str, started_ms: u64) -> Result<Option<(Worker, Option<String>)>> {
        let store = &self.core.store;
        let Some(rec) = store.get_session::<SessionRecord>(session)? else {
            return Ok(None);
        };
        // A check is a review of the work, whoever's branch it wrote to.
        if rec.task.as_ref().is_some_and(|t| t.check.is_some()) {
            return Ok(None);
        }
        let Some(e) = rec.execution_id.as_deref() else {
            return Ok(None);
        };
        let Some(e) = self.core.kernel.execution(e)? else {
            return Ok(None);
        };
        let task = rec.kind == SessionKind::Task;
        let graph = task.then(|| self.task_of(session)).flatten();
        let waits_for = match &e.wake {
            Some(theseus_kernel::Wake::Execution { execution_id }) => {
                let other = self.core.kernel.execution(execution_id)?;
                other.and_then(|e| self.title(&e.session_id))
            }
            _ => graph.as_ref().and_then(|t| self.open_dependency(t)),
        };
        let w = Worker {
            session: session.to_string(),
            task,
            state: e.state,
            waits_for,
            started_ms: if task {
                rec.created_at_unix_ms
            } else {
                started_ms
            },
            ended_ms: e.state.is_terminal().then_some(e.updated_at_ms),
            wake: e.wake,
        };
        Ok(Some((w, task.then(|| self.title(session)).flatten())))
    }

    /// A task session's record in the task graph: its id's tail is the session's.
    fn task_of(&self, session: &str) -> Option<theseus_protocol::tasks::TaskRecord> {
        let id = session.replacen("ses_", "tsk_", 1);
        crate::task_graph::get(&self.core.store, &id).ok().flatten()
    }

    fn open_dependency(&self, t: &theseus_protocol::tasks::TaskRecord) -> Option<String> {
        let mut deps = t.deps.iter();
        deps.find_map(|d| {
            let d = crate::task_graph::get(&self.core.store, d).ok()??;
            (!d.state.is_closed()).then_some(d.title)
        })
    }

    /// What a session is called.
    fn title(&self, session: &str) -> Option<String> {
        if let Some(t) = self.task_of(session).filter(|t| !t.title.is_empty()) {
            return Some(t.title);
        }
        let store = &self.core.store;
        let rec = store.get_session::<SessionRecord>(session).ok()??;
        rec.title.or(rec.label)
    }

    fn reviews(&self, seen: &Seen, of: &[Worker]) -> Result<Vec<Review>> {
        let mut out = Vec::new();
        let checks = of
            .iter()
            .filter_map(|w| seen.checks.get(&w.session))
            .flatten();
        for (check, at_ms) in checks {
            let store = &self.core.store;
            let e = store
                .get_session::<SessionRecord>(check)?
                .and_then(|r| r.execution_id);
            let e = e.map(|e| self.core.kernel.execution(&e)).transpose()?;
            let Some(e) = e.flatten() else { continue };
            let done = e.state == theseus_kernel::ExecState::Complete;
            // A review that was stopped or failed said nothing: it is no round.
            if e.state.is_terminal() && !done {
                continue;
            }
            out.push(Review {
                at_ms: *at_ms,
                ended_ms: done.then_some(e.updated_at_ms),
                passed: done.then(|| self.verdict(check)).flatten(),
                title: self.title(check).unwrap_or_else(|| "a review".into()),
            });
        }
        Ok(out)
    }

    fn verdict(&self, check: &str) -> Option<bool> {
        let kept = &self.core.changes.verdicts;
        let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
        *kept.entry(check.to_string()).or_insert_with(|| {
            let form = verdict_form::given(&self.core.store, check, Owed::PanelCheck)?;
            Some(form.verdict == "pass")
        })
    }

    /// The newest job of these sessions that runs now and builds or tests: one that names the branch, or that names no
    /// branch and is a task's.
    fn job(&self, seen: &Seen, of: &[Worker], lane: &Lane) -> Result<Option<Running>> {
        let mut out: Option<Running> = None;
        for w in of {
            let Some(rec) = self.core.store.get_session::<SessionRecord>(&w.session)? else {
                continue;
            };
            let Some(exe) = rec.execution_id else {
                continue;
            };
            for a in self.core.kernel.unsettled_actions(&exe)? {
                let Some(job) = seen.jobs.get(&a.correlation_id) else {
                    continue;
                };
                let runs = build_hold::runs(&job.argv);
                let build = runs.build || runs.web_build;
                if !(build || runs.test || runs.web_test) || !scan::is_of(job, lane, w.task) {
                    continue;
                }
                let since_ms = a.dispatched_at_ms.unwrap_or(a.planned_at_ms);
                if out.is_none_or(|o| since_ms > o.since_ms) {
                    out = Some(Running {
                        build: build && !runs.whole,
                        whole: runs.whole,
                        since_ms,
                    });
                }
            }
        }
        Ok(out)
    }

    /// The bundle that holds `commit`: a branch it was merged into, which `lane` is not. The newest of several.
    fn bundle(&self, seen: &Seen, r: &Repo, lane: &Lane, commit: &str) -> Result<Option<Bundle>> {
        let mut out: Option<Bundle> = None;
        for (other, sessions) in seen
            .lanes
            .iter()
            .filter(|(l, _)| l.0 == lane.0 && *l != lane)
        {
            let log = repo::reflog(&other.0, &other.1);
            let has = |c: &str| self.known().contains(&r.place, c, commit) == Some(true);
            if !repo::is_bundle(&log) || !r.tips.get(&other.1).is_some_and(|t| has(t)) {
                continue;
            }
            // One it had from its start was not merged into it.
            if log.first().is_none_or(|e| has(&e.to)) {
                continue;
            }
            // Its log names what it merged; one merged by its commit's id came with the last entry at the latest.
            let named = log.iter().find(|e| e.merged() == Some(&lane.1));
            let Some(e) = named.or(log.last()) else {
                continue;
            };
            if out.is_some_and(|o| o.since_ms >= e.at_ms) {
                continue;
            }
            let mut of = Vec::new();
            for (session, first) in sessions {
                of.extend(self.worker(session, *first)?.map(|(w, _)| w));
            }
            let all: HashSet<&str> = log.iter().filter_map(|e| e.merged()).collect();
            out = Some(Bundle {
                since_ms: e.at_ms,
                others: all.len().saturating_sub(1),
                running: self.job(seen, &of, other)?,
            });
        }
        Ok(out)
    }

    /// The change on one branch, as a row; none where it is no change of Theseus's.
    fn lane(
        &self,
        seen: &Seen,
        lane: &Lane,
        sessions: &BTreeMap<String, u64>,
        book: &looped::Book,
    ) -> Result<Option<ChangeRow>> {
        let r = self.repo(&lane.0);
        if !r.ours {
            return Ok(None);
        }
        let log = repo::reflog(&lane.0, &lane.1);
        let own: Vec<_> = log.iter().filter(|e| e.own().is_some()).collect();
        // A bundle with nothing of its own is told by the changes in it.
        if own.is_empty() && repo::is_bundle(&log) {
            return Ok(None);
        }
        // The branch as it is; one that is deleted, as its log last had it.
        let tip = r.tips.get(&lane.1).cloned();
        let tip = tip.or_else(|| log.last().map(|e| e.to.clone()));
        let (mut workers, mut titles) = (Vec::new(), Vec::new());
        for (session, first) in sessions {
            if let Some((w, title)) = self.worker(session, *first)? {
                titles.extend(title.map(|t| (w.started_ms, t)));
                workers.push(w);
            }
        }
        // The task that began it says what it is; a later one says what was fixed.
        titles.sort();
        let landing = tip
            .as_deref()
            .and_then(|t| book.of(self.known(), &r.place, t));
        let unknown = || Held::Unknown("it has no commit".into());
        let committed = tip.as_deref().filter(|_| !own.is_empty());
        let found = Found {
            reviews: self.reviews(seen, &workers)?,
            running: self.job(seen, &workers, lane)?,
            commits: own.iter().map(|e| e.at_ms).collect(),
            live: committed.map_or_else(unknown, |c| self.live(&r, c)),
            main: committed.map_or_else(unknown, |c| self.main(&r, c)),
            installing: committed.and_then(|c| self.installing(&r, c)),
            landing: landing.and_then(|l| l.landing.clone()),
            bundle: match committed {
                Some(c) => self.bundle(seen, &r, lane, c)?,
                None => None,
            },
            workers,
        };
        let Some(placed) = stage::place(&found) else {
            return Ok(None);
        };
        let first = titles.into_iter().next().map(|(_, t)| t);
        let title = first
            .or_else(|| landing.map(|l| l.title.clone()))
            .or_else(|| own.last().and_then(|e| e.own()).map(str::to_string))
            .unwrap_or_else(|| "A change with no title on record".into());
        let last = found.workers.iter().max_by_key(|w| w.started_ms);
        Ok(Some(ChangeRow {
            session_id: last.map(|w| w.session.clone()),
            branch: Some(lane.1.clone()),
            commit: tip,
            ..row(format!("{}:{}", lane.0.display(), lane.1), title, placed)
        }))
    }
}

fn row(id: String, title: String, p: Placed) -> ChangeRow {
    let (waits, waits_on) = p.waits.unzip();
    ChangeRow {
        id,
        title,
        stage: p.stage,
        since_ms: p.since_ms,
        waits,
        waits_on,
        ask: None,
        round: p.round,
        note: p.note,
        session_id: None,
        branch: None,
        commit: None,
    }
}

impl Core {
    /// `work.changes`, off the request's thread.
    pub(crate) async fn work_changes(self: &Arc<Self>) -> Result<WorkChangesResult> {
        let core = Arc::clone(self);
        tokio::task::spawn_blocking(move || {
            let now = theseus_protocol::now_unix_ms();
            core.changes_as(crate::build().commit, now)
        })
        .await?
    }

    /// The answer of a daemon whose build is `running`, at `now`.
    pub(crate) fn changes_as(
        &self,
        running: Option<String>,
        now: u64,
    ) -> Result<WorkChangesResult> {
        // One read at a time: a second page waits for the first and finds its work done.
        let seen = self.changes.seen.lock();
        let mut seen = seen.unwrap_or_else(PoisonError::into_inner);
        let mut unread = Vec::new();
        if !seen.read(&self.store, &self.kernel, now)? {
            unread
                .push("The record's index is being built: changes are missing until it is.".into());
        }
        seen.forget(now);
        let install = match self.self_install_state() {
            InstallState::Busy(i) => Some((i.merge, i.since_ms)),
            InstallState::NotKnown(why) => {
                unread.push(format!("Whether an install runs is not known: {why}"));
                None
            }
            InstallState::Quiet => None,
        };
        let read = Read {
            core: self,
            running: running.clone(),
            install,
            starts: {
                // Those of the day that is shown, and the one that ran as it began: what is live since then or longer
                // is not shown.
                let day = now.saturating_sub(SHOWN_MS);
                let before = seen.starts.iter().rposition(|(at, _)| *at < day);
                seen.starts[before.unwrap_or(0)..].to_vec()
            },
            repos: Mutex::default(),
        };
        let book = looped::Book::read(&self.store);
        let mut rows = Vec::new();
        for (lane, sessions) in &seen.lanes {
            rows.extend(read.lane(&seen, lane, sessions, &book)?);
        }
        read.landed(&seen, &book, &mut rows);
        let asked = match Asked::read(self) {
            Ok(a) => a,
            Err(e) => {
                unread.push(format!(
                    "Which changes wait for you could not be read: {e:#}"
                ));
                Asked::default()
            }
        };
        read.looped(&asked, &mut rows, &mut unread);
        rows.iter_mut().for_each(|r| asked.place(r));
        for r in &mut rows {
            let clean = |t: &mut String| *t = self.tools.scrubber.scrub(t).0;
            clean(&mut r.title);
            r.note.iter_mut().chain(&mut r.waits_on).for_each(clean);
        }
        rows.sort_by(|a, b| (b.since_ms, &a.id).cmp(&(a.since_ms, &b.id)));
        let (mut finished, mut in_flight): (Vec<_>, Vec<_>) =
            rows.into_iter().partition(|r| r.stage.is_over());
        // One whose time the record does not have went live before the record read here began.
        finished.retain(|r| r.since_ms.is_some_and(|t| t + SHOWN_MS >= now));
        in_flight.retain(|r| r.since_ms.is_none_or(|t| t + scan::WINDOW_MS >= now));
        Ok(WorkChangesResult {
            in_flight,
            finished,
            running,
            unread,
        })
    }
}
