//! `fleet.list` (343): the Fleet page in one read. One ship, Theseus; each task a boat; each place a port; and what was
//! before, a line each. Every row carries its part and the key `ledger.spend --by part` gives it, and their dollars are that
//! answer's.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct FleetListParams {
    /// The fleet as it stood then; now when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub at_ms: Option<u64>,
    /// The boats that came back more than seven days ago too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(test, ts(as = "Option<bool>", optional))]
    pub older: bool,
}

/// Where a row stands on the page, in its order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum FleetDeck {
    Ship,
    Out,
    /// Back in the last seven days.
    Back,
    Older,
    Port,
    Before,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum FleetState {
    Working,
    /// It waits for a result, a time or a free place.
    Waiting,
    /// At a moment of the past, where only that it had not ended is known.
    Out,
    Reported,
    /// A review that did not pass the work.
    SentBack,
    Failed,
    Stopped,
    Talking,
    Quiet,
    Over,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct FleetRow {
    /// `place:<place>` or `work:<session>`; `ship`.
    pub key: String,
    /// `place` or `work`.
    pub part: String,
    pub deck: FleetDeck,
    pub state: FleetState,
    pub name: String,
    /// What is said of it, under its name.
    pub line: String,
    /// The session a click opens: a boat's own, a port's newest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub open: Option<String>,
    pub turns: u64,
    pub tools: u64,
    /// Every token in, what of it was read from the cache, and every token out.
    pub tokens_in: u64,
    pub cached: u64,
    pub tokens_out: u64,
    pub usd: f64,
    /// Its budget, and what is left of it: while it is out, and of a port.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub limit_usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub left_usd: Option<f64>,
    /// Its last turn, or when it was launched or ended with none.
    pub at_ms: u64,
    /// Its helpers and its checks: their turns and dollars are in its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(as = "Option<Vec<FleetHand>>", optional))]
    pub hands: Vec<FleetHand>,
    /// The open questions asked in it, by id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(as = "Option<Vec<String>>", optional))]
    pub asks: Vec<String>,
}

/// A helper or a check of a boat.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct FleetHand {
    pub session: String,
    /// The session that started it: the boat's own, or another hand's.
    pub under: String,
    pub name: String,
    pub check: bool,
    pub state: FleetState,
    pub turns: u64,
    pub tools: u64,
    pub usd: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct FleetListResult {
    /// By deck, and on each the newest first.
    pub rows: Vec<FleetRow>,
    /// The boats that came back before the seven days, counted whether or not they are in `rows`.
    pub older: u64,
    /// What each part cost, as the Money river says: `place`, `work`, and `upkeep` once its past is read.
    pub parts: BTreeMap<String, f64>,
    /// The ledger's index is being rebuilt: nothing was read, ask again.
    pub building: bool,
}

/// `fleet.now` (348): what goes on now, for a bar or a board that wants no more, and the names of what it shows.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct FleetNowParams {
    /// What to name: a session by its last turn, or the turn that is named.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(as = "Option<Vec<(String, Option<String>)>>", optional))]
    pub of: Vec<(String, Option<String>)>,
    /// How many of the newest turns to tell of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub turns: Option<usize>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct FleetNowResult {
    /// Each place he talks in now and each task at work, once. One that waits for the owner is not at work.
    pub at_work: Vec<FleetAtWork>,
    /// What each of `of` was for, in its order: its key and its name.
    pub names: Vec<(String, String)>,
    /// The newest turns of every place and task, the newest first, those that go on among them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(as = "Option<Vec<FleetTurn>>", optional))]
    pub turns: Vec<FleetTurn>,
}

/// One turn, where it was, and what came of it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct FleetTurn {
    /// As its row books it; of one that goes on, when it began.
    pub turn: crate::ship::DeckTurn,
    /// As in `FleetRow`.
    pub key: String,
    pub name: String,
    /// `place`, `task`, `routine`, or `own`: work that Theseus gave himself.
    pub what: String,
    /// The first line of the last thing he said in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub said: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(test, ts(as = "Option<bool>", optional))]
    pub runs: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct FleetAtWork {
    /// As in `FleetRow`.
    pub key: String,
    pub name: String,
    /// What a click opens: the talk, or the task's own session.
    pub open: String,
    pub since_ms: u64,
}
