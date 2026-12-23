//! `session.history`'s `planning` (issue 153): the messages of a page that a
//! surface folds, because their turns' own ends called them planning.

use std::collections::HashMap;

use serde_json::Value;
use theseus_protocol::{LedgerKind, LedgerTailParams};

use super::server::RpcFailure;
use super::Core;
use crate::node::{Body, Node};

impl Core {
    /// The ids of a page's messages that are their turns' planning (issue 153), as each turn's `turn.ended` row says:
    /// a turn with no such row (it runs, it failed) or whose row names none (it was stopped) has none.
    pub(super) fn page_planning(
        &self,
        session: &str,
        nodes: &[(u64, Node)],
    ) -> Result<Vec<String>, RpcFailure> {
        let called = |(_, n): &&(u64, Node)| matches!(n.body, Body::ToolCall { .. });
        if !nodes.iter().any(|n| called(&n)) {
            return Ok(Vec::new());
        }
        let ended = self.ledger_tail(LedgerTailParams {
            n: Some(1000),
            kind: Some(LedgerKind::TurnEnded.as_str().into()),
            session_id: Some(session.into()),
            since_ms: nodes.first().map(|(_, n)| n.created_at_ms),
            ..Default::default()
        })?;
        let loops: HashMap<&str, &Value> = ended
            .rows
            .iter()
            .filter_map(|r| Some((r.turn_id.as_deref()?, r.data.get("planning")?)))
            .collect();
        let plans = |n: &Node| {
            let of_turn = n.turn_id.as_deref().and_then(|t| loops.get(t));
            let of_turn = of_turn.and_then(|l| l.as_array());
            matches!(n.body, Body::AssistantMessage { .. })
                && of_turn
                    .is_some_and(|l| l.iter().any(|i| i.as_u64() == n.loop_index.map(u64::from)))
        };
        let planning = nodes.iter().filter(|(_, n)| plans(n));
        Ok(planning.map(|(_, n)| n.id.clone()).collect())
    }
}
