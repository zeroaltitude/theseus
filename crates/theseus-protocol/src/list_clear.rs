//! The owner clears rows from the list (issue 139): a done task, a failure he
//! dismissed, or a session with nothing running, waiting on him or scheduled
//! leaves the terminal UI's list, and a cleared one comes back on its own
//! when something new happens in it. Nothing is erased: the session, its
//! history, the ledger and `theseus history` are as they were. Types only.
//!
//! - `list.clear { sessions, executions }`: the daemon checks each row and
//!   marks those it may clear, in one frame (a META record `list.cleared:<execution
//!   id>` each, and one `list.cleared` row with the count and the ids). The
//!   rest come back in `refused`, each with why in words. The mark holds while
//!   the execution's record is the one it covered: any later write of it (a
//!   message, a wake that fires, a question, a task started under it) ends it
//!   without a write of its own. `ExecutionView::cleared_at_ms` carries it to
//!   every surface while it holds.
//! - `list.unclear { sessions, executions }`: the marks end (a `list.uncleared`
//!   row), and the rows are back in the list.
//!
//! Both are the owner's, judged as `execution.dismiss` is.

use serde::{Deserialize, Serialize};

/// The META key prefix of a mark, before its execution's id.
pub const CLEARED_PREFIX: &str = "list.cleared:";

/// `list.clear`'s and `list.unclear`'s params: the rows, by session (`ses_…`)
/// or by execution (`exe_…`). Both lists may be given; either may be empty.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ListClearParams {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(optional, type = "Array<string>"))]
    pub sessions: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(optional, type = "Array<string>"))]
    pub executions: Vec<String>,
    /// Set by the Discord binding: the channel and user the press came from, which the place rule judges.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub discord: Option<crate::DiscordOrigin>,
}

impl ListClearParams {
    /// How many rows it names.
    pub fn len(&self) -> usize {
        self.sessions.len() + self.executions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// A row the daemon cleared, or brought back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ListRow {
    pub session_id: String,
    pub execution_id: String,
}

/// A row the daemon would not clear, and why, in words (`it is working`,
/// `it waits on you: 1 question`, `the task is not done: it is running`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ListRefusal {
    /// The id as it was asked for.
    pub id: String,
    pub why: String,
}

/// `list.clear`'s answer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ListClearResult {
    /// The rows cleared now, or cleared before and still clear.
    pub cleared: Vec<ListRow>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(as = "Option<Vec<ListRefusal>>", optional))]
    pub refused: Vec<ListRefusal>,
    /// When they were cleared (the daemon's clock).
    pub at_ms: u64,
}

/// `list.unclear`'s answer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ListUnclearResult {
    /// The rows back in the list (those that were cleared).
    pub restored: Vec<ListRow>,
    /// The ids asked for that were not cleared, or that name nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(optional, type = "Array<string>"))]
    pub not_cleared: Vec<String>,
}

/// META of the drawers he keeps open: a list of [`Shelf`](crate::work::shelf::Shelf)s, each a drawer's.
pub const KEPT: &str = "list.kept";

/// `list.kept`: which drawers he keeps open (issue 166), the same on every surface. It is told to him alone: which they are
/// is his choice, and a place that others read is drawn without it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ListKeptParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub discord: Option<crate::DiscordOrigin>,
}

/// `list.keep`: one drawer kept open from now on, or not any more. One at a time, so that two pages that are open at once
/// do not take back what the other did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ListKeepParams {
    pub drawer: crate::work::shelf::Shelf,
    pub keep: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub discord: Option<crate::DiscordOrigin>,
}

/// The drawers kept open, in the order the drawers are drawn.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ListKeptResult {
    pub kept: Vec<crate::work::shelf::Shelf>,
}

/// The stored mark (META `list.cleared:<execution id>`): when the owner cleared
/// the row, and the WAL position of the execution's record it covered. A
/// later record of the execution is new activity, and the mark no longer
/// holds. Not a wire type: the daemon's alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClearMark {
    pub at_ms: u64,
    pub upto: u64,
}

impl ClearMark {
    /// Whether the mark still holds for an execution whose newest record is at
    /// `exec_pos`.
    pub fn holds(&self, exec_pos: u64) -> bool {
        exec_pos <= self.upto
    }
}
