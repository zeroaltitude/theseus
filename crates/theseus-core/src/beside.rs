//! What was paid beside the turns (342): judging, memory and the rest of Upkeep, and speech.
//!
//! Jev alone writes about 2,000 rows a day, so a page never sums them: they are kept in one META record, by six hours and by
//! whose they are, with the position read so far. The day-total thread reads on every minute and writes it each [`PAGE`]
//! rows, so a start reads at most a page again; while the past is read for the first time, each [`PAST`] pages. A window
//! takes its whole steps from here, and its two ends from the rows.
//!
//! Not here, since no row says what they cost: the conversations' summaries and the nightly guidance (today's sum alone is
//! kept), and a replay of a past turn and a self-exam's review (`day_unbooked.rs`).

use std::collections::BTreeMap;
use std::sync::Mutex;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use theseus_kernel::usd_to_micros;
use theseus_protocol::Usage;
use theseus_store::pages::ledger_kind;
use theseus_store::{kinds, Page};

use crate::ledger::LedgerRow;
use crate::store::Store;

/// The record's key; a new one when [`of`] changes what a row counts, and the past is read again.
const KEY: &str = "spend.beside.1";
pub(crate) const STEP: u64 = 6 * 3_600_000;
/// Rows read at a time, and the most a start reads again.
const PAGE: usize = 512;
/// Pages between two writes of the record while there are more to read.
const PAST: usize = 20;

/// The kinds: what the day's own spend counts beside a turn's calls, and Jev's.
fn kinds() -> impl Iterator<Item = &'static str> {
    let days = crate::day_ceiling::counted_kinds();
    days.filter(|k| !k.starts_with("action.") && !k.starts_with("completion."))
        .chain(["judge.call"])
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Cost {
    pub micros: u64,
    pub calls: u64,
    pub usage: Usage,
}

/// By `whose|model`, where speech's whose is its session.
pub(crate) type Costs = BTreeMap<String, Cost>;

fn add(to: &mut Costs, whose: String, c: &Cost) {
    let its = to.entry(whose).or_default();
    its.micros += c.micros;
    its.calls += c.calls;
    crate::turn::add_usage(&mut its.usage, &c.usage);
}

/// What a row paid beside the turns.
fn of(row: &LedgerRow) -> Option<(String, Cost)> {
    let x = &row.data;
    let micros = match row.kind.as_str() {
        // A learning run's own calls are in the run's row.
        "judge.call" if matches!(x["budget"].as_str(), Some("replay" | "backfill")) => 0,
        "judge.call" => x["cost_micros"].as_u64().unwrap_or(0),
        "judge.proposal" => usd_to_micros(x["writer_usd"].as_f64().unwrap_or(0.0)),
        _ => usd_to_micros(x["cost_usd"].as_f64().unwrap_or(0.0)),
    };
    let whose = match (row.kind.split('.').next()?, &row.session_id) {
        ("speech", Some(session)) => session,
        ("judge", _) => "judging",
        ("synthesis" | "people" | "card" | "onto" | "todo", _) => "memory",
        _ => "other",
    };
    let model = x["model"].as_str().unwrap_or("model not recorded");
    let usage = serde_json::from_value(x["usage"].clone()).unwrap_or_default();
    let cost = Cost {
        micros,
        calls: 1,
        usage,
    };
    (micros > 0).then(|| (format!("{whose}|{model}"), cost))
}

#[derive(Default, Serialize, Deserialize)]
struct Kept {
    through: u64,
    steps: BTreeMap<u64, Costs>,
    /// Rows read since it was written.
    #[serde(skip)]
    unkept: usize,
}

#[derive(Default)]
pub(crate) struct Beside {
    kept: Mutex<Option<Kept>>,
    total: Mutex<Option<u64>>,
}

impl Beside {
    /// All of it in dollars, from memory: none until the past is read.
    pub(crate) fn total_usd(&self) -> Option<f64> {
        self.total.lock().unwrap().map(|m| m as f64 / 1e6)
    }

    /// Reads the next page: whether it was the last. None while the ledger's index is rebuilt.
    pub(crate) fn read_on(&self, store: &Store) -> Result<Option<bool>> {
        let mut kept = self.kept.lock().unwrap();
        let k = kept.get_or_insert_with(|| {
            let was = store.get_meta::<Kept>(KEY).ok().flatten();
            // One ahead of the log is from before the store was put back to an older copy.
            was.filter(|k| k.through <= store.last_position())
                .unwrap_or_default()
        });
        let Some((rows, last, more)) = page(store, k.through, None)? else {
            return Ok(None);
        };
        for (at, (whose, cost)) in rows.iter().filter_map(|r| Some((r.at_unix_ms, of(r)?))) {
            add(k.steps.entry(at / STEP).or_default(), whose, &cost);
        }
        k.through = last.unwrap_or(k.through);
        k.unkept += rows.len();
        if k.unkept >= if more { PAST * PAGE } else { PAGE } {
            store.put_meta(KEY, k)?;
            k.unkept = 0;
        }
        if !more {
            let all = k.steps.values().flat_map(BTreeMap::values);
            *self.total.lock().unwrap() = Some(all.map(|c| c.micros).sum());
        }
        Ok(Some(!more))
    }

    /// What was paid from `since` to `until`, both included: none while the past is still being read.
    pub(crate) fn window(&self, store: &Store, since: u64, until: u64) -> Result<Option<Costs>> {
        if self.read_on(store)? != Some(true) {
            return Ok(None);
        }
        let mut out = Costs::new();
        let whole = |s: u64| s * STEP >= since && (s + 1) * STEP - 1 <= until;
        for (_, costs) in (self.kept.lock().unwrap().iter())
            .flat_map(|k| &k.steps)
            .filter(|(s, _)| whole(**s))
        {
            costs.iter().for_each(|(w, c)| add(&mut out, w.clone(), c));
        }
        let mut ends = vec![since / STEP, until / STEP];
        ends.dedup();
        for step in ends.into_iter().filter(|s| !whole(*s)) {
            let (a, b) = (since.max(step * STEP), until.min(step * STEP + STEP - 1));
            let mut after = Some(0);
            while let Some(from) = after {
                let Some((rows, last, more)) = page(store, from, Some((a, b)))? else {
                    return Ok(None);
                };
                let inside = rows.iter().filter(|r| (a..=b).contains(&r.at_unix_ms));
                inside
                    .filter_map(of)
                    .for_each(|(w, c)| add(&mut out, w, &c));
                after = last.filter(|_| more);
            }
        }
        Ok(Some(out))
    }
}

type Rows = (Vec<LedgerRow>, Option<u64>, bool);

/// The rows after `after`, the oldest first: with `within`, those written about then.
fn page(store: &Store, after: u64, within: Option<(u64, u64)>) -> Result<Option<Rows>> {
    const SLACK: u64 = 60_000;
    let got = store.ledger_page(&Page {
        kind: kinds::LEDGER,
        tags: kinds().map(ledger_kind).collect(),
        after: Some(after),
        before: None,
        since_ms: within.map(|w| w.0.saturating_sub(SLACK)),
        until_ms: within.map(|w| w.1 + SLACK),
        limit: PAGE,
    })?;
    Ok(got.map(|g| {
        let rows = g.records.iter().filter_map(|r| r.decode().ok());
        (rows.collect(), g.last, g.more)
    }))
}
