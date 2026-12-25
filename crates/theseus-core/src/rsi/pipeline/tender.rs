//! The pipeline's tender (theseus-pw1q.16), after serving and only with
//! `[self] mode = "act"`: with the mode off it is not started, so no task
//! and no timer exists, and the night starts its items itself. It ticks
//! [`FIRST`] after the start, then every [`EVERY`] or at once when kicked (a
//! drop, a move, a halt, a night that filed), and spawns one self-join pass
//! when a branch waits on a review or a join, never two. A tick the gate
//! refuses reads the cached switch (and, once a halt, stops the builds).

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use theseus_protocol::rsi::SelfMode;

use super::Seams;
use crate::rpc::Core;

/// The first tick, after the start (the index's shape is built by then).
pub const FIRST: Duration = Duration::from_secs(60);
/// Between ticks, when nothing kicks.
pub const EVERY: Duration = Duration::from_secs(120);

impl Core {
    /// The self-improvement tenders after serving, in their order: the
    /// join's, the revert watch's (theseus-pw1q.10), the minted tools' tender
    /// (theseus-pw1q.21.8) and the pipeline's. First, on the blocking pool
    /// (issue 41): whether an install unit of this state directory still runs
    /// is looked for in the background (`installing`: not known until then,
    /// never quiet); a tree the loop
    /// opened that a daemon that is gone left open is closed, when this daemon
    /// owns the trees (`join::guard`; that holds whatever the tenders do
    /// meanwhile, since a tree this daemon opens is never taken for a gone
    /// one's); then the clone fetches once if it lacks the running build's
    /// commit.
    pub fn self_after_serving(self: &Arc<Self>) {
        let c = self.clone();
        // The builds that run on from before this start hold their turns (issue 171).
        if let Some(spool) = &self.tools.spool {
            self.tools.self_pr.turns.adopt(spool);
        }
        // Whether an install of this loop still runs, found in the background: "not known" until it is.
        self.discover_installing_after_serving();
        tokio::task::spawn_blocking(move || {
            c.tools.self_pr.turns.find();
            let _ = c.close_dead_trees();
            // And the clone looks for the running build's commit, once (issue 41; `join::contains`).
            c.fetch_running_at_start();
        });
        self.self_join_after_serving();
        self.self_revert_after_serving();
        self.mint_tender_after_serving();
        self.pipeline_after_serving();
    }

    /// One join pass, and another look at once when it moved something. One that waits is looked at again when what it
    /// waits for comes, which kicks, and else at the tender's own pace (issue 173: each pass woke the next, every second
    /// for as long as a card waited).
    pub(crate) async fn pipeline_joined(self: &Arc<Self>, seams: &Seams) {
        let kicks = || self.rsi.pipeline.kicks.load(Ordering::SeqCst);
        let before = kicks();
        match self.pipeline_join(seams).await {
            Ok(Some(p)) if p.moved() || !p.stopped.is_empty() => {
                tracing::info!(reviewed = ?p.reviewed, joined = ?p.joined, stopped = ?p.stopped,
                    "self pipeline: a join pass ran");
                if p.moved() {
                    return self.rsi.pipeline.kick();
                }
            }
            Ok(_) => {}
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "self pipeline: a join pass failed")
            }
        }
        // Somebody's word came while it ran, his answer among them: it may have been past what that was about.
        if kicks() != before {
            self.rsi.pipeline.kick();
        }
    }

    /// The tender, after serving: nothing with the mode off.
    pub fn pipeline_after_serving(self: &Arc<Self>) {
        if self.cfg.self_improve.mode != SelfMode::Act {
            return;
        }
        self.rsi.pipeline.runs.store(true, Ordering::Relaxed);
        let core = Arc::downgrade(self);
        tokio::spawn(async move {
            tokio::time::sleep(FIRST).await;
            let seams = Seams::default();
            loop {
                let Some(c) = core.upgrade() else { return };
                let ran = crate::resident::activity::ran(
                    crate::resident::activity::Kind::Job,
                    "self.pipeline.tick",
                );
                let tick = c.pipeline_tick(&seams).await;
                drop(ran);
                match tick {
                    Ok(t) => {
                        if !t.started.is_empty() || !t.said.is_empty() || !t.stopped.is_empty() {
                            tracing::info!(started = ?t.started, said = ?t.said, stopped = ?t.stopped,
                                hold = ?t.hold, "self pipeline: a tick moved");
                        }
                        if t.join_due && !c.rsi.pipeline.joining.load(Ordering::SeqCst) {
                            let (c2, s2) = (c.clone(), seams.clone());
                            tokio::spawn(async move { c2.pipeline_joined(&s2).await });
                        }
                    }
                    Err(e) => {
                        tracing::warn!(error = %format!("{e:#}"), "self pipeline: a tick failed")
                    }
                }
                let kick = c.rsi.pipeline.kick.clone();
                drop(c);
                let kicked = kick.notified();
                tokio::select! {
                    () = tokio::time::sleep(EVERY) => {}
                    () = kicked => {}
                }
            }
        });
    }
}
