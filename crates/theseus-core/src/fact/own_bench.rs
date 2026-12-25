//! A replay's fact (theseus-pw1q.12): a past turn sent to another profile by
//! hand, or by a minted flow's A/B (`turn.replayed`). A row and a sentence;
//! neither carries a reply's text.

use serde_json::{json, Value};
use theseus_protocol::NarrativePart::Model;
use theseus_protocol::{own_bench::TurnReplayResult, LedgerKind};

use super::{Fact, Say};
use crate::narrative;

/// A turn's first request, rebuilt and sent to another profile. Written by
/// `turn.replay` and by the mint's A/B; it is the only thing a replay writes.
pub struct TurnReplayed<'a> {
    pub by: &'a str,
    pub result: &'a TurnReplayResult,
    /// The model the original ran on and its first loop's cost.
    pub from_model: &'a str,
    /// The effort it ran at; empty: the profile's own.
    pub from_effort: &'a str,
}

impl Fact for TurnReplayed<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::TurnReplayed);

    fn row(&self) -> Value {
        let r = self.result;
        json!({
            "by": self.by,
            "profile": r.profile,
            "model": r.replay.model,
            "effort": r.effort,
            "scope": r.scope,
            "request_digest": r.request_digest,
            "from_model": self.from_model,
            "from_cost_usd": r.original.cost_usd,
            "input_tokens": r.replay.input_tokens,
            "output_tokens": r.replay.output_tokens,
            "replay_cost_usd": r.replay.cost_usd,
            "cost_usd": r.cost_usd,
            "elapsed_ms": r.elapsed_ms,
            "tool_calls": r.replay.tool_calls.len(),
            "from_effort": self.from_effort,
            "whole": r.whole.as_ref().map(|w| json!({
                "loops": w.loops, "capped": w.capped,
                "calls": w.calls.iter().map(|c| json!({"tool": c.tool, "how": c.how, "exit": c.exit})).collect::<Vec<_>>(),
                "stubs": w.calls.iter().filter(|c| c.how == "stub").map(|c| c.tool.as_str()).collect::<Vec<_>>(),
                "changed": w.changed, "original_changed": w.original_changed,
                "same": {"tests": w.same.tests, "files": w.same.files, "exits": w.same.exits},
                "caveats": w.caveats,
            })),
        })
    }

    fn narrate(&self, say: &mut Say<'_>) {
        let r = self.result;
        say.line(
            Model,
            format!(
                "Replayed turn {}'s {} on {} ({}): {} out, {}.",
                narrative::short(&r.turn),
                if r.whole.is_some() {
                    "whole turn"
                } else {
                    "first request"
                },
                r.profile,
                r.replay.model,
                narrative::count(r.replay.output_tokens, "token", "tokens"),
                narrative::money(Some(r.cost_usd)),
            ),
        );
    }
}
