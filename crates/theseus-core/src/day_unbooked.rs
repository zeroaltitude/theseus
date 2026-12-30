//! What a background run has paid for and no ledger row says yet.
//!
//! The day ceiling is read back at a start from the ledger's rows
//! (`day_ceiling.rs`), and a run of the learning loop's (a rewrite, a replay,
//! a backfill, an audit) writes its one row at its end, after its calls are
//! paid. So each run keeps one META record beside the rows
//! (`day_ceiling.unbooked.<run>`): each call is in it at its worst case from
//! before it is sent ([`TurnRunner::day_charge`]), and at its cost from when it
//! came back ([`TurnRunner::day_settle`]). The frame that writes the run's row
//! deletes it ([`TurnRunner::day_booked`]). So at every moment a dollar is in
//! the row or in the record, never in both and never in neither: a run that
//! ended half-way, or whose row was not written, still counts after a restart.
//!
//! A record counts on the day of its last change, as a row does on the day it
//! is written. One of this process is in the live counter already, so the
//! start's read takes those written before it alone (`from`).

use serde::{Deserialize, Serialize};
use theseus_kernel::Micros;
use theseus_store::{kinds, NewRecord, Store as _};

use crate::store::Store;
use crate::turn::TurnRunner;

/// The META key's start; the run's id ends it.
pub const PREFIX: &str = "day_ceiling.unbooked.";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Unbooked {
    /// When it last changed.
    at_ms: u64,
    /// The log's last position when it was written.
    from: u64,
    micros: Micros,
}

fn key(run: &str) -> String {
    format!("{PREFIX}{run}")
}

/// A call's worst case, held on the live day and kept in its run's record. It
/// is settled with [`TurnRunner::day_settle`]; dropped, the record counts it whole.
#[must_use = "a charge is settled with TurnRunner::day_settle"]
pub(crate) struct Charge {
    run: String,
    need: Micros,
    hold: theseus_kernel::Hold,
}

/// What earlier processes left of the day that began at `since_ms`: the
/// records written before the log's position `through` (`None`: all of them).
pub(crate) fn left(store: &Store, since_ms: u64, through: Option<u64>) -> anyhow::Result<Micros> {
    use anyhow::Context as _;
    let mut sum: Micros = 0;
    for r in store.inner().latest_with_prefix(kinds::META, PREFIX)? {
        if crate::day_ceiling::written_before(r.at_unix_ms, since_ms) {
            continue;
        }
        let u: Unbooked = r
            .decode()
            .context("today's unbooked model spending cannot be read")?;
        if u.at_ms >= since_ms && through.is_none_or(|t| u.from < t) {
            sum = sum.saturating_add(u.micros);
        }
    }
    Ok(sum)
}

impl TurnRunner {
    /// Hold `need` on the day for a call of `run`, a `what`, and keep it in the
    /// run's record before the call is sent; or the words that say why not.
    pub(crate) fn day_charge(&self, run: &str, need: Micros, what: &str) -> Result<Charge, String> {
        let hold = self.day_hold(need, what)?;
        self.unbooked(run, |m| m.saturating_add(need))
            .map_err(|e| format!("what it may cost was not written, so it was not sent: {e:#}"))?;
        Ok(Charge {
            run: run.to_string(),
            need,
            hold,
        })
    }

    /// The charged call is over, and cost `cost`. A write that fails leaves its
    /// worst case in the record, which counts.
    pub(crate) fn day_settle(&self, charge: Charge, cost: Micros) {
        charge.hold.settle(cost);
        let need = charge.need;
        if let Err(e) = self.unbooked(&charge.run, |m| m.saturating_sub(need).saturating_add(cost))
        {
            tracing::warn!(run = %charge.run, error = %format!("{e:#}"), "day ceiling: a call's cost was not written; its worst case counts");
        }
    }

    /// Write `frame`, which holds the row that says what `run` spent: its
    /// record goes in the same frame, so the two never both count.
    pub(crate) fn day_booked(&self, run: &str, mut frame: Vec<NewRecord>) -> anyhow::Result<()> {
        let key = key(run);
        if self.store.get_meta::<Unbooked>(&key)?.is_some() {
            frame.push(NewRecord::delete_meta(&key));
        }
        self.store.append(&frame)?;
        Ok(())
    }

    /// Change `run`'s record. A run makes one call at a time, so nothing else does.
    fn unbooked(&self, run: &str, change: impl FnOnce(Micros) -> Micros) -> anyhow::Result<()> {
        let key = key(run);
        let was = self.store.get_meta::<Unbooked>(&key)?.unwrap_or_default();
        self.store.put_meta(
            &key,
            &Unbooked {
                at_ms: theseus_protocol::now_unix_ms(),
                from: self.store.last_position(),
                micros: change(was.micros),
            },
        )
    }

    /// Delete the records of days before `since_ms`: nothing reads them again.
    /// Only a start does this, when every one of them is an ended process's.
    pub(crate) fn unbooked_swept(&self, since_ms: u64) {
        let old = || -> anyhow::Result<Vec<String>> {
            let all = self.store.inner().latest_with_prefix(kinds::META, PREFIX)?;
            Ok(all
                .into_iter()
                .filter(|r| crate::day_ceiling::written_before(r.at_unix_ms, since_ms))
                .filter_map(|r| r.key)
                .collect())
        };
        let swept = old().and_then(|keys| match keys.is_empty() {
            true => Ok(()),
            false => self.store.delete_meta_keys(&keys),
        });
        if let Err(e) = swept {
            tracing::warn!(error = %format!("{e:#}"), "day ceiling: old unbooked records were not deleted");
        }
    }
}
