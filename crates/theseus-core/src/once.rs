//! What one start does once for a store and never again: each piece has a mark in META, written when it is through. They
//! run after serving, one after the other, on a thread of their own, and hold the core for one unit at a time, so a stop
//! meanwhile still closes its store; one that is cut short starts over at the next start, and finds what it did done.
//! Each is a phase of the start's log, so the ledger says what it came to.

use std::sync::{Arc, Weak};
use std::time::Instant;

use serde_json::{json, Value};
use theseus_store::{kinds, NewRecord};

use crate::Core;

/// One piece: its mark's key, its phase's name, and the work, given a way to take the core for a unit.
type Piece = (
    &'static str,
    &'static str,
    fn(&Take) -> anyhow::Result<Value>,
);

const PIECES: &[Piece] = &[
    (
        "once.sessions_sorted",
        "sessions.sort",
        crate::started::sort_all,
    ),
    (
        "once.steps_ended",
        "steps.end",
        crate::task_graph::steps::end_standing,
    ),
    (
        "once.root_looked_again",
        "self.root_again",
        crate::rsi::backlog::aside::look_again,
    ),
];

/// Takes the core for one unit of work: none once the daemon stops.
pub(crate) struct Take(Weak<Core>);

impl Take {
    pub(crate) fn core(&self) -> anyhow::Result<Arc<Core>> {
        let core = (!crate::startup::stop_has_begun()).then(|| self.0.upgrade());
        core.flatten()
            .ok_or_else(|| anyhow::anyhow!("the daemon is stopping"))
    }
}

impl Core {
    pub fn once_after_serving(self: &Arc<Self>) {
        let take = Take(Arc::downgrade(self));
        let spawned = std::thread::Builder::new()
            .name("once".into())
            .spawn(move || {
                std::thread::sleep(crate::ledger_pin::START_AFTER);
                for piece in PIECES {
                    if let Err(e) = run(&take, piece) {
                        tracing::warn!(phase = piece.1, error = %format!("{e:#}"), "once: not through; the next start goes on");
                    }
                }
            });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "once: no thread; the next start goes on");
        }
    }
}

/// One piece, if it was never through: what it did, or none when there was nothing to do.
pub(crate) fn run(take: &Take, (key, phase, work): &Piece) -> anyhow::Result<()> {
    let core = take.core()?;
    if core.store.get_meta::<Value>(key)?.is_some() {
        return Ok(());
    }
    let log = core.startup_log.clone();
    drop(core);
    let at = log.begin(phase, true, Instant::now());
    let done = work(take);
    let said = match &done {
        Ok(v) => v.clone(),
        Err(e) => json!({"outcome": "failed", "error": format!("{e:#}")}),
    };
    log.end(at, said.clone());
    done?;
    let mark = NewRecord::json(kinds::META, Some(key), &said)?;
    take.core()?.store.append(&[mark])?;
    Ok(())
}

/// Every piece now, on this thread: a test's.
#[cfg(test)]
pub(crate) fn run_all(core: &Arc<Core>) -> anyhow::Result<()> {
    let take = Take(Arc::downgrade(core));
    PIECES.iter().try_for_each(|p| run(&take, p))
}
