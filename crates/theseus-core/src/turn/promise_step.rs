//! The promise rule (issue 73; theseus-slvl.9 before it): a reply that ends
//! on a promise of undone work must have something behind it.
//!
//! **What is read.** A reply's closing words: what the turn wrote after its
//! last tool call and after the last harness note it answered (`Held`'s
//! `closing`, moved by `model_call.rs`), read by `initiative::promise`'s
//! reader, which is free and deterministic, so the rule holds with Jev down.
//!
//! **What is behind it** (`TurnRunner::behind`): something this turn set
//! that starts a turn later and is still there, a wake or a watch still
//! pending (one the turn moved counts as one it set), a task not ended, a
//! routine it made that still holds a wake (`Pending::scheduled_items`; one
//! cancelled in the same turn keeps nothing);
//! a call or a budget question of this turn waiting on the operator (the turn
//! resumes when it is answered); a job of this turn still running, or one
//! that ended while the turn ran (its result starts the next turn); in a task,
//! a wake it holds (it parks on it, 37b). A plan item is behind nothing: no
//! code works on one.
//!
//! **What the harness does**, with `[initiative] promise_guard` on (the
//! default; the session's own `session.nudge` off lowers it), in a place that
//! is not shared, on a daemon that is neither one run's nor `--stdio`'s:
//! 1. **The guard**: once a turn, at a stop with no tool calls, after the stop
//!    nudge, the end note, the doubt note and the deliverable hint declined it,
//!    under `may_continue` (a strict loop cap, or a job of the turn still
//!    running, holds it): one harness node, [`GUARD_TEXT`], and its
//!    `promise.guarded` row in one frame, and one more model call. The model
//!    sets a wake or starts a task, or says it stopped.
//! 2. **The fallback wake**: a promise still unbacked where the turn ends (the
//!    guard spent, a strict loop cap, a `progress_stop`, which is not sent back
//!    to work, or an answer of the turn cut at the window, after which a request
//!    may not grow) gets a one-shot wake on its conversation [`FALLBACK_MS`]
//!    out, quoting it (`wake::set_for_promise`): one at a time, within
//!    `[kernel] max_wakes`, and at most [`MAX_RUN`] in a row, a turn a promise
//!    wake started being the next of its run. In a task it parks the task
//!    (37b) instead of letting it report.
//! 3. **The rows and the line**, at the turn's end: `promise.kept` or
//!    `promise.unkept` as before, now with the sentence, what found it and
//!    what the harness did, and the result's `promised`, the quiet line every
//!    surface shows under the reply when the harness acted. A turn whose
//!    reply promises nothing writes nothing here, and no frame of its own.
//! 4. **The decline** (Phase 1b): the broad reader errs toward asking, about
//!    seven times in ten on a sentence that promised nothing ("I'll leave the
//!    branch as it is"). The guard lets the model say so with the one word
//!    [`NONE`] (or no words): that answer is the harness's business, so it
//!    goes to no place, leaves the turn's output as it was, and shows no line;
//!    the turn's `promised` says `declined`, and no `promise.unkept` row is
//!    written. A guard answered after a tool call is not a decline.
//!
//! The stop nudge reads the same `behind` (issue 79): a turn whose wake, task,
//! routine or job already backs what it said is not nudged to say it again.
//!
//! `loop.v2`'s `announced_unfinished` is the rule's other signal (the design's
//! §3.3), and here it is shadow only: the guard's row carries the live verdict
//! on the same stop when the stop nudge asked for one, and a guarded turn's
//! last stop is judged after the turn, as a nudged one's is
//! (`nudge_step::Nudge::judged_last`). Acting on it is Phase 3's.
//!
//! A turn that took a wake or a task's report was Theseus speaking first: its
//! `initiative.spoke` row is what the owner's 👍 or 👎 names.

use serde_json::json;
use theseus_kernel::{FiredWake, KernelError};
use theseus_protocol::nudge::{PromiseOutcome, PromiseWake, TurnPromise};
use theseus_protocol::TurnSubmitResult;

use super::progress_step::PROGRESS_STOP;
use super::{fact, nudge_step, Node, Result, Turn, TurnRunner};
use crate::commitments::Kind;
use crate::initiative::promise::{closing_in, Promise};

/// The guard's author on its node.
pub const GUARD_AUTHOR: &str = "harness:promise";

/// What found a promise, as its rows and its line name it.
pub const BY: &str = "closing_words";

/// How far out the harness's wake for an unbacked promise falls: the owner's
/// 15 minutes (2026-12-04, the design's proposal).
pub const FALLBACK_MS: u64 = 15 * 60_000;

/// The most wakes for promises in a row: a turn a promise wake started that
/// ends on another unbacked promise is the second; the third is not set.
pub const MAX_RUN: u32 = 2;

/// The one line the model reads, in the harness's voice. A constant, as every
/// harness author's text is (`content::HARNESS_AUTHORS`): the sentence itself
/// is in the row and the line, never in the node.
pub const GUARD_TEXT: &str = concat!(
    "[The harness: your last message says you will do more, and nothing is set \
     to do it, so it will not happen. Before this turn ends, start it as a task \
     (`task_create` with a `brief`), set a wake (`wake_at`), or say plainly that \
     you have stopped and why. If that message promised nothing (the work it \
     names is done, or waits on the person), answer with the one word `none`. ",
    crate::content::not_for_the_person!(),
    "]"
);

/// The word that declines the guard (Phase 1b): the message promised nothing.
pub const NONE: &str = "none";

/// Whether the words the model answered the guard with decline it: none at
/// all, or [`NONE`] alone, its marks aside (`` `none`. ``).
pub fn declines(answer: &str) -> bool {
    let w = answer.trim_matches(|c: char| !c.is_alphanumeric());
    w.is_empty() || w.eq_ignore_ascii_case(NONE)
}

/// What the turn holds of its promise.
#[derive(Default)]
pub(super) struct Held {
    /// Where the turn's closing words begin in its output.
    pub(super) closing: usize,
    /// Where they began when the newest model call was made: an answer the
    /// turn discards (cut at the window, or refused and made again) takes its
    /// mark with it (`rewind`).
    pub(super) before: usize,
    /// The provider cut an answer of this turn at its window: a later request may not grow past the one it
    /// refused (`view_step::room`), so the guard's call is not made and the promise goes to the wake.
    cut: bool,
    /// The guard, when it was sent: the promise, and its loop.
    guard: Option<(Promise, u32)>,
    /// The turn's tool calls when the guard was sent: an answer after another
    /// call is not a decline.
    guard_calls: u32,
    /// The harness's wake for a promise still unbacked, or why none was set:
    /// the promise, its loop, and the outcome. Once a turn.
    fallback: Option<(Promise, u32, std::result::Result<PromiseWake, String>)>,
    /// The run of promise wakes this turn continues: the highest place of a
    /// promise wake it took, 0 for none.
    run: u32,
}

impl Held {
    /// The newest model call's answer was discarded, its words with it: the
    /// closing words begin where they did before that call.
    pub(super) fn rewind(&mut self) {
        self.closing = self.before;
    }

    /// The provider cut the newest answer at its window: rewound as any discarded answer is, and the turn is
    /// at the window's edge from now on.
    pub(super) fn window_cut(&mut self) {
        self.rewind();
        self.cut = true;
    }

    /// The wakes the turn took: one the harness set for a promise makes the
    /// turn the next of its run.
    pub(super) fn took(&mut self, fired: &[FiredWake]) {
        self.run = fired
            .iter()
            .filter_map(|f| crate::wake::promise_run(&f.wake.by))
            .max()
            .unwrap_or(0);
    }

    /// The run of promise wakes this turn continues: 0 when it took none
    /// (`wake_step` leaves a promise wake's turn as it was, issue 79).
    pub(super) fn run(&self) -> u32 {
        self.run
    }
}

/// The closing words of `output`, from `from` (a stale mark reads from the
/// nearest character before it).
fn closing_of(output: &str, from: usize) -> &str {
    // plain cut: the reader's input, never shown or kept; the sentence it quotes is cut by `promise::shown`
    &output[output.floor_char_boundary(from.min(output.len()))..]
}

/// What the harness's wake's turn reads: the promise, quoted.
fn wake_note(said: &str) -> String {
    format!(
        "The harness set this wake: your reply in this conversation promised more (\"{said}\"), \
         and nothing was set to do it. Do that work now, or say plainly that you have stopped \
         and why."
    )
}

impl TurnRunner {
    /// After the stop nudge, the end note, the doubt note and the deliverable
    /// hint declined this loop: true when the turn goes on once more, held to
    /// the promise its closing words make. A promise it is not held to (the
    /// guard spent, a strict loop cap, a `progress_stop`, an answer of the turn
    /// cut at the window) gets the harness's wake instead. `i` is the loop's
    /// index.
    pub(super) fn promise_guard(&self, t: &mut Turn<'_>, i: u32) -> Result<bool> {
        let progress_stop = t.stop_reason == PROGRESS_STOP;
        if (t.stop_reason != "no_tool_calls" && !progress_stop) || t.promise.fallback.is_some() {
            return Ok(false);
        }
        let Some(p) = closing_in(
            closing_of(&t.output, t.promise.closing),
            t.tc.task.is_none(),
        ) else {
            return Ok(false);
        };
        if !self.promise_rule_here(t)? || self.behind(t)?.is_some() {
            return Ok(false);
        }
        if !progress_stop && !t.promise.cut && t.promise.guard.is_none() && self.may_continue(t)? {
            Self::hold(t, p, i)?;
            return Ok(true);
        }
        let wake = Self::fallback_wake(t, &p);
        t.promise.fallback = Some((p, i, wake));
        Ok(false)
    }

    /// Whether the rule acts on this turn at all: on, in a place that is not
    /// shared, on a daemon whose wakes fire (neither one run's nor `--stdio`'s,
    /// a task's turn there too: its place kind is the task's, so the daemon's
    /// own mark decides), and in a session that did not turn its nudges off.
    fn promise_rule_here(&self, t: &Turn<'_>) -> Result<bool> {
        if !self.cfg.initiative.promise_guard
            || t.tc.class == crate::places::PlaceClass::Shared
            || t.tc.outbox.one_shot.follow_ms().is_some()
            || !self.failed_turns.driver_retries()
        {
            return Ok(false);
        }
        let key = nudge_step::session_key(t.tc.session_id);
        let own: Option<serde_json::Value> = t.tc.store.get_meta(&key)?;
        Ok(!own.is_some_and(|v| v["on"] == false))
    }

    /// What keeps the turn's promise, in words, or none: what it scheduled, a
    /// question of it waiting on the operator, a job of it still running, or,
    /// in a task, a wake the task holds. The stop nudge asks it too (issue 79).
    pub(super) fn behind(&self, t: &Turn<'_>) -> Result<Option<String>> {
        let pending = t.tc.commitments.get();
        for s in t.tc.commitments.scheduled_items().iter().rev() {
            let live = match s.kind {
                Kind::Wake => pending.iter().any(|w| w.id == s.id),
                Kind::Task => {
                    (t.tc.kernel.execution(&s.id)?).is_some_and(|e| !e.state.is_terminal())
                }
                Kind::Routine => (t.tc.kernel.execution(&s.id)?).is_some_and(|e| {
                    !e.state.is_terminal() && e.wakes.iter().any(|w| w.paused_at_ms.is_none())
                }),
            };
            if live {
                return Ok(Some(s.what.clone()));
            }
        }
        if t.awaiting.is_some() || t.budget_question.is_some() {
            return Ok(Some("a question waits on the operator".into()));
        }
        if self.jobs_outstanding(t.tc.execution_id, &t.background)? > 0 {
            return Ok(Some("a job of the turn still runs".into()));
        }
        // A result that settled while the turn ran (a job it left running that ended since): the
        // turn's end takes it, and another turn reads it (`take_late`).
        let e = t.tc.kernel.execution(t.tc.execution_id)?;
        if e.is_some_and(|e| !e.queued_results.is_empty()) {
            return Ok(Some("a result waits for the next turn".into()));
        }
        if t.tc.task.is_some() && crate::task::parks_on_wake(t.tc.kernel, t.tc.execution_id) {
            return Ok(Some("the task holds a wake and parks on it".into()));
        }
        let now = t.tc.kernel.now_ms();
        if let Some(comes) = crate::project::kept::comes(t.tc.store, t.tc.turn_id, now)? {
            return Ok(Some(comes));
        }
        // A pursuit's driver keeps its work going, and the work of the conversation that opened it (issue 73,
        // Phase 2): the design's "an open pursuit of the conversation with its driver pending".
        crate::pursuit::driving(t.tc.store, t.tc.session_id)
    }

    /// The guard: its row and its node in one frame (the row waits for the
    /// node's), and the turn goes on. `loop.v2`'s live verdict on this stop,
    /// when the stop nudge asked for one, rides the row in shadow.
    fn hold(t: &mut Turn<'_>, p: Promise, i: u32) -> Result<()> {
        let jev = t.nudge.seen_at(i).map(|v| {
            json!({"judgment": v.judgment, "by": v.by, "p": v.p, "acts": v.acts, "mode": "shadow"})
        });
        t.record(&fact::initiative::PromiseGuarded {
            phrase: p.form,
            said: &p.said,
            by: BY,
            loop_index: i,
            jev,
        });
        let (sid, turn_id) = (t.tc.session_id, t.tc.turn_id);
        let node = Node::relayed(
            sid,
            Some(turn_id),
            crate::node::Origin::Harness,
            GUARD_AUTHOR,
            GUARD_TEXT,
        );
        t.tc.store.append(&[node.record()?])?;
        nudge_step::relayed(t, &node);
        t.nudge.went_on();
        t.promise.guard = Some((p, i));
        t.promise.guard_calls = t.tool_calls;
        t.stop_reason.clear();
        Ok(())
    }

    /// The guard was declined (Phase 1b): its answer, which answered the
    /// harness, leaves the output and the post. `i` is the guarded loop: the
    /// loops after it answered the guard alone.
    fn declined(t: &mut Turn<'_>, result: &mut TurnSubmitResult, i: u32) {
        let out = &mut result.output;
        // plain cut: the turn's own output at the closing words' mark, where the guard's answer began; no value is cut
        let cut = out.floor_char_boundary(t.promise.closing.min(out.len()));
        let keep = out[..cut].trim_end().len();
        out.truncate(keep);
        t.said.retain(|(loop_index, _)| *loop_index <= i);
    }

    /// The harness's wake for promise `p`, the next of the turn's run, or why
    /// none was set.
    fn fallback_wake(t: &Turn<'_>, p: &Promise) -> std::result::Result<PromiseWake, String> {
        if t.promise.run >= MAX_RUN {
            return Err(format!("{MAX_RUN} wakes for promises in a row already"));
        }
        let due = t.tc.kernel.now_ms().saturating_add(FALLBACK_MS);
        match crate::wake::set_for_promise(&t.tc, t.promise.run + 1, due, &wake_note(&p.said)) {
            Ok(set) => Ok(PromiseWake {
                wake_id: set.wake.id.clone(),
                due_at_ms: set.wake.due_at_ms,
                at: crate::wake::local(set.wake.due_at_ms).hm(),
            }),
            Err(e) => Err(match e.downcast_ref::<KernelError>() {
                Some(KernelError::TooManyWakes { max }) => {
                    format!("{max} wakes are pending, the most it may hold")
                }
                _ => format!("the wake was not set: {e:#}"),
            }),
        }
    }

    /// At the turn's end: the promise's row, `promise.kept` or
    /// `promise.unkept`, and the result's `promised` when the harness acted
    /// on it; then `initiative.spoke` for a turn a wake or a report started.
    /// `late` is the results the turn's end took, which start the next turn.
    /// Rows ride the turn's next frame.
    pub(super) fn initiative_rows(
        &self,
        t: &mut Turn<'_>,
        result: &mut TurnSubmitResult,
        late: u32,
    ) {
        self.promise_rows(t, result, late);
        let kind = match (t.wakes.is_empty(), t.woke_by.is_empty()) {
            (true, true) => return,
            (false, _) => "wake",
            (true, false) => "report",
        };
        let persona = self
            .personas()
            .persona_for(t.target.persona.as_deref(), None)
            .name;
        t.record(&fact::initiative::InitiativeSpoke {
            id: t.tc.turn_id,
            kind,
            persona: &persona,
            cost_usd: None,
            model: None,
            text: None,
            stop_reason: None,
            output_tokens: None,
        });
    }

    /// The promise's row and line. The promise is the one the harness acted
    /// on (its wake's, else its guard's), else the closing words'. The results
    /// the turn's end took (`late`) were queued when its stop was judged:
    /// they back it still, since the next turn reads them (issue 73's review, A5).
    fn promise_rows(&self, t: &mut Turn<'_>, result: &mut TurnSubmitResult, late: u32) {
        let now = closing_in(
            closing_of(&result.output, t.promise.closing),
            t.tc.task.is_none(),
        );
        let guard = t.promise.guard.take();
        let guarded = guard.is_some();
        let fallback = t.promise.fallback.take();
        // A read that fails counts nothing behind it, as a row of the old rule did.
        let behind = self.behind(t).ok().flatten().or_else(|| {
            (late > 0 && result.stop_reason != "stopped")
                .then(|| "a result waits for the next turn".to_string())
        });
        let line = |p: &Promise, i: u32, outcome| TurnPromise {
            said: p.said.clone(),
            by: BY.into(),
            loop_index: i,
            guarded,
            outcome,
            ..Default::default()
        };
        if let Some((p, i, wake)) = fallback {
            let (outcome, why) = match &wake {
                Ok(_) => (PromiseOutcome::Wake, None),
                Err(why) => (PromiseOutcome::Unbacked, Some(why.clone())),
            };
            let at = wake
                .as_ref()
                .ok()
                .map(|w| (w.wake_id.as_str(), w.due_at_ms));
            t.record(&fact::initiative::PromiseUnkept {
                phrase: p.form,
                said: &p.said,
                by: BY,
                guarded,
                outcome: if at.is_some() { "wake" } else { "unbacked" },
                wake: at,
                why: why.as_deref(),
            });
            result.promised = Some(TurnPromise {
                wake: wake.ok(),
                why,
                ..line(&p, i, outcome)
            });
            return;
        }
        // The promise the rows name: the guard's (the one the person read
        // first), else the closing words'.
        let Some((p, i)) =
            guard.or_else(|| now.clone().map(|p| (p, result.loops.saturating_sub(1))))
        else {
            return;
        };
        if let Some(kept) = behind {
            t.record(&fact::initiative::PromiseKept {
                phrase: p.form,
                scheduled: t.tc.commitments.scheduled(),
                said: &p.said,
                by: BY,
                guarded,
            });
            if guarded {
                result.promised = Some(TurnPromise {
                    kept: Some(kept),
                    ..line(&p, i, PromiseOutcome::Kept)
                });
            }
            return;
        }
        // Told once, the model said its message promised nothing (Phase 1b): no row, no line, no post. Only an
        // answer that ended the turn as answers do declines: a failed or stopped call said nothing.
        let answered = closing_of(&result.output, t.promise.closing);
        let ended = result.stop_reason == "no_tool_calls";
        if guarded && ended && t.tool_calls == t.promise.guard_calls && declines(answered) {
            Self::declined(t, result, i);
            result.promised = Some(line(&p, i, PromiseOutcome::Declined));
            return;
        }
        // Unbacked with no wake: told once, the closing words promise nothing
        // now (it stopped), or the rule did not act where the turn ended.
        let outcome = match (guarded, now.is_none()) {
            (true, true) => "stopped",
            _ => "unbacked",
        };
        let why = (guarded && outcome == "unbacked")
            .then(|| format!("the turn ended ({})", result.stop_reason));
        t.record(&fact::initiative::PromiseUnkept {
            phrase: p.form,
            said: &p.said,
            by: BY,
            guarded,
            outcome,
            wake: None,
            why: why.as_deref(),
        });
        if guarded {
            let outcome = match outcome {
                "stopped" => PromiseOutcome::Stopped,
                _ => PromiseOutcome::Unbacked,
            };
            result.promised = Some(TurnPromise {
                why,
                ..line(&p, i, outcome)
            });
        }
    }
}
