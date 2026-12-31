//! What every part of `look.work` shares: one conversation's view of the whole, and the words for a place.
//!
//! **Another conversation's words** (a task's title, a question's reason, a reminder's note, a
//! routine's name) are marked as such by the part that gives them, and given, as every tool's result is
//! (`content::judges`). What Jev said of them stands on their own items and is not taken over by the
//! conversation that looks (build 316).
//!

use crate::scrub::Cuts;
use crate::Core;

/// The core, and the conversation that asks: what a part reads, and which words are its own.
pub(super) struct Reader<'a> {
    pub core: &'a Core,
    pub here: &'a str,
    /// Where the look's cuts may fall: never inside a value the scrubber knew when the call began.
    pub cuts: &'a Cuts,
}

impl<'a> Reader<'a> {
    pub(super) fn new(core: &'a Core, here: &'a str, cuts: &'a Cuts) -> Self {
        Self { core, here, cuts }
    }

    /// Where `session` speaks, as a person reads it: a bound place's name, or the CLI or the web UI
    /// with the end of the session's id.
    pub(super) fn place(&self, session: &str) -> String {
        place_words(&self.core.runner.place_name(session), self.cuts)
    }

    /// `text`, as a line of at most `max` characters.
    pub(super) fn words(&self, text: &str, max: usize) -> String {
        super::clip(text, max, self.cuts)
    }
}

/// How many characters a short field (a place's name, a tool's name, a state, a series, a span) may
/// take: each is clipped by itself, not left to the part's own cut.
pub(super) const FIELD_CHARS: usize = 80;

/// `s` as a short field: one line of at most [`FIELD_CHARS`] characters, cut at a known value's edge.
pub(super) fn field(s: &str, cuts: &Cuts) -> String {
    super::clip(s, FIELD_CHARS, cuts)
}

/// A place's name as a person reads it: the CLI or the web UI with the end of the session's id, else
/// the bound name; clipped. Either is cut at a known value's edge.
pub(super) fn place_words(name: &str, cuts: &Cuts) -> String {
    match name.strip_suffix(" on the CLI or the web UI") {
        Some(id) => format!("the CLI or the web UI (…{})", id_tail(name, id.len(), cuts)),
        None => field(name, cuts),
    }
}

/// The end of the id held by `name`'s first `end` bytes, as `crate::task::short` takes it (its last six
/// characters), its edges settled on the whole name: it starts after any known value its start would fall
/// inside, and ends before any that runs over its end. Empty when nothing is left between them.
fn id_tail<'n>(name: &'n str, end: usize, cuts: &Cuts) -> &'n str {
    let start = name[..end]
        .char_indices()
        .rev()
        .nth(5)
        .map_or(0, |(i, _)| i);
    let (to, from) = cuts.around(name, end, start);
    name.get(from..to).unwrap_or("")
}
