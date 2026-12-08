//! `look.work`'s filters and its `digest` part, on the input alone: what is accepted, what is refused in words, and
//! that nothing changes for a call that gives none of them. The played turns, through the whole core, are
//! `config_change/tests_work_filters.rs`. All words invented.

use serde_json::json;

use super::*;

/// `digest` is a part, but never in the default set: omitting `what` is the seven parts as before.
#[test]
fn digest_is_a_part_that_must_be_named() {
    let all = ask_of(&json!({})).unwrap();
    assert_eq!(all.parts, PARTS);
    assert!(!all.parts.contains(&"digest"));
    let named = ask_of(&json!({"what": ["digest"]})).unwrap();
    assert_eq!(named.parts, ["digest"]);
    // It sorts after history, whatever order it was named in.
    let both = ask_of(&json!({"what": ["digest", "history", "tasks"]})).unwrap();
    assert_eq!(both.parts, ["tasks", "history", "digest"]);
    // A part that is not one still says what to choose from, digest included.
    let bad = ask_of(&json!({"what": ["ledger"]})).err().unwrap();
    assert!(bad.contains("digest") && bad.contains("tasks"), "{bad}");
    // The schema offers it and every filter.
    let schema = schema();
    let props = schema["properties"].as_object().unwrap();
    for name in ["words", "since", "ended", "all", "id", "routine", "runs"] {
        assert!(props.contains_key(name), "{name}");
    }
    assert!(schema["properties"]["what"]["items"]["enum"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p == "digest"));
}

/// Each filter is read for its part and refused without it, and a call that omits `what` takes the filters of
/// none: a filter never silently narrows the default parts.
#[test]
fn a_filter_is_refused_without_its_part() {
    let some = ask_of(&json!({
        "what": ["tasks", "projects", "routines"],
        "words": " reef  ", "since": "2d", "ended": true, "all": true, "id": "tsk_abcd", "routine": "a1b2c3", "runs": 3
    }))
    .unwrap();
    assert_eq!(some.words.as_deref(), Some("reef"));
    assert_eq!(some.since.as_deref(), Some("2d"));
    assert_eq!(some.ended, Some(true));
    assert!(some.all && some.finds());
    assert_eq!(some.project.as_deref(), Some("tsk_abcd"));
    assert_eq!(some.routine.as_deref(), Some("a1b2c3"));
    assert_eq!(some.runs, 3);
    // Digest takes `since` alone.
    assert!(ask_of(&json!({"what": ["digest"], "since": "6h"})).is_ok());
    for (what, filter) in [
        (json!(["projects"]), json!({"words": "reef"})),
        (json!(["projects"]), json!({"ended": false})),
        (json!(["routines"]), json!({"since": "1d"})),
        (json!(["tasks"]), json!({"all": true})),
        (json!(["tasks"]), json!({"id": "tsk_abcd"})),
        (json!(["tasks"]), json!({"routine": "a1b2c3"})),
        (json!(["tasks"]), json!({"routine": "a1b2c3", "runs": 2})),
        (json!(["routines"]), json!({"runs": 2})),
    ] {
        let mut input = json!({ "what": what });
        input
            .as_object_mut()
            .unwrap()
            .extend(filter.as_object().unwrap().clone());
        let err = ask_of(&input).err().unwrap_or_else(|| panic!("{input}"));
        assert!(
            err.contains("name it in `what`") || err.contains("name it with `routine`"),
            "{input}: {err}"
        );
    }
    for filter in [
        json!({"words": "reef"}),
        json!({"since": "2d"}),
        json!({"ended": true}),
        json!({"all": true}),
        json!({"id": "tsk_abcd"}),
        json!({"routine": "a1b2c3"}),
    ] {
        let err = ask_of(&filter).err().unwrap_or_else(|| panic!("{filter}"));
        assert!(err.contains("name it in `what`"), "{filter}: {err}");
    }
}

/// Words, ids and spans are checked: empty, too long and unreadable ones are refused in words, and the number of
/// runs is bounded.
#[test]
fn the_filters_are_bounded_and_checked() {
    for bad in [
        json!({"what": ["tasks"], "words": "   "}),
        json!({"what": ["tasks"], "words": "x".repeat(ASK_CHARS + 1)}),
        json!({"what": ["tasks"], "since": "yesterday-ish"}),
        json!({"what": ["digest"], "since": "0m"}),
        json!({"what": ["projects"], "id": ""}),
        json!({"what": ["routines"], "routine": "y".repeat(ASK_CHARS + 1)}),
        json!({"what": ["tasks"], "ended": "yes"}),
        json!({"what": ["tasks"], "elsewhere": 1}),
    ] {
        assert!(ask_of(&bad).is_err(), "{bad}");
    }
    let runs = |n: u32| {
        ask_of(&json!({"what": ["routines"], "routine": "a1b2c3", "runs": n}))
            .unwrap()
            .runs
    };
    assert_eq!((runs(0), runs(7), runs(500)), (1, 7, RUNS_MAX as usize));
    let plain = ask_of(&json!({"what": ["routines"], "routine": "a1b2c3"})).unwrap();
    assert_eq!(plain.runs, RUNS as usize);
    // A time in UTC is a `since` too.
    assert!(ask_of(&json!({"what": ["digest"], "since": "2026-12-01 09:00"})).is_ok());
    // No filter: the old ask, parts and all, and none of them finds.
    let old = ask_of(&json!({"what": ["tasks"]})).unwrap();
    assert!(!old.finds() && !old.all && old.project.is_none() && old.routine.is_none());
}

/// The part's caps stay inside the look's: a part of 8,000 characters and an answer of 24,000, and the lines the
/// new parts list cannot fill a part on their own.
#[test]
fn the_new_parts_stay_under_the_caps() {
    const { assert!(TOTAL_CHARS == 8_000 && ANSWER_CHARS == 24_000) };
    // A digest line is clipped at 400 characters plus its time, a found task at its own line and a report's 200.
    const {
        assert!(
            DIGEST_MAX * (400 + 40) > TOTAL_CHARS,
            "the cut is what holds the digest"
        )
    };
    const { assert!(FOUND_MAX <= 25 && PROJECT_ITEMS_MAX + PROJECT_TASKS_MAX <= 40) };
}
