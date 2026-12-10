//! A call the gate refused by a rule of code is no `tool.invalid_input` cause: the model's input
//! was sound. Three GitHub act calls a task the owner did not start made, each refused by the
//! owner's wall, were filed as "The model sends github.thread_reply invalid input".

use serde_json::json;

use super::read::of_row;
use crate::ledger::LedgerRow;

fn refused(tool: &str, reason: &str) -> LedgerRow {
    LedgerRow::named(
        "tool.invalid_input",
        None,
        None,
        json!({"tool": tool, "tool_use_id": "toolu_1", "reason": reason, "input": {}}),
    )
}

/// The owner's wall, as the gate records it now, files nothing; nor do a place's, a mode's or a
/// content label's refusals, or a hold, which are the gate working as the wall is.
#[test]
fn a_refusal_by_a_rule_of_code_is_not_a_cause() {
    let owners = crate::policy::modes::refusal_reason(
        "github.thread_reply is the owner's own act: this task was not started from the owner's \
         own turn; nothing was sent",
    );
    assert!(owners.starts_with("owner: "), "{owners}");
    for reason in [
        owners.as_str(),
        "place: github.thread_reply is not offered in #lab",
        "mode: plan mode: read-only; present the plan with plan_present",
        "content: this session is holding: injection",
        "undo: move_aside (jdg_1)",
    ] {
        assert!(
            of_row(1, &refused("github.thread_reply", reason)).is_none(),
            "{reason}"
        );
    }
}

/// Input the tool could not read still files, as does a word that only begins like the wall's.
#[test]
fn input_the_tool_rejected_still_files() {
    for reason in [
        "validation: invalid input: thread is not a node id",
        "not json",
        "placement: a word that only begins like a place's",
        "ownership: a word that only begins like the owner's wall",
    ] {
        let o = of_row(1, &refused("github.thread_reply", reason));
        assert_eq!(
            o.map(|o| o.key),
            Some("tool.invalid_input:github.thread_reply".to_string()),
            "{reason}"
        );
    }
}
