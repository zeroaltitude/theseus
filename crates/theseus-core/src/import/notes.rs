//! The owner's say over an agent's own notes (row B4; issue 127): none enters memory without it. For the folders his
//! settings name it stands (`notes_sync`, which the daemon reads by itself). For any other it is given in person each
//! time: `theseus import notes --write` from his own terminal, or his press of Approve on the `import_notes` tool's card.
//! With it every note of the directory goes in as it is. Which of them are worth keeping (a rule, how something is set up)
//! and which only tell of one day's work, the judge says at night ([`crate::memory_pass::night`]); until issue 174's number
//! 9 a list of words decided it here, before the write.
//!
//! Who enforces it: [`Gate`], at `import.episodes` (`write::import_batch_gated`), in the daemon. Nothing a client sends
//! goes round it, and the gateless call sites get [`Gate::off`], so a caller that says nothing writes no note.

use super::episode::{Episode, NOTES_SOURCE};

/// The owner's say, as the import reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Gate {
    said: bool,
}

impl Gate {
    /// No say: every `agent-notes` episode is refused, which is the preview. It is what every
    /// caller without the owner's say gets, so the safe state is the one nobody has to remember.
    pub fn off() -> Self {
        Self::default()
    }

    /// The owner's say, given in person (issue 127).
    pub fn open() -> Self {
        Self { said: true }
    }
}

/// Why `e` is not written now, or `None` when it may be. Only an `agent-notes` episode is this gate's business: every
/// other source passes untouched, so it cannot hold up the OpenClaw sync or a harness import.
pub fn refused(e: &Episode, gate: &Gate) -> Option<String> {
    (e.source == NOTES_SOURCE && !gate.said).then(|| {
        format!(
            "{}: a preview: no agent note is written without the owner's say (`theseus import notes --write` from his \
             own terminal, or his press on the import_notes card)",
            e.place.name.as_deref().unwrap_or("a note")
        )
    })
}
