//! Which task is a boat, who helps it, and whether it is back (344, for 343 too): decided here once, for the Ship and for
//! Fleet. Who belongs where is `part.rs`'s rule. A boat comes back when its run ends, whatever was said in it since.

use std::collections::HashMap;

use theseus_kernel::{Execution, SessionKind};
use theseus_protocol::now_unix_ms;

use super::Core;
use crate::part::Sorter;
use crate::session::SessionRecord;

const DAY_MS: u64 = 24 * 60 * 60 * 1000;

/// A task that helps no other, or a routine, whose runs are its hands.
#[derive(Debug, Default)]
pub(super) struct Boat {
    /// The session its key in the sums names: `work:<session>`.
    pub(super) session: String,
    pub(super) name: String,
    /// Its own run; none for a routine.
    pub(super) own: Option<Execution>,
    /// The runs of what helps it, checks it, or is a run of it.
    pub(super) hands: Vec<Execution>,
    /// Its run goes on; a routine is out while a run of it does.
    pub(super) out: bool,
    /// When it came back; of one that is out, when it last changed.
    pub(super) at_ms: u64,
}

impl Boat {
    /// Whether it came back in the `days` before `now`.
    pub(super) fn back(&self, now: u64, days: u64) -> bool {
        !self.out && self.at_ms + days * DAY_MS >= now
    }
}

impl Core {
    /// When the run of `e` ended; none while it goes on. To dismiss a failure, or to try it again, is written on the failed run
    /// with the time it was done (`theseus-kernel/src/retry.rs`): that run ended with its session's last turn.
    pub(super) fn end_of(&self, e: &Execution) -> Option<u64> {
        if !e.state.is_terminal() {
            return None;
        }
        let touched = e.dismissed.is_some_and(|d| d.at_ms == e.updated_at_ms);
        let rec = || self.store.get_session::<SessionRecord>(&e.session_id);
        let its = touched.then(rec).and_then(|r| r.ok().flatten());
        Some(its.map_or(e.updated_at_ms, |r| r.last_active_ms.max(e.created_at_ms)))
    }

    /// Whether `e` had ended `at` then, or has by now.
    pub(super) fn ended(&self, e: &Execution, at: Option<u64>) -> bool {
        (self.end_of(e)).is_some_and(|end| at.is_none_or(|at| end <= at))
    }

    /// Every boat there was `at` then, or is now, in the order they were launched. The old self loop is none.
    pub(super) fn boats_at(
        &self,
        sorter: &mut Sorter<'_>,
        at: Option<u64>,
    ) -> anyhow::Result<Vec<Boat>> {
        let now = at.unwrap_or_else(now_unix_ms);
        let mut boats: Vec<Boat> = Vec::new();
        let mut place: HashMap<String, usize> = HashMap::new();
        for e in self.kernel.tasks(None)? {
            let (key, name) = sorter.of(&e.session_id, None);
            let its = key.strip_prefix("work:").filter(|s| s.starts_with("ses_"));
            let Some(session) = its.filter(|_| e.created_at_ms <= now) else {
                continue;
            };
            let i = *place.entry(session.into()).or_insert(boats.len());
            if i == boats.len() {
                boats.push(Boat {
                    session: session.into(),
                    name,
                    ..Default::default()
                });
            }
            match e.session_id == session && e.kind == SessionKind::Task {
                true => boats[i].own = Some(e),
                false => boats[i].hands.push(e),
            }
        }
        for b in &mut boats {
            let runs = b.own.as_ref().map_or(&b.hands[..], std::slice::from_ref);
            b.out = runs.iter().any(|e| !self.ended(e, at));
            let last = |e: &Execution| self.end_of(e).unwrap_or(e.updated_at_ms);
            b.at_ms = runs.iter().map(last).max().unwrap_or(0).min(now);
        }
        Ok(boats)
    }

    /// The project a boat sails for: the nearest above its record. It reads that record and those above it, so it is asked of
    /// the boats a page shows and not of every one there is.
    pub(super) fn project_over(&self, session: &str) -> anyhow::Result<Option<String>> {
        let mut id = Some(crate::task_graph::of_session(session));
        for _ in 0..32 {
            let Some(at) = id else { break };
            let Some(t) = crate::task_graph::get(&self.store, &at)? else {
                break;
            };
            if crate::project::is_project(&t) {
                return Ok(Some(t.title));
            }
            id = t.parent;
        }
        Ok(None)
    }
}
