//! The note for a message that arrived while the turn worked (issue 84). On
//! 2026-12-07 the owner's message came while a turn waited on a long test
//! job; the wait returned early, the turn read the message, looked at the
//! job, waited again, and wrote no text for minutes. The steer
//! (`steer_step.rs`) already puts the message in front of the model at the
//! next loop boundary; this is the line beside it that says what to do with
//! it: answer now, in a line or two, and go on.
//!
//! The rule, at the boundary where `steer_in` writes the messages it took:
//! when one of them is the owner's, and arrived after the turn last wrote
//! text to him, the same frame also carries one harness node, [`NOTE_TEXT`].
//!
//! - **Once per arrival.** The queue gives each message up once, so a message
//!   is noted at the boundary that takes it and never again; a boundary that
//!   takes several owner messages writes one note for them.
//! - **Not when the turn already wrote text.** A message that arrived while a
//!   model call ran, whose words were written after it came, has had text
//!   since: the turn does not ask for another.
//! - **Not for anyone else.** A collaborator's message joins the turn as it
//!   did and is no one the turn owes a line to in the owner's name.
//! - **It ends nothing.** The note is the one node and nothing more: it does not
//!   stop the turn, cancel a job (a build in the background runs on), or move
//!   the route. The reply to it is an ordinary loop's words, posted to the
//!   place as any are; the note is deliberately NOT one of the harness
//!   nudges (`content::HARNESS_NUDGE_AUTHORS`), whose answers are held back
//!   from the person, since this one's whole purpose is that the owner reads
//!   the answer.
//!
//! Waits that start with a message already queued do not wait: `job.wait` and
//! `time.wait` return at once (`toolrun/waits/steer.rs`, `Watch::raised`), and
//! a `proc.run` step goes to the background (`steps.rs`), which is the rest of
//! what OpenClaw's skipped-tail rule does for a long tool.

use std::time::Instant;

use super::*;
use crate::toolrun::waits::steer::Taken;

/// The note's author on its node: a harness author, but not a nudge.
pub const NOTE_AUTHOR: &str = "harness:message_note";

/// The one line the model reads, in the harness's voice.
pub const NOTE_TEXT: &str = "[The harness: A message arrived while you worked. Answer it now in \
     one or two lines (what you are doing and how long it may take), then continue.]";

/// When the turn last wrote text to the person.
#[derive(Default)]
pub(super) struct Heard {
    said_at: Option<Instant>,
}

impl Heard {
    /// A loop wrote text the person reads.
    pub(super) fn said(&mut self) {
        self.said_at = Some(Instant::now());
    }

    /// Whether the owner's message in `taken` arrived after the turn's last text.
    pub(super) fn owes(&self, taken: &Taken) -> bool {
        taken
            .messages()
            .any(|m| m.owner && self.said_at.map_or(true, |at| m.arrived > at))
    }
}

/// The note, as a node of `t`'s turn; the caller appends it in the steer's frame.
pub(super) fn note(t: &Turn<'_>) -> Node {
    Node::relayed(
        t.tc.session_id,
        Some(t.tc.turn_id),
        crate::node::Origin::Harness,
        NOTE_AUTHOR,
        NOTE_TEXT,
    )
}
