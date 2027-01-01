//! What works now, and the word on its pill beyond "Working" (`theseus_protocol::stage::Pill`): from the landings' book, the
//! jobs that run, the check tasks, and the files a task edited. Where they say no more, the plain word stays.

use std::collections::{BTreeMap, HashMap, HashSet};

use theseus_kernel::{ExecState, Execution, Wake};
use theseus_protocol::stage::{AtWork, Pill, TaskStage};
use theseus_protocol::tasks::TaskRecord;
use theseus_protocol::work::shelf::Shelf;
use theseus_protocol::{SessionKind, TaskInfo};

use crate::landing::book::{self, Landing, Step};
use crate::rpc::Core;
use crate::session::SessionRecord;

/// One read of what is on record.
struct Phases<'a> {
    core: &'a Core,
    /// What has not ended, by its session.
    open: BTreeMap<String, Execution>,
    landings: Vec<Landing>,
    /// The sessions of the jobs that run, and whether one of them builds or tests.
    jobs: HashMap<String, bool>,
    /// The sessions whose work a check task reads now.
    checked: HashSet<String>,
}

impl Phases<'_> {
    /// How far the work of `session` is; none for one at which nothing works.
    fn of(&self, session: &str) -> Option<Pill> {
        let newest = self.landings.iter().rev().find(|l| l.session == session);
        let live = newest.filter(|l| l.step == Step::Live);
        let e = self.open.get(session);
        let task = e.is_some_and(|e| e.kind == SessionKind::Task);
        Some(match newest {
            // A conversation goes on with other work meanwhile: what it lands has a line of its own.
            Some(l) if l.goes_on() && (task || e.is_none()) => Pill::Landing,
            _ if e.is_none() => return None,
            _ if task && e.is_some_and(crate::task_start::waits_its_turn) => Pill::NotStarted,
            _ if self.jobs.get(session) == Some(&true) => Pill::Testing,
            _ if self.checked.contains(session) => Pill::InReview,
            _ if !task => Pill::Working,
            // It has gone on with the next since.
            _ if self.codes(session, live.map_or(0, |l| l.at_ms)) => Pill::Coding,
            _ if live.is_some() => Pill::Live,
            _ => Pill::Working,
        })
    }

    /// Whether it has edited a file of a git checkout after `since`.
    fn codes(&self, session: &str, since: u64) -> bool {
        let rows = crate::rewind::rows(&self.core.store, session).unwrap_or_default();
        let inside = |f: &str| theseus_tools::worktree::checkout_of(f.as_ref()).is_some();
        (rows.iter()).any(|(_, p)| p.at_ms > since && inside(&p.path))
    }

    /// Whether a turn or a job runs in this conversation. One that only waits for its task is told by that.
    fn talks(&self, e: &Execution) -> bool {
        matches!(
            (e.state, &e.wake),
            (ExecState::Queued | ExecState::Running, _)
                | (ExecState::Waiting, Some(Wake::Actions { .. }))
        ) || self.jobs.contains_key(&e.session_id)
    }
}

impl Core {
    fn phases(&self) -> Phases<'_> {
        let open = self.kernel.open_executions().unwrap_or_default();
        let checks = (open.iter().filter(|e| e.kind == SessionKind::Task)).filter_map(|e| {
            let rec = self.store.get_session::<SessionRecord>(&e.session_id);
            Some(rec.ok()??.task?.check?.checked_task)
        });
        Phases {
            core: self,
            checked: checks.collect(),
            open: (open.into_iter())
                .map(|e| (e.session_id.clone(), e))
                .collect(),
            landings: book::read(&self.store).unwrap_or_default(),
            jobs: self.push.sessions_with_jobs(),
        }
    }

    /// The landings under way: work, though the turn that called for one has ended.
    pub(crate) fn landings_under_way(&self) -> Vec<Landing> {
        let all = book::read(&self.store).unwrap_or_default();
        let clean = |t: String| self.tools.scrubber.scrub(&t).0;
        (all.into_iter().filter(Landing::goes_on))
            .map(|l| Landing {
                title: clean(l.title),
                waits: l.waits.map(clean),
                ..l
            })
            .collect()
    }

    /// Everything at work, and how far; `stages` are told how far the work on each of them is.
    pub(crate) fn at_work(
        &self,
        tasks: &[TaskInfo],
        records: &[TaskRecord],
        stages: &mut BTreeMap<String, TaskStage>,
    ) -> Vec<AtWork> {
        let p = self.phases();
        for t in records {
            let Some(s) = stages.get_mut(&t.id) else {
                continue;
            };
            let by = s.run.as_deref();
            let by = by.or_else(|| t.claim.as_ref().map(|c| c.session.as_str()));
            match by.and_then(|by| p.of(by)) {
                Some(Pill::Landing) => (s.pill, s.beside) = (Pill::Landing, String::new()),
                Some(how) if s.pill == Pill::Working => s.pill = how,
                _ => {}
            }
        }
        let row = |id: &str, pill: Pill| AtWork {
            id: id.into(),
            session: id.into(),
            pill,
            title: None,
            beside: None,
            since_ms: None,
        };
        let mut out: Vec<AtWork> = (tasks.iter())
            .filter_map(|t| Some((t, p.of(&t.task_id)?)))
            .filter(|(t, how)| *how == Pill::Landing || t.shelf == Some(Shelf::InFlight))
            .map(|(t, how)| row(&t.task_id, how))
            .collect();
        let talks = (p.open.values())
            .filter(|e| e.kind == SessionKind::Conversation && p.talks(e))
            .filter(|e| !crate::started::with_agents(self.into(), &e.session_id));
        out.extend(talks.filter_map(|e| Some(row(&e.session_id, p.of(&e.session_id)?))));
        let of_a_task = |l: &Landing| tasks.iter().any(|t| t.task_id == l.session);
        let landings = self.landings_under_way();
        out.extend(
            (landings.into_iter().filter(|l| !of_a_task(l))).map(|l| AtWork {
                id: l.call,
                session: l.session,
                pill: Pill::Landing,
                title: Some(l.title),
                beside: l.waits,
                since_ms: Some(l.at_ms),
            }),
        );
        out
    }
}

#[cfg(test)]
#[path = "tests_work_phase.rs"]
mod tests;
