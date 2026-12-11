//! One run of the self loop's own (issue 99; `crate::rsi::watch`): `self.run`, written when the run
//! ends. Its fields are `SELF_ROWS`'s (`kind`, `branch`, `tree`, `command`, `budget`, `reached`)
//! beside every `self.*` row's `what`, `why`, `numbers` and `undo`: what ran, in which tree, under
//! which budget, and what it was seen to reach outside its tree. The weekly digest counts these
//! rows; a reach that changes what the owner approves was told to him as it was seen.

use serde_json::{json, Value};
use theseus_protocol::LedgerKind;
use theseus_protocol::NarrativePart::Approval;

use super::{Fact, Say};

/// A run of the loop's own, ended.
#[derive(Debug, Clone, PartialEq)]
pub struct SelfRun {
    /// What it was: `gate`, `merge gate`, `tests`, `planted revert`, `count`, `install build`,
    /// `fix check`, `second look`, or `command` (a self session's own).
    pub kind: String,
    /// The branch it ran for, when it is known.
    pub branch: Option<String>,
    /// The tree it ran in.
    pub tree: String,
    /// The command, as it was given, cut at 400 characters.
    pub command: String,
    /// The view it ran in (`rsi::watch::VIEW`).
    pub view: &'static str,
    /// The budget it ran under: the day's spend and line, and its branch's.
    pub budget: Value,
    /// What it was seen to reach outside its tree, each once, in words.
    pub reached: Vec<String>,
    /// The reaches of a class the owner is told of, as they were seen. Each message goes out once
    /// an hour, so a reach here may have been told by an earlier run's message (issue 100).
    pub told: Vec<String>,
    /// Its exit code, when it ended with one; its seconds.
    pub exit: Option<i32>,
    pub secs: u64,
}

impl SelfRun {
    fn what(&self) -> String {
        let on = self
            .branch
            .as_deref()
            .map(|b| format!(" of {b}"))
            .unwrap_or_default();
        let reached = match self.reached.len() {
            0 => "reached nothing outside its tree that the watch sees".to_string(),
            n => format!("reached {n} thing(s) outside its tree"),
        };
        format!("self {}{on} ran in {}, {reached}", self.kind, self.tree)
    }
}

impl Fact for SelfRun {
    const KIND: Option<LedgerKind> = Some(LedgerKind::SelfRun);

    fn row(&self) -> Value {
        json!({"kind": self.kind, "branch": self.branch, "tree": self.tree,
               "command": self.command, "view": self.view, "budget": self.budget,
               "reached": self.reached, "told": self.told,
               "what": self.what(),
               "why": "the loop's runs are watched (issue 99)",
               "numbers": {"exit": self.exit, "secs": self.secs},
               "undo": Value::Null})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        let mut line = format!("{}.", upper(&self.what()));
        if !self.reached.is_empty() {
            line.push_str(&format!(" Seen: {}.", self.reached.join("; ")));
        }
        say.line(Approval, line);
    }
}

fn upper(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}
