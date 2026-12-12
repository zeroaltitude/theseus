//! `context.history`'s raw search (issue 110): the stored past itself, searched word for word. Never the words index
//! (a ranked top-K), never a summary (`did`, the spoken form, a compaction's): the nodes as the store holds them.
//!
//! - **What is searched**: the person's messages and the text of their attachments, the replies, every tool call's
//!   whole input and every tool result's content as stored, and, with `thinking`, the readable part of the model's
//!   reasoning. A compaction's summary, a recall's copies, a task's arrangement and a synthesis are copies or
//!   summaries of nodes, so they are not; an imported conversation is not an exchange (`place: "import"` searches
//!   those).
//! - **Exhaustive**: every exchange of the timeline walked (`page::Lens::root`, so `place`, a span, a label and
//!   `exclude` narrow it as they narrow a page), newest first, every match, no top-K. A call is bounded by
//!   [`Bound::CALL`] (a time, a count of records read, a page of matches) and stops only between exchanges; its
//!   cursor continues exactly after the last exchange it searched, until nothing older is on record, and the page
//!   says how far back it reached and whether more remains. An exchange whose matches are more than a page shows a
//!   page of them and says how many more there are: its handle opens it whole ([`open`]).
//! - **Literal, any case**: the text asked, matched as given (Unicode lower case on both sides). A match is read
//!   from the text as it is shown: every text is scrubbed of the vault's values, and a call's input masked as the
//!   `ran` record masks it (`ladder::ran`), before anything is matched, whatever was asked. So a search for a secret's
//!   value finds nothing and takes the same course as one for text never written, and the text asked is never said
//!   back.
//! - **Who may see what** ([`Shows`]): messages and replies for every reader, as history's pages show them; a tool
//!   call's input, a result's content and, with `thinking`, the reasoning only on the owner's own turn in a private
//!   place, of a private place's exchange (`history_tool::calls_for`, issue 103's wall), or at the owner's own
//!   terminal. Anywhere else the page says what it did not search.
//! - **Erased stays erased**: a match is read from its node's newest record, and a tombstone holds nothing.
//! - **Not the asking turn**: a model's search leaves out its own turn's exchange, whose call holds the text asked
//!   and which is in view.

use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;

use super::page::{self, Feed, Lens, STEP};
use crate::exchange::{self, Exchange, OWNER};
use crate::node::Node;
use crate::scrub::{Cuts, Scrubber};
use crate::store::Store;
use crate::view::history::HistoryArgs;
use crate::view::timeline::Cursor;

pub(crate) mod answer;
pub(crate) mod open;
pub(crate) mod range;
pub(crate) mod shown;
#[cfg(test)]
mod tests;

pub(crate) use open::{names_raw, open, PREFIX};
pub(crate) use range::{has_run, own_nodes};

/// Records one exchange's run a search reads at most; past it the run is cut, the page names the exchange, and its raw
/// open (which has no such bound) reads it whole.
pub const RANGE_MOST: usize = 50_000;
/// Characters of text kept on each side of a match.
pub const AROUND: usize = 160;

/// What a raw read may show of an exchange's tool traffic and reasoning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shows {
    /// Messages and replies only: any turn that is not the owner's own in a private place.
    Messages,
    /// A private place's exchanges' calls, results (and, asked, reasoning) too: the owner's own private turn.
    PrivateCalls,
    /// Every exchange's: the owner's own terminal.
    AllCalls,
}

impl Shows {
    /// What a lens may show: none of the tool traffic without its `calls` (`history_tool::calls_for`).
    pub fn of(lens: &Lens<'_>) -> Self {
        match &lens.calls {
            None => Shows::Messages,
            Some(c) if c.every_place => Shows::AllCalls,
            Some(_) => Shows::PrivateCalls,
        }
    }

    /// Whether exchange `ex`'s tool traffic and reasoning may be shown.
    pub fn calls_of(self, ex: &Exchange) -> bool {
        match self {
            Shows::Messages => false,
            Shows::PrivateCalls => ex.private,
            Shows::AllCalls => true,
        }
    }
}

/// How much one call of the raw search reads before it stops between exchanges.
#[derive(Debug, Clone, Copy)]
pub struct Bound {
    pub deadline: Duration,
    pub records: usize,
    /// Matches a page shows.
    pub hits: usize,
    /// Characters of matched text a page shows.
    pub chars: usize,
}

impl Bound {
    /// A call's bound: about a second and a half, 60,000 records, 20 matches or 9,000 characters of them.
    pub const CALL: Bound = Bound {
        deadline: Duration::from_millis(1_500),
        records: 60_000,
        hits: 20,
        chars: 9_000,
    };
}

/// The places `needle` (in lower case) is found in `text`, any case (Unicode lower case), as byte ranges of `text`,
/// each after the last.
pub(crate) fn find_all(text: &str, needle: &str) -> Vec<Range<usize>> {
    if needle.is_empty() {
        return Vec::new();
    }
    // The text in lower case, and for each of its bytes the start of the character of `text` it came from.
    let mut low = String::with_capacity(text.len());
    let mut from: Vec<usize> = Vec::with_capacity(text.len());
    for (i, c) in text.char_indices() {
        for l in c.to_lowercase() {
            from.extend(std::iter::repeat_n(i, l.len_utf8()));
            low.push(l);
        }
    }
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(k) = low[at..].find(needle) {
        let (s, e) = (at + k, at + k + needle.len());
        let last = from[e - 1];
        let end = last + text[last..].chars().next().map_or(0, char::len_utf8);
        out.push(from[s]..end);
        at = e;
    }
    out
}

/// The text around each match in `text`, matches whose texts overlap given as one: `AROUND` characters on each side,
/// an ellipsis where the text goes on.
pub(crate) fn windows(text: &str, found: &[Range<usize>]) -> Vec<String> {
    let back = |at: usize| {
        text[..at]
            .char_indices()
            .rev()
            // plain cut: the text was scrubbed of every known value before it was matched, so no value is left to cut
            .nth(AROUND.saturating_sub(1))
            .map_or(0, |(i, _)| i)
    };
    let on = |at: usize| {
        text[at..]
            .char_indices()
            // plain cut: the text was scrubbed of every known value before it was matched, so no value is left to cut
            .nth(AROUND)
            .map_or(text.len(), |(i, _)| at + i)
    };
    let mut spans: Vec<Range<usize>> = Vec::new();
    for f in found {
        let w = back(f.start)..on(f.end);
        match spans.last_mut() {
            Some(l) if w.start <= l.end => l.end = l.end.max(w.end),
            _ => spans.push(w),
        }
    }
    spans
        .into_iter()
        .map(|w| {
            let open = if w.start > 0 { "\u{2026}" } else { "" };
            let close = if w.end < text.len() { "\u{2026}" } else { "" };
            format!("{open}{}{close}", &text[w])
        })
        .collect()
}

/// One match: its exchange's handle, when it was written, the place, what it is, its text, and whether it shows
/// another person's words.
#[derive(Debug, Clone)]
pub struct Hit {
    pub turn: String,
    pub at_ms: u64,
    pub place: String,
    pub kind: String,
    pub text: String,
    pub outside: bool,
}

/// How a raw search's page ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// More of the past remains: its cursor continues it.
    More,
    /// Nothing older is on record.
    Exhausted,
    /// The span's start is reached.
    SpanStart,
}

/// A call's search: its matches, the exchanges whose matches a page could not hold (with how many more), the
/// exchanges read and the span of time they cover, how it ended and where it resumes, and the exchanges read whose
/// reasoning is stored unreadable (only counted when the reasoning was asked) or whose range was cut.
#[derive(Debug, Clone)]
pub struct Searched {
    pub hits: Vec<Hit>,
    pub crowded: Vec<(String, usize)>,
    pub exchanges: usize,
    pub newest_ms: Option<u64>,
    pub oldest_ms: Option<u64>,
    pub end: End,
    pub resume: Option<Cursor>,
    pub unreadable: usize,
    /// The exchanges whose run passed [`RANGE_MOST`] records: only their first were searched.
    pub cut: Vec<String>,
}

/// What a raw search asks: the text (in lower case), whether reasoning is searched, what may be shown, and the asking
/// turn, whose own exchange is not searched (its call holds the text asked, and the exchange is in view).
pub(crate) struct Asked<'a> {
    pub needle: String,
    pub asking: Option<String>,
    pub thinking: bool,
    pub shows: Shows,
    pub scrubber: &'a Scrubber,
    pub cuts: &'a Cuts,
}

/// One exchange searched: its matches, whether its reasoning is stored unreadable, whether its run was cut, the records
/// read, and the late results of other turns met in its run (searched with their own exchanges, by [`search`]).
struct One {
    hits: Vec<Hit>,
    unreadable: bool,
    cut: bool,
    read: usize,
    strays: Vec<range::Held>,
}

/// Exchange `ex` searched for `q`; `seen` holds the nodes this call has searched.
fn search_one(
    store: &Store,
    ex: &Exchange,
    q: &Asked<'_>,
    seen: &mut HashSet<String>,
) -> Result<One> {
    let ranged = range::range(store, ex, RANGE_MOST)?;
    let mut one = One {
        hits: Vec::new(),
        unreadable: false,
        cut: ranged.cut,
        read: ranged.read,
        strays: ranged.strays,
    };
    search_held(store, ex, &ranged.held, q, (seen, &mut one))?;
    Ok(one)
}

/// The nodes `held` of exchange `ex` searched for `q`, their matches added to `one` (a node rewritten since holds two
/// records in a run, and `seen` has it searched once, as its newest says). Every text is scrubbed and masked before it
/// is matched, whatever was asked: the work does not depend on whether the stored text holds the text asked, so a
/// search for a secret's value takes the same course as one for text never written.
fn search_held(
    store: &Store,
    ex: &Exchange,
    held: &[range::Held],
    q: &Asked<'_>,
    (seen, one): (&mut HashSet<String>, &mut One),
) -> Result<()> {
    let see = shown::See {
        calls: q.shows.calls_of(ex),
        thinking: q.thinking && q.shows.calls_of(ex),
    };
    let place = page::place_said(&ex.place, q.cuts);
    let matched = |n: &Node| -> Vec<(shown::Text, String, Vec<Range<usize>>)> {
        (shown::texts(store, n, ex, see, q.cuts).texts.into_iter())
            .filter_map(|p| {
                let text = p.shown(q.scrubber);
                let at = find_all(&text, &q.needle);
                (!at.is_empty()).then_some((p, text, at))
            })
            .collect()
    };
    for h in held {
        if !seen.insert(h.node.id.clone()) {
            continue;
        }
        one.unreadable |= shown::texts(store, &h.node, ex, see, q.cuts).unreadable;
        let mut found = matched(&h.node);
        if found.is_empty() {
            continue;
        }
        // Read from the node's newest record: an erased node holds nothing, a rewritten one its new text.
        let Some(now) = range::fresh(store, h)? else {
            continue;
        };
        if !Arc::ptr_eq(&now, &h.node) {
            found = matched(&now);
        }
        for (p, text, at) in found {
            for w in windows(&text, &at) {
                one.hits.push(Hit {
                    turn: ex.turn_id.clone(),
                    at_ms: now.created_at_ms,
                    place: place.clone(),
                    kind: p.kind.clone(),
                    text: w,
                    outside: p.outside,
                });
            }
        }
    }
    Ok(())
}

/// Other turns' late results met in a run, each searched with its own exchange, by that exchange's permissions and
/// this call's filters: the lens admits it, its place is the one asked (`only`), the span holds it, and it is not the
/// asking turn's. `owners` keeps each turn's exchange as read.
fn search_strays(
    lens: &Lens<'_>,
    (q, only): (&Asked<'_>, Option<&str>),
    strays: Vec<range::Held>,
    owners: &mut std::collections::HashMap<String, Option<Exchange>>,
    (seen, one): (&mut HashSet<String>, &mut One),
) -> Result<()> {
    for h in strays {
        let Some(t) = h.node.turn_id.clone() else {
            continue;
        };
        if !owners.contains_key(&t) {
            let o = exchange::exchange(lens.store, &t)?;
            owners.insert(t.clone(), o);
        }
        let Some(Some(own)) = owners.get(&t) else {
            continue;
        };
        let admitted = lens.opens(own)?
            && only.is_none_or(|p| own.place == p)
            && lens.span.as_ref().is_none_or(|sp| sp.holds(own.start_ms))
            && q.asking.as_deref() != Some(own.turn_id.as_str());
        if admitted {
            search_held(
                lens.store,
                own,
                std::slice::from_ref(&h),
                q,
                (&mut *seen, &mut *one),
            )?;
        }
    }
    Ok(())
}

/// The search of `q` over what `lens` reads for `a`, from `before` (the raw position after the last exchange a call
/// searched), within `bound`.
pub(crate) fn search(
    lens: &Lens<'_>,
    a: &HistoryArgs,
    q: &Asked<'_>,
    before: Option<Cursor>,
    bound: Bound,
) -> Result<Searched> {
    let began = Instant::now();
    let (walks, _, only) = lens.root(a)?;
    let mut at = match &lens.span {
        Some(_) => before.or(lens.span_end()),
        None => before,
    };
    let mut feed = Feed::of(lens.store, &walks);
    let mut s = Searched {
        hits: Vec::new(),
        crowded: Vec::new(),
        exchanges: 0,
        newest_ms: None,
        oldest_ms: None,
        end: End::Exhausted,
        resume: None,
        unreadable: 0,
        cut: Vec::new(),
    };
    let (mut seen_nodes, mut seen_turns) = (HashSet::new(), HashSet::new());
    let mut owners: std::collections::HashMap<String, Option<Exchange>> = Default::default();
    let (mut read, mut chars) = (0usize, 0usize);
    'walk: loop {
        let refs = feed.newest(at.as_ref(), STEP)?;
        let last = refs.len() < STEP;
        for r in refs {
            if lens.past_span(r.at_ms) {
                s.end = End::SpanStart;
                break 'walk;
            }
            // Bounded between exchanges, never inside one; a call searches one exchange at least.
            let spent = began.elapsed() >= bound.deadline || read >= bound.records;
            if spent && s.exchanges > 0 {
                s.end = End::More;
                break 'walk;
            }
            let before_this = at.replace(r.cursor());
            if lens.span.as_ref().is_some_and(|sp| !sp.holds(r.at_ms)) {
                continue;
            }
            let Some(ex) = lens.admitted(&r)? else {
                continue;
            };
            // The asking turn's own exchange is not searched: its call holds the text asked.
            let asking = q.asking.as_deref() == Some(ex.turn_id.as_str());
            if asking
                || only.as_ref().is_some_and(|p| &ex.place != p)
                || !seen_turns.insert(ex.turn_id.clone())
            {
                continue;
            }
            let mut one = search_one(lens.store, &ex, q, &mut seen_nodes)?;
            let strays = std::mem::take(&mut one.strays);
            search_strays(
                lens,
                (q, only.as_deref()),
                strays,
                &mut owners,
                (&mut seen_nodes, &mut one),
            )?;
            let size: usize = one.hits.iter().map(|h| h.text.chars().count()).sum();
            let room = bound.hits.saturating_sub(s.hits.len());
            // An exchange that does not fit begins the next page, unless the page is empty: then it shows a page of
            // its matches and says how many more there are.
            if !s.hits.is_empty() && (one.hits.len() > room || chars + size > bound.chars) {
                at = before_this;
                s.end = End::More;
                break 'walk;
            }
            read += one.read;
            s.take(&ex, &one, q, (bound, &mut chars));
            if s.hits.len() >= bound.hits || chars >= bound.chars {
                s.end = End::More;
                break 'walk;
            }
        }
        if last {
            // A span with a start ends there; one with only an end reads to the end of what is on record.
            s.end = match lens.span.as_ref().and_then(|sp| sp.from_ms) {
                Some(_) => End::SpanStart,
                None => End::Exhausted,
            };
            break;
        }
    }
    s.resume = (s.end == End::More).then_some(at).flatten();
    Ok(s)
}

impl Searched {
    /// Exchange `ex`'s search `one` taken into the page: its matches as far as `bound` leaves room (`chars` the
    /// characters of matches the page holds), the rest counted, and what it says of the exchange.
    fn take(
        &mut self,
        ex: &Exchange,
        one: &One,
        q: &Asked<'_>,
        (bound, chars): (Bound, &mut usize),
    ) {
        let room = bound.hits.saturating_sub(self.hits.len());
        self.exchanges += 1;
        if self.newest_ms.is_none() {
            self.newest_ms = Some(ex.start_ms);
        }
        self.oldest_ms = Some(ex.start_ms);
        self.unreadable += usize::from(one.unreadable && q.thinking && q.shows.calls_of(ex));
        if one.cut {
            self.cut.push(ex.turn_id.clone());
        }
        let mut taken = 0;
        for h in &one.hits {
            let n = h.text.chars().count();
            if taken >= room || (taken > 0 && *chars + n > bound.chars) {
                break;
            }
            *chars += n;
            taken += 1;
            self.hits.push(h.clone());
        }
        if taken < one.hits.len() {
            self.crowded
                .push((ex.turn_id.clone(), one.hits.len() - taken));
        }
    }
}

/// Whether any match shows another person's words (the result is then marked External, `history_tool::marker`).
pub fn shows_another(s: &Searched) -> bool {
    s.hits.iter().any(|h| h.outside)
}

/// A matched text's lines, each behind the margin, so no line of it can read as one of the page's own.
pub(crate) fn margined(text: &str) -> String {
    text.split('\n')
        .map(|l| format!("\u{2502} {}", l.trim_end_matches('\r')))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The page in words: what was searched and what was not, each match under its heading, and how far back the call
/// reached and whether more remains (`next` says how to continue: a turn's token, or the cursor itself). The text
/// asked is never said back.
pub(crate) fn written(
    s: &Searched,
    heading: &str,
    (shows, thinking): (Shows, bool),
    next: Option<&str>,
) -> String {
    let mut out = vec![format!(
        "Raw search of {heading}, newest first: the stored text itself, word for word (no index, no summary)."
    )];
    out.push(match (shows, thinking) {
        (Shows::Messages, _) => "Searched: messages, attachments' text and replies. Tool calls, results and \
                                 reasoning are searched only on the owner's own turn in a private place, so not \
                                 here."
            .into(),
        (Shows::PrivateCalls, false) => "Searched: messages, attachments' text, replies, and the tool calls' \
                                         inputs and results of private places' exchanges. Reasoning is not \
                                         searched: thinking: true searches it."
            .into(),
        (Shows::PrivateCalls, true) => "Searched: messages, attachments' text, replies, and the tool calls' \
                                        inputs, results and readable reasoning of private places' exchanges."
            .into(),
        (Shows::AllCalls, false) => "Searched: messages, attachments' text, replies, tool calls' inputs and \
                                     results. Reasoning is not searched (--thinking searches it)."
            .into(),
        (Shows::AllCalls, true) => "Searched: messages, attachments' text, replies, tool calls' inputs and \
                                    results, and readable reasoning."
            .into(),
    });
    for (i, h) in s.hits.iter().enumerate() {
        out.push(format!(
            "{}. {} \u{b7} {} \u{b7} {} \u{b7} {PREFIX}{}\n{}",
            i + 1,
            page::when(h.at_ms),
            h.place,
            h.kind,
            h.turn,
            margined(&h.text)
        ));
    }
    for (turn, more) in &s.crowded {
        let es = if *more == 1 { "" } else { "es" };
        out.push(format!(
            "{PREFIX}{turn} holds {more} more match{es} than this page shows: open {PREFIX}{turn} to read it whole."
        ));
    }
    if s.unreadable > 0 {
        let n = s.unreadable;
        out.push(format!(
            "{n} exchange{} searched hold{} reasoning stored unreadable (encrypted by its provider): not searched.",
            if n == 1 { "" } else { "s" },
            if n == 1 { "s" } else { "" }
        ));
    }
    if !s.cut.is_empty() {
        let n = s.cut.len();
        let handles: Vec<String> = s.cut.iter().map(|t| format!("{PREFIX}{t}")).collect();
        out.push(format!(
            "{n} exchange{} longer than {RANGE_MOST} records: only {} first {RANGE_MOST} were searched; open {} to read \
             {} whole.",
            if n == 1 { " was" } else { "s were" },
            if n == 1 { "its" } else { "their" },
            handles.join(", "),
            if n == 1 { "it" } else { "each" }
        ));
    }
    let reach = match (s.newest_ms, s.oldest_ms) {
        (Some(n), Some(o)) => format!(
            "{} match{} in {} exchange{} searched, from {} back to {}.",
            s.hits.len(),
            if s.hits.len() == 1 { "" } else { "es" },
            s.exchanges,
            if s.exchanges == 1 { "" } else { "s" },
            page::when(n),
            page::when(o)
        ),
        _ => "No exchange was searched.".into(),
    };
    out.push(reach);
    out.push(match (s.end, next) {
        (End::More, Some(n)) => {
            format!("More of the past remains: call again with before {n} to go on.")
        }
        (End::More, None) => "More of the past remains.".into(),
        (End::Exhausted, _) => "Nothing older is on record: the search is complete.".into(),
        (End::SpanStart, _) => "The span's start is reached: nothing older is in it.".into(),
    });
    out.join("\n")
}

/// Whether `ex` shows another person's words, as a page's line does: its person is known and is not the owner.
pub(crate) fn another(ex: &Exchange) -> bool {
    ex.person.as_deref().is_some_and(|p| p != OWNER)
}
