//! The owner's runs, each on his press of a card (issues 125 and 127): where the approved call of `judge.backfill`
//! or `import.notes` runs, with the press its confirm kept, and the floor such a run's directory is checked against.
//! And the Rex tools' calls (issue 83), which wait on the `rex` program as an async tool waits, and an act's posture
//! on the owner's own `[policy.tools]` line (issue 138, `rex::told`). Moved out of `toolrun.rs` for its size.

use std::path::PathBuf;
use std::time::Instant;

use anyhow::Result;
use serde_json::Value;
use theseus_tools::Tool;

use super::{guarded_paths, CallOutcome, ToolRuntime, TurnCtx};
use crate::policy::{Decision, Posture};
use crate::provider::ToolUse;
use crate::rex::told::Line;
use crate::rex::tools::Ran;

/// The floor's paths (Theseus's own state, the vault's token, the prompt files) from `cfg`: what a tool that walks a
/// directory of the owner's naming must never be in or over (`import::notes_tool`, issue 127).
pub(crate) fn floor_paths(cfg: &crate::Config) -> Vec<PathBuf> {
    let mut floor = guarded_paths(cfg).1;
    floor.extend(crate::lsp::own::floor(&super::state_dir_in_use(cfg)));
    floor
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

    /// An owner's act (`owner_acts`): on his kept press, the card's item and no other.
    pub(super) fn owner_act_tool(
        &self,
        tc: &TurnCtx<'_>,
        correlation_id: &str,
        call: &ToolUse,
        (tool, ran_at): (&str, Posture),
    ) -> Result<(String, Value), String> {
        crate::owner_acts::run(
            self.config_change.core(),
            tc,
            self.profile.take_yes(correlation_id),
            tool,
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
        // A told act asks its line and its floor again here, where it runs (issue 138).
        let ran = match (ran_at, crate::rex::is_act(tool.name())) {
            (Posture::Approve, _) => Ran::Pressed,
            (Posture::Notify, true) => match (
                self.rex_line(tool.name()),
                self.rex_floor(tc, tool.name(), &call.input),
            ) {
                (Line::Told(setting), None) => Ran::Told(setting),
                (Line::Asks, _) => Ran::Held("the owner's settings do not tell it".into()),
                (Line::Told(_), Some(why)) => Ran::Held(why),
            },
            _ => Ran::Unasked,
        };
        let ids = (call.id.as_str(), correlation_id);
        let done = crate::rex::tools::run(&self.rex, tc, tool.name(), &call.input, ids, ran).await;
        let none = crate::task_graph::tools::Done::default();
        self.harness_done(tc, correlation_id, tool, call, (started, t0), (done, none))
    }

    /// A Rex act's posture (issue 138), applied after `rex::tools::asks` made it `approve`: told when
    /// the owner's own `[policy.tools]` line says `notify` and the floor is clear; else the card, with
    /// the floor's reason when the line said `notify`. Read from his settings and his tightening
    /// alone, never from `d`, which a grant, a routine, a mode or a judgment may have moved. With no
    /// such line it costs nothing.
    pub(super) fn rex_posture(
        &self,
        tc: &TurnCtx<'_>,
        tool: &str,
        input: &Value,
        summary: &str,
        d: Decision,
    ) -> Decision {
        if !crate::rex::is_act(tool) {
            return d;
        }
        let line = self.rex_line(tool);
        if line == Line::Asks {
            return d;
        }
        let held = self.rex_floor(tc, tool, input);
        crate::rex::told::decide(&line, held, tool, summary, d)
    }

    /// The owner's own line for a Rex act, and his tightening of it (`rex::told::line`).
    fn rex_line(&self, tool: &str) -> Line {
        let t = self.tightened.get(tool);
        crate::rex::told::line(
            &self.policy,
            t.as_ref().map(crate::tighten::as_tightened),
            tool,
        )
    }

    /// Why the floor keeps a Rex act on its card now (`rex::told::floor`), or why its notice cannot
    /// be told whole in one message; none when it may be told.
    fn rex_floor(&self, tc: &TurnCtx<'_>, tool: &str, input: &Value) -> Option<String> {
        crate::rex::told::floor(tc.store, tc.session_id).or_else(|| {
            match crate::rex::tools::told_notice(&self.rex, tc.scrubber, tool, input) {
                Some(n) if crate::rex::told::fits(&n) => None,
                Some(_) => Some(format!(
                    "its notice would be longer than one message shows whole ({} characters); its card \
                     shows it in parts",
                    crate::rex::told::NOTICE_UNITS
                )),
                None => Some("its notice could not be drawn".into()),
            }
        })
    }
}
