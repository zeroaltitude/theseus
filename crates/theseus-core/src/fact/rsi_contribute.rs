//! The fact of a change that is not joined to a main of the person's own (issue 160): `self.contributed`, written as
//! each thing happens to it (sent, used here) and once more when both are settled. The queues, the install's check and
//! its notice read it beside `self.joined`; the revert, which works on main, does not.

use serde_json::{json, Value};
use theseus_protocol::LedgerKind;
use theseus_protocol::NarrativePart::Approval;

use super::{Fact, Say};

/// What happened to a contributed change.
pub struct SelfContributed {
    pub item: String,
    pub branch: String,
    pub head: String,
    pub why: String,
    pub cost_usd: f64,
    /// The pull request's address, once there is one.
    pub pull: Option<String>,
    /// The fork's branch it went to, once it was sent.
    pub fork: Option<String>,
    /// The commit it was built into here: only on the row of that build.
    pub merge: Option<String>,
    /// Of that build: the root's main it stands on, every change in it, the gate.
    pub built: Value,
    /// Both questions are settled: nothing more is asked of this change.
    pub done: bool,
}

impl SelfContributed {
    /// Whether its build is the one without it.
    fn takes_out(&self) -> bool {
        self.built["without"].is_string()
    }

    fn what(&self) -> String {
        let at = |m: &str| m[..m.len().min(12)].to_string();
        match (&self.merge, &self.pull, &self.fork) {
            (Some(m), _, _) if self.takes_out() => {
                format!(
                    "its own copy of self branch {} is out of the build, now {}",
                    self.branch,
                    at(m)
                )
            }
            (Some(m), _, _) => format!("self branch {} built in here, as {}", self.branch, at(m)),
            (None, Some(url), _) => format!("self branch {} proposed: {url}", self.branch),
            (None, None, Some(b)) => {
                format!("self branch {} sent to the fork, as {b}", self.branch)
            }
            (None, None, None) => format!("self branch {} stays on this machine", self.branch),
        }
    }
}

impl Fact for SelfContributed {
    const KIND: Option<LedgerKind> = Some(LedgerKind::SelfContributed);

    fn row(&self) -> Value {
        let mut numbers = self.built.clone();
        if !numbers.is_object() {
            numbers = json!({});
        }
        json!({"item": self.item, "branch": self.branch, "head": self.head, "merge": self.merge,
               "pull": self.pull, "fork": self.fork, "done": self.done, "cost_usd": self.cost_usd,
               "gate": self.built["gate"], "what": self.what(), "why": self.why, "numbers": numbers,
               "undo": self.merge.as_ref().filter(|_| !self.takes_out()).map(|m| format!("theseus self revert {m}"))})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(Approval, format!("Self-contribute: {}.", self.what()));
    }
}

/// Somebody else's pull request that main holds by the maintainer's yes (issue 180): `self.taken`.
pub struct SelfTaken {
    pub number: u64,
    /// The commit that was offered.
    pub head: String,
    /// The signed merge main moved to.
    pub merge: String,
    pub url: String,
}

impl SelfTaken {
    fn what(&self) -> String {
        // plain cut: a commit's first digits
        let at = self.merge.get(..12).unwrap_or(&self.merge);
        format!(
            "somebody's pull request #{} was taken onto main as {at}",
            self.number
        )
    }
}

impl Fact for SelfTaken {
    const KIND: Option<LedgerKind> = Some(LedgerKind::SelfTaken);

    fn row(&self) -> Value {
        json!({"number": self.number, "head": self.head, "merge": self.merge, "url": self.url, "what": self.what()})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(Approval, format!("Self-takes: {}.", self.what()));
    }
}
