//! `time.wait`'s run (the owner's amendment to #230, 2026-12-05; its schema and plan are theseus-tools'
//! `time_wait.rs`): a pause in the call's own task, ended at once by a person's message queued behind the turn
//! (`Steer`, theseus-qu1lc, as a `job.wait` is) and by a stop (the runtime aborts the task: `ToolRuntime::stops`).
//!
//! It waits as long as the call asked and at most `[tools] job_wait_max_secs` (never less than `proc_sync_secs`, as
//! `job.wait`'s bound is), and says which when it cut the ask. It looks at nothing and sends nothing while it waits:
//! a wait for something that changes on its own is a `job.wait` on that job, which ends when the job does.

use std::time::Duration;

use serde_json::{json, Value};
use theseus_tools::time_wait::Args;
use theseus_tools::{parse, AsyncMediaRun, ToolFailure, ToolOutput};
use tokio::time::Instant;

use super::jobs_tools::INTERRUPTED_BY;
use super::{ToolRuntime, TurnCtx};

impl ToolRuntime {
    /// `time.wait`'s run: in the call's own task, the sleep and the message racing.
    pub(super) fn run_time_wait(&self, tc: &TurnCtx<'_>, input: &Value) -> AsyncMediaRun {
        let a = match parse::<Args>(input) {
            Ok(a) if a.secs > 0 => a,
            Ok(_) => return fail("secs must be at least 1".into()),
            Err(e) => return fail(e),
        };
        let asked = a.secs;
        let secs = asked.min(self.job_wait_max_secs.max(self.proc_sync_secs).max(1));
        let steer = self.job_waits.steers.watch_all(tc.session_id);
        Box::pin(async move {
            let t0 = Instant::now();
            let interrupted = tokio::select! {
                () = tokio::time::sleep(Duration::from_secs(secs)) => false,
                () = steer.raised() => true,
            };
            let waited = t0.elapsed();
            let mut meta = json!({"waited_ms": u64::try_from(waited.as_millis()).unwrap_or(u64::MAX), "asked": asked, "secs": secs});
            let came = interrupted.then(|| steer.came());
            if interrupted {
                meta[INTERRUPTED_BY] = json!("message");
            }
            Ok((
                ToolOutput {
                    text: said(waited, secs, asked, came),
                    meta,
                },
                None,
                None,
            ))
        })
    }
}

fn fail(why: String) -> AsyncMediaRun {
    Box::pin(std::future::ready(Err(ToolFailure::new(why))))
}

/// What the wait says of itself.
fn said(waited: Duration, secs: u64, asked: u64, came: Option<&str>) -> String {
    match (came, asked > secs) {
        (Some(came), _) => format!(
            "Waited {:.1} s of {secs}: {came}, so the wait returned early.",
            waited.as_secs_f64()
        ),
        (None, false) => format!("Waited {secs} s."),
        (None, true) => {
            format!("Waited {secs} s (the longest one wait lasts; {asked} s was asked).")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wait_says_how_it_ended() {
        let s = |w, secs, asked, i: bool| {
            said(
                Duration::from_millis(w),
                secs,
                asked,
                i.then_some("a message arrived"),
            )
        };
        assert_eq!(s(30_000, 30, 30, false), "Waited 30 s.");
        assert_eq!(
            s(1_800_000, 1800, 5000, false),
            "Waited 1800 s (the longest one wait lasts; 5000 s was asked)."
        );
        assert_eq!(
            s(2_340, 30, 30, true),
            "Waited 2.3 s of 30: a message arrived, so the wait returned early."
        );
    }
}
