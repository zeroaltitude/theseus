//! What the card keeps in the store (theseus-slvl.6): the proposals, the
//! episodes the job has already sent a model, and the job's own state. All
//! are META records, so no store format changes; a proposal's answer is the
//! same key written again (the latest wins), in the frame of its row.

use std::collections::{BTreeMap, HashSet};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use theseus_protocol::{
    CardObservation, CardProposal, ObservationState, ProposalState, CARD_OBS_PREFIX,
    CARD_PROPOSAL_PREFIX,
};
use theseus_store::{kinds, NewRecord, Store as _};

use crate::store::Store;

/// The job's state, one META record.
pub const STATE_KEY: &str = "card.state";
/// The lines the job is done with, keyed by the call that was sent them, or in which the judge put them aside.
pub const SENT_PREFIX: &str = "card.sent.";
/// The lines the judge let stay, keyed by the call: not judged again.
pub const KEPT_PREFIX: &str = "card.kept.";

/// The job's own state: when it last ran, whether the owner said done, and
/// what it has spent.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct State {
    #[serde(default)]
    pub last_run_ms: Option<u64>,
    #[serde(default)]
    pub done: bool,
    /// The local day `day_usd` counts.
    #[serde(default)]
    pub day: String,
    #[serde(default)]
    pub day_usd: f64,
    #[serde(default)]
    pub total_usd: f64,
    /// The worst case of each call that is out, on `day`, by its hold's id
    /// (`money.rs`): written before the call, so one whose process ended
    /// still counts as spent that day.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub holds: BTreeMap<String, f64>,
}

impl State {
    pub fn read(store: &Store) -> Result<State> {
        Ok(store.get_meta::<State>(STATE_KEY)?.unwrap_or_default())
    }

    pub fn record(&self) -> Result<NewRecord> {
        NewRecord::json(kinds::META, Some(STATE_KEY), self)
    }

    /// What `day` has spent so far.
    pub fn spent_on(&self, day: &str) -> f64 {
        if self.day == day {
            self.day_usd
        } else {
            0.0
        }
    }

    /// What `day` has spent so far, and what its calls that are out may cost.
    pub fn used_on(&self, day: &str) -> f64 {
        if self.day == day {
            self.day_usd + self.holds.values().sum::<f64>()
        } else {
            0.0
        }
    }

    /// The account is `day`'s from here on. It is never turned back.
    fn roll(&mut self, day: &str) {
        if self.day.as_str() < day {
            self.day = day.to_string();
            self.day_usd = 0.0;
            self.holds.clear();
        }
    }

    /// Hold `usd`, a call's worst case, on `day` under `id`.
    pub fn hold(&mut self, day: &str, id: &str, usd: f64) {
        self.roll(day);
        self.holds.insert(id.to_string(), usd);
    }

    /// The call held on `day` under `id` cost `usd`: its hold goes, and `day`'s spend
    /// and the total grow by it. Once the account is a later day's, only the
    /// total does: a call is the day's it began, whose stop had room for it.
    pub fn settle(&mut self, day: &str, id: &str, usd: f64) {
        self.roll(day);
        self.holds.remove(id);
        if self.day == day {
            self.day_usd += usd;
        }
        self.total_usd += usd;
    }
}

pub fn key(id: &str) -> String {
    format!("{CARD_PROPOSAL_PREFIX}{id}")
}

pub fn record(p: &CardProposal) -> Result<NewRecord> {
    NewRecord::json(kinds::META, Some(&key(&p.id)), p)
}

/// Every proposal, oldest first. A record that does not read is left out and
/// warned of.
pub fn proposals(store: &Store) -> Result<Vec<CardProposal>> {
    let mut out = Vec::new();
    for r in store
        .inner()
        .latest_with_prefix(kinds::META, CARD_PROPOSAL_PREFIX)?
    {
        match r.decode::<CardProposal>() {
            Ok(p) => out.push(p),
            Err(_) => tracing::warn!(key = ?r.key, "a card proposal does not read: left out"),
        }
    }
    out.sort_by(|a, b| (a.created_ms, &a.id).cmp(&(b.created_ms, &b.id)));
    Ok(out)
}

/// The META key of an observation.
pub fn obs_key(id: &str) -> String {
    format!("{CARD_OBS_PREFIX}{id}")
}

/// The record of an observation (theseus-6f8t0).
pub fn obs_record(o: &CardObservation) -> Result<NewRecord> {
    NewRecord::json(kinds::META, Some(&obs_key(&o.id)), o)
}

/// Every observation, newest first, or only those in `state`. The one reader
/// of the `card.obs.` records: the observer, the live pass and `card.observed`
/// all call it. A record that does not read is left out and warned of.
pub fn observations(
    store: &Store,
    state: Option<ObservationState>,
) -> Result<Vec<CardObservation>> {
    let mut out = Vec::new();
    for r in store
        .inner()
        .latest_with_prefix(kinds::META, CARD_OBS_PREFIX)?
    {
        match r.decode::<CardObservation>() {
            Ok(o) if state.is_none_or(|s| o.state == s) => out.push(o),
            Ok(_) => {}
            Err(_) => tracing::warn!(key = ?r.key, "a card observation does not read: left out"),
        }
    }
    out.sort_by(|a, b| (b.at_ms, &b.id).cmp(&(a.at_ms, &a.id)));
    Ok(out)
}

/// The record of `clusters`, every line of theirs: under [`SENT_PREFIX`] what a call was sent or the judge put aside, under
/// [`KEPT_PREFIX`] what the judge let stay.
pub fn lines_record<'a>(
    prefix: &str,
    call: &str,
    clusters: impl Iterator<Item = &'a super::cluster::Cluster>,
) -> Result<NewRecord> {
    let mut lines: Vec<&String> = clusters
        .flat_map(|c| c.said.iter().map(|(_, k)| k))
        .collect();
    lines.sort();
    lines.dedup();
    NewRecord::json(kinds::META, Some(&format!("{prefix}{call}")), &lines)
}

/// Every line recorded under `prefix`, for good. Under [`SENT_PREFIX`] it is what the job is done with: a proposal's lines
/// were sent in the frame that made it.
pub fn lines(store: &Store, prefix: &str) -> Result<HashSet<String>> {
    let mut out = HashSet::new();
    for r in store.inner().latest_with_prefix(kinds::META, prefix)? {
        if let Ok(v) = r.decode::<Vec<String>>() {
            out.extend(v);
        }
    }
    Ok(out)
}

/// The proposals in `state`.
pub fn in_state(all: &[CardProposal], state: ProposalState) -> impl Iterator<Item = &CardProposal> {
    all.iter().filter(move |p| p.state == state)
}

/// A proposal by its id or the end of one (four characters at least) that no
/// other shares.
pub fn resolve<'a>(all: &'a [CardProposal], id: &str) -> Result<&'a CardProposal, String> {
    let id = id.trim();
    if let Some(p) = all.iter().find(|p| p.id == id) {
        return Ok(p);
    }
    if id.len() < 4 {
        return Err(format!(
            "{id:?} names no proposal (give the whole id, or the last four characters at least)"
        ));
    }
    let mut hits = all.iter().filter(|p| p.id.ends_with(id));
    match (hits.next(), hits.next()) {
        (Some(p), None) => Ok(p),
        (Some(_), Some(_)) => Err(format!(
            "{id:?} names more than one proposal; give more of its id"
        )),
        _ => Err(format!("no proposal {id:?}")),
    }
}
