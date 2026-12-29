//! A refused answer to a question is a cause named by the question's tool. Its row has a `tool` and
//! no `act`, and the read looked at `act` alone: every refused answer, whatever it answered, was
//! one cause called `unknown`, with a note that did not say why.

use serde_json::{json, Value};

use super::read::{of_row, Obs};
use crate::ledger::LedgerRow;

fn refused(data: Value) -> Obs {
    of_row(1, &LedgerRow::named("approval.refused", None, None, data)).unwrap()
}

/// The row `ActRefused` writes for an answer.
fn answer(tool: &str) -> Value {
    json!({"correlation_id": "act_1", "tool": tool, "approve": true, "who": "the example client",
           "via": "cli", "why": "only the owner answers it", "by": "the example client"})
}

/// Answers to two tools' questions are two causes, each named by its tool, and the note says where
/// the answer came from and why it did not count.
#[test]
fn a_refused_answer_is_named_by_its_tool_and_says_why() {
    let o = refused(answer("fs.edit"));
    assert_eq!(o.key, "approval.refused:answer:fs.edit");
    assert_eq!(o.title, "Answers refused for fs.edit");
    assert_eq!(
        o.note,
        "an answer to fs.edit refused through cli: only the owner answers it"
    );
    assert_ne!(refused(answer("proc.run")).key, o.key);
}

/// An act that names a tool too is still keyed by the act, and its note says why as well.
#[test]
fn a_refused_act_keeps_its_key_and_says_why() {
    let o = refused(
        json!({"act": "policy.tighten", "tool": "fs.edit", "who": "someone",
                           "via": "mcp", "why": "it is never an approval surface"}),
    );
    assert_eq!(o.key, "approval.refused:policy.tighten");
    assert_eq!(o.title, "Approvals refused for policy.tighten");
    assert_eq!(
        o.note,
        "policy.tighten refused through mcp: it is never an approval surface"
    );
}
