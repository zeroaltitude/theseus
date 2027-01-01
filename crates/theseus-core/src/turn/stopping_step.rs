//! A daemon whose clean stop has begun sends no model call (theseus-jtrc).
//! The stop's first step (`stop_record`) stops the outbox's sending; a call
//! the loop plans from then on is settled failed before its request goes
//! out, so the turn's run of failures says backoff, its execution is woken,
//! and the next start's driver takes the retry. Before, a call sent during
//! the stop met a refused connection whenever its connect came after the
//! runtime's end began; when the connect came first, the request reached
//! the provider: a headless run (`theseus --spawn theseusd ask`) whose turn
//! failed had the driver's retry begin as its client asked the stop, a
//! request paid for and never read. A stopping daemon makes no in-turn
//! retry (`[model.retries] transient`) either.
//!
//! The failure has a class of its own, `stopping`, which passes with time
//! (theseus-36re). It is no provider's failure: its run posts no notice, and
//! health and telemetry count no provider error for it. Settled as a refused
//! connection (`network`), it had a place's "Turn failed" notice written
//! during the stop and dispatched at the next start, before the retry's
//! answer.
//!
//! A task goes on at the next start too. No one waits on a task's input, so a
//! failed turn ends it (DD7); a turn that failed only because the daemon was
//! stopping ended it the same way, reported failed over work that was never
//! refused. Its turn's end now queues it, in the end's own frame, and the next
//! start's driver takes it up as it does a turn a crash cut.

use super::*;

impl TurnRunner {
    /// The failure of a call about to be sent once the daemon's stop has
    /// begun, or `None` while it serves.
    pub(super) fn not_sent_for_the_stop(&self) -> Option<anyhow::Error> {
        self.stopping().then(|| {
            ProviderError::Stopping {
                message: "not sent: the daemon's stop began before the call went out".into(),
            }
            .into()
        })
    }

    /// Whether a task's turn that failed with `e` is taken up by the next
    /// start: the daemon is stopping, and the failure is one that passes with
    /// time. That is the call the stop kept back, and one whose retry inside
    /// the turn the stop kept back (`retry_after`).
    pub(super) fn left_to_the_next_start(&self, e: &anyhow::Error) -> bool {
        self.stopping() && e.downcast_ref::<TurnError>().is_some_and(|te| te.transient)
    }

    /// Whether the daemon's stop has begun.
    pub(super) fn stopping(&self) -> bool {
        self.outbox.stopping()
    }
}
