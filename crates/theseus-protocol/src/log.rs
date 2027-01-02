//! `log.read` (352): one stretch of time with every place in it: what was said to him and what he answered, and the tasks
//! that began, worked and ended beside the talk. What is a talk, and what is drawn of it, is the page's (`lib/log.ts`).

use serde::{Deserialize, Serialize};

use crate::fleet::FleetState;
use crate::ship::DeckTurn;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LogReadParams {
    /// The turns that ended from then on.
    pub since_ms: u64,
    /// And no later than then; up to now when absent, with the turns that go on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub until_ms: Option<u64>,
    /// Only the turns whose row is this one or comes before it: where a read back goes on (`LogResult::older`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub to: Option<u64>,
    /// Only the turns whose row comes after this one: what is new since the last read (`LogResult::last`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub after: Option<u64>,
    /// Only what was said for this project, whenever it was: the newest turns, each with all it cost (366).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub project: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LogResult {
    /// The turns of his places, in the order they began; those of the self-improvement that is gone among them, without words.
    /// A turn from before the stretch is here when one in it goes on from it.
    pub turns: Vec<LogTurn>,
    /// The tasks that began, ended or worked in the stretch.
    pub boats: Vec<LogBoat>,
    /// The questions that he was asked in the stretch, by when.
    #[serde(default)]
    pub asks: Vec<LogAsk>,
    /// The newest turn's row that was read.
    pub last: u64,
    /// The newest turn's row that is older than all of these, and when that turn ended: where the next read back goes on.
    /// None: there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub older: Option<(u64, u64)>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LogTurn {
    /// As its row books it; of one that goes on, when it began.
    pub turn: DeckTurn,
    /// As in `FleetRow`.
    pub key: String,
    pub name: String,
    /// The project it was said for, or that he filed its talk under (`project.attach` with `turns`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub project: Option<crate::projects::AttachedProject>,
    /// Nobody spoke and nothing new came: he went on from the turn before.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(test, ts(as = "Option<bool>", optional))]
    pub on: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(test, ts(as = "Option<bool>", optional))]
    pub runs: bool,
    /// A restart of the daemon cut it off: it has no end, and a later turn goes on from it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(test, ts(as = "Option<bool>", optional))]
    pub cut: bool,
    /// Of one that goes on since a result came late: when that call was made, in an earlier turn of the session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub since_ms: Option<u64>,
    /// How many more messages reached him while it ran.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub more: Option<u32>,
    /// What woke him, where nobody spoke: `A reminder`, `A report came back`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub woke: Option<String>,
    /// Who spoke: `You`, a person's name, a program's; none where no record says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub who: Option<String>,
    /// The beginning of what was said to him, and of his answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub said: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub answer: Option<String>,
    /// Where its first node stands in its session's history; its last is before `turn.position`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub from: Option<u64>,
}

/// A task, or one run of a routine; its helpers and its checks count in it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LogBoat {
    /// Its own session.
    pub session_id: String,
    pub name: String,
    pub state: FleetState,
    pub start_ms: u64,
    /// None while it is out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub end_ms: Option<u64>,
    pub usd: f64,
    /// What came of it, in one line, when it ended in the stretch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub line: Option<String>,
    /// When each of its turns that this read holds ended.
    pub turns: Vec<u64>,
}

/// A question to him: what, when, in whose work or talk, and how it ended.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LogAsk {
    pub id: String,
    pub session_id: String,
    pub name: String,
    pub what: String,
    pub at_ms: u64,
    /// None while it waits: `Answered`, `It expired`, `Stopped`, `Withdrawn`, or what came instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub how: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub end_ms: Option<u64>,
}
