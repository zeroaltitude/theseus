//! A raw open (issue 110): `open: "raw:<turn>"` gives exchange `<turn>` word for word, every node of its turn in the
//! order written, never the spoken form: the person's messages and attachments' text, the replies, and, where a call
//! may be shown (`super::Shows`), each tool call's input (masked as a raw search masks it) and each result's content,
//! and with `thinking` the readable reasoning. Paged at [`OPEN_CHARS`] characters: `raw:<turn>@2` is its second page,
//! and each page names the next. The same lens opens it as opens any exchange (`page::Lens::opens`: a fork's cut, a
//! self loop's scope, `exclude`), and an erased node is left out.

use super::shown::{self, See};
use super::{margined, own_nodes, Shows};
use crate::exchange;
use crate::history_tool::page::{self, Lens};
use crate::scrub::Scrubber;

/// What a raw handle begins with.
pub const PREFIX: &str = "raw:";
/// Characters a page of a raw open holds, about 3,000 tokens: an opened exchange's spoken form is cut there too.
pub const OPEN_CHARS: usize = 12_000;
/// A line longer than this is split, each part behind the margin.
const LINE_CHARS: usize = 2_000;

/// Whether `handle` names a raw open.
pub fn names_raw(handle: &str) -> bool {
    handle.trim().starts_with(PREFIX)
}

/// A raw open's page: its words, whether it shows another person's words, and the handle of its next page.
#[derive(Debug, Clone)]
pub struct Opened {
    pub text: String,
    pub outside: bool,
    pub next: Option<String>,
}

/// `handle` (`raw:<turn>`, or `raw:<turn>@<page>`) opened through `lens`, `shows` saying what of its tool traffic
/// may be shown and `thinking` whether its readable reasoning is.
pub(crate) fn open(
    lens: &Lens<'_>,
    handle: &str,
    (shows, thinking): (Shows, bool),
    scrubber: &Scrubber,
) -> Result<Opened, String> {
    let rest = handle.trim().strip_prefix(PREFIX).unwrap_or_default();
    let (turn, nth) = match rest.split_once('@') {
        Some((t, n)) => (t, n.parse::<usize>().ok().filter(|n| *n >= 1)),
        None => (rest, Some(1)),
    };
    let none = || {
        format!(
            "no exchange {} can be opened here",
            page::flat(handle.trim())
        )
    };
    let nth = nth.ok_or_else(|| format!("{}: a page is a number from 1", none()))?;
    let ex = exchange::exchange(lens.store, turn)
        .map_err(|e| format!("{e:#}"))?
        .ok_or_else(none)?;
    if !lens.opens(&ex).map_err(|e| format!("{e:#}"))? {
        return Err(none());
    }
    let see = See {
        calls: shows.calls_of(&ex),
        thinking: thinking && shows.calls_of(&ex),
    };
    // Every node of its run, with no bound: an open is paged, and shows an exchange whole however long.
    let (nodes, _) = own_nodes(lens.store, &ex, usize::MAX).map_err(|e| format!("{e:#}"))?;
    let (mut lines, mut outside, mut withheld, mut unreadable) = (Vec::new(), false, 0usize, false);
    for n in &nodes {
        let p = shown::pieces(lens.store, n, &ex, see, &lens.cuts);
        unreadable |= p.unreadable;
        let traffic = matches!(
            n.body,
            crate::node::Body::ToolCall { .. } | crate::node::Body::ToolResult { .. }
        );
        withheld += usize::from(traffic && !see.calls);
        for piece in p.pieces {
            outside |= piece.outside;
            let at = page::when(n.created_at_ms);
            lines.push(format!("\u{2500}\u{2500} {at} \u{b7} {}", piece.kind));
            for part in split(&piece.shown(scrubber)) {
                lines.push(margined(&part));
            }
        }
    }
    let mut head = format!(
        "Exchange {PREFIX}{} \u{b7} {} \u{b7} {}, word for word as stored.",
        ex.turn_id,
        page::when(ex.start_ms),
        page::place_said(&ex.place, &lens.cuts)
    );
    if withheld > 0 {
        head.push_str(&format!(
            " {withheld} tool calls and results are not shown: only on the owner's own turn in a private place."
        ));
    }
    if see.thinking && unreadable {
        head.push_str(" Some of its reasoning is stored unreadable (encrypted by its provider).");
    } else if !see.thinking && see.calls {
        head.push_str(" Reasoning is not shown: thinking: true shows it.");
    }
    let pages = paged(&lines);
    let total = pages.len().max(1);
    if nth > total {
        return Err(format!(
            "{PREFIX}{turn} has {total} page{}",
            if total == 1 { "" } else { "s" }
        ));
    }
    let body = pages.get(nth - 1).cloned().unwrap_or_default();
    let next = (nth < total).then(|| format!("{PREFIX}{turn}@{}", nth + 1));
    let tail = match &next {
        Some(n) => format!("Page {nth} of {total}. More: open {n}."),
        None if total > 1 => format!("Page {nth} of {total}, the last."),
        None => String::new(),
    };
    let text = [head, body, tail]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    Ok(Opened {
        text,
        outside,
        next,
    })
}

/// `text` in parts of at most [`LINE_CHARS`] characters, at line breaks where it can.
fn split(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.split('\n') {
        let chars: Vec<char> = line.chars().collect();
        if chars.is_empty() {
            out.push(String::new());
        }
        for c in chars.chunks(LINE_CHARS) {
            out.push(c.iter().collect());
        }
    }
    let mut joined: Vec<String> = Vec::new();
    for l in out {
        match joined.last_mut() {
            Some(j) if j.chars().count() + l.chars().count() < LINE_CHARS => {
                j.push('\n');
                j.push_str(&l);
            }
            _ => joined.push(l),
        }
    }
    joined
}

/// `lines` in pages of about [`OPEN_CHARS`] characters, never splitting a line.
fn paged(lines: &[String]) -> Vec<String> {
    let mut pages: Vec<String> = Vec::new();
    let (mut cur, mut chars) = (String::new(), 0usize);
    for l in lines {
        let n = l.chars().count();
        if !cur.is_empty() && chars + n > OPEN_CHARS {
            pages.push(std::mem::take(&mut cur));
            chars = 0;
        }
        if !cur.is_empty() {
            cur.push('\n');
        }
        cur.push_str(l);
        chars += n + 1;
    }
    if !cur.is_empty() {
        pages.push(cur);
    }
    pages
}
