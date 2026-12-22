//! Where a plan may cut text it puts in its summary, and what a reader that
//! numbers lines masks first. The runtime sets a call's cut
//! ([`ToolCtx::cut`](crate::ToolCtx)) so that it never falls inside a value
//! the runtime knows. It can only place a cut in text the plan already holds
//! (it returns a piece of that text and nothing else), and mask such text
//! ([`Cut::mask`]): it returns the text with each value it knows replaced,
//! and where each replacement is, never a value.

use std::borrow::Cow;
use std::sync::Arc;

/// Places a cut in text: a head, or the first line; and masks text a reader
/// is about to number.
pub trait Cut: Send + Sync {
    /// `text`'s first `max` characters, ending earlier where a cut there
    /// would fall inside a known value, and whether anything was cut.
    fn head<'t>(&self, text: &'t str, max: usize) -> (&'t str, bool);

    /// The text's first line that is not blank, trimmed: whole when it has
    /// at most `max` characters, else a head of at most `keep` characters
    /// that ends earlier as [`Cut::head`] does; and whether it was cut.
    fn first_line<'t>(&self, text: &'t str, max: usize, keep: usize) -> (&'t str, bool);

    /// `text` with every value the runtime knows replaced by its stand-in
    /// (`[redacted:<name>]`), in every form the exits find it in, but with
    /// each line break inside a value kept and a stand-in on each of its
    /// lines, so the text has the lines it had (issue 77, line 5). A reader
    /// that numbers lines masks what it shows first: a numbered row splits a
    /// value that spans lines, and the exit mask, which reads the rows, never
    /// sees it whole. With where each replaced part was and is.
    fn mask<'t>(&self, text: &'t str) -> Masked<'t>;

    /// How far a value the runtime knows reaches in text, for a reader that
    /// holds only part of a text and masks a margin around what it shows: a
    /// guide, not a bound on every form (an escape of an escape of a long value,
    /// or an escape folded over many lines, reaches further), so a reader that
    /// holds the whole text masks all of it. 0 when it knows none, and nothing
    /// is masked.
    fn reach(&self) -> usize;

    /// Whether `text`, `shown` bytes a reader shows and all of the text on one side of them that it holds, is enough: no
    /// value the runtime knows, in any form it is found in, can reach from what is shown past the text's other end.
    /// What [`Cut::reach`] cannot say of an escape of an escape or a folded one, for a reader that holds part of a text
    /// and may read on until this says yes. The two are given in one piece, since an escape may lie across their border.
    fn enough(&self, text: &str, shown: usize) -> bool {
        text.len() >= shown.saturating_add(self.reach())
    }
}

/// What [`Cut::mask`] made of a text: the text with each known value's parts
/// replaced by stand-ins, and where each replaced part was and is. Positions
/// only, never a value.
pub struct Masked<'t> {
    text: Cow<'t, str>,
    /// `[raw start, raw end, masked start, masked end]` of each replaced
    /// part, in order, none overlapping.
    parts: Vec<[usize; 4]>,
}

impl<'t> Masked<'t> {
    /// `text`, nothing replaced.
    pub fn plain(text: &'t str) -> Self {
        Self {
            text: Cow::Borrowed(text),
            parts: Vec::new(),
        }
    }

    /// A masked text, and its replaced parts as `[raw start, raw end, masked
    /// start, masked end]`, in order.
    pub fn new(text: String, parts: Vec<[usize; 4]>) -> Self {
        Self {
            text: Cow::Owned(text),
            parts,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// The greatest position of the masked text at or before its byte `at`
    /// that is not inside a stand-in: a cut there keeps each stand-in whole or
    /// leaves it out, never halved.
    pub fn back(&self, at: usize) -> usize {
        match self.parts.partition_point(|p| p[2] < at) {
            0 => at,
            i => {
                let [_, _, start, end] = self.parts[i - 1];
                if at < end {
                    start
                } else {
                    at
                }
            }
        }
    }

    /// Where the raw text's byte `raw` is in the masked text. Inside a
    /// replaced part it is that part's end, so text that ends there holds the
    /// part's stand-in whole and never what it replaced.
    pub fn at(&self, raw: usize) -> usize {
        match self.parts.partition_point(|p| p[0] < raw) {
            0 => raw,
            i => {
                let [_, raw_end, _, masked_end] = self.parts[i - 1];
                if raw < raw_end {
                    masked_end
                } else {
                    masked_end + (raw - raw_end)
                }
            }
        }
    }
}

/// The cut where it is asked: it knows no value.
pub struct Plain;

impl Cut for Plain {
    fn head<'t>(&self, text: &'t str, max: usize) -> (&'t str, bool) {
        match text.char_indices().nth(max) {
            None => (text, false),
            Some((at, _)) => (&text[..at], true),
        }
    }

    fn first_line<'t>(&self, text: &'t str, max: usize, keep: usize) -> (&'t str, bool) {
        let Some(line) = text.lines().find(|l| !l.trim().is_empty()) else {
            return ("", false);
        };
        let line = line.trim();
        if line.chars().count() <= max {
            return (line, false);
        }
        match line.char_indices().nth(keep) {
            None => (line, false),
            Some((at, _)) => (&line[..at], true),
        }
    }

    fn mask<'t>(&self, text: &'t str) -> Masked<'t> {
        Masked::plain(text)
    }

    fn reach(&self) -> usize {
        0
    }
}

/// A call's cut: the one the runtime set, or [`Plain`].
#[derive(Clone, Default)]
pub struct Cutter(Option<Arc<dyn Cut>>);

impl Cutter {
    pub fn new(cut: Arc<dyn Cut>) -> Self {
        Self(Some(cut))
    }

    pub fn get(&self) -> &dyn Cut {
        self.0.as_deref().unwrap_or(&Plain)
    }
}

impl std::fmt::Debug for Cutter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self.0 {
            Some(_) => "Cutter(set)",
            None => "Cutter(plain)",
        })
    }
}
