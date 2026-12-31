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
//! A run that no counted row speaks for (a replay of a past turn, a self-exam's
//! review) keeps its record: that is where the day finds it.
//!
//! The record holds each call on its day, as the live counter does: at its
//! worst case on the day it was sent, at its cost on the day it came back. So a
//! run over midnight leaves the new day only what it paid on it, and its row,
//! which says the whole cost, says that part apart (`day_micros`). A record of
//! this process is in the live counter already, so the start's read takes
//! those written before it alone (`from`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use theseus_kernel::Micros;
use theseus_store::{kinds, NewRecord, Store as _};

use crate::ledger::LedgerRow;
use crate::store::Store;
use crate::turn::TurnRunner;

/// The META key's start; the run's id ends it.
pub const PREFIX: &str = "day_ceiling.unbooked.";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Unbooked {
    /// The log's last position when it was written.
    from: u64,
    /// What each local day has of it.
    days: BTreeMap<String, Micros>,
}

fn key(run: &str) -> String {
    format!("{PREFIX}{run}")
}

/// A call's worst case, held on the live day and kept in its run's record. It
/// is settled with [`TurnRunner::day_settle`]; dropped (a call cut short, which
/// may have been billed), the live day and the record both count it whole.
#[must_use = "a charge is settled with TurnRunner::day_settle"]
pub(crate) struct Charge {
    run: String,
    /// The day it was sent on.
    day: String,
    need: Micros,
    hold: Option<theseus_kernel::Hold>,
}

impl Drop for Charge {
    fn drop(&mut self) {
        if let Some(h) = self.hold.take() {
            h.settle(self.need);
        }
    }
}

/// What earlier processes left of `day`, which began at `since_ms`: the
/// records written before the log's position `through` (`None`: all of them).
pub(crate) fn left(
    store: &Store,
    day: &str,
    since_ms: u64,
    through: Option<u64>,
) -> anyhow::Result<Micros> {
    use anyhow::Context as _;
    let mut sum: Micros = 0;
    for r in store.inner().latest_with_prefix(kinds::META, PREFIX)? {
        if crate::day_ceiling::written_before(r.at_unix_ms, since_ms) {
            continue;
        }
        let u: Unbooked = r
            .decode()
            .context("today's unbooked model spending cannot be read")?;
        if through.is_none_or(|t| u.from < t) {
            sum = sum.saturating_add(u.days.get(day).copied().unwrap_or(0));
        }
    }
    Ok(sum)
}

impl TurnRunner {
    /// Hold `need` on the day for a call of `run`, a `what`, and keep it in the
    /// run's record before the call is sent; or the words that say why not.
    pub(crate) fn day_charge(&self, run: &str, need: Micros, what: &str) -> Result<Charge, String> {
        let hold = self.day_hold(need, what)?;
        let day = self.day_now();
        self.unbooked(run, |days| {
            let m = days.entry(day.clone()).or_default();
            *m = m.saturating_add(need);
        })
        .map_err(|e| format!("what it may cost was not written, so it was not sent: {e:#}"))?;
        Ok(Charge {
            run: run.to_string(),
            day,
            need,
            hold: Some(hold),
        })
    }

    /// The charged call is over, and cost `cost`. A write that fails leaves its
    /// worst case in the record, which counts.
    pub(crate) fn day_settle(&self, mut charge: Charge, cost: Micros) {
        if let Some(h) = charge.hold.take() {
            h.settle(cost);
        }
        let today = self.day_now();
        let settled = self.unbooked(&charge.run, |days| {
            if let Some(m) = days.get_mut(&charge.day) {
                *m = m.saturating_sub(charge.need);
            }
            let m = days.entry(today).or_default();
            *m = m.saturating_add(cost);
        });
        if let Err(e) = settled {
            tracing::warn!(run = %charge.run, error = %format!("{e:#}"), "day ceiling: a call's cost was not written; its worst case counts");
        }
    }

    /// Write `frame`, which holds the row that says what `run` spent.
    pub(crate) fn day_booked(&self, run: &str, frame: Vec<NewRecord>) -> anyhow::Result<()> {
        self.store.append(&self.day_frame(run, frame)?)?;
        Ok(())
    }

    /// `frame`, which holds the row that says what `run` spent, with the end of
    /// its record, so the two never both count. The row is told what of the
    /// cost is its own day's. A frame with no such row leaves the record.
    pub(crate) fn day_frame(
        &self,
        run: &str,
        mut frame: Vec<NewRecord>,
    ) -> anyhow::Result<Vec<NewRecord>> {
        let key = key(run);
        let Some(u) = self.store.get_meta::<Unbooked>(&key)? else {
            return Ok(frame);
        };
        for r in frame.iter_mut().filter(|r| r.kind == kinds::LEDGER) {
            let mut row: LedgerRow = serde_json::from_slice(&r.payload)?;
            if crate::day_ceiling::SPEND_KINDS.contains(&row.kind.as_str()) {
                let (day, ..) = self.kernel.day_ceiling().day_of(row.at_unix_ms);
                row.data["day_micros"] = u.days.get(&day).copied().unwrap_or(0).into();
                r.payload = serde_json::to_vec(&row)?;
                frame.push(NewRecord::delete_meta(&key));
                break;
            }
        }
        Ok(frame)
    }

    /// The local day, as the live counter has it.
    fn day_now(&self) -> String {
        let c = self.kernel.day_ceiling();
        c.day_of(c.now()).0
    }

    /// Change `run`'s record. A run makes one call at a time, so nothing else does.
    fn unbooked(
        &self,
        run: &str,
        change: impl FnOnce(&mut BTreeMap<String, Micros>),
    ) -> anyhow::Result<()> {
        let key = key(run);
        theseus_store::blocking(|| {
            let mut u = self.store.get_meta::<Unbooked>(&key)?.unwrap_or_default();
            change(&mut u.days);
            u.from = self.store.last_position();
            self.store.put_meta(&key, &u)
        })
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
