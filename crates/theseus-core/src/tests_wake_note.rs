//! How long a wake's note may be: `wake.at` states its limits where the model
//! reads them before it writes, a check-in's note has more room than a message
//! posted to the owner, and a refusal says how to put the note right.

use serde_json::{json, Value};
use theseus_tools::{Tool, ToolCtx};

use crate::wake::WakeAt;

fn plan(input: Value) -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    WakeAt
        .plan(&input, &ToolCtx::for_tests(dir.path()))
        .map(|_| ())
}

fn note(chars: usize) -> String {
    "é".repeat(chars)
}

#[test]
fn the_schema_states_both_limits() {
    let schema = WakeAt.input_schema();
    let says = schema["properties"]["note"]["description"]
        .as_str()
        .unwrap();
    assert!(says.contains("4000 characters"), "{says}");
    assert!(says.contains("2000 with for = owner"), "{says}");
}

#[test]
fn a_check_in_takes_a_note_longer_than_a_message() {
    for chars in [2_000, 2_175, 4_000] {
        assert_eq!(
            plan(json!({"after": "1h", "note": note(chars)})),
            Ok(()),
            "{chars} characters"
        );
    }
}

#[test]
fn a_check_in_over_its_limit_is_told_how_to_fit() {
    let why = plan(json!({"after": "1h", "for": "self", "note": note(4_060)})).unwrap_err();
    assert!(why.contains("4060 characters, over the 4000"), "{why}");
    assert!(why.contains("shorten it by at least 60"), "{why}");
}

#[test]
fn a_reminder_for_the_owner_still_fits_one_message() {
    for say_only in [false, true] {
        let set = |chars| {
            plan(json!({"after": "1h", "for": "owner", "say_only": say_only, "note": note(chars)}))
        };
        assert_eq!(set(2_000), Ok(()));
        let why = set(2_001).unwrap_err();
        assert!(why.contains("over the 2000 a reminder"), "{why}");
    }
}
