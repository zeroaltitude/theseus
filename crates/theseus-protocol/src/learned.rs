//! `learned.log`: what Theseus changed about himself by learning, newest first. Packs moved or learned, extensions, corrected routings,
//! syntheses. A change of his code is work like any other, and is among the tasks.

use serde::{Deserialize, Serialize};

/// `learned.log`'s params.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LearnedLogParams {
    /// Only rows at this time or after (unix ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub since_ms: Option<u64>,
    /// At most this many rows (default 50, at most 500).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub limit: Option<usize>,
}

/// One thing he changed about himself.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LearnedRow {
    pub position: u64,
    pub at_unix_ms: u64,
    pub kind: String,
    /// What changed, in a sentence.
    pub what: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub why: Option<String>,
    /// The numbers it carries (a cost, a replay's fixed and broken, a share).
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    #[cfg_attr(test, ts(type = "unknown"))]
    pub numbers: serde_json::Value,
    /// The command that reverses it, where there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub undo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub session_id: Option<String>,
}

/// `learned.log`'s answer: the rows, newest first.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LearnedLogResult {
    pub rows: Vec<LearnedRow>,
    /// More rows matched past `limit`.
    pub more: bool,
    /// The ledger's index is still being built after a start: nothing could
    /// be read yet, so the list is empty for now, not empty for good.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub building: bool,
}
