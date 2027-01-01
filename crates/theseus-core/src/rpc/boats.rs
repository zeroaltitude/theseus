//! Which task is a boat, who helps it, and whether it is back (344, for 343 too): decided here once, for the Ship and for
//! Fleet. Who belongs where is `part.rs`'s rule. A boat comes back when its run ends, whatever was said in it since.

use std::collections::HashMap;

use theseus_kernel::{Execution, SessionKind};
use theseus_protocol::now_unix_ms;

use super::Core;
use crate::part::Sorter;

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

/// Whether `e` had ended `at` then, or has by now.
pub(super) fn ended(e: &Execution, at: Option<u64>) -> bool {
    e.state.is_terminal() && at.is_none_or(|at| e.updated_at_ms <= at)
}

impl Core {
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
            b.out = runs.iter().any(|e| !ended(e, at));
            b.at_ms = runs
                .iter()
                .map(|e| e.updated_at_ms)
                .max()
                .unwrap_or(0)
                .min(now);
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
