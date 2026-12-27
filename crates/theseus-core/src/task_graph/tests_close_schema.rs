//! `task.close` asks in its schema for what it refuses a call without: a `done` with no evidence is
//! invalid input, so the schema may not call `evidence` optional.

use serde_json::{json, Value};
use theseus_tools::Tool;

use super::tools::{close_in, TaskClose};

/// A close that gives only what `schema` requires, of what a model would fill in.
fn only_required(schema: &Value) -> Value {
    let full = json!({
        "id": "tsk_0000kite", "version": 1, "outcome": "done", "open": "inbox",
        "evidence": [{"identity": "file:kites.txt"}],
    });
    let required = schema["required"].as_array().unwrap();
    let names = required.iter().map(|n| n.as_str().unwrap());
    names.map(|n| (n.to_string(), full[n].clone())).collect()
}

#[test]
fn a_done_that_gives_what_the_schema_requires_is_valid() {
    let whole = TaskClose.input_schema();
    // Listed in brief, a tool keeps its schema's structure and loses its words.
    let brief = crate::tools_defer::terse::bare(&whole);
    for schema in [whole, brief] {
        let input = only_required(&schema);
        let read = close_in(&input);
        assert!(read.is_ok(), "{input}: {read:?}");
    }
}

#[test]
fn the_schema_says_when_evidence_may_be_empty() {
    let schema = TaskClose.input_schema();
    let words = schema["properties"]["evidence"]["description"].as_str();
    let words = words.unwrap_or_default();
    assert!(
        words.contains("`done`") && words.contains("at least one"),
        "{words:?}"
    );
}

#[test]
fn only_done_is_refused_without_evidence() {
    let close = |outcome: &str| json!({"id": "tsk_0000kite", "version": 1, "outcome": outcome});
    for outcome in ["abandoned", "failed"] {
        let mut input = close(outcome);
        assert!(close_in(&input).is_ok(), "{outcome}, with none named");
        input["evidence"] = json!([]);
        assert!(close_in(&input).is_ok(), "{outcome}, with an empty list");
    }
    let refused = close_in(&close("done")).unwrap_err();
    // The refusal shows the shape that would be taken.
    assert!(
        refused.contains(r#"[{"identity": "commit:<sha>"}]"#),
        "{refused}"
    );
}
