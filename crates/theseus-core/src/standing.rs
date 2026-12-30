//! The owner's standing records (theseus-a7vi): orders, preferences and facts, one record each. No request carries
//! one since build 315: a rule for every conversation is a line of the owner's own instruction file
//! (`project_context::own_file`).
//!
//! - **Records** are META keys under `standing:` (store format 29), each
//!   `protocol::StandingRecord`. Append-only: a revoke, or the edit of one, is
//!   a new record whose `ends` names the one it ends. The set is read from the
//!   store once and kept in memory (`Board`).

use std::sync::{Arc, Mutex, RwLock};

use anyhow::Result;
#[cfg(test)]
use theseus_protocol::StandingKind;
use theseus_protocol::{StandingRecord, StandingScope};
use theseus_store::{kinds, NewRecord, Store as _};

use crate::store::Store;

/// The META key prefix of a record.
pub const PREFIX: &str = "standing:";

/// The longest text of a record, in chars, and the most live records one
/// scope may hold.
pub const MAX_TEXT: usize = 1000;
pub const MAX_LIVE: usize = 64;

/// What the turn's scope is: its session, and its place's target.
#[derive(Debug, Clone, Copy)]
pub struct Scope<'a> {
    pub session: &'a str,
    pub place: Option<&'a str>,
    /// The surface the turn's input came through (`surface_name`).
    pub surface: Option<&'a str>,
    /// The persona the turn speaks as (theseus-a8n7).
    pub persona: Option<&'a str>,
}

impl Scope<'_> {
    pub fn holds(&self, r: &StandingRecord) -> bool {
        match &r.scope {
            StandingScope::Everywhere => true,
            StandingScope::Session(s) => s == self.session,
            StandingScope::Place(p) => self.place == Some(p.as_str()),
            StandingScope::Surface(s) => self.surface == Some(s.as_str()),
            StandingScope::Persona(p) => self.persona == Some(p.as_str()),
        }
    }
}

pub fn key(id: &str) -> String {
    format!("{PREFIX}{id}")
}

/// A record's state at `now`: `live`, `revoked`, `replaced`, `expired`, or
/// `ending` for a revoke record itself (it has no text and shows nowhere).
pub fn state(all: &[StandingRecord], r: &StandingRecord, now_ms: u64) -> &'static str {
    if r.text.is_empty() {
        return "ending";
    }
    if let Some(e) = all.iter().find(|e| e.ends.as_deref() == Some(&r.id)) {
        return if e.text.is_empty() {
            "revoked"
        } else {
            "replaced"
        };
    }
    match r.until_ms {
        Some(u) if u <= now_ms => "expired",
        _ if r.since_ms > now_ms => "expired",
        _ => "live",
    }
}

/// The live records of `scope` at `now`, oldest first.
pub fn live<'a>(
    all: &'a [StandingRecord],
    scope: Option<Scope<'_>>,
    now_ms: u64,
) -> Vec<&'a StandingRecord> {
    let mut out: Vec<&StandingRecord> = all
        .iter()
        .filter(|r| state(all, r, now_ms) == "live" && scope.is_none_or(|s| s.holds(r)))
        .collect();
    out.sort_by(|a, b| (a.since_ms, &a.id).cmp(&(b.since_ms, &b.id)));
    out
}

/// The records in memory, and the lock their writers take.
#[derive(Default)]
pub struct Board {
    records: RwLock<Option<Arc<Vec<StandingRecord>>>>,
    writes: Mutex<()>,
    /// What capture keeps between messages (theseus-slvl.5), and the
    /// messages it is to hear.
    pub capture: crate::capture::state::Capture,
    pub expected: crate::capture::expect::Expected,
}

impl Board {
    /// Every record: memory once built; built now, by one META prefix scan,
    /// when nothing has built it yet. A record that does not read is left
    /// out and warned of.
    pub fn all(&self, store: &Store) -> Result<Arc<Vec<StandingRecord>>> {
        if let Some(r) = self.held() {
            return Ok(r);
        }
        theseus_store::blocking(|| {
            let _w = self.writes.lock().unwrap();
            if let Some(r) = self.held() {
                return Ok(r);
            }
            let mut records = Vec::new();
            for r in store.inner().latest_with_prefix(kinds::META, PREFIX)? {
                match r.decode::<StandingRecord>() {
                    Ok(rec) => records.push((r.position, rec)),
                    Err(_) => {
                        tracing::warn!(key = ?r.key, "a standing record does not read: left out")
                    }
                }
            }
            // By start, then as written: the order memory keeps (`write`). Two records of one millisecond (a fast
            // host's) came back in their ids' order, not memory's (theseus-ihu7l).
            records.sort_by_key(|(at, r)| (r.since_ms, *at));
            let all = Arc::new(records.into_iter().map(|(_, r)| r).collect::<Vec<_>>());
            *self.records.write().unwrap() = Some(all.clone());
            Ok(all)
        })
    }

    pub fn held(&self) -> Option<Arc<Vec<StandingRecord>>> {
        self.records.read().unwrap().clone()
    }

    /// Write `records` in one frame with `rows`, which `rows` makes from the
    /// set as it was before; then hold the new set. `check` runs under the
    /// lock against that set, and a refusal writes nothing.
    pub fn write(
        &self,
        store: &Store,
        check: impl FnOnce(&[StandingRecord]) -> Result<Vec<StandingRecord>>,
        rows: impl FnOnce(&[StandingRecord], &[StandingRecord]) -> Result<Vec<NewRecord>>,
    ) -> Result<Vec<StandingRecord>> {
        let now = self.all(store)?;
        theseus_store::blocking(|| {
            let _w = self.writes.lock().unwrap();
            let now = self.held().unwrap_or(now);
            let records = check(&now)?;
            let mut frame = Vec::with_capacity(records.len() + 1);
            for r in &records {
                frame.push(NewRecord::json(kinds::META, Some(&key(&r.id)), r)?);
            }
            frame.extend(rows(&now, &records)?);
            store.append(&frame)?;
            let mut next = (*now).clone();
            next.extend(records.iter().cloned());
            // The order a restart's scan gives (`all`): by start, then as written.
            next.sort_by_key(|r| r.since_ms);
            *self.records.write().unwrap() = Some(Arc::new(next));
            Ok(records)
        })
    }
}

/// An id no record holds: `std_` and eight hex digits of a UUIDv7's random
/// part, short enough to type and to read in a prompt.
pub fn mint(all: &[StandingRecord]) -> String {
    loop {
        let u = crate::new_id("std");
        let id = format!("std_{}", &u[u.len() - 8..]);
        if all.iter().all(|r| r.id != id) {
            return id;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(id: &str, kind: StandingKind, text: &str, since: u64) -> StandingRecord {
        StandingRecord {
            id: id.into(),
            kind,
            text: text.into(),
            scope: StandingScope::Everywhere,
            since_ms: since,
            until_ms: None,
            source: "the CLI".into(),
            ends: None,
        }
    }

    /// A record is live until a later one ends it or its time passes; a
    /// revoke names what it ends and shows nowhere; an edit ends the old.
    #[test]
    fn a_record_is_live_until_it_is_ended_or_expires() {
        let mut lapses = rec("std_b", StandingKind::Preference, "short answers", 20);
        lapses.until_ms = Some(500);
        let mut revoke = rec("std_r", StandingKind::Order, "", 40);
        revoke.ends = Some("std_a".into());
        let mut edit = rec("std_e", StandingKind::Fact, "keeps bees", 50);
        edit.ends = Some("std_c".into());
        let all = vec![
            rec("std_a", StandingKind::Order, "never push to main", 10),
            lapses,
            rec("std_c", StandingKind::Fact, "keeps hens", 30),
            revoke,
            edit,
        ];
        let st = |now| -> Vec<(&str, &str)> {
            all.iter()
                .map(|r| (r.id.as_str(), state(&all, r, now)))
                .collect()
        };
        assert_eq!(
            st(100),
            [
                ("std_a", "revoked"),
                ("std_b", "live"),
                ("std_c", "replaced"),
                ("std_r", "ending"),
                ("std_e", "live")
            ]
        );
        assert_eq!(st(500)[1], ("std_b", "expired"), "until is exclusive");
        let live_ids = |now| -> Vec<&str> {
            live(&all, None, now)
                .iter()
                .map(|r| r.id.as_str())
                .collect()
        };
        assert_eq!(live_ids(100), ["std_b", "std_e"]);
        assert_eq!(live_ids(600), ["std_e"]);
    }
}
