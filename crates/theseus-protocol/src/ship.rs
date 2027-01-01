//! `ship.deck` (344): what the Ship draws, in one read. She is one ship: her benches are the newest turns of every place.
//! The tasks are her boats, the places her ports. The client never asks for a list of every session.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::SessionInfo;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ShipDeckParams {
    /// The deck as it stood then; now when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub at_ms: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ShipDeckResult {
    /// Her newest turns, then each boat's, the oldest first.
    pub turns: Vec<DeckTurn>,
    /// The name of each place a turn of hers names.
    pub places: BTreeMap<String, String>,
    /// The boats that are out, then those back in the last seven days, the newest first: twenty at most.
    pub boats: Vec<DeckBoat>,
    /// The boats after those twenty, in the same order: a few hundred at most.
    #[serde(default)]
    pub far: Vec<DeckSail>,
    /// How many boats are out, came back in the last day, and in the last seven, drawn or not.
    pub out: u32,
    pub back_day: u32,
    pub back_week: u32,
    /// The boats' sessions, and the sessions whose turns are on her deck.
    pub sessions: Vec<SessionInfo>,
    /// A helper's or a check's session, and the boat it helps.
    pub hands: BTreeMap<String, String>,
    /// Each session at work now, and what for: `place:<place>`, or `work:<the boat's session>`.
    pub now: BTreeMap<String, String>,
}

/// One turn, as its own row books it: a bench.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DeckTurn {
    pub turn_id: String,
    pub session_id: String,
    /// Its row in the ledger: its nodes are the ones before it.
    pub position: u64,
    /// The place its words came from; none on a boat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub place: Option<String>,
    /// When it ended, and how long it took.
    pub at_ms: u64,
    pub ms: u64,
    pub usd: f64,
    /// Its model calls and its tool calls.
    pub loops: u64,
    pub calls: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(test, ts(as = "Option<bool>", optional))]
    pub failed: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DeckBoat {
    pub session_id: String,
    pub out: bool,
    /// It was a review that did not pass: it is back, and the work is not done.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(test, ts(as = "Option<bool>", optional))]
    pub sent_back: bool,
    /// When it came back, or last changed.
    pub at_ms: u64,
    /// The project it sails for: its convoy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub project: Option<String>,
}

/// A boat further out: what its sail says, and nothing that is read for it alone.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DeckSail {
    pub session_id: String,
    pub title: String,
    /// How its run stands, as `SessionInfo.execution_state`; of a routine, its last run.
    pub state: String,
    pub out: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(test, ts(as = "Option<bool>", optional))]
    pub sent_back: bool,
    pub at_ms: u64,
}
