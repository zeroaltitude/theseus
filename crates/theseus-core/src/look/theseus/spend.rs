//! `look.theseus`'s `spend` part (issue 86, G5): what the sessions' own turns cost, by `day`, `place`, `session`,
//! `model`, `person` or `topic`, over a window (`since`, `until`) and, with `session`, one session's. It asks the
//! daemon's one aggregation (`ledger.spend`, `rpc/spend.rs`), the same that `theseus budgets --by` prints, so the
//! agent, the CLI and the cockpit agree to the cent, and their total is the sum of the sessions' lifetime costs
//! `budgets` lists (a test holds it).
//!
//! - **Live spend only.** An imported session was never run here, so it has no cost recorded: it is never shown as
//!   zero. A person's or topic's group says how many sessions it holds beside how many spent, and the head says
//!   which sessions the figures are. A turn whose model the catalog does not price is counted and not priced.
//! - **Not Jev.** Jev's own judgments are billed to Jev's day budget (`theseus judge report`), not to a session.
//! - **Where (D5, 2026-12-08).** The agent may read spend in every place: the one place check is [`refused_in`],
//!   which refuses nowhere, and `tests_ledger.rs` says what holds today, so a change of the owner's rule is one
//!   line here. (`look.theseus` as a whole is the owner's private look, behind `look::refusal`.)
//! - **Words that are stored text.** A place, a person's or a topic's name is stored text, one quoted cut line,
//!   and a result that prints one is marked as text from outside, as `person` marks the names it prints.

use std::fmt::Write as _;

use theseus_protocol::{LedgerSpendParams, PlaceClass};

use super::ledger::{session_of, window};
use super::person::data;
use super::Input;
use crate::history_tool::page::when;
use crate::scrub::Cuts;
use crate::Core;

/// Groups listed: the default, and the most.
const DEFAULT: usize = 20;
const CEILING: usize = 100;
const LABEL_CHARS: usize = 80;

/// Why a place may not read spend, or none when it may: the one place check of this part (D5).
pub(crate) fn refused_in(_class: PlaceClass) -> Option<&'static str> {
    None
}

/// What the part is asked, checked.
pub(super) struct Ask {
    params: LedgerSpendParams,
}

/// The axes `by` may name, as `ledger.spend` reads them.
fn axis(i: &Input) -> Result<String, String> {
    let by = i.by.as_deref().map_or("day", str::trim);
    if crate::rpc::SPEND_AXES.contains(&by) {
        Ok(by.to_string())
    } else {
        Err(format!(
            "`by` for the `spend` part is one of {}",
            crate::rpc::SPEND_AXES.join(", ")
        ))
    }
}

/// The ask, checked.
pub(super) fn ask(i: &Input, now_ms: u64) -> Result<Ask, String> {
    let (since_ms, until_ms) = window(i, now_ms)?;
    let limit = i.limit.map_or(DEFAULT, |l| l as usize);
    if !(1..=CEILING).contains(&limit) {
        return Err(format!("`limit` is 1 to {CEILING} for the `spend` part"));
    }
    if i.kind.is_some() {
        return Err("`kind` is for the `ledger` part".into());
    }
    Ok(Ask {
        params: LedgerSpendParams {
            since_ms,
            until_ms,
            by: Some(axis(i)?),
            session_id: session_of(i)?,
            limit: Some(limit),
        },
    })
}

/// The words for the part, and whether they print stored text (a place, a name).
pub(super) fn words(core: &Core, i: &Input, class: PlaceClass, cuts: &Cuts) -> (String, bool) {
    if let Some(why) = refused_in(class) {
        return (format!("Spend: {why}.\n"), false);
    }
    let a = match ask(i, theseus_protocol::now_unix_ms()) {
        Ok(a) => a,
        Err(e) => return (format!("Spend: {e}.\n"), false),
    };
    let r = match core.ledger_spend(a.params) {
        Ok(r) => r,
        Err(f) => {
            return (
                format!("Spend: it could not be read: {}.\n", f.message),
                false,
            )
        }
    };
    if r.building {
        return (
            "Spend: the ledger's index is being rebuilt: ask again in a minute.\n".into(),
            false,
        );
    }
    if r.no_cost_recorded {
        return (
            "Spend: that session is imported, so it has no cost recorded (it was never run here): not zero, nothing.\n"
                .into(),
            false,
        );
    }
    let mut outside = false;
    let span = match (r.since_ms, r.until_ms) {
        (Some(s), Some(u)) => format!(" from {} to {}", when(s), when(u)),
        (Some(s), None) => format!(" since {}", when(s)),
        (None, Some(u)) => format!(" until {}", when(u)),
        (None, None) => " over the whole record".into(),
    };
    let mut out = format!(
        "Spend by {}{span} (the sessions' own turns; imported sessions have no cost recorded, never zero; Jev's judgments are billed to Jev's day budget, not here): ${:.4} over {} turn{} in {} session{}",
        r.by,
        r.total_usd,
        r.turns,
        if r.turns == 1 { "" } else { "s" },
        r.sessions,
        if r.sessions == 1 { "" } else { "s" }
    );
    if r.turns_without_cost > 0 {
        let _ = write!(out, ", {} with no known cost", r.turns_without_cost);
    }
    out.push_str(".\n");
    let stored = matches!(r.by.as_str(), "place" | "person" | "topic" | "part");
    for g in &r.groups {
        let name = if stored {
            outside = true;
            data(&core.tools.scrubber.scrub(&g.label).0, LABEL_CHARS, cuts)
        } else {
            crate::history_tool::page::cut(&g.label, LABEL_CHARS, cuts)
        };
        let _ = write!(
            out,
            "- {name} · ${:.4} · {} turn{} · {} session{}",
            g.usd,
            g.turns,
            if g.turns == 1 { "" } else { "s" },
            g.sessions,
            if g.sessions == 1 { "" } else { "s" }
        );
        if let Some(h) = g.held {
            let _ = write!(
                out,
                " · holds {h} session{} in all (imported ones have no cost recorded)",
                if h == 1 { "" } else { "s" }
            );
        }
        out.push('\n');
    }
    if r.more > 0 {
        let _ = writeln!(
            out,
            "… and {} more group{}, ${:.4}",
            r.more,
            if r.more == 1 { "" } else { "s" },
            r.more_usd
        );
    }
    if let Some(b) = r.beside_usd {
        let _ = writeln!(
            out,
            "Upkeep and speech, which no turn booked, are ${b:.4} more, and in these groups."
        );
    }
    if r.overlaps {
        out.push_str("A session counts under each topic it holds, so the groups can add to more than the total.\n");
    }
    (out, outside)
}
