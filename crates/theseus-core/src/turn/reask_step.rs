//! The re-ask check (issue 73, Phase 3; `docs/design/tasking.md`): once the
//! owner has said yes to a piece of work, the agent does not ask him again
//! whether to start it.
//!
//! **Where his yes is on record.** A pursuit (Phase 2) holds it, proved: the
//! owner's own message, quoted. While one goes on (`pursuit::yes_here`), the
//! check acts on its own turns and on the conversation that opened it. Its
//! driver keeps the work moving and picks it up after a stall, a failure or a
//! restart, which is what 18 of the replay's 25 re-asks asked to be allowed to
//! do (`initiative/reask.rs` has the numbers).
//!
//! **What it does**, in a place that is not shared, with `[tasks] pursue` on
//! and the session's nudges not off, under `may_continue`, once a turn, at a
//! stop with no tool calls, first among the stop's notes: when the closing
//! words put a question or an offer to the owner (`initiative::reask`), that
//! message is held. One harness node, [`GUARD_TEXT`], and its `reask.held` row
//! in one frame, and one more model call. The held words leave the turn's
//! output and its post; where they streamed into a place already, the post
//! shows [`WITHDRAWN`] under their keys (`outbox::reply_texts`). The model
//! writes its reply again without the question and goes on, or, when its
//! question is about something his yes did not cover, answers the one word
//! [`NEW`]: that answer was the harness's, so it goes nowhere, and the held
//! message goes to him as it was (`reask.passed`). A question the turn asks
//! again after the hold goes out: the turn's last words always do.
//!
//! The stop nudge and the promise guard never act here: an open pursuit backs
//! its conversation's promises (`promise_step::behind`).

use theseus_protocol::TurnSubmitResult;

use super::promise_step::closing_of;
use super::{fact, nudge_step, Node, Result, Turn, TurnRunner};
use crate::initiative::reask::{asked, Asked};
use crate::pursuit::Pursuit;

/// The guard's author on its node.
pub const GUARD_AUTHOR: &str = "harness:reask";

/// The one note the model reads, in the harness's voice. A constant, as every
/// harness author's text is (`content::HARNESS_AUTHORS`): the question itself
/// is in the row, never in the node.
pub const GUARD_TEXT: &str = concat!(
    "[The harness: the owner already said yes to the work a pursuit carries here, and your last \
     message asks him something. If it asks whether to start, go on with or pick up that work, or \
     how to run it, it is withdrawn: write your reply again without that question, keeping \
     anything else he needs, and go on (in the pursuit's own turns, take the next step now). Ask \
     him only about what his yes did not cover: merging, installing and restarting stay his, and \
     so does a choice that changes what is built or spending past the budget. If your question is \
     about one of those or about other work, answer with the one word `new`, and your message \
     goes to him as it was. ",
    crate::content::not_for_the_person!(),
    "]"
);

/// The word that passes a held question to the owner: it is new.
pub const NEW: &str = "new";

/// What a place shows where a withdrawn message had streamed already: its
/// post's part under the same key edits the streamed text (the Discord
/// binding's live messages, which a post edits and nothing deletes).
pub const WITHDRAWN: &str = "*(Withdrawn: it asked again about work you had already said yes to.)*";

/// Whether the words the model answered the guard with pass the question on:
/// none at all, or [`NEW`] alone, its marks aside (`` `new`. ``).
pub fn passes(answer: &str) -> bool {
    let w = answer.trim_matches(|c: char| !c.is_alphanumeric());
    w.is_empty() || w.eq_ignore_ascii_case(NEW)
}

/// What the turn holds of the check: the message it held, once a turn.
#[derive(Default)]
pub(super) struct Held {
    guard: Option<Guarded>,
}

/// A held message: what asked, its loop, its words and its entries of the
/// post, kept to put back if the model passes it.
struct Guarded {
    asked: Asked,
    loop_index: u32,
    /// Where its words began in the output, and the words, the break before
    /// them included.
    from: usize,
    words: String,
    said: Vec<(u32, String)>,
    /// The turn's tool calls when it was held: an answer after another call
    /// passes nothing.
    calls: u32,
}

impl Held {
    /// The loop a post shows withdrawn: the held one, unless it was passed
    /// on at the turn's end (`reask_end` takes it then).
    pub(super) fn withdrawn(&self) -> Option<u32> {
        self.guard.as_ref().map(|g| g.loop_index)
    }
}

impl TurnRunner {
    /// At a stop, before the stop's other notes: true when the turn goes on
    /// once more because its closing words asked the owner something while a
    /// pursuit carries his yes. `i` is the loop's index.
    pub(super) fn reask_guard(&self, t: &mut Turn<'_>, i: u32) -> Result<bool> {
        if t.stop_reason != "no_tool_calls" || t.reask.guard.is_some() {
            return Ok(false);
        }
        // The words first, which read nothing: most stops ask the owner nothing.
        let Some(a) = asked(closing_of(&t.output, t.promise.closing)) else {
            return Ok(false);
        };
        if !self.reask_here(t)? {
            return Ok(false);
        }
        let Some(p) = crate::pursuit::yes_here(t.tc.store, t.tc.session_id)? else {
            return Ok(false);
        };
        if !self.may_continue(t)? {
            return Ok(false);
        }
        Self::hold_reask(t, a, &p, i)?;
        Ok(true)
    }

    /// Whether the check acts on this turn at all: pursuits on, a place that is
    /// not shared, and a session that did not turn its nudges off.
    fn reask_here(&self, t: &Turn<'_>) -> Result<bool> {
        if !self.cfg.tasks.pursue || t.tc.class == crate::places::PlaceClass::Shared {
            return Ok(false);
        }
        let key = nudge_step::session_key(t.tc.session_id);
        let own: Option<serde_json::Value> = t.tc.store.get_meta(&key)?;
        Ok(!own.is_some_and(|v| v["on"] == false))
    }

    /// The hold: its row and its node in one frame (the row waits for the
    /// node's), the held words out of the output and the post, and the turn
    /// goes on.
    fn hold_reask(t: &mut Turn<'_>, a: Asked, p: &Pursuit, i: u32) -> Result<()> {
        t.record(&fact::initiative::ReaskHeld {
            said: &a.said,
            form: a.form,
            loop_index: i,
            pursuit: &p.short(),
            yes_at_ms: p.yes.at_ms,
        });
        let node = Node::relayed(
            t.tc.session_id,
            Some(t.tc.turn_id),
            crate::node::Origin::Harness,
            GUARD_AUTHOR,
            GUARD_TEXT,
        );
        t.tc.store.append(&[node.record()?])?;
        nudge_step::relayed(t, &node);
        t.nudge.went_on();
        // plain cut: the turn's own output at the closing words' mark, where the held message began
        let from = t
            .output
            .floor_char_boundary(t.promise.closing.min(t.output.len()));
        let words = t.output.split_off(from);
        let said = t.said.iter().filter(|(l, _)| *l == i).cloned().collect();
        t.said.retain(|(l, _)| *l != i);
        t.reask.guard = Some(Guarded {
            asked: a,
            loop_index: i,
            from,
            words,
            said,
            calls: t.tool_calls,
        });
        t.stop_reason.clear();
        Ok(())
    }

    /// At the turn's end, before its promise is read and its post staged: a
    /// held message the model passed on (`new`, or no words, and no call
    /// since) comes back as it was, and the answer leaves the output and the
    /// post; `reask.passed` says so. Otherwise the held words stay out.
    pub(super) fn reask_end(t: &mut Turn<'_>, result: &mut TurnSubmitResult) {
        let Some(g) = t.reask.guard.as_ref() else {
            return;
        };
        let out = &mut result.output;
        let at = out.floor_char_boundary(g.from.min(out.len()));
        let ended = result.stop_reason == "no_tool_calls";
        if !(ended && t.tool_calls == g.calls && passes(&out[at..])) {
            return;
        }
        let Some(g) = t.reask.guard.take() else {
            return;
        };
        // plain cut: the turn's own output where the answer to the guard began; no value is cut
        out.truncate(at);
        out.push_str(&g.words);
        t.said.retain(|(l, _)| *l < g.loop_index);
        t.said.extend(g.said);
        t.promise.closing = at;
        t.record(&fact::initiative::ReaskPassed {
            said: &g.asked.said,
            loop_index: g.loop_index,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_new_or_nothing_passes_the_question_on() {
        for a in ["new", "`new`.", " New ", "", "**new**"] {
            assert!(passes(a), "{a:?}");
        }
        for a in [
            "The pursuit is on item 3; its line will say when it is done.",
            "new work: should I also refactor the reader?",
            "none",
        ] {
            assert!(!passes(a), "{a:?}");
        }
    }

    #[test]
    fn the_guard_says_whose_it_is_and_how_to_pass() {
        assert!(GUARD_TEXT.starts_with("[The harness:"));
        assert!(GUARD_TEXT.contains(crate::content::NOT_FOR_THE_PERSON));
        assert!(GUARD_TEXT.contains("the one word `new`"));
        assert!(GUARD_TEXT.ends_with(']'));
    }
}
