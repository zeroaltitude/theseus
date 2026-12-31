//! The card's day account: `[card] day_usd`, one line for the observer's calls
//! (`observe.rs`) and the proposals' (`run.rs`).
//!
//! The account is in the job's state (`state::State`), and every change of that
//! record is made under the one card lock: read again there, changed, and
//! written before the lock is let go ([`Core::card_state`]). A call holds its
//! worst case on the account before it is made ([`Core::card_hold`]), so two
//! that are out together cannot both have the same money, and each is settled
//! at what it cost, a failed one at its worst case.

use anyhow::Result;
use theseus_kernel::{micros_to_usd, usd_to_micros, Micros};
use theseus_store::NewRecord;

use super::state::State;
use crate::judge::spend;
use crate::rpc::Core;
use crate::sweep_notice::SweepId;
use crate::turn::TurnRunner;

/// A call's worst case, held on the card's day and on the day ceiling.
pub(super) struct CardHold {
    /// The day it is held on, and booked on.
    day: String,
    id: String,
    ceiling: crate::day_unbooked::Charge,
}

/// What a held call cost, still to be booked on the card's day.
pub(super) struct Cost {
    day: String,
    id: String,
    pub(super) micros: Micros,
}

impl CardHold {
    /// The call is over, and cost `micros`: settled on the day ceiling, and to
    /// be booked with [`Cost::book`] in the frame that says what came of it.
    pub(super) fn cost(self, runner: &TurnRunner, micros: Micros) -> Cost {
        runner.day_settle(self.ceiling, micros);
        Cost {
            day: self.day,
            id: self.id,
            micros,
        }
    }
}

impl Cost {
    pub(super) fn book(&self, st: &mut State) {
        st.settle(&self.day, &self.id, micros_to_usd(self.micros));
    }

    /// `frame`, which holds the row that says the cost: the day counts it from
    /// there. A failed observation has none, and stays in the day's own record.
    pub(super) fn rowed(
        &self,
        runner: &TurnRunner,
        frame: Vec<NewRecord>,
    ) -> Result<Vec<NewRecord>> {
        runner.day_frame(&self.id, frame)
    }
}

impl Core {
    /// Change the job's state as it is now, and write it with the records
    /// `change` gives; nothing is written when it gives `None`.
    pub(super) async fn card_state<T>(
        &self,
        change: impl FnOnce(&mut State) -> Result<(Option<Vec<NewRecord>>, T)>,
    ) -> Result<T> {
        self.card_frame(|_| {
            let mut st = State::read(&self.store)?;
            let (frame, out) = change(&mut st)?;
            let frame = match frame {
                Some(mut f) => {
                    f.push(st.record()?);
                    f
                }
                None => Vec::new(),
            };
            Ok((frame, out))
        })
        .await
    }

    /// Hold a call's worst case, `need`, on the card's day and then on the day
    /// ceiling: the hold, or the words that say why not. The owner hears of
    /// the line a granted call reaches, and of the stop a refused one would
    /// pass (D16).
    pub(super) async fn card_hold(&self, need: Micros) -> Result<Result<CardHold, String>> {
        let line = usd_to_micros(self.cfg.card.day_usd);
        let stop = self.runner.day_stop(line);
        let today = spend::local_day(theseus_protocol::now_unix_ms());
        let id = crate::new_id("crh");
        let (fits, used) = self
            .card_state(|st| {
                let used = usd_to_micros(st.used_on(&today));
                if used.saturating_add(need) > stop {
                    return Ok((None, (false, used)));
                }
                st.hold(&today, &id, micros_to_usd(need));
                Ok((Some(Vec::new()), (true, used)))
            })
            .await?;
        if !fits {
            return Ok(Err(self.card_stopped(line, used, need, &today)));
        }
        match self.runner.day_charge(&id, need, "card") {
            Ok(ceiling) => {
                self.runner.sweep_heads_up(SweepId::Card, line, used, need);
                Ok(Ok(CardHold {
                    day: today,
                    id,
                    ceiling,
                }))
            }
            Err(why) => {
                self.card_state(|st| {
                    st.settle(&today, &id, 0.0);
                    Ok((Some(Vec::new()), ()))
                })
                .await?;
                Ok(Err(format!("budget: {why}")))
            }
        }
    }

    /// The day's stop has no room for `need` beside what is `used`: the owner
    /// is told once a day, and the words say it.
    fn card_stopped(&self, line: Micros, used: Micros, need: Micros, today: &str) -> String {
        let stop = self.runner.day_stop(line);
        self.runner.sweep_heads_up(SweepId::Card, line, used, need);
        self.outbox.notify_rule(
            None,
            crate::rule_notice::Notice {
                rule: crate::rule_notice::Rule::D16,
                limit_usd: micros_to_usd(stop),
                spent_usd: micros_to_usd(used),
                or_held: true,
                next_usd: micros_to_usd(need),
                scope: today,
                ..crate::rule_notice::Notice::default()
            },
        );
        format!(
            "budget: ${:.2} is left before [card] day_usd stops at ${:.2}, under a call's worst case (${:.2})",
            micros_to_usd(stop.saturating_sub(used)),
            micros_to_usd(stop),
            micros_to_usd(need)
        )
    }
}
