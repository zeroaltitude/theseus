//! What main took of a landing (`self.joined`, the name its rows have had since the self loop wrote them).

use serde_json::{json, Value};
use theseus_protocol::LedgerKind;
use theseus_protocol::NarrativePart::Approval;

use super::{Fact, Say};
use crate::landing::short;

/// Finished work is on main.
pub struct Landed {
    /// The commit that was merged, and the merge.
    pub head: String,
    pub merge: String,
    pub title: String,
    /// Which review it had, or why none.
    pub review: String,
    /// Main's gate that passed it, by its blob; how long it took; the tests that passed only alone.
    pub gate: String,
    pub secs: u64,
    pub again: Vec<String>,
}

impl Fact for Landed {
    const KIND: Option<LedgerKind> = Some(LedgerKind::SelfJoined);

    fn row(&self) -> Value {
        json!({"head": self.head, "merge": self.merge, "gate": format!("green (main's gate, blob {})", self.gate),
               "review": self.review, "why": self.title,
               "what": format!("main took {} as {}", short(&self.head), short(&self.merge)),
               "numbers": {"gate_secs": self.secs, "reran": self.again},
               "undo": format!("git revert -m 1 {}, then land that", self.merge)})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(
            Approval,
            format!("Landed on main as {}: {}.", short(&self.merge), self.title),
        );
    }
}
