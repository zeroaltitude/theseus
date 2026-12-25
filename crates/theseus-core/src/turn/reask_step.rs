//! The re-ask check (issue 73, Phase 3; `docs/design/tasking.md`): once the
//! owner has said yes to a piece of work, the agent does not ask him again
//! whether to start it.
//!
//! **Where his yes is on record.** A pursuit (Phase 2) holds it, proved: the
//! owner's own message, quoted. While one goes on (`pursuit::going_here`), the
//! check acts on its own turns and on the conversation that opened it. Its
//! driver keeps the work moving and picks it up after a stall, a failure or a
//! restart, which is what 18 of the replay's 25 re-asks asked to be allowed to
//! do. A pursuit that waits on the
//! owner holds nothing: its question to him (the driver's, a card of its task,
//! a budget question) or his pause is the open one, and a reply that relays it
//! asks nothing again.
//!
//! **What it does**, in a place that is not shared, with `[tasks] pursue` on
//! and the session's nudges not off, under `may_continue`, once a turn, at a
//! stop with no tool calls, first among the stop's notes: when the judge says
//! that the stop's message asks him again for the go-ahead he gave
//! (`asks_again`, `stop_step`), the message of the loop that just answered is held. One harness node, [`GUARD_TEXT`], and its `reask.held` row
//! in one frame, and one more model call. The held words leave the turn's
//! output and its post, and every place that showed them as they streamed is
//! told the loop's words are now [`WITHDRAWN`] (a second `model.answered` for
//! the loop, which a Discord place or a task's channel edits its message to).
//! The model writes its reply again without the question and goes on, or,
//! when its message asks nothing of the kind, answers the one word [`NEW`]. The
//! answer is read at the very next stop, before any other note of that stop
//! can send the turn on (review B1): passed, the held message comes back as it
//! was, in the output, the post and the places (`reask.passed`), and the `new`
//! goes nowhere. A question the turn asks again after the hold goes out: the
//! turn's last words always do.
//!
//! The stop nudge and the promise guard never act here: an open pursuit backs
//! its conversation's promises (`promise_step::behind`).

use theseus_kernel::Wake;

use super::stop_step::last_words;
use super::{fact, nudge_step, Node, Result, Turn, TurnRunner};
use crate::judge::stop::StopVerdict;
use crate::pursuit::Pursuit;

/// The guard's author on its node.
pub const GUARD_AUTHOR: &str = "harness:reask";

/// The one note the model reads, in the harness's voice. A constant, as every
/// harness author's text is (`content::HARNESS_AUTHORS`): the question itself
/// is in the row, never in the node.
pub const GUARD_TEXT: &str = concat!(
    "[The harness: the owner already said yes to the work a pursuit carries here, and your last \
     message may ask him about it again. If it asks whether to start, go on with or pick up that \
     work, or how to run it, that question is withdrawn: write your reply again without it, \
     keeping anything else he needs, and go on (in the pursuit's own turns, take the next step \
     now). Ask him only about what his yes did not cover: merging, installing and restarting stay \
     his, and so does a choice that changes what is built or spending past the budget. If your \
     message asks nothing of that kind (no question to him, or only one about what his yes did not \
     cover or about other work), answer with the one word `new`, and it goes to him as it was. ",
    crate::content::not_for_the_person!(),
    "]"
);

/// The word that passes a held message on to the owner as it was.
pub const NEW: &str = "new";

/// What a place shows where a withdrawn message had streamed already: the
/// loop's words, told again (`model.answered`) and, in a conversation, its
/// post's part under the same key (`outbox::reply_texts`).
pub const WITHDRAWN: &str = "*(Withdrawn: it asked again about work you had already said yes to.)*";

/// Whether the words the model answered the guard with pass the message on:
/// none at all, or [`NEW`] alone, its marks aside (`` `new`. ``).
pub fn passes(answer: &str) -> bool {
    let w = answer.trim_matches(|c: char| !c.is_alphanumeric());
    w.is_empty() || w.eq_ignore_ascii_case(NEW)
}

/// Whether a task waiting on `wake` waits on the owner: a card of it (an
/// `owner_ask`, an approval) or a budget question (review B3).
pub fn waits_on_owner(wake: Option<&Wake>) -> bool {
    matches!(wake, Some(Wake::Confirm { .. } | Wake::Budget { .. }))
}

/// Where the asking loop's words begin in the turn's output, the break before
/// them included: the output ends with them, since the loop that just answered
/// wrote last. None when it does not (then nothing is held).
fn held_from(output: &str, text: &str) -> Option<usize> {
    let at = output.len().checked_sub(text.len())?;
    // plain cut: a boundary check on the turn's own output, nothing is cut or shown
    if text.is_empty() || !output.is_char_boundary(at) || &output[at..] != text {
        return None;
    }
    Some(match output[..at].strip_suffix("\n\n") {
        Some(before) => before.len(),
        None => at,
    })
}

/// What he said yes to, as the judge reads it: the work, his words, the proposal they answered, and what his yes
/// left out.
pub(super) fn agreed(p: &Pursuit) -> String {
    let mut out = format!("{}\nHis words: {}", p.title, p.yes.quote);
    for (what, text) in [
        ("He answered this", &p.yes.proposal),
        ("Not covered", &p.scope),
    ] {
        if let Some(t) = text {
            out.push_str(&format!("\n{what}: {t}"));
        }
    }
    out
}

/// What the turn holds of the check, once a turn.
#[derive(Default)]
pub(super) struct Held {
    /// The pursuit that carries his yes at the stop being read, when the check may act there.
    pub(super) pursuit: Option<Pursuit>,
    /// The guard was sent this turn.
    spent: bool,
    /// The held message, while it stays withdrawn.
    guard: Option<Guarded>,
}

/// A held message: its end and what the judge said of it, its loop, its words and its entries of the
/// post, kept to put back if the model passes it on.
struct Guarded {
    asked: String,
    verdict: StopVerdict,
    loop_index: u32,
    /// Where its words began in the output, the words (the break before them
    /// included), and the loop's own text, as the places were told it.
    from: usize,
    /// Where the closing words began when it was held, for a pass to put back.
    closing: usize,
    words: String,
    text: String,
    said: Vec<(u32, String)>,
    /// The turn's tool calls when it was held: an answer after another call
    /// passes nothing.
    calls: u32,
    /// The answer was read, at the first stop after the hold.
    read: bool,
}

impl Held {
    /// The loop a post shows withdrawn: the held one, unless it was passed on.
    pub(super) fn withdrawn(&self) -> Option<u32> {
        self.guard.as_ref().map(|g| g.loop_index)
    }
}

impl TurnRunner {
    /// At a stop, before the stop's other notes: true when the turn goes on
    /// once more because the stop's own message asked the owner something
    /// while a pursuit carries his yes. At the first stop after that hold, the
    /// model's answer is read instead, and nothing else is done. `i` is the
    /// loop's index.
    ///
    /// The stop's own message is the loop that just answered, whose words are
    /// the output's last: each stop's message is read at its own stop, this
    /// check first, so no question waits for a later one. An end note's answer
    /// is no harness nudge and does not move the closing words' mark, so those
    /// can span two loops; the hold takes the asking loop's words alone.
    pub(super) fn reask_guard(&self, t: &mut Turn<'_>, i: u32) -> Result<bool> {
        if t.stop_reason != "no_tool_calls" {
            return Ok(false);
        }
        let Some(v) = t.nudge.seen_at(i).filter(|v| v.asks_again).cloned() else {
            return Ok(false);
        };
        let Some(p) = t.reask.pursuit.take().filter(|_| !t.reask.spent) else {
            return Ok(false);
        };
        let text = t.last.as_ref().map(|r| r.text.as_str()).unwrap_or_default();
        let Some(from) = held_from(&t.output, text) else {
            return Ok(false);
        };
        if !self.may_continue(t)? {
            return Ok(false);
        }
        Self::hold_reask(t, v, &p, (i, from))?;
        Ok(true)
    }

    /// The pursuit that carries the owner's yes here, when the check may act on this stop: one goes on, none of
    /// them waits on him, and no message of the turn was held yet.
    pub(super) fn yes_carried(&self, t: &Turn<'_>) -> Result<Option<Pursuit>> {
        if t.reask.spent || t.stop_reason != "no_tool_calls" || !self.reask_here(t)? {
            return Ok(None);
        }
        let going = crate::pursuit::going_here(t.tc.store, t.tc.session_id)?;
        for q in &going {
            if self.pursuit_waits_on_owner(t, q)? {
                return Ok(None);
            }
        }
        Ok(going.into_iter().next())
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

    /// Whether pursuit `p` waits on the owner now, though its record says it
    /// goes on (review B3): its task held by his pause, or waiting on a card of
    /// it or a budget question.
    fn pursuit_waits_on_owner(&self, t: &Turn<'_>, p: &Pursuit) -> Result<bool> {
        if self.task_paused(&p.session) {
            return Ok(true);
        }
        let e = t.tc.kernel.execution(&p.execution)?;
        Ok(e.is_some_and(|e| waits_on_owner(e.wake.as_ref())))
    }

    /// The hold: its row and its node in one frame (the row waits for the
    /// node's), the held words out of the output and the post, the places told
    /// they are withdrawn, and the turn goes on.
    fn hold_reask(
        t: &mut Turn<'_>,
        verdict: StopVerdict,
        p: &Pursuit,
        (i, from): (u32, usize),
    ) -> Result<()> {
        // plain cut: the turn's own output where the asking loop's words began (`held_from`)
        let asked = last_words(&t.output[from..]);
        t.record(&fact::initiative::ReaskHeld {
            said: &asked,
            judgment: &verdict.judgment,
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
        // plain cut: the turn's own output where the asking loop's words began (`held_from`)
        let words = t.output.split_off(from);
        let said = t.said.iter().filter(|(l, _)| *l == i).cloned().collect();
        t.said.retain(|(l, _)| *l != i);
        let text = t.last.as_ref().map(|r| r.text.clone()).unwrap_or_default();
        t.record(&fact::initiative::LoopRetold {
            turn_id: t.tc.turn_id,
            loop_index: i,
            text: WITHDRAWN,
        });
        t.reask.spent = true;
        t.reask.guard = Some(Guarded {
            asked,
            verdict,
            loop_index: i,
            from,
            closing: t.promise.closing.min(from),
            words,
            text,
            said,
            calls: t.tool_calls,
            read: false,
        });
        t.stop_reason.clear();
        Ok(())
    }

    /// The first stop after the hold, loop `i`, before any other note of it (review
    /// B1): the model passed the message on (`new`, or no words, and no call
    /// since), so it comes back as it was, in the output, the post and the
    /// places, `reask.passed` says so, and the answer is out of all three;
    /// otherwise the held words stay out.
    pub(super) fn reask_answered(t: &mut Turn<'_>, i: u32) {
        let stopped = t.stop_reason == "no_tool_calls";
        let Some(g) = t.reask.guard.as_mut().filter(|g| stopped && !g.read) else {
            return;
        };
        g.read = true;
        // plain cut: the turn's own output from where the asking loop's words began; no value is cut
        let at = t.output.floor_char_boundary(g.from.min(t.output.len()));
        if t.tool_calls != g.calls || !passes(&t.output[at..]) {
            return;
        }
        let Some(g) = t.reask.guard.take() else {
            return;
        };
        // plain cut: the turn's own output where the answer to the guard began; no value is cut
        t.output.truncate(at);
        t.output.push_str(&g.words);
        t.said.retain(|(l, _)| *l < g.loop_index);
        t.said.extend(g.said);
        t.promise.closing = g.closing;
        // The message is the turn's last again, and what the judge said of it stands.
        t.nudge.seen(i, Some(g.verdict), g.words, t.tool_calls);
        t.record(&fact::initiative::ReaskPassed {
            said: &g.asked,
            loop_index: g.loop_index,
        });
        t.record(&fact::initiative::LoopRetold {
            turn_id: t.tc.turn_id,
            loop_index: g.loop_index,
            text: &g.text,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_new_or_nothing_passes_the_message_on() {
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

    /// The asking loop's words are the output's last, the break before them
    /// included; anything else is not held.
    #[test]
    fn the_held_words_are_the_asking_loops_alone() {
        assert_eq!(
            held_from("Item 4 is written.\n\nWant more?", "Want more?"),
            Some(18)
        );
        assert_eq!(held_from("Want more?", "Want more?"), Some(0));
        assert_eq!(
            held_from("Item 4 is written.\n\nWant more?", "Other?"),
            None
        );
        assert_eq!(held_from("", ""), None);
    }

    /// A card of the task or a budget question waits on the owner; its own
    /// input, a due time or a job's action does not (review B3).
    #[test]
    fn a_card_or_a_budget_question_waits_on_the_owner() {
        let confirm = Wake::Confirm {
            confirm_id: "cnf_1".into(),
        };
        let budget = Wake::Budget {
            correlation_id: "cor_1".into(),
        };
        assert!(waits_on_owner(Some(&confirm)) && waits_on_owner(Some(&budget)));
        for w in [Wake::Input, Wake::DueAt { at_ms: 1 }] {
            assert!(!waits_on_owner(Some(&w)), "{w:?}");
        }
        assert!(!waits_on_owner(None));
    }
}
