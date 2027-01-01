//! `look.theseus`'s `kind` and `match` as models write them (`tool.invalid_input:look.theseus`): a family as a glob
//! (`action.*`) and two kinds as a list are read as what they plainly mean, a `match` given to the ledger is refused
//! with the fields that do narrow it, and the schema says how both are written. Every name is invented.

use std::sync::Arc;

use serde_json::{json, Value};

use super::*;
use crate::rpc::{Core, Parts};
use crate::store::Store;

fn core() -> (Arc<Core>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = crate::Config::example();
    cfg.server.state_dir = dir.path().to_string_lossy().into_owned();
    let store = Store::open(&dir.path().join("store")).unwrap();
    let core = Core::build(Parts::for_tests(
        cfg,
        Arc::new(crate::provider::FakeProvider::default()),
        store,
    ))
    .unwrap();
    (core, dir)
}

fn put(core: &Core, at: u64, kind: &str) {
    let row =
        json!({"at_unix_ms": at, "kind": kind, "session_id": "ses_one", "data": {"loops": 2}});
    core.store.append_ledger(&row).unwrap();
}

fn read(core: &Core, input: Value) -> String {
    let i: Input = serde_json::from_value(input).unwrap();
    let cuts = core.tools.scrubber.cuts();
    ledger::words(core, &i, &cuts).0
}

fn now() -> u64 {
    theseus_protocol::now_unix_ms()
}

#[test]
fn a_family_written_as_a_glob_is_the_family() {
    for glob in ["action.*", "action*", " action.* "] {
        let ask = json!({"what": ["ledger"], "kind": glob});
        assert!(ask_of(&ask).is_ok(), "{glob}: {:?}", ask_of(&ask).err());
    }
    let (c, _d) = core();
    let t = now() - 60_000;
    put(&c, t, "action.failed");
    put(&c, t + 1, "turn.failed");
    put(&c, t + 2, "action.succeeded");
    let family = read(&c, json!({"what": ["ledger"], "kind": "action."}));
    let glob = read(&c, json!({"what": ["ledger"], "kind": "action.*"}));
    assert!(family.contains("2 rows of"), "{family}");
    assert_eq!(glob, family, "a glob reads what its family reads");
}

#[test]
fn several_kinds_in_one_kind_are_each_read() {
    for list in [
        "turn.failed, turn.refused",
        "turn.failed,turn.refused",
        "turn.failed | turn.refused",
        "turn.failed turn.refused",
    ] {
        let ask = json!({"what": ["ledger"], "kind": list});
        assert!(ask_of(&ask).is_ok(), "{list}: {:?}", ask_of(&ask).err());
    }
    let (c, _d) = core();
    let t = now() - 60_000;
    put(&c, t, "turn.failed");
    put(&c, t + 1, "turn.refused");
    put(&c, t + 2, "action.failed");
    let text = read(
        &c,
        json!({"what": ["ledger"], "kind": "turn.failed, turn.refused"}),
    );
    assert!(text.contains("2 rows of 2 kinds"), "{text}");
    assert!(
        text.contains("turn.failed") && text.contains("turn.refused"),
        "{text}"
    );
    assert!(!text.contains("action.failed"), "{text}");
}

/// The stored rows of a kind no longer written are found through a glob and a list, as through its name.
#[test]
fn a_kind_no_longer_written_is_read_by_glob_and_in_a_list() {
    let (c, _d) = core();
    let t = now() - 60_000;
    put(&c, t, "standing.added");
    put(&c, t + 1, "turn.failed");
    put(&c, t + 2, "action.failed");
    let glob = read(&c, json!({"what": ["ledger"], "kind": "standing.*"}));
    assert!(glob.contains("standing.added"), "{glob}");
    assert!(!glob.contains("turn.failed"), "{glob}");
    let list = read(
        &c,
        json!({"what": ["ledger"], "kind": "standing.added, turn.failed"}),
    );
    assert!(
        list.contains("standing.added") && list.contains("turn.failed"),
        "{list}"
    );
    assert!(!list.contains("action.failed"), "{list}");
}

#[test]
fn a_kind_of_the_wrong_shape_is_still_refused() {
    for bad in [
        "*",
        "action.**",
        "Action.*",
        "no.such*",
        "turn.failed, no.such",
        ",",
        "a.,b.,c.,d.,e.,f.,g.,h.,i.",
    ] {
        let ask = json!({"what": ["ledger"], "kind": bad});
        assert!(ask_of(&ask).is_err(), "{bad}");
    }
    let err = ask_of(&json!({"what": ["ledger"], "kind": "Action.*"})).unwrap_err();
    assert!(
        err.contains("`action.*`") && err.contains("commas"),
        "{err}"
    );
}

#[test]
fn a_match_given_to_the_ledger_names_what_narrows_it() {
    let err = ask_of(&json!({"what": ["ledger"], "kind": "action.failed", "match": "github"}))
        .unwrap_err();
    assert!(
        err.contains("`kind`") && err.contains("`session`") && err.contains("`since`"),
        "{err}"
    );
}

/// `spend` refuses `kind`, alone and beside the ledger, so a `match` given to it names only what narrows it, and a
/// call that gives those fields in the `match`'s place is taken.
#[test]
fn a_match_given_to_the_spend_names_no_kind() {
    for what in [json!(["spend"]), json!(["ledger", "spend"])] {
        let err = ask_of(&json!({"what": what, "match": "x"})).unwrap_err();
        assert!(
            err.contains("`session`") && err.contains("`since`") && err.contains("`until`"),
            "{err}"
        );
        assert!(!err.contains("`kind`"), "{err}");
        let named = json!({"what": what, "session": "ses_one", "since": "2h", "until": "1h"});
        assert!(ask_of(&named).is_ok(), "{:?}", ask_of(&named).err());
        let kind = json!({"what": what, "kind": "action.failed"});
        assert!(ask_of(&kind).is_err(), "{what}: `kind` is taken");
    }
}

/// The two fields the refused calls got wrong say how they are written, within the family's measured token
/// ceiling (`config_change/tests_look.rs`), which is why the others still lean on `what`'s description.
#[test]
fn the_schema_says_how_kind_and_match_are_written() {
    let s = schema();
    let props = s["properties"].as_object().unwrap();
    let kind = props["kind"]["description"].as_str().unwrap_or("");
    assert!(
        kind.contains("action.*") && kind.contains("comma"),
        "{kind}"
    );
    let matching = props["match"]["description"].as_str().unwrap_or("");
    assert!(matching.contains("Not for ledger"), "{matching}");
}
