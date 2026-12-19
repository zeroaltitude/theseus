//! The owner's runs, each on his press of a card (issues 125 and 127): where the approved call of `judge.backfill`
//! or `import.notes` runs, with the press its confirm kept, and the floor such a run's directory is checked against.
//! And the Rex tools' calls (issue 83), which wait on the `rex` program as an async tool waits. Moved out of
//! `toolrun.rs` for its size.

use std::path::PathBuf;
use std::time::Instant;

use anyhow::Result;
use serde_json::Value;
use theseus_tools::Tool;

use super::{guarded_paths, CallOutcome, ToolRuntime, TurnCtx};
use crate::policy::Posture;
use crate::provider::ToolUse;

/// The floor's paths (Theseus's own state, the vault's token, the prompt files) from `cfg`: what a tool that walks a
/// directory of the owner's naming must never be in or over (`import::notes_tool`, issue 127).
pub(crate) fn floor_paths(cfg: &crate::Config) -> Vec<PathBuf> {
    guarded_paths(cfg).1
}

impl ToolRuntime {
    /// `import.notes`'s run (issue 127): on the owner's kept press, the card's notes written.
    pub(super) fn import_notes_tool(
        &self,
        tc: &TurnCtx<'_>,
        correlation_id: &str,
        call: &ToolUse,
        ran_at: Posture,
    ) -> Result<(String, Value), String> {
        crate::import::notes_tool::run(
            self.config_change.core(),
            tc,
            self.profile.take_yes(correlation_id),
            &call.input,
            (correlation_id, &call.id),
            ran_at == Posture::Approve,
        )
    }

    /// `judge.backfill`'s run (issue 125): on the owner's kept press, the card's events judged.
    pub(super) fn judge_backfill_tool(
        &self,
        tc: &TurnCtx<'_>,
        correlation_id: &str,
        call: &ToolUse,
        ran_at: Posture,
    ) -> Result<(String, Value), String> {
        crate::learning::backfill_tool::run(
            self.config_change.core(),
            tc,
            self.profile.take_yes(correlation_id),
            &call.input,
            (correlation_id, &call.id),
            ran_at == Posture::Approve,
        )
    }

    /// A Rex tool's call (issue 83): awaited, never on a core, and written as any harness call's.
    pub(super) async fn run_rex(
        &self,
        tc: &TurnCtx<'_>,
        correlation_id: &str,
        tool: &dyn Tool,
        call: &ToolUse,
        ran_at: Posture,
    ) -> Result<CallOutcome> {
        Self::harness_started(tc, correlation_id, tool, call);
        let started = theseus_protocol::now_unix_ms();
        let t0 = Instant::now();
        let approved = ran_at == Posture::Approve;
        let ids = (call.id.as_str(), correlation_id);
        let done =
            crate::rex::tools::run(&self.rex, tc, tool.name(), &call.input, ids, approved).await;
        let none = crate::task_graph::tools::Done::default();
        self.harness_done(tc, correlation_id, tool, call, (started, t0), (done, none))
    }
}
