//! What a turn wrote on its way, apart from its reply (issue 153). A model
//! writes a line or two before it calls its tools ("Let me look at the config
//! first"): that is the turn's **planning**, and every surface folds it away
//! once the reply is there, as Discord folds a turn's steps.
//!
//! The rule is read from the turn's typed parts, never from the words: a
//! loop's text is planning when the loop called a tool and a later loop of
//! the turn has text. So a turn's last words are always its reply, whatever
//! came after them, and a turn that called nothing has no planning.
//!
//! One loop that called nothing is a draft all the same: the answer the
//! harness held at the turn's end over an edit's errors ([`HELD`], issue
//! 162). The model is asked for its whole answer again, and that one is the
//! reply; the person never sees the two.
//!
//! Two loops that called a tool keep their words in sight all the same:
//! - the first words after a person's message that joined the turn while it
//!   worked: they answer that person;
//! - the words beside a question to the owner (`owner_ask`): they are the
//!   question's own introduction.
//!
//! Words that answered a harness nudge go to no place (theseus-emqbm), so
//! they are no planning either, unless they are the turn's last.
//!
//! The core decides it once, at the turn's end, and says it in the reply's
//! post, in the turn's result ([`Planned`]) and in its `turn.ended` row
//! (`planning`, the loops), which `session.history` and the cockpit read: a
//! conversation read back folds what the turn's own end called planning, and
//! nothing of a turn that runs still, failed, was stopped, or ended before
//! the row said it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The harness's nudges, whose answers go to no place: the core's
/// `content::HARNESS_NUDGE_AUTHORS`, which a test there holds equal to this.
pub const NUDGES: [&str; 5] = [
    "harness:progress",
    "harness:stop_nudge",
    "harness:helper",
    "harness:promise",
    "harness:reask",
];

/// The author of the harness's note that holds a turn at its end and asks for
/// the whole answer again: the answer before it is a draft.
pub const HELD: &str = "harness:edit_errors";

/// The authors of a user-role node nobody typed: the harness's lines, a
/// task's report, a wake's note, an MCP server's.
const RELAYED: [&str; 4] = ["harness:", "task:", "wake:", "mcp"];

/// One thing a turn did, in its order, as the rule reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step<'a> {
    /// A user-role message: a person's, or one relayed by the harness, a task
    /// or a wake, as its author says.
    Message { author: &'a str },
    /// The model's answer in a loop, and whether it holds any text.
    Answer { loop_index: u32, text: bool },
    /// A tool the loop called.
    Call { loop_index: u32, tool: &'a str },
}

/// What the rule knows of one loop.
#[derive(Debug, Default)]
struct Loop {
    text: bool,
    called: bool,
    /// Its words stay in sight though it called a tool.
    kept: bool,
    /// It answered a harness nudge: its words go to no place.
    quiet: bool,
    /// The harness held the turn at it, and asked for the answer again.
    held: bool,
}

/// The loops of one turn whose words are its planning, in order, from what
/// the turn did, oldest first.
pub fn of_steps<'a>(steps: impl IntoIterator<Item = Step<'a>>) -> Vec<u32> {
    let mut loops: BTreeMap<u32, Loop> = BTreeMap::new();
    let (mut began, mut owed, mut nudged) = (false, false, false);
    for s in steps {
        match s {
            // The message the turn began with is not one that joined it.
            Step::Message { author } => {
                if NUDGES.contains(&author) {
                    nudged = true;
                } else if author == HELD {
                    if let Some(mut l) = loops.last_entry() {
                        l.get_mut().held = true;
                    }
                } else if began && !RELAYED.iter().any(|r| author.starts_with(r)) {
                    owed = true;
                }
            }
            Step::Answer { loop_index, text } => {
                began = true;
                let l = loops.entry(loop_index).or_default();
                l.text = text;
                // A person's message outranks a nudge riding in the same call.
                l.quiet = std::mem::take(&mut nudged) && !owed;
                if text && owed {
                    l.kept = true;
                    owed = false;
                }
            }
            Step::Call { loop_index, tool } => {
                let l = loops.entry(loop_index).or_default();
                l.called = true;
                l.kept |= tool == crate::work::ask::OWNER_ASK;
            }
        }
    }
    let Some(last) = loops.iter().rev().find(|(_, l)| l.text).map(|(i, _)| *i) else {
        return Vec::new();
    };
    loops
        .iter()
        .filter(|(i, l)| **i < last && l.text && !l.quiet)
        .filter(|(_, l)| l.held || (l.called && !l.kept))
        .map(|(i, _)| *i)
        .collect()
}

/// A turn's planning, told with its result: absent from a turn that wrote
/// none, whose `output` is its reply.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Planned {
    /// The loops whose words are planning, in order.
    pub loops: Vec<u32>,
    /// `output` without them: what the turn answered.
    pub reply: String,
}

impl crate::TurnSubmitResult {
    /// What the turn answered: its `output`, its planning left out.
    pub fn reply(&self) -> &str {
        self.planned.as_ref().map_or(&self.output, |p| &p.reply)
    }

    /// Whether loop `loop_index`'s words are the turn's planning.
    pub fn plans(&self, loop_index: u32) -> bool {
        self.planned
            .as_ref()
            .is_some_and(|p| p.loops.contains(&loop_index))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NodeInfo;

    #[derive(Deserialize)]
    struct Case {
        name: String,
        nodes: Vec<NodeInfo>,
        planning: Vec<String>,
    }

    fn step_of(n: &NodeInfo) -> Option<Step<'_>> {
        match n.kind.as_str() {
            "user_message" => Some(Step::Message {
                author: n.author.as_deref().unwrap_or(""),
            }),
            "assistant_message" => Some(Step::Answer {
                loop_index: n.loop_index?,
                text: !n.text.trim().is_empty(),
            }),
            "tool_call" => Some(Step::Call {
                loop_index: n.loop_index?,
                tool: n.detail["tool"].as_str().unwrap_or(""),
            }),
            _ => None,
        }
    }

    /// The rule, case by case: turns as their nodes, and which are planning.
    #[test]
    fn the_rule_reads_the_typed_parts_case_by_case() {
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("../tests/fixtures/planning.json")).unwrap();
        assert!(cases.len() >= 10);
        for c in cases {
            let loops = of_steps(c.nodes.iter().filter_map(step_of));
            let said = |n: &&NodeInfo| n.kind == "assistant_message";
            let got: Vec<&str> = c
                .nodes
                .iter()
                .filter(said)
                .filter(|n| n.loop_index.is_some_and(|i| loops.contains(&i)))
                .map(|n| n.node_id.as_str())
                .collect();
            assert_eq!(got, c.planning, "{}", c.name);
        }
    }

    /// Whatever a turn did, its last words are never planning: the rule can
    /// never leave a turn with nothing to show. Every turn of up to four
    /// loops, each with or without text, a call and a question.
    #[test]
    fn a_turns_last_words_are_never_planning() {
        let mut turns = 0;
        for n in 1..=4u32 {
            for bits in 0..(1u32 << (3 * n)) {
                let mut steps = vec![Step::Message { author: "ana" }];
                let mut last = None;
                for i in 0..n {
                    let b = bits >> (3 * i);
                    let text = b & 1 != 0;
                    steps.push(Step::Answer {
                        loop_index: i,
                        text,
                    });
                    if text {
                        last = Some(i);
                    }
                    if b & 2 != 0 {
                        let tool = if b & 4 != 0 { "owner_ask" } else { "fs.read" };
                        steps.push(Step::Call {
                            loop_index: i,
                            tool,
                        });
                    } else if b & 4 != 0 {
                        steps.push(Step::Message {
                            author: "harness:promise",
                        });
                    }
                }
                let got = of_steps(steps);
                assert!(
                    last.is_none_or(|l| !got.contains(&l)),
                    "{n} {bits:b}: {got:?}"
                );
                assert!(last.is_some() || got.is_empty());
                turns += 1;
            }
        }
        assert_eq!(turns, 8 + 64 + 512 + 4096);
    }

    #[test]
    fn a_result_without_planning_answers_with_its_whole_output() {
        let mut r = crate::TurnSubmitResult {
            output: "Look first.\n\nIt is 7.".into(),
            ..Default::default()
        };
        assert_eq!(r.reply(), "Look first.\n\nIt is 7.");
        assert!(!r.plans(0));
        r.planned = Some(Planned {
            loops: vec![0],
            reply: "It is 7.".into(),
        });
        assert_eq!(r.reply(), "It is 7.");
        assert!(r.plans(0) && !r.plans(1));
    }
}
