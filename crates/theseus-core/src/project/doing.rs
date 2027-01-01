//! What is kept of a task that is Theseus's to do, beside its record (META `plan.do:<task>`): the owner's word for it, its
//! budget, its tries, its run, and what that run said. The engine (`drive.rs`) goes by this, and the acts write it.
//!
//! **[`Doing::asks_first`] is the one question whether Theseus may start by himself**, and its answer is the line he reads.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use theseus_protocol::stage::Left;
use theseus_protocol::tasks::TaskEvidence;
use theseus_store::NewRecord;

use super::kept::meta;
use crate::exchange::cause::Cause;
use crate::store::Store;

const KEY: &str = "plan.do:";
/// For how long his word holds, from when he gave it or from its date.
const WORD_MS: u64 = 7 * 86_400_000;
/// How many runs a task gets out of its one budget.
pub const TRIES: u32 = 2;

/// What he is asked where nothing more can be said.
pub const SHALL_IT: &str = "Shall Theseus do this?";
/// Where another hand changed its words since.
pub const CHANGED: &str = "It was changed since you asked. Shall Theseus do it as it is now?";
/// Where a project gave it, its first try is over, and it waits for another task by now.
pub const WAITED: &str =
    "It waited for another task after its first try. Shall Theseus go on with it?";
/// Where it had ended and is open again.
pub const AGAIN: &str = "It is open again. Shall Theseus go on with it?";

/// What a run says of its own task with a tool, for when it has ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// What done means holds: what shows it.
    Done(Vec<TaskEvidence>),
    Needs(String),
    Failed(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Doing {
    /// When it was asked for.
    pub at_ms: u64,
    /// By his own press: it is the answer to every question there was.
    #[serde(default)]
    pub pressed: bool,
    /// He is asked this before it starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first: Option<String>,
    /// The conversation it was asked for in, where it was no press: its end is told there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked_in: Option<String>,
    /// He pressed it in his direct messages: its end is told there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dm: bool,
    /// The turn whose words asked for it, where it was no press.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<String>,
    /// The budget, for all its tries: none until its first run where nobody named one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget_micros: Option<u64>,
    /// What he said with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub say: Option<String>,
    #[serde(default)]
    pub tries: u32,
    /// What its runs have spent of that since it was asked for.
    #[serde(default)]
    pub spent_micros: u64,
    /// The session of the run at work, or of the last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    /// That run has ended, and what it left is worked in here.
    #[serde(default)]
    pub settled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<Verdict>,
    /// What the last run left, where it did not end the task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<Left>,
    /// What went wrong the last time, for the next run and for his line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wrong: Option<String>,
    /// Theseus took it by itself, for this project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taken: Option<Taken>,
}

/// The project whose next task it was, and which of its budgets it comes out of (`Takes::id`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Taken {
    pub project: String,
    pub budget: String,
}

impl Doing {
    /// Whose word it stands on: his own press, the turn whose words asked for it, or the project he gave.
    pub fn cause(&self) -> Option<Cause> {
        match (self.pressed, &self.asked_in, &self.turn) {
            (true, ..) => Some(Cause::His),
            (_, Some(session), Some(turn)) => Some(Cause::Sent(session.clone(), turn.clone())),
            _ => self.taken.as_ref().map(|_| Cause::Given),
        }
    }

    /// The run that is not settled yet: at work, or ended a moment ago.
    pub fn at_work(&self) -> Option<&str> {
        self.run.as_deref().filter(|_| !self.settled)
    }

    /// What he is asked before a run is opened by itself; none when it may start. `day` words a time.
    /// What only the opening can tell (no budget left, no room) becomes `first` when it is tried.
    pub fn asks_first(
        &self,
        now_ms: u64,
        due_ms: Option<u64>,
        auto: bool,
        day: &dyn Fn(u64) -> String,
    ) -> Option<String> {
        if let Some(asks) = &self.first {
            return Some(asks.clone());
        }
        let from = self.at_ms.max(due_ms.unwrap_or(0));
        if now_ms > from.saturating_add(WORD_MS) {
            return Some(format!(
                "You asked for this on {}. Shall Theseus still do it?",
                day(self.at_ms)
            ));
        }
        // What a project gives him was said yes to with the project.
        let yes = self.pressed || self.taken.is_some();
        (!auto && !yes).then(|| SHALL_IT.to_string())
    }
}

pub fn get(store: &Store, task: &str) -> Result<Option<Doing>> {
    store.get_meta(&format!("{KEY}{task}"))
}

/// What is kept of every task that is or was Theseus's.
pub fn all(store: &Store) -> Result<std::collections::HashMap<String, Doing>> {
    use theseus_store::Store as _;
    let rows = store
        .inner()
        .latest_with_prefix(theseus_store::kinds::META, KEY)?;
    let mut out = std::collections::HashMap::new();
    for r in rows {
        if let Some(id) = r.key.as_deref().and_then(|k| k.strip_prefix(KEY)) {
            out.insert(id.to_string(), r.decode()?);
        }
    }
    Ok(out)
}

pub fn record(task: &str, d: &Doing) -> Result<NewRecord> {
    meta(&format!("{KEY}{task}"), d)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// KEY: what holds a start back, in the order it is asked.
    #[test]
    fn his_word_holds_for_a_week_from_its_date() {
        const DAY: u64 = 86_400_000;
        let day = |ms: u64| format!("day {}", ms / DAY);
        let word = Doing {
            at_ms: 10 * DAY,
            ..Doing::default()
        };
        let asks = |d: &Doing, now, due, auto| d.asks_first(now, due, auto, &day);
        assert_eq!(asks(&word, 17 * DAY, None, true), None);
        assert_eq!(
            asks(&word, 17 * DAY + 1, None, true).as_deref(),
            Some("You asked for this on day 10. Shall Theseus still do it?")
        );
        // "Do it on that Friday" is no older than that Friday.
        assert_eq!(asks(&word, 40 * DAY, Some(39 * DAY), true), None);
        assert!(asks(&word, 47 * DAY, Some(39 * DAY), true).is_some());
        // Where Theseus asks before every start, a press is the answer, and his words in a turn are not.
        assert_eq!(
            asks(&word, 11 * DAY, None, false).as_deref(),
            Some(SHALL_IT)
        );
        let pressed = Doing {
            pressed: true,
            ..word
        };
        assert_eq!(asks(&pressed, 11 * DAY, None, false), None);
        let changed = Doing {
            first: Some(CHANGED.into()),
            ..pressed
        };
        assert_eq!(
            asks(&changed, 11 * DAY, None, true).as_deref(),
            Some(CHANGED)
        );
    }
}
