//! `rsi.evidence`'s run. `self.propose_change`, whose gate runs for minutes, is one of the calls the harness waits on
//! (`behind::waited`): a cancel does not cut it short, the kill switch and a stop are asked between its phases, and its
//! gate is bounded by `rsi::tree::GATE_SILENCE`.

use serde_json::Value;

use super::{ToolRuntime, TurnCtx};

impl ToolRuntime {
    /// `rsi.evidence`: read-only, and for a self session alone (theseus-cudar). It sits here, as
    /// `proc.sudo`'s wall sits beside `decided`, so `run_harness` stays under clippy's line limit.
    pub(super) fn run_evidence(
        &self,
        tc: &TurnCtx<'_>,
        input: &Value,
    ) -> Result<(String, Value), String> {
        match crate::rsi::own_tree::is_self(self, tc.session_id) {
            true => crate::rsi::evidence::run(
                self.self_pr.state_dir(),
                tc.store,
                theseus_protocol::now_unix_ms(),
                input,
            ),
            false => Err("only a self session may read its evidence".into()),
        }
    }
}
