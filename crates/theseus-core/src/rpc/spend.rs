//! `ledger.spend` (issue 86): what the sessions' own turns cost in a window, grouped. ONE aggregation, so the
//! agent's `look.theseus spend`, `theseus budgets --by` and the cockpit agree to the cent.
//!
//! - **The source is the turn's books.** A turn's cost is what its `turn.ended` (or, for a turn that failed
//!   after it began, `turn.failed`) row booked in its session: the figure `SessionRecord::cost_usd` adds up, and
//!   `budget.list` shows as each session's `lifetime_usd`. Summed over a whole ledger, the total is the sum of those
//!   figures over the sessions `budget.list` lists (a test holds it); `budget.list` lists the open executions only, so
//!   a session whose execution has ended is in this total and not in that one. A provider call's own row is not
//!   summed: a call that was cut, or a turn that had an unpriced call, would make two sums that differ.
//! - **Each turn once.** A turn counts under its id the first time, so a second accounting row for it (there is
//!   never one) could not double it.
//! - **Live spend only.** An imported session was never run here: it has no turn, so no cost is recorded for it,
//!   which is not zero. A window that asks for one says so (`no_cost_recorded`), and a person's or topic's group
//!   says how many sessions it holds (`held`) beside how many of them spent.
//! - **Grouped by what is recorded.** `day` is the daemon's local day (the one the day ceiling turns on),
//!   `model` the turn's own, `place` and `person` the turn's exchange (the fallback for a place is the session's
//!   binding; a turn with no exchange has no person: `unknown`), `topic` the topics its session holds (a session
//!   counts under each, so the groups can add to more than the total: `overlaps`).
//! - **By `part`**, what each dollar was for, also shows what no turn booked: `spend_part.rs`.
//! - **Read only**, off every lock: the two booking kinds' postings (a row a turn), never a scan of the whole ledger. The
//!   window is each row's own time, not the time index's (the time a row was written).

use std::collections::{HashMap, HashSet};

use theseus_protocol::{error_code, LedgerSpendParams, LedgerSpendResult, SpendGroup, Usage};
use theseus_store::pages::{ledger_kind, ledger_kind_session};
use theseus_store::{kinds, Page};

use super::server::RpcFailure;
use super::Core;
use crate::ledger::LedgerRow;
use crate::session::SessionRecord;

/// What `by` may be.
pub const AXES: [&str; 7] = [
    "day", "place", "session", "model", "person", "topic", "part",
];
/// Groups listed unless asked for fewer or more, and the most.
pub(super) const DEFAULT_GROUPS: usize = 20;
pub(super) const MAX_GROUPS: usize = 200;
/// Rows read from the index for one page.
const PAGE: usize = 1000;
/// The two kinds that book a turn: every turn writes exactly one.
const BOOKING: [&str; 2] = ["turn.ended", "turn.failed"];
/// A turn whose place or person nothing proves.
const UNKNOWN: &str = "unknown";
/// A turn that failed before it could say its model.
pub(super) const NO_MODEL: &str = "(a failed turn)";

/// A sum of dollars at the micro-dollar the budgets are kept in. Floating sums differ in their last bits by the order
/// they are added in, so a total is never a float sum of turns: each SESSION's turns are added in the order they were
/// booked (the order `SessionRecord::cost_usd` adds them in, so its bits are the same), each session's figure is
/// rounded to a whole micro-dollar, and the total is the integer sum of those (`whole_micros`). `budget.list`'s
/// lifetime total is made the same way, so the two print the same cents whatever the sessions' fractions.
pub(crate) fn micros(usd: f64) -> f64 {
    whole_micros(usd) as f64 / 1e6
}

/// `usd` as whole micro-dollars.
pub(crate) fn whole_micros(usd: f64) -> i64 {
    (usd * 1e6).round() as i64
}

/// One booked turn.
pub(super) struct Booked {
    pub(super) session: String,
    pub(super) turn: Option<String>,
    pub(super) at_ms: u64,
    pub(super) usd: Option<f64>,
    pub(super) model: Option<String>,
    pub(super) usage: Usage,
    pub(super) tools: u64,
}

/// A group while it fills.
#[derive(Default)]
struct Acc {
    label: String,
    usd: f64,
    turns: u64,
    sessions: HashSet<String>,
    held: Option<u64>,
}

impl Core {
    /// `ledger.spend`: see the module.
    pub(crate) fn ledger_spend(
        &self,
        p: LedgerSpendParams,
    ) -> Result<LedgerSpendResult, RpcFailure> {
        let by = p.by.as_deref().unwrap_or("");
        if !by.is_empty() && !AXES.contains(&by) {
            return Err(RpcFailure::new(
                error_code::INVALID_PARAMS,
                format!("`by` is one of {}", AXES.join(", ")),
            ));
        }
        let mut out = LedgerSpendResult {
            by: by.to_string(),
            since_ms: p.since_ms,
            until_ms: p.until_ms,
            ..Default::default()
        };
        let session = p.session_id.as_deref().map(super::window::session_of);
        if let Some(sid) = &session {
            let rec: SessionRecord = self.store.get_session(sid)?.ok_or_else(|| {
                RpcFailure::new(error_code::NOT_FOUND, format!("nothing has the id {sid}"))
            })?;
            if rec.imported.is_some() {
                out.no_cost_recorded = true;
                return Ok(out);
            }
        }
        let Some(turns) = self.booked_turns(&p, session.as_deref())? else {
            out.building = true;
            return Ok(out);
        };
        let mut sessions = HashSet::new();
        let mut per_session: HashMap<String, f64> = HashMap::new();
        let mut groups: HashMap<String, Acc> = HashMap::new();
        let mut keyer = Keyer::new(self, by)?;
        for t in &turns {
            out.turns += 1;
            sessions.insert(t.session.clone());
            match t.usd {
                Some(usd) => *per_session.entry(t.session.clone()).or_insert(0.0) += usd,
                None => out.turns_without_cost += 1,
            }
            for (key, label, held) in keyer.keys(self, t) {
                let g = groups.entry(key).or_default();
                if g.label.is_empty() {
                    g.label = label;
                    g.held = held;
                }
                g.usd += t.usd.unwrap_or(0.0);
                g.turns += 1;
                g.sessions.insert(t.session.clone());
            }
        }
        out.sessions = sessions.len() as u64;
        out.total_usd = per_session.values().map(|&s| whole_micros(s)).sum::<i64>() as f64 / 1e6;
        out.overlaps = by == "topic";
        if by == "part" {
            self.spend_by_part(&p, &turns, &mut out)?;
            return Ok(out);
        }
        let mut all: Vec<SpendGroup> = groups
            .into_iter()
            .map(|(key, g)| SpendGroup {
                label: g.label,
                key,
                usd: micros(g.usd),
                turns: g.turns,
                sessions: g.sessions.len() as u64,
                held: g.held,
                ..Default::default()
            })
            .collect();
        if by == "day" {
            all.sort_by(|a, b| a.key.cmp(&b.key));
        } else {
            all.sort_by(|a, b| b.usd.total_cmp(&a.usd).then_with(|| a.key.cmp(&b.key)));
        }
        let shown = p.limit.unwrap_or(DEFAULT_GROUPS).clamp(1, MAX_GROUPS);
        if all.len() > shown {
            // The costliest groups stay; of days, the newest.
            let left: Vec<SpendGroup> = match by {
                "day" => all.drain(..all.len() - shown).collect(),
                _ => all.split_off(shown),
            };
            out.more = left.len() as u64;
            out.more_usd = micros(left.iter().map(|g| g.usd).sum());
        }
        out.groups = all;
        Ok(out)
    }

    /// What each session's turns have cost since `since_ms`, in micros, by session, none for one with a turn that has no price;
    /// none at all while the ledger's index is rebuilt.
    pub(crate) fn spent_by_session(
        &self,
        since_ms: u64,
    ) -> Result<Option<HashMap<String, Option<u64>>>, RpcFailure> {
        let p = LedgerSpendParams {
            since_ms: Some(since_ms),
            ..Default::default()
        };
        let Some(turns) = self.booked_turns(&p, None)? else {
            return Ok(None);
        };
        let mut usd: HashMap<String, Option<f64>> = HashMap::new();
        for t in turns {
            let its = usd.entry(t.session).or_insert(Some(0.0));
            *its = its.zip(t.usd).map(|(a, b)| a + b);
        }
        let micros = |usd: f64| u64::try_from(whole_micros(usd)).unwrap_or(0);
        Ok(Some(
            usd.into_iter().map(|(s, u)| (s, u.map(micros))).collect(),
        ))
    }

    /// The turns the window books, each once, oldest first: `Ok(None)` while the ledger's index is being rebuilt.
    pub(super) fn booked_turns(
        &self,
        p: &LedgerSpendParams,
        session: Option<&str>,
    ) -> Result<Option<Vec<Booked>>, RpcFailure> {
        let tags: Vec<String> = BOOKING
            .iter()
            .map(|k| match session {
                Some(s) => ledger_kind_session(k, s),
                None => ledger_kind(k),
            })
            .collect();
        let mut seen: HashSet<String> = HashSet::new();
        let mut turns = Vec::new();
        let mut after = 0u64;
        loop {
            let page = Page {
                kind: kinds::LEDGER,
                tags: tags.clone(),
                after: Some(after),
                before: None,
                // No window here: the time index counts a row at the time it was written, which is not always the
                // time it booked, and a turn the window holds must not be lost to that. The booking kinds hold a
                // row a turn, so reading both whole is a read of about the turns, and each row's own time decides.
                since_ms: None,
                until_ms: None,
                limit: PAGE,
            };
            let Some(got) = self.store.ledger_page(&page)? else {
                return Ok(None);
            };
            for r in &got.records {
                after = r.position;
                let Ok(row) = r.decode::<LedgerRow>() else {
                    continue;
                };
                // The kind's clock may hold a row a little early: its own time decides.
                if p.since_ms.is_some_and(|s| row.at_unix_ms < s)
                    || p.until_ms.is_some_and(|u| row.at_unix_ms > u)
                {
                    continue;
                }
                let Some(sid) = row.session_id.clone() else {
                    continue;
                };
                if session.is_some_and(|s| s != sid) {
                    continue;
                }
                // A turn is booked once: the first row that says so is its books.
                if row
                    .turn_id
                    .as_ref()
                    .is_some_and(|t| !seen.insert(t.clone()))
                {
                    continue;
                }
                let usage = match &row.data["usage"] {
                    // A turn that failed says what it had used by then.
                    serde_json::Value::Null => &row.data["usage_so_far"],
                    u => u,
                };
                turns.push(Booked {
                    usage: serde_json::from_value(usage.clone()).unwrap_or_default(),
                    session: sid,
                    turn: row.turn_id.clone(),
                    at_ms: row.at_unix_ms,
                    usd: row.data["cost_usd"].as_f64(),
                    model: row.data["model"].as_str().map(str::to_string),
                    tools: row.data["tool_calls"].as_u64().unwrap_or(0),
                });
            }
            if !got.more {
                return Ok(Some(turns));
            }
        }
    }
}

/// How a turn is filed under `by`, with the reads that need the store kept by session, so a window's many turns
/// of one session read it once.
struct Keyer {
    by: String,
    ontology: Option<std::sync::Arc<theseus_ontology::Ontology>>,
    counts: HashMap<String, u64>,
    topics: HashMap<String, Vec<(String, String)>>,
    places: HashMap<String, String>,
}

impl Keyer {
    fn new(core: &Core, by: &str) -> Result<Self, RpcFailure> {
        let wants = matches!(by, "person" | "topic");
        let ontology = if wants {
            Some(core.runner.ontology.snapshot(&core.store)?)
        } else {
            None
        };
        let counts = ontology.as_ref().map_or_else(HashMap::new, |o| {
            o.member_counts()
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect()
        });
        Ok(Self {
            by: by.to_string(),
            ontology,
            counts,
            topics: HashMap::new(),
            places: HashMap::new(),
        })
    }

    /// The groups a turn counts in, each as (key, label, held).
    fn keys(&mut self, core: &Core, t: &Booked) -> Vec<(String, String, Option<u64>)> {
        let one = |k: String| vec![(k.clone(), k, None)];
        match self.by.as_str() {
            "" | "part" => Vec::new(),
            "day" => one(core.kernel.day_ceiling().day_of(t.at_ms).0),
            "session" => one(t.session.clone()),
            "model" => one(t.model.clone().unwrap_or_else(|| NO_MODEL.into())),
            "place" => one(self.place(core, t)),
            "person" => self.person(core, t),
            _ => self.topics_of(t),
        }
    }

    /// The turn's place: its exchange's, else where its session speaks.
    fn place(&mut self, core: &Core, t: &Booked) -> String {
        let proved = t
            .turn
            .as_deref()
            .and_then(|turn| crate::exchange::exchange(&core.store, turn).ok().flatten())
            .map(|e| e.place)
            .filter(|p| p != UNKNOWN);
        proved.unwrap_or_else(|| {
            self.places
                .entry(t.session.clone())
                .or_insert_with(|| {
                    core.runner
                        .target_of(&t.session)
                        .unwrap_or_else(|| UNKNOWN.to_string())
                })
                .clone()
        })
    }

    /// The turn's person: the category that holds its exchange's handle, else the handle as it is; `unknown`
    /// where no exchange says.
    fn person(&mut self, core: &Core, t: &Booked) -> Vec<(String, String, Option<u64>)> {
        let handle = t
            .turn
            .as_deref()
            .and_then(|turn| crate::exchange::exchange(&core.store, turn).ok().flatten())
            .and_then(|e| e.person);
        let Some(handle) = handle else {
            return vec![(UNKNOWN.into(), "no person recorded".into(), None)];
        };
        let found = self
            .ontology
            .as_ref()
            .and_then(|o| o.person_by_handle(&handle));
        match found {
            Some(c) => {
                let id = c.id.to_string();
                let held = self.counts.get(&id).copied().unwrap_or(0);
                vec![(id, c.name.clone(), Some(held))]
            }
            None => vec![(handle.clone(), handle, None)],
        }
    }

    /// The topics the turn's session holds; `(none)` for a session that holds none.
    fn topics_of(&mut self, t: &Booked) -> Vec<(String, String, Option<u64>)> {
        let Some(o) = self.ontology.clone() else {
            return Vec::new();
        };
        let held: Vec<(String, String)> = self
            .topics
            .entry(t.session.clone())
            .or_insert_with(|| {
                o.memberships(&t.session)
                    .into_iter()
                    .filter(|m| m.kind() == "topic")
                    .map(|m| {
                        let name = o
                            .category(&m.category)
                            .map_or_else(|| m.category.to_string(), |c| c.name.clone());
                        (m.category.to_string(), name)
                    })
                    .collect()
            })
            .clone();
        if held.is_empty() {
            return vec![("(none)".into(), "no topic held".into(), None)];
        }
        held.into_iter()
            .map(|(id, name)| {
                let n = self.counts.get(&id).copied();
                (id, name, n)
            })
            .collect()
    }
}
