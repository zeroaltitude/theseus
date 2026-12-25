//! The stop nudge (theseus-fh0u; the owner's D8): a turn the baseline ends
//! with no tool calls is judged at its stop (`stop_step`). When its last
//! message announced work still to come (`announced_unfinished` in its act
//! band), the turn goes on once: one line in the harness's own voice, a
//! harness node the model reads as the user's (as a wake's), and its
//! `turn.nudged` row, in one frame, then one more model call in the same
//! turn. At most one nudge a turn: a nudged turn that stops again ends, and
//! its end lands `loop.v1`'s `nudge_loop` event for its rollback rule.
//!
//! Never sent: in a shared place (no nudging where others read), with the
//! switch off (`[judge] stop_nudge`, or the session's own, `session.nudge`), while a job of the turn still runs
//! (its end comes to the turn; the turn is waiting, not stopped), at a
//! strict loop cap, and with no answer of the judge's. Nor when what the turn started already
//! backs what it said (issue 79; the promise rule's `behind`): a wake, watch,
//! task or routine it set and still there, a wake it moved, a question of it
//! waiting, a job of it still running. On 2026-12-05 a turn that had set its
//! wake was nudged here and sent its reply twice. Its last stop is then
//! judged after the turn, in shadow, as any stop not asked live is.

use theseus_judge::learn::CanaryEvent;
use theseus_protocol::nudge::TurnNudge;

use super::*;
use crate::judge::stop::StopVerdict;

/// The nudge's author on its node.
pub const NUDGE_AUTHOR: &str = "harness:stop_nudge";

/// The one line the model reads, in the harness's voice.
pub const NUDGE_TEXT: &str = concat!(
    "[The harness: your last message said more work follows, and this \
     turn would end here. Continue, or say that you are done. ",
    crate::content::not_for_the_person!(),
    "]"
);

/// The session's own switch: META `stop_nudge.<session>`, `{"on": false}`
/// to keep its turns from the nudge (`session.nudge`).
pub fn session_key(session_id: &str) -> String {
    format!("stop_nudge.{session_id}")
}

/// What the turn holds of its stops' verdicts and its nudge.
#[derive(Default)]
pub(super) struct Nudge {
    /// The last loop whose stop was judged live, so the turn's end does not
    /// judge that one again.
    asked: Option<u32>,
    /// The nudge sent: what the result says, the turn's tool calls before
    /// it, and the stopped answer's text.
    sent: Option<(TurnNudge, u32, String)>,
    /// The nudged turn's end was told to the ladder.
    landed: bool,
    /// What the judge said of the last stop it was asked about: its loop, the answer, the message it read, and the
    /// turn's tool calls by then.
    seen: Option<(u32, StopVerdict, String, u32)>,
}

impl Nudge {
    /// Loop `i`'s stop was asked about.
    pub(super) fn asked(&mut self, i: u32) {
        self.asked = Some(i);
    }

    /// What came back for loop `i`'s stop, which said `said`: none when no answer came in time.
    pub(super) fn seen(&mut self, i: u32, v: Option<StopVerdict>, said: String, calls: u32) {
        self.seen = v.map(|v| (i, v, said, calls));
    }

    /// The message the judge read last, and what it said of it, while the turn has said and done nothing since.
    pub(super) fn standing(&self, output: &str, calls: u32) -> Option<(&StopVerdict, &str)> {
        (self.seen.as_ref())
            .filter(|(_, _, said, by)| *by == calls && output.trim_end().ends_with(said.as_str()))
            .map(|(_, v, said, _)| (v, said.as_str()))
    }

    /// Whether loop `i`'s stop was judged live: the turn's end judges no
    /// stop twice.
    pub(super) fn judged(&self, i: u32) -> bool {
        self.asked == Some(i)
    }

    /// The live verdict on loop `i`'s stop, if one came.
    pub(super) fn seen_at(&self, i: u32) -> Option<&StopVerdict> {
        self.seen
            .as_ref()
            .filter(|(at, ..)| *at == i)
            .map(|(_, v, ..)| v)
    }

    /// The stop nudge went on once this turn: no end note after it.
    pub(super) fn sent(&self) -> bool {
        self.sent.is_some()
    }

    /// The result's `nudged`: `acted` when the model called a tool after it.
    pub(super) fn result(&self, tool_calls: u32) -> Option<TurnNudge> {
        self.sent.as_ref().map(|(n, before, _)| TurnNudge {
            acted: tool_calls > *before,
            ..n.clone()
        })
    }
}

impl TurnRunner {
    /// After a loop the Advancer ended: true when the turn goes on once more,
    /// nudged. `i` is the loop's index.
    pub(super) fn stop_nudge(&self, t: &mut Turn<'_>, i: u32) -> Result<bool> {
        if t.nudge.sent.is_some() {
            self.nudged_turn_ended(t);
            return Ok(false);
        }
        let Some(v) = t.nudge.seen_at(i).filter(|v| v.acts).cloned() else {
            return Ok(false);
        };
        if t.stop_reason != "no_tool_calls" || !self.may_nudge(t)? {
            return Ok(false);
        }
        let (sid, turn_id) = (t.tc.session_id, t.tc.turn_id);
        let nudge = TurnNudge {
            judgment: v.judgment,
            by: v.by.unwrap_or_default(),
            p: v.p.unwrap_or_default(),
            loop_index: i,
            acted: false,
        };
        // The row and the node, in one frame: the row waits for the node's.
        t.record(&fact::turn::TurnNudged { nudge: &nudge });
        let node = Node::relayed(
            sid,
            Some(turn_id),
            crate::node::Origin::Harness,
            NUDGE_AUTHOR,
            NUDGE_TEXT,
        );
        t.tc.store.append(&[node.record()?])?;
        relayed(t, &node);
        let before = t.last.as_ref().map(|r| r.text.clone()).unwrap_or_default();
        t.nudge.sent = Some((nudge, t.tool_calls, before));
        t.stop_reason.clear();
        Ok(true)
    }
}

/// A node a turn relayed into its own transcript: announced as any written
/// node is, and, when it is a harness nudge ([`crate::content::harness_nudge`]),
/// noted on the turn, so the loop that answers it is the harness's business
/// and not the person's (theseus-emqbm). Every nudge's write site calls this
/// instead of `TurnCtx::node_written`, so the list in `content.rs` is the one
/// rule; turn.rs is at its line ceiling, so it lives here.
///
/// A flag a turn sets and never takes dies with the `Turn`, which is per-turn
/// state: `t.nudged` is cleared only by the take in `call_model`, so a turn that
/// writes a nudge and ends with no further model call leaves it set, harmlessly.
pub(super) fn relayed(t: &mut Turn<'_>, node: &Node) {
    t.tc.node_written(node);
    t.nudged |= crate::content::harness_nudge(node.origin, node.author.as_deref());
}

impl TurnRunner {
    /// `loop.v1`'s mark at the turn's end (23b), unless the turn's last stop
    /// was judged live at the stop.
    pub(super) fn mark_end(&self, t: &mut Turn<'_>, result: &TurnSubmitResult) {
        let (task, judged) = (
            t.tc.task.is_some(),
            t.nudge.judged(t.loops.saturating_sub(1)),
        );
        self.judge.mark_turn_end(&mut t.trace, result, task, judged);
    }

    /// Whether this stop may go on at all, whoever asks: never in a shared
    /// place, at a strict loop cap, or while a job of the turn runs (its end
    /// comes to the turn; the turn is waiting, not stopped). The stop nudge
    /// and the end note both ask it.
    pub(super) fn may_continue(&self, t: &Turn<'_>) -> Result<bool> {
        if t.tc.class == crate::places::PlaceClass::Shared {
            return Ok(false);
        }
        if t.target.on_max_loops != crate::config::MaxLoopsMode::Notify
            && t.loops >= t.target.max_loops
        {
            return Ok(false);
        }
        Ok(self.jobs_outstanding(t.tc.execution_id, &t.background)? == 0)
    }

    /// Whether this stop may be nudged at all, before anything is asked.
    fn may_nudge(&self, t: &Turn<'_>) -> Result<bool> {
        if !self.judge.config().stop_nudge {
            return Ok(false);
        }
        let own: Option<Value> = t.tc.store.get_meta(&session_key(t.tc.session_id))?;
        if own.is_some_and(|v| v["on"] == false) {
            return Ok(false);
        }
        Ok(self.may_continue(t)? && self.behind(t)?.is_none())
    }

    /// A nudged turn ended: `loop.v1`'s `nudge_loop` rule counts it (a
    /// nudged turn that made no new call and said the same again rolls the
    /// pack back). Off the worker: the event is a frame of its own.
    fn nudged_turn_ended(&self, t: &mut Turn<'_>) {
        let Some((_, before, said)) = t.nudge.sent.as_ref().filter(|_| !t.nudge.landed) else {
            return;
        };
        t.nudge.landed = true;
        let event = CanaryEvent::NudgedTurnEnded {
            task: t.tc.turn_id.into(),
            new_tool_calls: t.tool_calls.saturating_sub(*before),
            final_before: said.clone(),
            final_after: t.last.as_ref().map(|r| r.text.clone()).unwrap_or_default(),
        };
        let judge = self.judge.clone();
        tokio::task::spawn_blocking(move || judge.land(crate::judge::LOOP_PACK, event));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The last message the judge read stands however many notes got nothing back, until the turn says or does
    /// something.
    #[test]
    fn a_message_stands_until_the_turn_says_or_does_more() {
        let mut n = Nudge::default();
        let v = StopVerdict {
            acts: true,
            ..Default::default()
        };
        n.seen(3, Some(v), "Next come the totals.".into(), 2);
        assert_eq!(
            n.standing("Read it.\n\nNext come the totals.\n\n", 2)
                .unwrap()
                .1,
            "Next come the totals."
        );
        assert!(n.standing("Next come the totals.", 3).is_none(), "it acted");
        let more = "Next come the totals.\n\nThey add up.";
        assert!(n.standing(more, 2).is_none(), "it spoke");
        n.seen(4, None, "Nobody read this.".into(), 2);
        assert!(n.standing("Nobody read this.", 2).is_none());
    }
}
