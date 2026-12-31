//! A task's limits that notify (theseus-usei): the spend limit and the loop
//! cap reached, each a notice to the session's place, its row, and its
//! narrative line, and the work going on. The row and the post ride in the
//! turn's next frame.

use serde_json::{json, Value};
use theseus_kernel::{micros_to_usd, Micros};
use theseus_protocol::LedgerKind;
use theseus_protocol::NarrativePart::Session;

use super::{Fact, Say};

/// `budget.reached`: the session's spend reached its limit, or a multiple
/// of it (`multiple`: 1 at the limit, 2 at twice it, …), under a limit that
/// notifies; the call went on.
pub struct SpendReached<'a> {
    /// The spend the limit counts: a conversation's in its window (issue 75).
    pub spent: Micros,
    pub limit: Micros,
    pub multiple: u64,
    /// The limit's window in hours; 0 counts the whole spend.
    pub window_hours: u64,
    /// The session's lifetime cost, which no reset lowers.
    pub lifetime_usd: f64,
    /// Whether the notice was posted to a place (a session with none is
    /// heard in its clients and the cockpit alone).
    pub posted: bool,
    /// The notice's words.
    pub text: &'a str,
}

impl Fact for SpendReached<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::BudgetReached);

    fn row(&self) -> Value {
        json!({"mode": "notify", "spent_usd": micros_to_usd(self.spent),
               "limit_usd": micros_to_usd(self.limit), "multiple": self.multiple,
               "next_usd": micros_to_usd(self.limit.saturating_mul(self.multiple + 1)),
               "window_hours": self.window_hours,
               "lifetime_usd": self.lifetime_usd, "posted": self.posted})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(Session, self.text.to_string());
    }
}

/// `loop.cap_reached`: the turn reached its profile's `max_loops`, or a
/// multiple of it, under a cap that notifies; the turn went on.
pub struct LoopsReached<'a> {
    pub loops: u32,
    pub max_loops: u32,
    pub multiple: u32,
    pub posted: bool,
    pub text: &'a str,
}

impl Fact for LoopsReached<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::LoopCapReached);

    fn row(&self) -> Value {
        json!({"mode": "notify", "loops": self.loops, "max_loops": self.max_loops,
               "multiple": self.multiple, "posted": self.posted})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(Session, self.text.to_string());
    }
}

/// `spend.ceiling` (theseus-kp20): the daemon's day ceiling refused its first
/// model call of the local day. Written once a day, with the owner's post
/// when a DM with the owner is bound; the start reads today's back, so a
/// restart on a day already stopped posts nothing again.
pub struct DayCeilingReached<'a> {
    pub reached: &'a theseus_kernel::Reached,
    /// What was not made: `turn`, `task`, `judge`, `consolidation`, …
    pub what: &'a str,
    pub posted: bool,
    pub text: &'a str,
}

impl Fact for DayCeilingReached<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::SpendCeiling);

    fn row(&self) -> Value {
        let r = self.reached;
        json!({"day": r.day, "limit_usd": micros_to_usd(r.limit),
               "spent_usd": micros_to_usd(r.spent), "held_usd": micros_to_usd(r.held),
               "needed_usd": micros_to_usd(r.needed), "turns_at_ms": r.turns_at_ms,
               "turns_at": r.turns_at, "what": self.what, "posted": self.posted})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(Session, self.text.to_string());
    }
}

/// `spend.day_warning` (theseus-9e02): the daemon's day ceiling, under notify,
/// was reached (`level` 1), or a `daily_notice_step_usd` step past it (2, 3,
/// ...). Written once a level a day with the owner's post when a DM with the
/// owner is bound; the start reads today's levels back, so a restart warns
/// of nothing twice. No call was refused.
pub struct DayCeilingWarned<'a> {
    pub warning: &'a theseus_kernel::Warning,
    pub posted: bool,
    pub text: &'a str,
}

impl Fact for DayCeilingWarned<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::SpendDayWarning);

    fn row(&self) -> Value {
        let w = self.warning;
        json!({"day": w.day, "level": w.level, "ceiling_usd": micros_to_usd(w.limit),
               "step_usd": micros_to_usd(w.step), "spent_usd": micros_to_usd(w.spent),
               "runaway_usd": micros_to_usd(w.runaway), "turns_at": w.turns_at,
               "posted": self.posted})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(Session, self.text.to_string());
    }
}

/// `sweep.stopping`: a background sweep (one of the five with a day budget
/// of its own) reached its line or a multiple of it and goes on (`stage`
/// "over"), is going to stop for the day ("near") or has stopped ("stopped").
/// Written once a multiple, and once a warning, a day a sweep, with the
/// owner's post when a DM with the owner is bound.
pub struct SweepStopping<'a> {
    pub sweep: &'a str,
    pub row: &'a str,
    pub key: &'a str,
    pub stage: &'a str,
    pub cap_micros: u64,
    pub spent_micros: u64,
    pub needed_micros: u64,
    pub posted: bool,
    pub text: &'a str,
}

impl Fact for SweepStopping<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::SweepStopping);

    fn row(&self) -> Value {
        json!({"sweep": self.sweep, "row": self.row, "key": self.key, "stage": self.stage,
               "cap_micros": self.cap_micros, "spent_micros": self.spent_micros,
               "needed_micros": self.needed_micros, "posted": self.posted})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(Session, self.text.to_string());
    }
}
