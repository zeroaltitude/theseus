//! A filter given without its part asks for that part, and a field filled with nothing is read as left out: each
//! of these was refused as invalid input. All words invented.

use serde_json::json;

use super::*;

fn parts(input: serde_json::Value) -> Vec<&'static str> {
    match ask_of(&input) {
        Ok(a) => a.parts,
        Err(e) => panic!("{input}: {e}"),
    }
}

#[test]
fn a_filter_with_no_what_gives_its_part_alone() {
    assert_eq!(parts(json!({"words": "reef"})), ["tasks"]);
    assert_eq!(parts(json!({"ended": true})), ["tasks"]);
    assert_eq!(parts(json!({"all": true})), ["projects"]);
    assert_eq!(parts(json!({"id": "tsk_abcd"})), ["projects"]);
    assert_eq!(parts(json!({"routine": "a1b2c3"})), ["routines"]);
    assert_eq!(parts(json!({"since": "2d"})), ["digest"]);
    assert_eq!(parts(json!({"since": "2d", "words": "reef"})), ["tasks"]);
    // The digest is not tied to one conversation: for this one, `since` is the tasks'.
    assert_eq!(parts(json!({"scope": "here", "since": "2d"})), ["tasks"]);
    assert_eq!(
        parts(json!({"scope": "here", "what": ["routines"], "since": "1d"})),
        ["tasks", "routines"]
    );
    assert_eq!(
        parts(json!({"scope": "here", "what": ["digest"], "since": "1d"})),
        ["digest"]
    );
    assert_eq!(
        parts(json!({"what": [], "routine": "a1b2c3", "words": "reef"})),
        ["tasks", "routines"]
    );
}

#[test]
fn a_filter_adds_its_part_to_the_ones_named() {
    assert_eq!(
        parts(json!({"what": ["projects"], "words": "reef"})),
        ["tasks", "projects"]
    );
    assert_eq!(
        parts(json!({"what": ["tasks"], "id": "tsk_abcd"})),
        ["tasks", "projects"]
    );
    assert_eq!(
        parts(json!({"what": ["routines"], "since": "1d"})),
        ["routines", "digest"]
    );
    // One of `since`'s two parts is enough.
    assert_eq!(parts(json!({"what": ["tasks"], "since": "1d"})), ["tasks"]);
}

#[test]
fn a_field_filled_with_nothing_asks_for_nothing() {
    let filled = json!({
        "what": ["tasks"], "words": "", "since": " ", "id": "", "routine": "",
        "ended": false, "all": false, "runs": 5
    });
    let ask = ask_of(&filled).unwrap();
    assert_eq!(ask.parts, ["tasks"]);
    assert!(ask.words.is_none() && ask.since.is_none() && !ask.all);
    assert!(ask.project.is_none() && ask.routine.is_none());
    assert_eq!(
        parts(json!({"words": "", "all": false, "runs": 2})),
        PARTS.to_vec()
    );
    assert_eq!(
        parts(json!({"what": ["routines"], "runs": 2})),
        ["routines"]
    );
}
