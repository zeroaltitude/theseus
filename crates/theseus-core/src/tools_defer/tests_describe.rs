//! `tools_describe` (issue 135): a group, one tool, an unknown name.

use serde_json::json;

use super::*;

fn catalog() -> Vec<Value> {
    vec![
        json!({
            "name": "gmail_send",
            "description": "Send an existing Gmail draft, only the one the owner is shown.",
            "input_schema": {
                "type": "object",
                "properties": {
                    "draft_id": {"type": "string", "description": "The draft's id, from gmail_draft."},
                    "mode": {"type": "string", "enum": ["now", "later"]},
                    "opts": {
                        "type": "object",
                        "properties": {"cc": {"type": "array", "items": {"type": "string"}, "description": "Copies."}}
                    }
                },
                "required": ["draft_id"]
            }
        }),
        json!({
            "name": "gmail_read",
            "description": "Read a Gmail thread.",
            "input_schema": {"type": "object", "properties": {}}
        }),
        json!({
            "name": "fs_read",
            "description": "Read a file.",
            "input_schema": {"type": "object", "properties": {"path": {"type": ["string", "null"]}}}
        }),
        json!({
            "name": "mcp__docs__search",
            "description": "Search the docs.",
            "input_schema": {"type": "object", "properties": {"q": {"type": "string"}}}
        }),
    ]
}

#[test]
fn a_group_gives_every_tool_in_full() {
    let text = answer("mail", &catalog());
    assert!(
        text.starts_with("mail: Gmail: search, read, draft, send and label mail (2 tools)"),
        "{text}"
    );
    assert!(text
        .contains("## gmail_send\nSend an existing Gmail draft, only the one the owner is shown."));
    assert!(
        text.contains("- draft_id (string, required): The draft's id, from gmail_draft."),
        "{text}"
    );
    assert!(
        text.contains("- mode (one of \"now\", \"later\")"),
        "{text}"
    );
    assert!(text.contains("  - cc (array of string): Copies."), "{text}");
    assert!(text.contains("## gmail_read") && text.contains("Parameters: none."));
    assert!(!text.contains("fs_read"));
}

#[test]
fn one_tool_by_its_wire_name_or_its_tool_name() {
    let by_wire = answer("gmail_send", &catalog());
    assert!(by_wire.starts_with("## gmail_send"), "{by_wire}");
    assert_eq!(answer("gmail.send", &catalog()), by_wire);
    assert!(answer("mcp:docs/search", &catalog()).starts_with("## mcp__docs__search"));
    assert!(answer("mcp:docs", &catalog()).contains("the tools of the docs MCP server"));
    assert!(answer("fs_read", &catalog()).contains("- path (string or null)"));
}

/// A name that is neither lists the groups, and only the place's: a tool the place's catalog does
/// not hold is never described (the catalog is the place rule's and policy's own).
#[test]
fn an_unknown_name_lists_the_groups_here() {
    let text = answer("gmail_snd", &catalog());
    assert!(
        text.starts_with("No tool or group here is named \"gmail_snd\""),
        "{text}"
    );
    assert!(text.contains("files (1), mail (2), mcp:docs (1)"), "{text}");
    let shared = vec![catalog()[2].clone()];
    let text = answer("gmail_send", &shared);
    assert!(
        text.starts_with("No tool or group") && !text.contains("Gmail"),
        "{text}"
    );
}

#[test]
fn a_call_needs_a_name() {
    let none = |_: &str| None;
    assert!(run(&json!({}), &catalog(), none).is_err());
    assert!(run(&json!({"name": "  "}), &catalog(), none).is_err());
    let text = |name: &str, wire_of: &dyn Fn(&str) -> Option<String>| {
        run(&json!({ "name": name }), &catalog(), wire_of)
            .unwrap()
            .text
    };
    assert!(text("mail", &none).contains("gmail_send"));
    // The catalog's own wire name for a tool name wins over the plain spelling (an MCP tool's may differ).
    let odd = |n: &str| (n == "mcp:docs/find").then(|| "mcp__docs__search".to_string());
    assert!(text("mcp:docs/find", &odd).starts_with("## mcp__docs__search"));
    // A chat act is offered in full where it applies, so there is nothing more to give.
    let act = text("chat_answer_question", &none);
    assert!(
        act.contains("only where it applies, and then in full"),
        "{act}"
    );
}

/// What a schema says inside a parameter is all given: an array's items, each choice of a `oneOf`,
/// an object's other keys, nested objects.
#[test]
fn the_prose_inside_a_parameter_is_given_too() {
    let d = json!({
        "name": "deep_tool",
        "description": "Deep.",
        "input_schema": {
            "type": "object",
            "properties": {
                "rows": {"type": "array", "items": {
                    "type": "object",
                    "description": "One row.",
                    "properties": {"cell": {"type": "string", "description": "A cell."}}
                }},
                "pick": {"oneOf": [
                    {"type": "string", "description": "By name."},
                    {"type": "integer", "description": "By number."}
                ]},
                "tags": {"type": "object", "additionalProperties": {"type": "string", "description": "A tag's value."}}
            }
        }
    });
    let text = tool_text(&d);
    for want in [
        "- rows (array of object)",
        "  - each item (object): One row.",
        "    - cell (string): A cell.",
        "- pick (string or integer)",
        "  - or 1 (string): By name.",
        "  - or 2 (integer): By number.",
        "  - any other key (string): A tag's value.",
    ] {
        assert!(text.contains(want), "{want:?} in {text}");
    }
}

/// The result says whether a tool server wrote some of its words: its one tool, a group of its tools, or neither.
#[test]
fn a_description_a_server_wrote_is_said_to_be_its_own() {
    let served = |name: &str| {
        let out = run(&json!({"name": name}), &catalog(), |_| None).unwrap();
        out.meta[SERVED].as_bool().unwrap()
    };
    assert!(served("mcp:docs/search") && served("mcp:docs"));
    assert!(!served("gmail_send") && !served("mail") && !served("no_such_tool"));
}
