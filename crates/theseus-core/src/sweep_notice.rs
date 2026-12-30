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
//! way a sweep's stop is told; and so does every site that has made one, since
//! the line itself only tells. In a local day it says once that the line is
//! reached and once each further multiple of it, once when the day's spend
//! reaches [`NEAR_PERCENT`] of the stop (`[kernel] spend_limit_hard_multiple`
//! times the line: "going to stop"), and once when a call that would pass the
//! stop is refused ("stopped"). One META mark per sweep holds the day, the
//! highest multiple said and the warning said, each apart from the other, in
//! the frame of the row and the owner's post.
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

/// The owner's words for a sweep near its stop, or at it (issue 163): what stops, that it goes on tomorrow, the figures; the
/// setting last. `more` is said after the figures.
pub fn words(
    s: &Sweep,
    stage: Stage,
    stop: Micros,
    spent: Micros,
    need: Micros,
    more: &str,
) -> String {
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
    let next = match (stage, need) {
        (_, 0) => String::new(),
        (Stage::Near, n) => format!("; the next step could cost up to {}", usd(n)),
        (_, n) => format!(
            "; the next step {}",
            could_cost(theseus_kernel::micros_to_usd(n))
        ),
    };
    let said = note(
        kind,
        &title,
        &format!(
            "{} of the {} a day where it stops is spent or set aside{next}.{more}",
            usd(spent),
            usd(stop)
        ),
        crate::rule_notice::TOMORROW,
    );
    detailed(
        &said,
        &[&format!("rule {}", s.row), &format!("`{}`", s.key)],
    )
}

/// What the owner was told of a sweep, a META record.
#[derive(serde::Serialize, serde::Deserialize, Default)]
struct Mark {
    day: String,
    /// The warning of the stop last said: [`NEAR`] or [`STOPPED`], and 0 none. The numbers are stored: a build before the
    /// multiples wrote the same two, of a stop that was the line itself.
    stage: u8,
    /// Whether he was told, or only the ledger, with no direct message bound.
    #[serde(default = "yes")]
    posted: bool,
    /// The highest multiple of the line said, whatever `stage` is.
    #[serde(default)]
    multiple: u64,
    /// The line `multiple` counts, and the stop `stage` is of; 0 in an older build's mark.
    #[serde(default)]
    line: Micros,
    #[serde(default)]
    stop: Micros,
}

const NEAR: u8 = 1;
const STOPPED: u8 = 2;

fn yes() -> bool {
    true
}

impl Mark {
    /// What of the mark still holds today, for this line and this stop.
    fn now(self, today: &str, dm: bool, line: Micros, stop: Micros) -> Self {
        // One that only the ledger heard is told once there is where to tell it.
        if self.day != today || (dm && !self.posted) {
            return Self::default();
        }
        let or_line = |m: Micros| if m == 0 { line } else { m };
        Self {
            stage: match or_line(self.stop) == stop {
                true => self.stage,
                false => 0,
            },
            multiple: match or_line(self.line) == line {
                true => self.multiple,
                false => 0,
            },
            ..self
        }
    }

    /// What is to be said of a sweep at `at`, `multiple` times its line: none when he has heard it.
    fn due(&self, at: Stage, multiple: u64) -> Option<Stage> {
        let further = multiple > self.multiple;
        match at {
            // Smaller steps go on after one that was refused, and what they pass is told.
            Stage::Stopped => (self.stage < STOPPED).then_some(at),
            Stage::Near if self.stage < NEAR => Some(at),
            Stage::Near | Stage::Over => further.then_some(Stage::Over),
            Stage::Quiet => None,
        }
    }
}

impl TurnRunner {
    /// A sweep is about to reserve `need` with `spent` of today's `cap` spent
    /// or set aside (all in micros), or, with `need` 0, has just paid: says so
    /// once at the line and at each multiple of it, once if it is going to
    /// stop, and once if it has. Quiet, and no frame, otherwise; never fails
    /// the sweep.
    pub fn sweep_heads_up(&self, id: SweepId, cap: Micros, spent: Micros, need: Micros) -> Stage {
        let times = self.cfg.kernel.spend_limit_hard_multiple;
        let at = stage(cap, times, spent, need);
        if at != Stage::Quiet {
            theseus_store::blocking(|| {
                // One caller at a time reads the mark, decides, and writes it.
                let _one = self.outbox.lines_told();
                self.sweep_tell(id, at, (cap, times), (spent, need));
            });
        }
        at
    }

    /// Says a sweep is `at` its stage, if that is still to be said. Under `Outbox::lines_told`.
    fn sweep_tell(
        &self,
        id: SweepId,
        at: Stage,
        (cap, times): (Micros, u64),
        (spent, need): (Micros, Micros),
    ) {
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
        let stop = crate::rule_notice::stops_at(cap, times);
        let held: Mark = self.store.get_meta(&key).ok().flatten().unwrap_or_default();
        let said = held.now(&today, dm, cap, stop);
        // A refused step was not spent: it moves no multiple.
        let after = spent.saturating_add(need);
        let multiple = match at {
            Stage::Stopped => said.multiple,
            _ => (after / cap).max(said.multiple),
        };
        let Some(tell) = said.due(at, multiple) else {
            if said.posted {
                the_rule_is_told();
            }
            return;
        };
        let of = (said.multiple, multiple);
        let text = text(s, tell, (cap, stop), (spent, need), of);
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
                stage: tell.word(),
                cap_micros: if tell == Stage::Over { cap } else { stop },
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
                    stage: match tell {
                        Stage::Stopped => STOPPED,
                        Stage::Near => NEAR,
                        _ => said.stage,
                    },
                    posted: dm,
                    multiple,
                    line: cap,
                    stop,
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
    }
}

/// The notice at `stage`: the line's own at a multiple, `was` the highest told before it, and else the stop's.
fn text(
    s: &Sweep,
    stage: Stage,
    (line, stop): (Micros, Micros),
    (spent, need): (Micros, Micros),
    (was, multiple): (u64, u64),
) -> String {
    let more = beside(line, was, multiple);
    if stage != Stage::Over {
        return words(s, stage, stop, spent, need, &more);
    }
    let over = crate::rule_notice::Over {
        what: &format!("Today's {}", s.does),
        scope: "",
        key: s.key,
        line,
        spent: spent.saturating_add(need),
        stop,
    };
    crate::rule_notice::over_text(&over, was, multiple)
}

/// The multiple of its line that a warning of the stop is told with, when it is a new one: one notice says both.
fn beside(line: Micros, was: u64, multiple: u64) -> String {
    let usd = crate::owner_note::money(theseus_kernel::micros_to_usd(line));
    let span = crate::rule_notice::span(was, multiple);
    match multiple {
        m if m <= was => String::new(),
        1 => format!(" That is its {usd} line."),
        n => format!(" That is {n} times its {usd} line.{span}"),
    }
}

#[cfg(test)]
mod tests;
