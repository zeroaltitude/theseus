//! A continuation that made no model call posts no reply (theseus-posww). A
//! turn that ends `nothing_new` or `awaiting_confirm` with no loop has no
//! answer to give, and its footer alone looked like one: on 2026-10-11 a
//! person asked for a retry of a failed turn and was sent `0 loops · $0.0000
//! this reply · stopped: nothing_new`, which said nothing of why. Now such a
//! turn posts nothing, unless a person is waiting on it (the session is in a
//! run of failed turns, and this continuation is its retry): then one plain
//! line says why nothing was done and what they can do.

use super::*;

/// The stop reasons of a turn that looked at the session and found nothing for
/// the model to do.
const NO_CALL: [&str; 2] = ["nothing_new", "awaiting_confirm"];

impl TurnRunner {
    /// What a turn that ended posts: its post, or, for a turn a stop ended, only the answers
    /// another profile gave it: it posts nothing of its own, but an answer that was produced and
    /// paid for is shown (its live message is already in the place) and its post marks it
    /// (issue 28).
    pub(super) fn stage_end_post(
        &self,
        t: &Turn<'_>,
        result: &TurnSubmitResult,
        failing: Option<&crate::session::Failing>,
    ) -> Result<()> {
        match result.stop_reason == "stopped" {
            false => self.stage_turn_post(t, result, failing),
            true => self.post_subagents(t, true),
        }
    }

    /// The turn's post: its reply, or for a continuation that made no model
    /// call, a line to the person waiting on it, or nothing.
    pub(super) fn stage_turn_post(
        &self,
        t: &Turn<'_>,
        result: &TurnSubmitResult,
        failing: Option<&crate::session::Failing>,
    ) -> Result<()> {
        // What another profile answered a call of this turn, whichever path ran the call, is
        // shown before the turn's post (issue 28).
        self.post_subagents(t, false)?;
        let no_call = t.continuation
            && result.loops == 0
            && NO_CALL.contains(&result.stop_reason.as_str())
            && t.wakes.is_empty()
            && t.woke_by.is_empty();
        // He has read the answer already, and the turn had nothing to add (build 314).
        if t.heard.may_be_silent && t.said.is_empty() && result.loops > 0 {
            return Ok(());
        }
        if !no_call {
            return self.stage_reply(t, result);
        }
        let Some(failing) = failing else {
            return Ok(());
        };
        let Some(target) = self.outbox.target(t.tc.session_id) else {
            return Ok(());
        };
        let (post, records) = self.outbox.stage(
            t.tc.session_id,
            t.tc.execution_id,
            &target,
            json!({"kind": "notice", "text": nothing_to_retry(&result.stop_reason, failing)}),
        )?;
        for r in records {
            t.tc.store.defer(r)?;
        }
        t.tc.posts.lock().unwrap().push(post);
        Ok(())
    }
}

/// What a person is told when the retry of their failed turn found nothing to
/// do: why, and what they can do.
pub(crate) fn nothing_to_retry(stop_reason: &str, failing: &crate::session::Failing) -> String {
    let why = if stop_reason == "awaiting_confirm" {
        "one step waits for your approval: answer its card, or stop it"
    } else {
        "everything you sent has been answered"
    };
    let said = format!("There was nothing to try again: {why}. Send a message to go on.");
    crate::owner_note::detailed(&said, &[&format!("the turn had failed: {}", failing.class)])
}
