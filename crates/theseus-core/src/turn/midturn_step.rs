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
//! a `proc.run` step goes to the background (`steps.rs`). Any other call goes on
//! behind the turn once it has had three seconds, and what the response had left
//! is not started (`toolrun/behind.rs`).

use std::time::Instant;

use super::*;
use crate::toolrun::waits::steer::Taken;

/// The note's author on its node: a harness author, but not a nudge.
pub const NOTE_AUTHOR: &str = "harness:message_note";

/// The one line the model reads, in the harness's voice.
pub const NOTE_TEXT: &str = "[The harness: A message arrived while you worked. Answer it now in \
     one or two lines (what you are doing and how long it may take), then continue.]";

/// When the turn wrote text to the person, loop by loop.
#[derive(Default)]
pub(super) struct Heard {
    said_at: Vec<(u32, Instant)>,
    /// The note went in at this boundary: the next model call answers the
    /// owner, and is posted whatever harness nudge rides in it.
    owed: bool,
}

impl Heard {
    /// Loop `i` wrote text the person reads.
    pub(super) fn said(&mut self, i: u32) {
        self.said_at.push((i, Instant::now()));
    }

    /// Loop `i` wrote text the person reads, unless it answered a harness
    /// nudge (`quiet`: those loops' numbers), whose words are held back from him.
    pub(super) fn said_unless(&mut self, i: u32, quiet: &std::collections::BTreeSet<u32>) {
        if !quiet.contains(&i) {
            self.said(i);
        }
    }

    /// When the turn last wrote text that still stands (`said`: the turn's
    /// own list of kept loops).
    fn last_said(&self, said: &[(u32, String)]) -> Option<Instant> {
        self.said_at
            .iter()
            .filter(|(i, _)| said.iter().any(|(l, _)| l == i))
            .map(|(_, at)| *at)
            .max()
    }

    /// The next model call: whether its words are held back from the person
    /// as the answer to a harness nudge (`nudged`). The owner's message wins:
    /// a call that answers it is posted even when a nudge rides in the same
    /// request, whichever of the two was written first.
    pub(super) fn quiet(&mut self, nudged: bool) -> bool {
        // Take `owed` on every call: this call is the one that answers the
        // owner, nudge or not, and a later call's nudge must not inherit it.
        let owed = std::mem::take(&mut self.owed);
        nudged && !owed
    }

    /// Whether the owner's message in `taken` arrived after the turn's last
    /// text that still stands: `said` is the turn's own list of loops whose
    /// words were kept, so a reply a refusal retry or a guard re-ask cut does
    /// not count as having answered anyone.
    pub(super) fn owes(&mut self, taken: &Taken, said: &[(u32, String)]) -> bool {
        let last = self.last_said(said);
        self.owed = taken
            .messages()
            .any(|m| m.owner && last.is_none_or(|at| m.arrived > at));
        self.owed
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A stand-in model reads the last user text that is not the harness's, so the note is listed as the
    /// harness's (`task_graph::view::is_head`): otherwise a scripted rule matched on the owner's message
    /// reads the note instead and the turn goes off script (the acceptance journey's join, train 5).
    #[test]
    fn the_note_is_the_harness_words_to_a_stand_in() {
        assert!(crate::task_graph::view::is_head(NOTE_TEXT));
        assert!(!crate::task_graph::view::is_head("Skip berth nine."));
    }

    #[test]
    fn a_nudge_holds_back_its_answer_unless_the_owner_is_owed_one() {
        let mut h = Heard::default();
        assert!(h.quiet(true), "a nudge's answer is held back");
        assert!(!h.quiet(false), "no nudge, no quiet");
        h.owed = true;
        assert!(
            !h.quiet(true),
            "the owner's answer is posted, a nudge or not"
        );
        assert!(h.quiet(true), "and the next call's is a nudge's again");
        // The call that answers the owner carries no nudge: it still settles
        // the debt, so a later nudge's answer is held back as ever.
        h.owed = true;
        assert!(!h.quiet(false));
        assert!(h.quiet(true), "an ordinary answer settled the debt");
    }

    #[test]
    fn a_reply_the_turn_cut_is_no_answer() {
        let mut h = Heard::default();
        assert!(h.last_said(&[]).is_none());
        h.said(0);
        let first = h.said_at[0].1;
        std::thread::sleep(std::time::Duration::from_millis(5));
        h.said(2);
        let both = vec![(0, "a".to_string()), (2, "b".to_string())];
        assert!(h.last_said(&both).unwrap() > first);
        // Loop 2's words were cut (a retry, a re-ask): only loop 0 stands.
        let kept = vec![(0, "a".to_string())];
        assert_eq!(h.last_said(&kept), Some(first));
        assert!(
            h.last_said(&[]).is_none(),
            "nothing stands, nothing was said"
        );
    }
}
