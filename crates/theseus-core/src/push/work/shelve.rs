//! Where each view of the work board is listed (issue 166): the rule is the protocol's (`work::shelf`), its facts are
//! `crate::shelves`'s, and this asks for them as a view goes on the board. A conversation goes quiet by the clock alone, so
//! the ones whose days are over are found with the next frame ([`WorkBoard::gone_quiet`]).

use theseus_protocol::work::shelf::Shelf;
use theseus_protocol::work::{WorkKind, WorkView};

use super::{Dirty, WorkBoard};
use crate::shelves::{self, Beside};

/// How old a reading of the planned tasks may grow while frames come: a date passes with none of its own.
const STAGED_MS: u64 = 60_000;

impl WorkBoard {
    /// How the planned tasks here stand, read again where one of them changed or a run under one did, by the one reading
    /// that every list asks; and those that stand otherwise now are drawn again.
    pub(super) fn restage(&mut self, core: &crate::rpc::Core, d: &mut Dirty) {
        let over = (d.execs.iter())
            .filter_map(|id| self.task_of_exec.get(id)?.parent.clone())
            .filter(|p| self.steps.contains_key(p));
        let over: Vec<String> = over.collect();
        d.steps.extend(over);
        let old = self.now_ms.saturating_sub(self.staged_ms) >= STAGED_MS;
        if self.steps.is_empty() || (d.steps.is_empty() && !old) {
            return;
        }
        self.staged_ms = self.now_ms;
        let Ok(records) = core.task_records(None) else {
            return;
        };
        let now = core.record_stages(&records);
        let moved = (self.steps.keys()).filter(|id| self.stages.get(*id) != now.get(*id));
        d.steps.extend(moved.cloned().collect::<Vec<_>>());
        self.stages = now;
    }

    pub(super) fn shelf_of(&self, v: &WorkView, now_ms: u64) -> Option<Shelf> {
        match v.kind {
            WorkKind::Conversation | WorkKind::Task => {
                let ei = self.execs.get(&v.id)?;
                let beside = Beside {
                    agents: ei.started.as_ref().is_some_and(|s| s.others),
                    paused: ei.paused && ei.x.asks.is_none(),
                    waits_ahead: ei.wakes.iter().any(|w| w.paused_at_ms.is_none()),
                    retired: ei.retired,
                    panel_lives: ei.panel.as_ref().is_some_and(|p| p.ended.is_none()),
                    last_ms: ei.last_ms,
                };
                shelves::of_execution(&ei.x, beside, shelves::Window::of(&self.sessions, now_ms))
            }
            WorkKind::Step => {
                let t = self.steps.get(&v.id)?;
                let all = self.records();
                let agents = |session: &str| {
                    let e = self
                        .by_session
                        .get(session)
                        .and_then(|id| self.execs.get(id));
                    e.and_then(|e| e.started.as_ref()).is_some_and(|s| s.others)
                };
                // A project is no view of this board's (`task.list` places it), so no run's place is asked here.
                let run = |_: &str| None;
                shelves::Records {
                    all: &all,
                    agents: &agents,
                    stages: &self.stages,
                    run: &run,
                }
                .of(t)
            }
            _ => {
                let up = v.parent.as_deref().and_then(|p| self.views.get(p));
                shelves::of_view(v, up.is_some_and(|p| p.state.working()))
            }
        }
    }

    /// How many conversations and tasks no person takes part in work now.
    pub(in crate::push) fn agents_working(&self) -> u32 {
        let run = |v: &&WorkView| {
            matches!(v.kind, WorkKind::Conversation | WorkKind::Task)
                && v.shelf == Some(Shelf::Agents)
                && v.attention.level == theseus_protocol::Level::Working
        };
        self.views.values().filter(run).count() as u32
    }

    /// The executions that are listed elsewhere than they were, since this was last asked.
    pub(in crate::push) fn take_moved(&mut self) -> Vec<String> {
        std::mem::take(&mut self.shelf_moved)
    }

    /// The executions' views say where each is listed as this board does.
    pub(in crate::push) fn stamp(&self, views: &mut [theseus_protocol::ExecutionView]) {
        for v in views {
            v.shelf = self.views.get(&v.execution_id).and_then(|w| w.shelf);
        }
    }

    /// The records the board holds, for the walk up from a step.
    fn records(&self) -> std::collections::HashMap<&str, &crate::task_graph::TaskRecord> {
        let runs = self.task_of_exec.values().map(|t| (t.id.as_str(), t));
        let steps = self.steps.values().map(|t| (t.id.as_str(), t));
        runs.chain(steps).collect()
    }

    /// The conversations whose days are over since they were last sent, to be built again with this frame.
    /// Looked for once a minute: the setting is in days.
    pub(super) fn gone_quiet(&mut self, now_ms: u64, d: &mut Dirty) {
        const EVERY_MS: u64 = 60_000;
        if now_ms < self.quiet_looked_ms + EVERY_MS {
            return;
        }
        self.quiet_looked_ms = now_ms;
        for v in self.views.values() {
            if v.shelf == Some(Shelf::Conversation)
                && self.shelf_of(v, now_ms) == Some(Shelf::Quiet)
            {
                d.execs.insert(v.id.clone());
            }
        }
    }
}
