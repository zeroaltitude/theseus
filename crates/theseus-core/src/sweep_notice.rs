//! A sweep says so before it stops for the day (the owner: "for the low dollar
//! budget sweeps (ontology, people, etc): lets raise to 5$ and it should
//! notify if it's going to stop").
//!
//! Five background sweeps each hold their own day budget, read back from
//! their own rows (the dream's guidance, under the consolidation cap; people,
//! ontology, the learn writer, the owner card), so their
//! arithmetic cannot be one function. What can be one is the notice: every
//! site that is about to refuse a call for want of its day's money first asks
//! [`TurnRunner::sweep_heads_up`] with its [`SweepId`], and that is the only
//! way a sweep's stop is told. It says so twice a local day at most: when the
//! day's spend, with the next call's worst case, reaches [`NEAR_PERCENT`] of
//! the cap ("going to stop"), and when the call that would pass the cap is
//! refused ("stopped"). One META mark per sweep holds the day and the stage
//! said, in the frame of the row and the owner's post.
//!
//! [`SWEEPS`] lists them, and `tests` walks the list and the source: a sweep
//! with no call site fails it.

use serde_json::json;
use theseus_judge::price::Micros;

use crate::fact::limits::SweepStopping;
use crate::turn::TurnRunner;

/// The share of its day's cap at which a sweep says it is going to stop.
pub const NEAR_PERCENT: u64 = 80;

/// A sweep whose day budget the owner raised and wants told of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SweepId {
    Consolidation,
    People,
    Ontology,
    LearnWriter,
    Card,
}

/// One sweep: its row in the owner's spending table, its words, its key.
#[derive(Debug, Clone, Copy)]
pub struct Sweep {
    pub id: SweepId,
    /// Its row in the spending table.
    pub row: &'static str,
    /// What the rows call it.
    pub name: &'static str,
    /// What it does, in the owner's words: "Theseus has stopped ... for today".
    pub does: &'static str,
    /// The config key that is its day's cap.
    pub key: &'static str,
}

/// Every sweep that has a day budget of its own.
pub const SWEEPS: [Sweep; 5] = [
    Sweep {
        id: SweepId::Consolidation,
        row: "D7",
        // What the owner sees: the dream's guidance is all that spends under
        // this cap since the nightly synthesis writer was retired; the id,
        // its META key and `[memory] synth_limit_usd_per_day` stay.
        name: "dream guidance",
        does: "tidying what it remembers",
        key: "[memory] synth_limit_usd_per_day",
    },
    Sweep {
        id: SweepId::People,
        row: "D8",
        name: "people",
        does: "reading conversations for people",
        key: "[people] sweep_usd_per_day",
    },
    Sweep {
        id: SweepId::Ontology,
        row: "D9",
        name: "ontology",
        does: "sorting conversations by topic",
        key: "[ontology] sweep_usd_per_day",
    },
    Sweep {
        id: SweepId::LearnWriter,
        row: "D10",
        name: "learn writer",
        does: "improving its judgments",
        key: "[judge.learn] writer_limit_usd_per_day",
    },
    Sweep {
        id: SweepId::Card,
        row: "D16",
        name: "card",
        does: "updating what it knows of you",
        key: "[card] day_usd",
    },
];

impl SweepId {
    pub fn sweep(self) -> &'static Sweep {
        SWEEPS
            .iter()
            .find(|s| s.id == self)
            .expect("every sweep is listed")
    }
}

/// How near its stop a sweep is: what a notice says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    /// Under the line: nothing to say.
    Quiet,
    /// Past the line: it is told, and goes on.
    Over,
    /// Reaching the near line under the stop: it is going to stop.
    Near,
    /// The next call would pass the stop (`crate::rule_notice::stops_at`): it has stopped.
    Stopped,
}

impl Stage {
    pub fn word(self) -> &'static str {
        match self {
            Stage::Quiet => "quiet",
            Stage::Over => "over",
            Stage::Near => "near",
            Stage::Stopped => "stopped",
        }
    }
}

/// The stage of a sweep with `spent` today under the line `cap`, which stops
/// it at `times` that, about to reserve `need`. A cap of 0 is the sweep off,
/// never a stop.
pub fn stage(cap: Micros, times: u64, spent: Micros, need: Micros) -> Stage {
    if cap == 0 {
        return Stage::Quiet;
    }
    let stop = crate::rule_notice::stops_at(cap, times);
    let after = spent.saturating_add(need);
    if after > stop {
        Stage::Stopped
    } else if after.saturating_mul(100) >= stop.saturating_mul(NEAR_PERCENT) && times > 0 {
        Stage::Near
    } else if after >= cap {
        Stage::Over
    } else {
        Stage::Quiet
    }
}

/// The META key of a sweep's mark: the day and the stage last said.
pub fn mark_key(id: SweepId) -> String {
    format!("sweep.notice.{}", id.sweep().row.to_lowercase())
}

/// The owner's words for a stage (issue 163): what stops, that it goes on tomorrow, the figures; the setting last.
pub fn words(s: &Sweep, stage: Stage, cap: Micros, spent: Micros, need: Micros) -> String {
    use crate::owner_note::{could_cost, detailed, money, note, Kind};
    let usd = |m: Micros| money(theseus_kernel::micros_to_usd(m));
    let title = match stage {
        Stage::Near => format!("Theseus is about to stop {} for today", s.does),
        _ => format!("Theseus has stopped {} for today", s.does),
    };
    // Its rule's own urgency: what he may have asked for himself is an alert (`Rule::background`).
    let its_rule = crate::rule_notice::RULES.iter().find(|r| r.id == s.row);
    let kind = match stage {
        Stage::Stopped if its_rule.is_some_and(|r| !r.rule.background()) => Kind::Alert,
        _ => Kind::Fyi,
    };
    let said = note(
        kind,
        &title,
        &format!(
            "{} of its {} a day is spent; the next step {}.",
            usd(spent),
            usd(cap),
            match stage {
                Stage::Near => format!("could cost up to {}", usd(need)),
                _ => could_cost(theseus_kernel::micros_to_usd(need)),
            }
        ),
        crate::rule_notice::TOMORROW,
    );
    detailed(
        &said,
        &[&format!("rule {}", s.row), &format!("`{}`", s.key)],
    )
}

#[derive(serde::Serialize, serde::Deserialize, Default)]
struct Mark {
    day: String,
    stage: u8,
    /// Whether he was told, or only the ledger, with no direct message bound.
    #[serde(default = "yes")]
    posted: bool,
    /// For `over`: the highest multiple of the line said.
    #[serde(default)]
    multiple: u64,
}

fn yes() -> bool {
    true
}

impl TurnRunner {
    /// A sweep is about to reserve `need` with `spent` of today's `cap` spent
    /// (all in micros): says so once if it is going to stop, and once if it
    /// has. Quiet, and no frame, otherwise; never fails the sweep.
    pub fn sweep_heads_up(&self, id: SweepId, cap: Micros, spent: Micros, need: Micros) -> Stage {
        let times = self.cfg.kernel.spend_limit_hard_multiple;
        let at = stage(cap, times, spent, need);
        if at == Stage::Quiet {
            return at;
        }
        let s = id.sweep();
        let today = crate::judge::spend::local_day(theseus_protocol::now_unix_ms());
        let key = mark_key(id);
        // One stop, one notice (issue 163): this one, whose mark outlives a restart, and not its rule's as well.
        let dm = self.place_rule.owner_dm_bound();
        let its_rule = (crate::rule_notice::RULES.iter())
            .find(|r| r.id == s.row)
            .filter(|_| at == Stage::Stopped);
        let the_rule_is_told = || {
            if let Some(r) = its_rule {
                self.outbox.rule_first(r.rule, &today);
            }
        };
        let told_by_its_rule = || its_rule.is_some_and(|r| self.outbox.rule_told(r.rule, &today));
        let said: Mark = self.store.get_meta(&key).ok().flatten().unwrap_or_default();
        let multiple = spent.saturating_add(need).checked_div(cap).unwrap_or(0);
        let further = at == Stage::Over && said.stage == at as u8 && multiple > said.multiple;
        if said.day == today && said.stage >= at as u8 && !further && (said.posted || !dm) {
            if said.posted {
                the_rule_is_told();
            }
            return at;
        }
        let stop = crate::rule_notice::stops_at(cap, times);
        let text = match at {
            Stage::Over => crate::rule_notice::over_text(
                &crate::rule_notice::Over {
                    what: &format!("Today's {}", s.does),
                    scope: &today,
                    key: s.key,
                    line: cap,
                    spent: spent.saturating_add(need),
                    stop,
                },
                multiple,
            ),
            _ => words(s, at, stop, spent, need),
        };
        let written = (|| -> anyhow::Result<()> {
            let mut frame = Vec::new();
            let post = match dm && !told_by_its_rule() {
                true => {
                    let body = json!({"kind": "notice", "text": text});
                    let (a, records) = self.outbox.stage_to_operator(None, body)?;
                    frame.extend(records);
                    Some(a)
                }
                false => None,
            };
            let f = SweepStopping {
                sweep: s.name,
                row: s.row,
                key: s.key,
                stage: at.word(),
                cap_micros: if at == Stage::Over { cap } else { stop },
                spent_micros: spent,
                needed_micros: need,
                posted: post.is_some(),
                text: &text,
            };
            frame.push(crate::fact::row(&f, None, None)?);
            frame.push(theseus_store::NewRecord::json(
                theseus_store::kinds::META,
                Some(&key),
                &Mark {
                    day: today.clone(),
                    stage: at as u8,
                    posted: dm,
                    multiple,
                },
            )?);
            self.store.append(&frame)?;
            // Only a notice that is written speaks for its rule: after a write that failed the rule's own still goes out.
            if let Some(a) = post {
                self.outbox.posted(&a);
                the_rule_is_told();
            }
            Ok(())
        })();
        if let Err(e) = written {
            tracing::warn!(sweep = s.name, error = %format!("{e:#}"), "a sweep's notice was not written");
        }
        at
    }
}

#[cfg(test)]
mod tests;
