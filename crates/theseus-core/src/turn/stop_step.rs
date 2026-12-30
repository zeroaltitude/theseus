//! A turn's stop (issue 174): the one ask about its last message, and the notes that may send the turn on.
//!
//! A loop whose answer calls no tool would end the turn. Before it does, the judge is asked once about the turn's
//! closing words (`judge/stop.rs`, the loop pack): do they promise work not done, ask the person again for a yes
//! he gave, or leave a doubt the turn could settle itself? No list of phrases reads them. What follows each
//! answer is its own step's, in this order, and the first that acts sends the turn on once:
//!
//! 0. a message of his that the turn has written nothing after (`beside_step::owes_him`, build 314);
//! 1. a question he already answered, while a pursuit carries his yes (`reask_step`);
//! 2. an edit's errors nobody has read, and a task's own open steps (`edit_errors_step`, `open_steps_step`);
//! 3. the stop nudge, for a promise (`nudge_step`);
//! 4. the end note, the doubt, the deliverable (`end_note_step`, `close_out_step`);
//! 5. the promise rule: a promise still made is held once, then gets a wake (`promise_step`).
//!
//! **Asked:** at every stop in a place that is not shared, with words to read, one ask a stop. The turn waits for
//! the answer at most `judge::stop::WAIT`. **No answer** (Jev down, late, switched off): nothing is held and the
//! turn ends as it would have.

use super::progress_step::PROGRESS_STOP;
use super::*;
use crate::judge::stop::StopVerdict;

/// The most a row, a line and a wake quote of a message's last words, in characters.
pub const SAID_CHARS: usize = 200;

/// The closing words of `output`, from `from` (a stale mark reads from the nearest character before it): what the
/// turn wrote after its last tool call and after the last harness note it answered.
pub(super) fn closing_of(output: &str, from: usize) -> &str {
    // plain cut: the judge's input, scrubbed as it is built; what a row quotes of it is cut by `last_words`
    output[output.floor_char_boundary(from.min(output.len()))..].trim()
}

/// A message, its spaces collapsed and its last stop gone, whole or at most [`SAID_CHARS`] of its end: what a row, a line
/// and a wake quote of a message the judge read. Which of its sentences made the judge say so, nobody knows.
pub(super) fn last_words(text: &str) -> String {
    let last = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let last = last.trim_end_matches(['.', '!']).to_string();
    match crate::scrub::safe::tail(&last, SAID_CHARS - 1) {
        (_, false) => last,
        (end, true) => format!("…{}", end.trim_start()),
    }
}

impl TurnRunner {
    /// After loop `i`, which would end the turn: whether it goes on once more.
    pub(super) async fn at_stop(&self, t: &mut Turn<'_>, i: u32) -> Result<bool> {
        // The answer to a held message, before anything else of this stop is read.
        Self::reask_answered(t, i);
        self.ask_stop(t, i).await?;
        Ok(Self::owes_him(t)?
            || self.reask_guard(t, i)?
            || self.edit_errors(t).await?
            || self.open_steps(t)?
            || self.stop_nudge(t, i)?
            || self.end_note(t, i)?
            || self.doubt_note(t, i)?
            || self.deliverable_note(t, i)?
            || self.promise_guard(t, i)?)
    }

    /// Ask the judge about this stop, and keep what it says for the steps after it (`Nudge::seen_at`).
    async fn ask_stop(&self, t: &mut Turn<'_>, i: u32) -> Result<()> {
        // An answer cut at a cap is read too: nothing sends that turn on, and what it promised is still counted.
        let stopped = matches!(
            t.stop_reason.as_str(),
            "no_tool_calls" | PROGRESS_STOP | "max_tokens" | WINDOW_EXCEEDED
        );
        if !stopped
            || t.nudge.seen_at(i).is_some()
            || t.tc.class == crate::places::PlaceClass::Shared
            || self.judge.jev_unreachable()
            || t.promise.declined(t.tool_calls, &t.output)
        {
            return Ok(());
        }
        let said = closing_of(&t.output, t.promise.closing).to_string();
        let (sid, turn_id) = (t.tc.session_id, t.tc.turn_id);
        if said.is_empty() {
            return Ok(());
        }
        let Some(d) = self.judge.plan_stop(sid) else {
            return Ok(());
        };
        t.reask.pursuit = self.yes_carried(t)?;
        let end = crate::judge::LoopEnd {
            session_id: sid.into(),
            execution_id: t.tc.execution_id.into(),
            turn_id: turn_id.into(),
            task: t.tc.task.is_some(),
            output: said.clone(),
            loops: t.loops,
            cost_usd: t.cost,
            tool_calls: t.tool_calls,
            agreed: t.reask.pursuit.as_ref().map(reask_step::agreed),
        };
        let class = end.class();
        let Some(rx) = self.judge.ask_at_stop(&d, end) else {
            return Ok(());
        };
        d.mark(&mut t.trace, json!({"loop": i, "class": class}));
        let t0 = t.trace.now_us();
        let wait = self.judge.stop_wait();
        let got = wait_for(rx, wait).await;
        t.trace.record(
            "judge",
            "wait",
            t0,
            t.trace.now_us(),
            json!({"pack": d.pack, "point": d.point, "judgment": d.id, "answered": got.is_some(),
                   "acts": got.as_ref().is_some_and(|v| v.acts), "wait_ms": wait.as_millis() as u64}),
        );
        t.nudge.seen(i, got, said, t.tool_calls);
        Ok(())
    }
}

/// The verdict, or none past the wait: one handed over before the wait
/// ends is taken; after it, the judgment finds the turn gone.
async fn wait_for(
    mut rx: tokio::sync::oneshot::Receiver<StopVerdict>,
    wait: Duration,
) -> Option<StopVerdict> {
    match tokio::time::timeout(wait, &mut rx).await {
        Ok(got) => got.ok(),
        Err(_) => {
            rx.close();
            rx.try_recv().ok()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_is_quoted_whole_and_a_long_one_keeps_its_end() {
        assert_eq!(
            last_words("Item 2\nis next.\n\nItem 1 is written. "),
            "Item 2 is next. Item 1 is written"
        );
        assert_eq!(last_words(""), "");
        let long = format!("{} and then the tide card.", "the reef parser ".repeat(30));
        let said = last_words(&long);
        assert!(said.chars().count() <= SAID_CHARS, "{said}");
        assert!(said.starts_with('…') && said.ends_with("and then the tide card"));
    }

    #[test]
    fn the_closing_words_begin_at_the_mark_or_the_character_before_it() {
        assert_eq!(closing_of("Read it.\n\nNext.", 8), "Next.");
        assert_eq!(closing_of("é", 1), "é");
        assert_eq!(closing_of("short", 99), "");
    }
}
