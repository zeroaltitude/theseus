//! DEFCON's reset to normal: `defcon.ack` called with `reset: true`. The model raises the card in the owner's own
//! private conversation; his press of Approve, judged as the acknowledgement's is (`rpc/defcon.rs`,
//! `ack_tool::refusal`), acknowledges every open hard signal the card named and closes every open soft one that
//! comes from what the tender had read when it was made.
//! `theseus defcon ack` and the alert card's button still touch hard signals alone; `theseus defcon ack --reset` is this
//! reset from the owner's own terminal ([`press_now`]).
//!
//! - **The card** ([`card_text`]): the level before and after, each hard signal on its own line, and the soft ones by
//!   kind with their count and the times of the oldest and the newest. Never cut (a `post` preview).
//! - **Frozen when it is made** ([`ResetCard`]), as the acknowledgement's is: the hard ids, and for the soft ones the
//!   newest ledger position the tender had read (`through`). A soft signal's id names the row that raised it, so what
//!   was raised after the card is told by its position, not by a clock: a row written before the card and not yet read
//!   was not on it, and stays open too. A bound also holds where a list of ids would not: a counted signal (surprises, paired
//!   labels) takes another row's id once an older row leaves the window, and a closed one must not come back so.
//! - **What it does** (`Core::defcon_reset`): one `defcon.acked` row with `reset`, the hard ids (`signals`), the soft
//!   ids (`soft`) and the bound (`soft_through`), who pressed and by which surface, in one frame with the cache. The
//!   level is what the floor's own rules make of what is left: normal with nothing open, else as after any
//!   acknowledgement.
//! - **Across a restart** the bound is read back from the row (`tend::restore`), so the cache holds nothing new. A row
//!   that has left the 30-day window is not needed: every signal it closed left before it.
//! - **Refused with no card** ([`refusal`]) when there is nothing to reset, or while the level cannot be computed.
//! - It unlocks nothing: no level closes anything.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use theseus_protocol::defcon::{name, DefconSignalView};

use super::ack_tool::{self, NO_CARD, WIRE};
use super::floor::NORMAL;
use crate::approval::Answerer;
use crate::rpc::Core;

/// Where a reset call's card is kept in META: this, then the call's id.
pub const CARD_KEY: &str = "defcon.reset_card.";

/// The call in a few words, as its card's summary says it.
pub const SUMMARY: &str = "reset DEFCON to normal (4)";

/// A reset's card as it was first drawn.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResetCard {
    /// The hard signals it named.
    pub hard: Vec<String>,
    /// The newest ledger position it covers: the soft signals raised by rows up to it. None: it covers nothing.
    pub through: Option<u64>,
    pub body: String,
}

/// The open soft signals of one kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoftKind {
    pub kind: String,
    pub count: usize,
    pub oldest_ms: u64,
    pub newest_ms: u64,
}

/// What a reset would close now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    pub level: u8,
    pub hard: Vec<DefconSignalView>,
    /// By kind, the most first.
    pub soft: Vec<SoftKind>,
    pub through: u64,
}

/// What a reset closed, and the level after it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Closed {
    pub hard: Vec<String>,
    pub soft: Vec<String>,
    pub from: u8,
    pub level: u8,
}

impl super::State {
    /// What a reset would close, or why there is none to make.
    pub fn reset_plan(&self) -> Result<Plan, String> {
        if let Some(why) = &self.problem {
            return Err(format!(
                "DEFCON's level cannot be computed now ({why}), so there is no honest list to reset: nothing was \
                 changed. Try again once `theseus defcon` shows a level without that"
            ));
        }
        let (hard, soft): (Vec<_>, Vec<_>) = self.open().into_iter().partition(|s| s.hard);
        if self.level >= NORMAL && hard.is_empty() && soft.is_empty() {
            return Err(
                "DEFCON is already at 4 (normal) with no open signal: nothing to reset".into(),
            );
        }
        let mut kinds: Vec<SoftKind> = Vec::new();
        for s in soft {
            if let Some(k) = kinds.iter_mut().find(|k| k.kind == s.kind) {
                k.count += 1;
                k.oldest_ms = k.oldest_ms.min(s.at_ms);
                k.newest_ms = k.newest_ms.max(s.at_ms);
            } else {
                kinds.push(SoftKind {
                    kind: s.kind.into(),
                    count: 1,
                    oldest_ms: s.at_ms,
                    newest_ms: s.at_ms,
                });
            }
        }
        kinds.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.kind.cmp(&b.kind)));
        Ok(Plan {
            level: self.level,
            hard: hard.into_iter().map(super::view).collect(),
            soft: kinds,
            through: self.cursor,
        })
    }
}

/// What a reset would close now, or why none can be made.
fn plan(core: &Core) -> Result<Plan, String> {
    let t = &core.runner.defcon;
    if !t.started() {
        return Err(
            "DEFCON has not read its signals yet since the daemon started: nothing was changed. \
             Try again in a few seconds"
                .into(),
        );
    }
    let plan = t.lock().reset_plan();
    plan
}

/// Why a reset gets no card, or none: asked before any card is raised.
pub fn refusal(core: Option<&Core>, tool: &str, input: &Value) -> Option<String> {
    if tool != ack_tool::TOOL || !ack_tool::is_reset(input) {
        return None;
    }
    plan(core?).err()
}

/// A span of time in its largest unit: `3 d`, `5 h`, `12 min`.
fn span(ms: u64) -> String {
    match ms / 60_000 {
        m if m >= 2 * 24 * 60 => format!("{} d", m / (24 * 60)),
        m if m >= 120 => format!("{} h", m / 60),
        m => format!("{m} min"),
    }
}

fn plural(n: usize) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

/// One soft kind's line: how many, what they are, and the times of the oldest and the newest.
fn soft_line(k: &SoftKind, now: u64) -> String {
    let age = |at: u64| span(now.saturating_sub(at));
    let raised = if k.count == 1 {
        format!(
            "raised {} ({} old)",
            ack_tool::when(k.newest_ms),
            age(k.newest_ms)
        )
    } else {
        format!(
            "raised {} to {} ({} to {} old)",
            ack_tool::when(k.oldest_ms),
            ack_tool::when(k.newest_ms),
            age(k.oldest_ms),
            age(k.newest_ms)
        )
    };
    format!(
        "\n- {} {}: {}; {raised}",
        k.count,
        k.kind,
        super::words::risk(&k.kind)
    )
}

/// The card's text at `now`: the level before and after, every hard signal, the soft ones by kind, and what Approve
/// does not do. Never cut.
pub fn card_text(p: &Plan, now: u64) -> String {
    let soft: usize = p.soft.iter().map(|k| k.count).sum();
    let mut out = format!(
        "Reset DEFCON from {} ({}) to {NORMAL} ({}).",
        p.level,
        name(p.level),
        name(NORMAL)
    );
    let hard = p.hard.len();
    if hard == 0 {
        out.push_str("\nNo hard signal is open.");
    } else {
        out.push_str(&format!(
            "\nAcknowledges {hard} hard signal{}:",
            plural(hard)
        ));
        for s in &p.hard {
            out.push_str(&ack_tool::hard_line(s));
        }
    }
    if soft == 0 {
        out.push_str("\nNo soft signal is open.");
    } else {
        out.push_str(&format!("\nCloses {soft} soft signal{}:", plural(soft)));
        for k in &p.soft {
            out.push_str(&soft_line(k, now));
        }
    }
    out.push_str(&format!(
        "\nTotal: {hard} hard, {soft} soft. These counts and times are as of this card. Approve acknowledges \
         the hard signals named here, and closes every soft signal that comes from what DEFCON had read when this card \
         was made, even if a late result has regrouped them by then. A signal DEFCON had not read yet, though it was \
         recorded before this card, and one raised after it, stay open and may hold the level below {NORMAL}. It \
         unlocks nothing."
    ));
    out
}

/// The card kept for the call `call`, made now if there is none. None when it cannot be kept.
pub fn card(core: &Core, call: &str) -> Option<ResetCard> {
    ack_tool::keep_once(&core.store, &format!("{CARD_KEY}{call}"), || {
        match plan(core) {
            Ok(p) => ResetCard {
                hard: p.hard.iter().map(|s| s.id.clone()).collect(),
                through: Some(p.through),
                body: card_text(&p, theseus_protocol::now_unix_ms()),
            },
            Err(why) => ResetCard {
                body: format!("{why}. Approve changes nothing."),
                ..ResetCard::default()
            },
        }
    })
}

/// The owner's reset with no card, from his own terminal, after the press was judged his: everything the tender has read.
pub(crate) fn press_now(core: &Core, by: &str, via: &str) -> anyhow::Result<Closed> {
    let p = plan(core).map_err(anyhow::Error::msg)?;
    let hard: Vec<String> = p.hard.iter().map(|s| s.id.clone()).collect();
    core.defcon_reset(&hard, p.through, by, via, theseus_protocol::now_unix_ms())
}

/// The approved call's act, after `ack_tool::run` judged the press: exactly what its kept card covered.
pub fn run(core: &Arc<Core>, who: &Answerer, call_id: &str) -> Result<(String, Value), String> {
    let card: ResetCard = core
        .store
        .get_meta(&format!("{CARD_KEY}{call_id}"))
        .ok()
        .flatten()
        .ok_or(NO_CARD)?;
    let through = card.through.ok_or(
        "Refused: this call's card covered nothing, so nothing was changed; call defcon_ack again for a fresh card",
    )?;
    let closed = core
        .defcon_reset(
            &card.hard,
            through,
            &who.who(),
            &format!("tool {WIRE} ({})", who.via()),
            theseus_protocol::now_unix_ms(),
        )
        .map_err(|e| format!("Refused: {e:#}; nothing was changed"))?;
    let (hard, soft, level) = (closed.hard.len(), closed.soft.len(), closed.level);
    let mut text = format!(
        "DEFCON reset on the owner's press: {hard} hard signal{} acknowledged, {soft} soft closed. It was {} ({}) and \
         is now {level} ({}).",
        plural(hard),
        closed.from,
        name(closed.from),
        name(level)
    );
    if level < NORMAL {
        text.push_str(" A signal raised after the card, or not read yet when it was made, is still open; Jev reads what is left \
             now.",
        );
    }
    Ok((
        text,
        json!({"reset": true, "acked": closed.hard, "soft_closed": soft, "from": closed.from, "level": level}),
    ))
}
