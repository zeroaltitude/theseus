//! The people money of a day: `[people] sweep_usd_per_day`, one line for the
//! nightly sweep (`sweep.rs`) and the nightly sync's people step (`sync.rs`).
//!
//! One META record ([`DAY`]) is the account, and one session at a time spends
//! on it: [`Core::people_money`] waits for the other job's session, then reads
//! what the day has spent. The session's worst case is written as held before
//! its first call and replaced by what it cost after its last. A hold that is
//! found (its process ended, or its settlement was not written) was perhaps
//! paid, so it counts as spent.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use theseus_judge::price::Micros;
use theseus_kernel::usd_to_micros;

use super::run::meta;
use super::sweep::{SweepMark, LAST_RUN};
use crate::judge::spend;
use crate::rpc::Core;

/// The account's META key.
pub const DAY: &str = "people.money.day";
/// The sync step's own spend, as builds before the one account wrote it.
const OLD_SYNC_DAY: &str = "people.sync.day";

/// What a local day has spent, and holds for the session that is being read.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MoneyDay {
    pub day: String,
    pub spent: Micros,
    #[serde(default)]
    pub held: Micros,
}

impl MoneyDay {
    pub fn used(&self) -> Micros {
        self.spent.saturating_add(self.held)
    }
}

/// The account while one session spends on it: no other does until it is dropped.
pub(super) struct Money<'a> {
    core: &'a Core,
    _alone: tokio::sync::MutexGuard<'a, ()>,
    at: MoneyDay,
}

impl Core {
    /// What the sweep and the sync's step have spent on `day`, a session being read included.
    pub(crate) fn people_day(&self, day: &str) -> Result<MoneyDay> {
        if let Some(d) = self.store.get_meta::<MoneyDay>(DAY)? {
            if d.day == day {
                return Ok(d);
            }
        }
        // The day an older build began: each job's own record.
        let swept: Option<SweepMark> = self.store.get_meta(LAST_RUN)?;
        let synced: Option<serde_json::Value> = self.store.get_meta(OLD_SYNC_DAY)?;
        let swept = swept.filter(|m| m.day == day).map_or(0.0, |m| m.spent_usd);
        let synced = synced
            .filter(|d| d["day"] == day)
            .and_then(|d| d["spent_usd"].as_f64())
            .unwrap_or(0.0);
        Ok(MoneyDay {
            day: day.to_string(),
            spent: usd_to_micros(swept).saturating_add(usd_to_micros(synced)),
            held: 0,
        })
    }

    /// Today's account, for one session: waits for the other job's.
    pub(super) async fn people_money(&self) -> Result<Money<'_>> {
        let alone = self.runner.judge.people.money.lock().await;
        let today = spend::local_day(theseus_protocol::now_unix_ms());
        let mut at = theseus_store::blocking(|| self.people_day(&today))?;
        at.spent = at.used();
        at.held = 0;
        Ok(Money {
            core: self,
            _alone: alone,
            at,
        })
    }
}

impl Money<'_> {
    pub(super) fn spent(&self) -> Micros {
        self.at.spent
    }

    /// Hold a session's worst case, before anything of it is paid.
    pub(super) async fn hold(&mut self, worst: Micros) -> Result<()> {
        self.at.held = worst;
        self.write().await
    }

    /// The session cost `spent`. A write that fails leaves the hold in the store, which counts.
    pub(super) async fn settle(&mut self, spent: Micros) {
        self.at.spent = self.at.spent.saturating_add(spent);
        self.at.held = 0;
        if let Err(e) = self.write().await {
            tracing::warn!(error = %format!("{e:#}"), "people: a session's cost was not written; its worst case counts");
        }
    }

    async fn write(&self) -> Result<()> {
        self.core.people_write(&[meta(DAY, &self.at)?]).await
    }
}
