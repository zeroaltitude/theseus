//! Where a cut of text may fall: never inside a span a known value takes,
//! verbatim or in any encoding the scrubber reads (`Substitution::spans`),
//! so what a cut keeps holds each value whole or not at all.
//!
//! A [`Cuts`] is taken from the [`Scrubber`] and holds the values it knew
//! then. It answers positions only: it has no `Debug`, `Clone` or
//! `Serialize`, writes nothing, and its values are zeroized when it drops.
//! The spans are found on the whole text, never a window of it: a folded
//! escape can stretch a value's encoding over any number of bytes.

use zeroize::Zeroizing;

use super::{merged, Scrubber, Span, Substitution, MIN_VALUE};
use crate::secrets::{SecretBoard, SecretState};

/// The values known when it was taken, for placing a cut.
pub struct Cuts {
    values: Vec<(Zeroizing<String>, String)>,
    /// Where each board's values end in `values`, for a cut that knows the
    /// values of more than one board.
    boards: Vec<usize>,
    /// No value was still loading.
    settled: bool,
}

impl Scrubber {
    /// Where a cut may fall in text, for the values the scrubber knows now.
    pub fn cuts(&self) -> Cuts {
        let mut values: Vec<(Zeroizing<String>, String)> = self
            .exact
            .iter()
            .map(|(v, n)| (Zeroizing::new(v.clone()), n.clone()))
            .collect();
        let settled = self
            .board
            .as_ref()
            .is_none_or(|b| ready_values(b, &mut values));
        Cuts {
            values,
            boards: Vec::new(),
            settled,
        }
    }
}

/// Adds `board`'s ready values (trimmed, each at least [`MIN_VALUE`] long)
/// to `values`; whether none of its values is still loading.
fn ready_values(board: &SecretBoard, values: &mut Vec<(Zeroizing<String>, String)>) -> bool {
    let mut settled = true;
    for (name, s) in board.states().iter() {
        match s {
            SecretState::Ready(v) => {
                let v = v.expose().trim();
                if v.len() >= MIN_VALUE {
                    values.push((Zeroizing::new(v.to_string()), name.clone()));
                }
            }
            SecretState::Resolving => settled = false,
            SecretState::Failed(_) => {}
        }
    }
    settled
}

/// Whether `text` holds a ready value of a board alive in the process that is too short to be masked ([`MIN_VALUE`]): what
/// shows `text` where it need not leaves it out instead.
pub fn holds_unmaskable(text: &str) -> bool {
    SecretBoard::live().iter().any(|board| {
        (board.states().values()).any(|s| match s {
            SecretState::Ready(v) => {
                let v = v.expose().trim();
                !v.is_empty() && v.len() < MIN_VALUE && text.contains(v)
            }
            SecretState::Resolving | SecretState::Failed(_) => false,
        })
    })
}

/// `text` with every copy of a value [`holds_unmaskable`] finds in it written as `[left out]`: for a message that is sent all
/// the same, checked whole once it is rendered.
pub fn leave_unmaskable_out(text: &str) -> String {
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for board in SecretBoard::live() {
        for s in board.states().values() {
            let SecretState::Ready(v) = s else { continue };
            let v = v.expose().trim();
            if v.is_empty() || v.len() >= MIN_VALUE {
                continue;
            }
            // Every start, so that copies that overlap are all taken.
            let starts = text.char_indices().map(|(at, _)| at);
            spans.extend(
                (starts.filter(|&at| text[at..].starts_with(v))).map(|at| (at, at + v.len())),
            );
        }
    }
    spans.sort_unstable();
    let (mut out, mut done) = (String::new(), 0);
    for (from, to) in spans {
        if from >= done {
            out.push_str(&text[done..from]);
            out.push_str("[left out]");
        }
        done = done.max(to);
    }
    out.push_str(&text[done..]);
    out
}

impl Cuts {
    /// Knows the ready values of every [`SecretBoard`] alive in the process,
    /// for a cut with no scrubber at hand (`scrub::safe`); settled only when
    /// no board has a value still loading. In the daemon the one board is
    /// the scrubber's, so it knows what [`Scrubber::cuts`] knows; with no
    /// board alive it knows nothing and a cut falls where it is asked.
    /// With more than one board, the spans of each board's values read
    /// alone are kept beside those of all values read together, so a cut
    /// never falls later than the one that board's own scrubber places.
    pub fn live() -> Self {
        let mut values = Vec::new();
        let mut boards = Vec::new();
        let mut settled = true;
        for board in SecretBoard::live() {
            settled &= ready_values(&board, &mut values);
            boards.push(values.len());
        }
        Cuts {
            values,
            boards,
            settled,
        }
    }

    /// Knows no value: a cut falls where it is asked. For text a mask has
    /// already passed.
    pub fn none() -> Self {
        Self {
            values: Vec::new(),
            boards: Vec::new(),
            settled: true,
        }
    }

    /// No value is still loading: a mask reads every value there will be.
    pub fn settled(&self) -> bool {
        self.settled
    }

    /// The spans the known values take in `text`, sorted, overlapping ones
    /// merged. When values of more than one board are known, each board's
    /// own spans are added: replacing a longer value first can leave
    /// another value's encoding unread that its own board's scrubber reads.
    fn spans(&self, text: &str) -> Vec<(usize, usize)> {
        if self.values.is_empty() {
            return Vec::new();
        }
        let mut found = spans_of(text, &self.values);
        let mut groups = Vec::new();
        let mut from = 0;
        for &to in &self.boards {
            if to > from {
                groups.push(&self.values[from..to]);
            }
            from = to;
        }
        if groups.len() > 1 {
            for group in groups {
                found.extend(spans_of(text, group));
            }
        }
        merged(text, found)
            .0
            .into_iter()
            .map(|(a, b, _)| (a, b))
            .collect()
    }

    /// Where a head of `text` that would end at byte `at` ends: the greatest
    /// character boundary at or before `at` that is not inside a known
    /// value's span. While a value is still loading it also falls at
    /// whitespace (or at the start when there is none before `at`): a value
    /// with no whitespace never spans such a place, one that holds
    /// whitespace may.
    pub fn before(&self, text: &str, at: usize) -> usize {
        self.back(text, at, &self.spans(text))
    }

    /// Where a tail of `text` that would start at byte `at` starts: the
    /// least character boundary at or after `at` that is not inside a known
    /// value's span, at whitespace (or the end) too while a value is still
    /// loading, as [`Cuts::before`].
    pub fn after(&self, text: &str, at: usize) -> usize {
        self.on(text, at, &self.spans(text))
    }

    /// [`Cuts::before`] of `head` and [`Cuts::after`] of `tail`, the text
    /// read once for both.
    pub fn around(&self, text: &str, head: usize, tail: usize) -> (usize, usize) {
        let spans = self.spans(text);
        (self.back(text, head, &spans), self.on(text, tail, &spans))
    }

    fn back(&self, text: &str, at: usize, spans: &[(usize, usize)]) -> usize {
        let mut at = floor(text, at.min(text.len()));
        loop {
            let was = at;
            if let Some((a, _)) = spans.iter().find(|(a, b)| *a < at && at < *b) {
                at = *a;
            }
            if !self.settled {
                while !at_edge(text, at) {
                    at = floor(text, at - 1);
                }
            }
            if at == was {
                return at;
            }
        }
    }

    fn on(&self, text: &str, at: usize, spans: &[(usize, usize)]) -> usize {
        let mut at = ceil(text, at.min(text.len()));
        loop {
            let was = at;
            if let Some((_, b)) = spans.iter().find(|(a, b)| *a < at && at < *b) {
                at = *b;
            }
            if !self.settled {
                while !at_edge(text, at) {
                    at = ceil(text, at + 1);
                }
            }
            if at == was {
                return at;
            }
        }
    }

    /// Where a head of `text` ends that a rewrite changing the characters
    /// `changes` names may take: before the first known value's span that
    /// holds such a character, so every value the rewritten head keeps is
    /// still whole and as written; the text's end when there is none.
    pub fn unchanged(&self, text: &str, changes: impl Fn(char) -> bool) -> usize {
        self.spans(text)
            .into_iter()
            .find(|(a, b)| text[*a..*b].chars().any(&changes))
            .map_or(text.len(), |(a, _)| a)
    }

    /// `text` masked as the exits mask it, but with every line break kept
    /// (`splice_lines`): each known value, in every form the scrubber reads,
    /// read on the whole text (all values together, and each board's alone
    /// when there is more than one, as [`Cuts::spans`]), replaced by
    /// `[redacted:<name>]` on each of its lines; and where each replaced part
    /// was and is. What a reader that numbers lines shows is masked so before
    /// it is numbered (issue 77, line 5).
    pub fn mask<'t>(&self, text: &'t str) -> theseus_tools::Masked<'t> {
        if self.values.is_empty() {
            return theseus_tools::Masked::plain(text);
        }
        let mut found = spans_of(text, &self.values);
        let mut from = 0;
        let groups: Vec<_> = self
            .boards
            .iter()
            .filter_map(|&to| {
                let g = (to > from).then(|| &self.values[from..to]);
                from = to;
                g
            })
            .collect();
        if groups.len() > 1 {
            for group in groups {
                found.extend(spans_of(text, group));
            }
        }
        match super::splice_lines(text, found) {
            Some((out, parts)) => theseus_tools::Masked::new(out, parts),
            None => theseus_tools::Masked::plain(text),
        }
    }

    /// How far a known value reaches in text, for a reader that holds part of
    /// a text ([`theseus_tools::Cut::reach`]): eight times the longest value's
    /// length and a little more, which its verbatim, base64 (wrapped or not),
    /// percent-encoded and once-escaped forms stay within; an escape of an
    /// escape (36 bytes a character at most) or a folded escape may reach
    /// further, which only a reader of the whole text masks. 0 when none is
    /// known, and a reader masks nothing.
    pub fn reach(&self) -> usize {
        self.values
            .iter()
            .map(|(v, _)| v.len())
            .max()
            .map_or(0, |n| n * 8 + 64)
    }

    /// Whether `text`, `shown` bytes of a row and the text on one side of them, holds more than any value this knows can
    /// take there ([`theseus_tools::Cut::enough`]). A value is found verbatim, in base64 or percent-encoded in the text
    /// or in what its escapes decode to, twice at most (`escaped.rs`), and each of those is within [`Self::reach`] bytes
    /// of the text it is found in. So the side is enough when it is in each of those texts: an escape that decodes to
    /// little, or a folded line break that decodes to nothing, counts for what it decodes to, however many there are.
    /// What is shown is counted at its raw length, which it never decodes to more than.
    pub fn enough(&self, text: &str, shown: usize) -> bool {
        super::escaped::least_decoded(text) >= shown.saturating_add(self.reach())
    }

    /// `text`'s first `max` characters, ending where [`Cuts::before`] says,
    /// and whether anything was cut.
    pub fn head<'t>(&self, text: &'t str, max: usize) -> (&'t str, bool) {
        match text.char_indices().nth(max) {
            None => (text, false),
            Some((at, _)) => (&text[..self.before(text, at)], true),
        }
    }

    /// The text's first line that is not blank, trimmed: whole when it has
    /// at most `max` characters and no known value runs on past its end,
    /// else its head of at most `keep` characters that stops before any
    /// known value, perhaps empty. A value holding a line break is seen
    /// whole, since its spans are found in the whole text. The flag says
    /// whether the line was cut.
    pub fn first_line<'t>(&self, text: &'t str, max: usize, keep: usize) -> (&'t str, bool) {
        let Some(line) = text.lines().find(|l| !l.trim().is_empty()) else {
            return ("", false);
        };
        let line = line.trim();
        let start = line.as_ptr() as usize - text.as_ptr() as usize;
        let end = start + line.len();
        let at = if line.chars().count() > max {
            line.char_indices()
                .nth(keep)
                .map_or(end, |(i, _)| start + i)
        } else {
            end
        };
        let cut = self.before(text, at);
        if cut >= end {
            (line, false)
        } else {
            (&text[start..cut.max(start)], true)
        }
    }
}

/// A tool's plan cuts its summary with the core's cut (`ToolCtx::cut`).
impl theseus_tools::Cut for Cuts {
    fn head<'t>(&self, text: &'t str, max: usize) -> (&'t str, bool) {
        Cuts::head(self, text, max)
    }

    fn first_line<'t>(&self, text: &'t str, max: usize, keep: usize) -> (&'t str, bool) {
        Cuts::first_line(self, text, max, keep)
    }

    fn mask<'t>(&self, text: &'t str) -> theseus_tools::Masked<'t> {
        Cuts::mask(self, text)
    }

    fn reach(&self) -> usize {
        Cuts::reach(self)
    }

    fn enough(&self, text: &str, shown: usize) -> bool {
        Cuts::enough(self, text, shown)
    }
}

/// Every span `values` take in `text`, read together.
fn spans_of<'v>(text: &str, values: &'v [(Zeroizing<String>, String)]) -> Vec<Span<'v>> {
    Substitution::new(
        values
            .iter()
            .map(|(v, n)| (v.as_str(), n.as_str()))
            .collect(),
    )
    .spans(text)
}

/// Whether a cut at `at` falls at whitespace or an end: a value with no
/// whitespace in it never spans it.
fn at_edge(text: &str, at: usize) -> bool {
    at == 0
        || at == text.len()
        || text[at..].starts_with(char::is_whitespace)
        || text[..at].ends_with(char::is_whitespace)
}

/// The greatest character boundary at or before `at`.
fn floor(text: &str, mut at: usize) -> usize {
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// The least character boundary at or after `at`.
fn ceil(text: &str, mut at: usize) -> usize {
    while !text.is_char_boundary(at) {
        at += 1;
    }
    at
}
