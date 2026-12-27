//! `self.evidence` takes a report or a gate log by the full path it was
//! handed, as a brief or a `self.propose_change` result names it, and still
//! reads nothing outside those two folders.

use serde_json::json;

use super::*;

#[test]
fn a_file_is_read_by_the_full_path_it_was_handed() {
    let d = tempfile::tempdir().unwrap();
    let state = d.path().canonicalize().unwrap();
    for sub in ["self/reports", "self/gates/deeper"] {
        std::fs::create_dir_all(state.join(sub)).unwrap();
    }
    let store = Store::open(&state.join("store")).unwrap();
    let report = state.join("self/reports/run.md");
    let log = state.join("self/gates/run.log");
    std::fs::write(&report, "the report\n").unwrap();
    std::fs::write(&log, "the log\n").unwrap();
    std::fs::write(state.join("secret.txt"), "not for the model\n").unwrap();
    std::fs::write(state.join("self/gates/deeper/x.log"), "nested\n").unwrap();
    let call =
        |input: Value| run(&state, &store, theseus_protocol::now_unix_ms(), &input).map(|(t, _)| t);

    let said = call(json!({"kind": "reports", "item": "tsk_1", "name": report}));
    assert_eq!(said.as_deref(), Ok("the report\n"));
    let said = call(json!({"kind": "gates", "name": log}));
    assert_eq!(said.as_deref(), Ok("the log\n"));
    // A report names its gate log: the path says which folder it is in.
    let said = call(json!({"kind": "reports", "item": "tsk_1", "name": log}));
    assert_eq!(said.as_deref(), Ok("the log\n"));
    // A blank name is no name: the listing.
    let said = call(json!({"kind": "gates", "name": ""}));
    assert!(
        said.as_ref().is_ok_and(|s| s.contains("run.log")),
        "{said:?}"
    );

    for bad in [
        state.join("secret.txt"),
        state.join("self/gates/../../secret.txt"),
        state.join("self/gates/deeper/x.log"),
    ] {
        let got = call(json!({"kind": "gates", "name": bad}));
        assert!(got.is_err(), "{}: {got:?}", bad.display());
    }
}
