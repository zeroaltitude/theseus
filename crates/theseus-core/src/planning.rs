//! A turn's planning (issue 153), read from its nodes: the core's side of
//! `theseus_protocol::planning`, whose rule it feeds. The turn's end asks it
//! once, for the reply's post and the turn's result
//! (`TurnRunner::planned`), and a Discord place asks it again for a turn it
//! reads back after a restart (`theseus-discord`'s `render/refold.rs`).

use theseus_protocol::planning::{of_steps, Step};
use theseus_store::{kinds, NewRecord};

use crate::node::{Body, Node};
use crate::store::Store;

/// The loops of turn `<id>` that were its planning, as its end decided:
/// `planning.<turn id>`, by turn and not by session, so that a page of a
/// conversation, one that a fork inherited included, asks for its own turns'
/// alone. Written in the turn's last frame, when there are any.
const PREFIX: &str = "planning.";

/// The record of it.
pub fn record(turn_id: &str, loops: &[u32]) -> anyhow::Result<NewRecord> {
    NewRecord::json(kinds::META, Some(&format!("{PREFIX}{turn_id}")), &loops)
}

/// What turn `turn_id`'s end called planning: none for a turn that wrote none,
/// runs still, failed, was stopped, or ended before this was kept.
pub fn kept(store: &Store, turn_id: &str) -> anyhow::Result<Vec<u32>> {
    Ok(store
        .get_meta(&format!("{PREFIX}{turn_id}"))?
        .unwrap_or_default())
}

/// A node as a step of its turn; None for one the rule does not read.
pub fn step_of(n: &Node) -> Option<Step<'_>> {
    match &n.body {
        Body::UserMessage { .. } => Some(Step::Message {
            author: n.author.as_deref().unwrap_or(""),
        }),
        Body::AssistantMessage { .. } => Some(Step::Answer {
            loop_index: n.loop_index?,
            text: text_of(n).is_some(),
        }),
        Body::ToolCall { tool, .. } => Some(Step::Call {
            loop_index: n.loop_index?,
            tool,
        }),
        _ => None,
    }
}

/// What an assistant's node said; None for no words, or for another node.
pub fn text_of(n: &Node) -> Option<String> {
    match &n.body {
        Body::AssistantMessage { blocks, .. } => {
            Some(crate::provider::text_of(blocks)).filter(|t| !t.trim().is_empty())
        }
        _ => None,
    }
}

/// Turn `turn_id`'s planning among `nodes` (its session's, oldest first):
/// each loop and its words, in order.
pub fn of_turn(nodes: &[(u64, Node)], turn_id: &str) -> Vec<(u32, String)> {
    let turn = || {
        nodes
            .iter()
            .map(|(_, n)| n)
            .filter(|n| n.turn_id.as_deref() == Some(turn_id))
    };
    let loops = of_steps(turn().filter_map(step_of));
    turn()
        .filter(|n| n.loop_index.is_some_and(|i| loops.contains(&i)))
        .filter_map(|n| Some((n.loop_index?, text_of(n)?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use theseus_protocol::planning::NUDGES;

    /// The rule's list of nudges is the core's, whose answers go to no place.
    #[test]
    fn the_rules_nudges_are_the_harnesss() {
        let mut ours = crate::content::HARNESS_NUDGE_AUTHORS;
        let mut rule = NUDGES;
        ours.sort_unstable();
        rule.sort_unstable();
        assert_eq!(ours, rule);
    }
}
