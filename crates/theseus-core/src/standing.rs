//! The owner's standing records (theseus-a7vi): orders, preferences and facts, one record each. No request carries
//! one since build 315: a rule for every conversation is a line of the owner's own instruction file
//! (`project_context::own_file`).
//!
//! - **Records** are META keys under `standing:` (store format 29), each
//!   `protocol::StandingRecord`. Append-only: a revoke, or the edit of one, is
//!   a new record whose `ends` names the one it ends. Nothing writes one: they
//!   are read for the history alone (`standing.list`, `theseus standing`).

use anyhow::Result;
use theseus_protocol::StandingRecord;
use theseus_store::{kinds, Store as _};

use crate::store::Store;

/// The META key prefix of a record.
pub const PREFIX: &str = "standing:";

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

/// The records live at `now`, oldest first.
pub fn live(all: &[StandingRecord], now_ms: u64) -> Vec<&StandingRecord> {
    let mut out: Vec<&StandingRecord> = all
        .iter()
        .filter(|r| state(all, r, now_ms) == "live")
        .collect();
    out.sort_by(|a, b| (a.since_ms, &a.id).cmp(&(b.since_ms, &b.id)));
    out
}

/// Every record of the store, by start and then as written. One that does not read is left out and warned of, by its key
/// alone.
pub fn read_all(store: &Store) -> Result<Vec<StandingRecord>> {
    let mut records = Vec::new();
    for r in store.inner().latest_with_prefix(kinds::META, PREFIX)? {
        match r.decode::<StandingRecord>() {
            Ok(rec) => records.push((r.position, rec)),
            Err(_) => tracing::warn!(key = ?r.key, "a standing record does not read: left out"),
        }
    }
    records.sort_by_key(|(at, r)| (r.since_ms, *at));
    Ok(records.into_iter().map(|(_, r)| r).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use theseus_protocol::{StandingKind, StandingScope};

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
        let live_ids =
            |now| -> Vec<&str> { live(&all, now).iter().map(|r| r.id.as_str()).collect() };
        assert_eq!(live_ids(100), ["std_b", "std_e"]);
        assert_eq!(live_ids(600), ["std_e"]);
    }
}
