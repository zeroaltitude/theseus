//! `session.history`'s `planning` (issue 153): the messages of a page that a
//! surface folds, because their turns' own ends called them planning
//! (`crate::planning::kept`): one read by key a turn, whatever page the turn's
//! calls are on, however many turns came after it, and in a fork too.

use std::collections::HashMap;

use super::server::RpcFailure;
use super::Core;
use crate::node::{Body, Node};

impl Core {
    /// The ids of a page's messages that are their turns' planning.
    pub(super) fn page_planning(&self, nodes: &[(u64, Node)]) -> Result<Vec<String>, RpcFailure> {
        let mut kept: HashMap<&str, Vec<u32>> = HashMap::new();
        let mut out = Vec::new();
        for (_, n) in nodes {
            let (Body::AssistantMessage { .. }, Some(turn), Some(i)) =
                (&n.body, n.turn_id.as_deref(), n.loop_index)
            else {
                continue;
            };
            if !kept.contains_key(turn) {
                kept.insert(turn, crate::planning::kept(&self.store, turn)?);
            }
            if kept[turn].contains(&i) {
                out.push(n.id.clone());
            }
        }
        Ok(out)
    }
}
