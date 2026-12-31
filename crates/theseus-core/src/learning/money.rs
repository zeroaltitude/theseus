//! The learning writer's money of a day: `[judge.learn]
//! writer_limit_usd_per_day`, one account for the nightly loop and the owner's
//! runs, which may be out at once.
//!
//! One META record ([`DAY`]) is the account. Each of the day's calls is in it
//! under its proposal's id: at its worst case from before it is sent, and at
//! what it cost from when it came back, whatever becomes of the candidate. So
//! two runs cannot both have the same money, and a call whose process ended
//! while it was out (it may have been billed) stays at its worst case. A call is the
//! day's it began. The record is read, changed and written under [`ONE`],
//! which is never held across a call.
//!
//! The day ceiling's own record of the call (`day_unbooked.rs`) is apart from
//! this one: it goes when the proposal's row says the cost.
//!
//! The card's account (`card/money.rs`) is a part of its job's state and the
//! people's (`judge/people/money.rs`) is one session's at a time, so neither
//! could be this one.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use theseus_judge::price::{micros_to_usd, usd_to_micros, Micros};

use crate::judge::{lineage, spend};
use crate::rpc::Core;
use crate::sweep_notice::SweepId;

/// The account's META key.
pub const DAY: &str = "learn.writer.day";

/// Held while the account is read, changed and written.
static ONE: Mutex<()> = Mutex::new(());

fn one() -> MutexGuard<'static, ()> {
    ONE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What a local day's writer calls have spent, or may.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WriterDay {
    pub day: String,
    /// What the day's proposal rows of a build before this account spent.
    pub before: Micros,
    /// Each call by its proposal's id: its worst case while it is out, its cost after.
    pub calls: BTreeMap<String, Micros>,
}

impl WriterDay {
    fn used(&self) -> Micros {
        self.calls
            .values()
            .fold(self.before, |sum, m| sum.saturating_add(*m))
    }
}

/// A writer call's worst case, held on the writer's day and on the day ceiling.
pub(super) struct WriterHold {
    id: String,
    ceiling: crate::day_unbooked::Charge,
}

impl Core {
    /// `day`'s account. Its first use starts it with what the day's rows of an older build spent; a row whose call the
    /// account before it counted (one that began before midnight) is no part of that.
    fn writer_day(&self, day: &str) -> Result<WriterDay> {
        let last = self.store.get_meta::<WriterDay>(DAY)?.unwrap_or_default();
        // As the card's: a clock set back does not turn the account back.
        if last.day.as_str() >= day {
            return Ok(last);
        }
        let mut before: Micros = 0;
        for root in lineage::REWRITTEN {
            for (at, p) in self.proposals(root)? {
                if spend::local_day(at) == day && !last.calls.contains_key(&p.id) {
                    before = before.saturating_add(usd_to_micros(p.writer_usd));
                }
            }
        }
        Ok(WriterDay {
            day: day.to_string(),
            before,
            calls: BTreeMap::new(),
        })
    }

    /// Hold `need` for the call of proposal `id`, on the writer's day and then on the day ceiling: the hold, or the words
    /// that say why not. The owner hears of the line a granted call reaches, and of the stop a refused one would pass (D10).
    pub(super) fn writer_hold(&self, id: &str, need: Micros) -> Result<Result<WriterHold, String>> {
        let line = usd_to_micros(self.cfg.judge.learn.writer_limit_usd_per_day);
        let stop = self.runner.day_stop(line);
        let today = spend::local_day(theseus_protocol::now_unix_ms());
        let (fits, used) = {
            let _one = one();
            let mut at = self.writer_day(&today)?;
            let used = at.used();
            let fits = used.saturating_add(need) <= stop;
            if fits {
                at.calls.insert(id.to_string(), need);
                self.store.put_meta(DAY, &at)?;
            }
            (fits, used)
        };
        let heads_up = || {
            let id = SweepId::LearnWriter;
            self.runner.sweep_heads_up(id, line, used, need)
        };
        if !fits {
            heads_up();
            self.outbox.notify_rule(
                None,
                crate::rule_notice::Notice {
                    rule: crate::rule_notice::Rule::D10,
                    limit_usd: micros_to_usd(stop),
                    spent_usd: micros_to_usd(used),
                    or_held: true,
                    next_usd: micros_to_usd(need),
                    scope: &today,
                    ..crate::rule_notice::Notice::default()
                },
            );
            return Ok(Err(format!(
                "the writer would reserve {} with {} spent or set aside today, past where [judge.learn] \
                 writer_limit_usd_per_day stops ({}); nothing was sent",
                crate::narrative::dollars(need),
                crate::narrative::dollars(used),
                crate::narrative::dollars(stop)
            )));
        }
        match self.runner.day_charge(id, need, "learning writer") {
            Ok(ceiling) => {
                heads_up();
                let id = id.to_string();
                Ok(Ok(WriterHold { id, ceiling }))
            }
            Err(why) => {
                self.writer_cost(id, 0);
                Ok(Err(why))
            }
        }
    }

    /// The held call came back and cost `cost`.
    pub(super) fn writer_settle(&self, hold: WriterHold, cost: Micros) {
        self.writer_cost(&hold.id, cost);
        self.runner.day_settle(hold.ceiling, cost);
    }

    /// The call of proposal `id` cost `cost`. Another day's account has no such call: it was counted on the day it began. A
    /// write that fails leaves its worst case, which counts.
    fn writer_cost(&self, id: &str, cost: Micros) {
        let written = (|| -> Result<()> {
            let _one = one();
            let mut at = self.store.get_meta::<WriterDay>(DAY)?.unwrap_or_default();
            if let Some(m) = at.calls.get_mut(id) {
                *m = cost;
                self.store.put_meta(DAY, &at)?;
            }
            Ok(())
        })();
        if let Err(e) = written {
            tracing::warn!(error = %format!("{e:#}"), "learning: the writer's cost was not written; its worst case counts");
        }
    }
}
