//! The raw read's answer for the history tool's one read (`history_tool::read`, issue 110): what it refuses, a raw
//! search's page and a raw open, each as words with their meta, the text asked never said back.

use serde_json::json;
use theseus_tools::ToolOutput;

use super::{
    open as open_raw, search as search_raw, shows_another, written, Asked, Bound, End, Shows,
};
use crate::history_tool::category::Answered;
use crate::history_tool::page::{self, Lens, Walks};
use crate::history_tool::{heading_of, imports, outside_of, Allowance, OPENS_PER_TURN};
use crate::view::history::{HistoryArgs, LOOKS_PER_TURN};
use crate::view::timeline::Cursor;
use crate::Core;

/// What a raw read may not be given, refused in words before anything is read: never a read wider, or other, than
/// the one asked.
pub(crate) fn refuse(a: &HistoryArgs) -> Result<(), String> {
    let given = |s: &Option<String>| s.as_deref().is_some_and(|s| !s.trim().is_empty());
    let opens_raw = a.open.as_ref().is_some_and(|h| super::names_raw(&h.0));
    let Some(raw) = a.raw.as_deref() else {
        return match a.thinking.is_some() && !opens_raw {
            true => Err("thinking goes with raw, or with open of a raw: handle".into()),
            false => Ok(()),
        };
    };
    if raw.trim().is_empty() {
        return Err("raw is empty: name the text to find".into());
    }
    if given(&a.words) {
        return Err("raw and words are two searches: call with one of them".into());
    }
    if a.open.is_some() {
        return Err("raw searches; open reads one exchange: call with one of them".into());
    }
    if imports::named(a).is_some() {
        return Err(
            "raw searches the exchanges; the imported conversations are searched with words and place \"import\""
                .into(),
        );
    }
    Ok(())
}

/// A raw search's page of `needle` over what `lens` reads for `a`, from `before`, the turn's `looks` before it.
pub(crate) fn search(
    core: &Core,
    lens: &Lens<'_>,
    (a, needle): (&HistoryArgs, &str),
    (allowance, before, looks): (&Allowance<'_>, Option<Cursor>, u32),
) -> Result<Answered, String> {
    if looks >= LOOKS_PER_TURN {
        return Ok(Answered {
            out: ToolOutput {
                text: format!(
                    "This turn's allowance of looks is used: {LOOKS_PER_TURN} reads of history. Do not search \
                     again this turn: tell the person what you found and offer to search further."
                ),
                meta: json!({"raw": true, "look": looks, "of": LOOKS_PER_TURN}),
            },
            next: None,
            outside: false,
        });
    }
    let shows = Shows::of(lens);
    let thinking = a.thinking.unwrap_or(false);
    let scrubber = core.tools.scrubber.clone();
    let q = Asked {
        // The text as given, its blanks too: a literal match (only an empty or blank text is refused).
        needle: needle.to_lowercase(),
        asking: match allowance {
            Allowance::Turn { turn, .. } => Some(turn.to_string()),
            Allowance::NoTurn => None,
        },
        thinking,
        shows,
        scrubber: &scrubber,
        cuts: &lens.cuts,
    };
    let s = theseus_store::blocking(|| search_raw(lens, a, &q, before, Bound::CALL))
        .map_err(|e| format!("{e:#}"))?;
    let every = lens.root(a).map_err(|e| format!("{e:#}"))?.0 == Walks::EveryPlace;
    let heading = heading_of(a, &lens.here, every, &lens.cuts);
    // A turn's continuation is an opaque token the board keeps; a caller with no turn is given the cursor itself.
    let next = s.resume.clone().map(|c| match allowance {
        Allowance::Turn { board, turn } => board.keep(turn, c),
        Allowance::NoTurn => c,
    });
    let said = next.as_ref().map(page::cursor_text);
    let text = written(&s, &heading, (shows, thinking), said.as_deref());
    let outside = shows_another(&s);
    let of = match every {
        true => page::EVERY_PLACE.to_string(),
        false => lens.here.clone(),
    };
    let end = match s.end {
        End::More => "more",
        End::Exhausted => "history_exhausted",
        End::SpanStart => "span_start",
    };
    let meta = json!({
        "raw": true, "hits": s.hits.len(), "exchanges": s.exchanges, "end": end, "next": next,
        "look": looks + 1, "of": LOOKS_PER_TURN, "outside": outside_of(outside, &of),
    });
    Ok(Answered {
        out: ToolOutput { text, meta },
        next,
        outside,
    })
}

/// A raw open of `handle` through `lens`, the turn's `opens` with it.
pub(crate) fn open(
    core: &Core,
    lens: &Lens<'_>,
    handle: &str,
    a: &HistoryArgs,
    opens: u32,
) -> Result<Answered, String> {
    let shows = Shows::of(lens);
    let thinking = a.thinking.unwrap_or(false);
    let scrubber = core.tools.scrubber.clone();
    let o = theseus_store::blocking(|| open_raw(lens, handle, (shows, thinking), &scrubber))?;
    let meta = json!({
        "open": page::flat(handle), "raw": true, "opens": opens, "of": OPENS_PER_TURN, "next": o.next,
        "outside": outside_of(o.outside, handle.trim()),
    });
    Ok(Answered {
        out: ToolOutput { text: o.text, meta },
        next: None,
        outside: o.outside,
    })
}
