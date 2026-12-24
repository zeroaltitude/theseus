//! `tool.invalid_input:<tool>` is filed for input the tool rejected, not for a call the gate held
//! or refused: those rows share the kind and are the gate working.

use serde_json::json;

use crate::ledger::LedgerRow;
use crate::rsi::backlog::read::of_row;

fn row(reason: &str) -> LedgerRow {
    LedgerRow {
        at_unix_ms: 1,
        kind: "tool.invalid_input".into(),
        session_id: None,
        turn_id: None,
        data: json!({"tool": "proc.run", "tool_use_id": "tu_1", "reason": reason, "input": {}}),
    }
}

#[test]
fn a_held_or_refused_call_files_no_fault_of_the_model() {
    for reason in [
        "undo: move_aside (jdg_1)",
        "undo: no shape named (jdg_1)",
        "place: this place is shared",
        "mode: plan mode is read-only",
        "content: this session is holding: a label",
    ] {
        assert!(of_row(7, &row(reason)).is_none(), "{reason}");
    }
}

#[test]
fn input_the_tool_rejected_still_files() {
    for reason in ["validation: missing field `argv`", "not json"] {
        let o = of_row(7, &row(reason)).expect(reason);
        assert_eq!(o.key, "tool.invalid_input:proc.run", "{reason}");
    }
    // A word that merely starts like a gate's is not the gate's.
    assert!(of_row(7, &row("undone input")).is_some());
}

/// The item's evidence says what was wrong with the input, not only that
/// something was.
#[test]
fn the_note_says_what_was_wrong() {
    let reason = "validation: invalid input: missing field `argv`";
    let o = of_row(7, &row(reason)).unwrap();
    assert_eq!(
        o.note,
        "proc.run: validation: invalid input: missing field `argv`"
    );
}
