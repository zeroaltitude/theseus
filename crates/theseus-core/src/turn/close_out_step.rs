//! How a turn that did work ends (theseus-eb4o4, theseus-rqu7j): two rules,
//! one file, both about the last stretch of a turn that edited a file or ran a
//! command. Neither builds a check; both are a sentence in the harness's
//! voice, which the model reads as it reads the progress check's.
//!
//! - **The deliverable, called as the task spells it** (eb4o4): from the loop
//!   after its first file edit, the request's tail carries
//!   [`DELIVERABLE_HINT`], the way a `deep_coding` turn carries its reading
//!   hint (`tier.rs`): after the cached prefix, so no byte of it moves and no
//!   other session's request changes. A turn that wrote no file (a question, a
//!   lookup, a run of commands) never carries it, so the tails the DM task
//!   flow's golden and the cache tests read stay as they were. Nor does a
//!   chat turn that writes one (theseus-uy5ts): it rides a `deep_coding` turn
//!   and a headless or task turn ([`deliverable_here`]), and not an owner's
//!   DM, channel or CLI turn whose tier was not coding, which has no task to
//!   spell. On a `deep_coding` turn that edits both tails ride, 724 bytes, 242
//!   estimated tokens a request after the first edit; a chat turn that
//!   edits carries neither, so it is 110 tokens a request lighter than it was.
//! - **A doubt the closing message names** (rqu7j): a turn that would end with
//!   a message saying something was not checked, run or verified, with less
//!   than [`CLOSE_OUT_SHARE`] of its time and of its spend used, goes on once,
//!   told so in a harness node, and spends the next loop on it. The judge
//!   says whether the message leaves such a doubt (`open_doubt`, `stop_step`);
//!   no list of phrases does since issue 174. It builds no check and installs nothing;
//!   the model that wrote the doubt closes it, or says why it cannot. Its row
//!   is the progress check's (`turn.progress`, decision `doubt`), which
//!   already carries both shares.
//!
//! The share guard bites only where a share is measured: a turn with a
//! deadline (a bench or `turn.submit` turn) has a time share, and one under a
//! spend limit has a spend share. An interactive turn has neither (no
//! deadline, and cents against a large line), so there the gate is the judge's
//! answer alone, by design, and costs at most the one loop below
//! (theseus-6lpxx). The share is not made to mean something it cannot there:
//! the thing gated is a help, and a turn that says "I haven't tested it" is the
//! one the help is for.
//!
//! The doubt is never asked in a shared place, at a strict loop cap, while a
//! job of the turn runs (`may_continue`), in a turn that has not worked, and
//! never twice in one turn. It follows the stop nudge and the end note rather
//! than yielding to them: a message that names a doubt after the end note's
//! loop is the one this rule is for (the first live trial ended so, with the
//! end note's `__pycache__` loop spent and its unrun file named in the last
//! message), so a turn can go on three times past a natural end (the stop
//! nudge, the end note, the doubt), each once and under the loop cap. A doubt
//! past the share is the model's to keep: a turn near its end is not sent
//! back to work.

use super::progress_step as progress;
use super::*;
use crate::tools_defer::PlaceKind;

/// The share of a turn's time, and of its spend, under which a doubt sends it
/// back to work: past it the budget is for finishing, not for a new check.
pub const CLOSE_OUT_SHARE: f64 = 0.4;

/// What the harness says to a working turn that built something, when it says it is done
/// (theseus-eb4o4; at close-out since issue 46: once a tail block on every request after the edit).
pub const DELIVERABLE_HINT: &str = concat!("[The harness: before you report this work done, call what you built once, the way the task spells it. Named options in the task are options on the command line; the input the task lists first comes first; a path handed to a program that outlives the call is absolute. Where two readings are both cheap to support, support both. ", crate::content::not_for_the_person!(), "]");

/// What the harness says to a turn whose closing message named a doubt.
pub const DOUBT_TEXT: &str = concat!("[The harness: your last message names something it did not check or run. Check it now if you can, then finish; if you cannot, say why. ", crate::content::not_for_the_person!(), "]");

/// Whether a turn that wrote a file is in the work the hint was cut for
/// (theseus-uy5ts): a `deep_coding` turn anywhere (its tier says it is coding
/// work), or a headless run or a task's session, whose place is a bench or a
/// delegated build. Not a chat turn in a DM, a channel or the CLI that its
/// tier did not call coding: the owner's ordinary file writing is not a task
/// spelled by someone else. The hint is a help, so the one place it is cut
/// from is the one with no task to spell.
pub(super) fn deliverable_here(kind: PlaceKind, coding: bool) -> bool {
    coding || matches!(kind, PlaceKind::Headless | PlaceKind::Task)
}

impl TurnRunner {
    /// A stop of a turn that wrote a file, in coding or bench work (`deliverable_here`): it goes on once
    /// more, told to call what it built once the way the task spells it, under the doubt note's gate
    /// (`may_continue`); once a turn. `i` is the loop's index.
    pub(super) fn deliverable_note(&self, t: &mut Turn<'_>, i: u32) -> Result<bool> {
        if t.stop_reason != "no_tool_calls" || t.deliverable_told || !progress::edited(t) {
            return Ok(false);
        }
        let coding = t.route.injection.as_ref().is_some_and(|b| b.coding);
        let kind = self.place_kind(t.tc.session_id, t.tc.task.is_some());
        if !deliverable_here(kind, coding) || !self.may_continue(t)? {
            return Ok(false);
        }
        t.deliverable_told = true;
        let guarded = self.cfg.kernel.spend_limit_mode == crate::config::SpendLimitMode::Ask;
        let (signals, deadline) = progress::now(t, guarded);
        progress::tell(t, "deliverable", i, (&signals, deadline), DELIVERABLE_HINT)?;
        t.stop_reason.clear();
        Ok(true)
    }

    /// After the stop nudge and the end note declined this loop: true when
    /// the turn goes on once more, told its closing message named a doubt.
    /// `i` is the loop's index.
    pub(super) fn doubt_note(&self, t: &mut Turn<'_>, i: u32) -> Result<bool> {
        if t.stop_reason != "no_tool_calls" {
            return Ok(false);
        }
        if !t.nudge.seen_at(i).is_some_and(|v| v.doubt) || !self.may_continue(t)? {
            return Ok(false);
        }
        let guarded = self.cfg.kernel.spend_limit_mode == crate::config::SpendLimitMode::Ask;
        let Some((signals, deadline)) = progress::doubtful(t, guarded, CLOSE_OUT_SHARE) else {
            return Ok(false);
        };
        progress::tell(t, "doubt", i, (&signals, deadline), DOUBT_TEXT)?;
        t.stop_reason.clear();
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The hint's gate (theseus-uy5ts): coding work anywhere, and a headless
    /// run or a task's session whatever its tier; no ordinary chat turn.
    #[test]
    fn the_deliverable_hint_is_for_coding_and_bench_work() {
        for kind in PlaceKind::ALL {
            assert!(deliverable_here(kind, true), "{kind:?}, a coding turn");
            let chat = !matches!(kind, PlaceKind::Headless | PlaceKind::Task);
            assert_eq!(deliverable_here(kind, false), !chat, "{kind:?}, not coding");
        }
    }
}
