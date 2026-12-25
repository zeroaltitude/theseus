//! A conversation's exchange end: what is read of it once its turn has ended
//! with no tool calls, each off the turn's path and on a mark of its own:
//! the people it names (`people::live`), the owner's own lines for his card
//! (`card::observe`), and its `did` line with its place's folds
//! (`ladder::build`).
//!
//! The first two share a rule for when they are due ([`due`]): 10 human
//! messages have arrived since the session's mark, or this exchange began
//! after 30 minutes' quiet and a human message arrived since that mark. A
//! mark ([`Mark`]) names the newest human message read, so a decision reads
//! only the session's records after it.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::JudgeService;
use crate::node::{Body, Node, Origin};
use crate::rpc::Core;

/// Human messages since the last read that bring the next.
pub const EVERY: usize = 10;
/// The quiet before an exchange that brings a read, when anything new
/// arrived since the last.
pub const QUIET_MS: u64 = 30 * 60_000;

/// A session's last read at an exchange's end, and the newest human message
/// it read: the next reads the session's records after `through`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    pub judgment: String,
    /// The WAL position of the newest human message it read.
    pub through: u64,
    /// When that message was written.
    pub through_ms: u64,
    pub at_ms: u64,
}

/// Why a read is due.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    /// [`EVERY`] human messages since the last.
    Count,
    /// The exchange began after [`QUIET_MS`] of quiet.
    Quiet,
}

/// A human message: one an operator wrote. A task's brief and report, a
/// wake's note, and the harness's notices are not.
pub fn is_human(n: &Node) -> bool {
    n.origin == Origin::Operator && matches!(n.body, Body::UserMessage { .. })
}

/// Whether a read is due, from the session's nodes after its mark
/// (every node, when it has none), oldest first.
///
/// "The first exchange end after 30 minutes' quiet" is read as: the run of
/// human messages that began the latest exchange (its first message, and
/// any that followed it with nothing between) came 30 minutes or more after
/// the node before it, or after the mark's message when the run is the
/// first thing after it. A session's first message has nothing before it,
/// so it is never quiet. Once read, the mark moves past the run, so the
/// same quiet brings one read.
pub fn due(after: &[(u64, Node)], mark: Option<&Mark>) -> Option<Trigger> {
    let human = after.iter().filter(|(_, n)| is_human(n)).count();
    if human >= EVERY {
        return Some(Trigger::Count);
    }
    let last = after.iter().rposition(|(_, n)| is_human(n))?;
    let mut first = last;
    while first > 0 && is_human(&after[first - 1].1) {
        first -= 1;
    }
    let before = match first {
        0 => mark.map(|m| m.through_ms)?,
        i => after[i - 1].1.created_at_ms,
    };
    (after[first].1.created_at_ms.saturating_sub(before) >= QUIET_MS).then_some(Trigger::Quiet)
}

/// What the turn's end hands the point.
#[derive(Debug, Clone)]
pub struct ExchangeEnd {
    pub session_id: String,
    pub execution_id: String,
    pub turn_id: String,
}

impl JudgeService {
    /// The core the points read (its places, its ontology), held by `Weak`:
    /// set once, as the core is built.
    pub fn attach(&self, core: &Arc<Core>) {
        let _ = self.attached.set(Arc::downgrade(core));
        // Every judgment holds on the daemon's day ceiling too (theseus-kp20).
        let weak = Arc::downgrade(core);
        let hook = move |r: &theseus_kernel::Reached| {
            if let Some(c) = weak.upgrade() {
                c.runner.day_refused(r, "judgment", None);
            }
        };
        self.budget
            .set_ceiling(core.kernel.day_ceiling().clone(), Box::new(hook));
    }

    /// The core it was attached to, while it lives (the notices' outbox).
    pub(crate) fn core(&self) -> Option<Arc<Core>> {
        self.attached.get()?.upgrade()
    }

    /// A conversation's turn that the baseline ended with no tool calls:
    /// each read decides in a task of its own whether it is due. Returns at
    /// once, whatever a model does.
    pub fn at_exchange_end(&self, end: &ExchangeEnd, task: bool) {
        // The people it names, on people.v1's own mark (theseus-wy7y).
        self.people_at_exchange_end(end, task);
        // The owner's own lines, read for the card (theseus-6f8t0).
        self.observe_at_exchange_end(end, task);
        // Its `did` line and its place's folds (issue 44, step 4).
        self.ladder_at_exchange_end(end, task);
    }
}
