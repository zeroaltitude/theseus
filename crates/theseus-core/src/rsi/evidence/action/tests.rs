//! `self.evidence` kind `action`: one action by its id, with no
//! conversation text (issue 116).

use serde_json::json;
use theseus_kernel::{Action, ActionState, RetryClass};
use theseus_store::{kinds, NewRecord};

use crate::ledger::LedgerRow;
use crate::store::Store;

fn action(id: &str, state: ActionState, resolution: Option<&str>) -> Action {
    let now = theseus_protocol::now_unix_ms();
    Action {
        correlation_id: id.into(),
        schema: 4,
        execution_id: "exe_ev1".into(),
        session_id: "ses_ev1".into(),
        tool: "fs.grep".into(),
        args_digest: "d".into(),
        proposal: None,
        resource: Some("/conversation/secret-words".into()),
        retry_class: RetryClass::SafeToRepeat,
        state,
        deadline_at_ms: now + 60_000,
        planned_at_ms: now - 2_000,
        authorized_at_ms: Some(now - 1_900),
        dispatched_at_ms: Some(now - 1_800),
        settled_at_ms: Some(now - 1_000),
        external_op_id: None,
        result_ref: Some("node_with_the_words".into()),
        confirm: None,
        cancel: None,
        verdict: None,
        reservation_id: None,
        reserved_micros: Default::default(),
        resolution: resolution.map(str::to_string),
        completions_seen: 1,
        detail: Some(json!({"error": "the conversation's own words"})),
        parent: None,
    }
}

fn put(store: &Store, a: &Action) {
    let r = NewRecord::json(kinds::ACTION, Some(&a.correlation_id), a).unwrap();
    store.append(&[r]).unwrap();
}

/// A failed action reads as its tool, its times and its failure's class, and
/// nothing of its arguments, its result or its error's words; a declined
/// one says it was declined without its note; an id not in the record says
/// so; a string that is no id is refused.
#[test]
fn an_action_is_looked_up_by_id_with_no_conversation_text() {
    let d = tempfile::tempdir().unwrap();
    let store = Store::open(&d.path().join("store")).unwrap();
    put(&store, &action("act_ev_failed", ActionState::Failed, None));
    store
        .append_ledger(&LedgerRow::named(
            "action.failed",
            None,
            None,
            json!({"correlation_id": "act_ev_failed", "failure": "timeout",
                   "detail": {"error": "the conversation's own words"}}),
        ))
        .unwrap();
    let said = super::look(&store, "\"act_ev_failed\"").unwrap();
    assert!(said.starts_with("action `act_ev_failed`"), "{said}");
    assert!(said.contains("- tool: fs.grep"), "{said}");
    assert!(said.contains("- ended: failed (timeout)"), "{said}");
    for private in ["secret-words", "node_with_the_words", "own words"] {
        assert!(!said.contains(private), "{private}: {said}");
    }
    put(
        &store,
        &action(
            "act_ev_declined",
            ActionState::Cancelled,
            Some("declined by operator: my private reason"),
        ),
    );
    let said = super::look(&store, "act_ev_declined").unwrap();
    assert!(said.contains("- ended: declined"), "{said}");
    assert!(!said.contains("private reason"), "{said}");
    assert_eq!(
        super::look(&store, "act_ev_none").unwrap(),
        "no action `act_ev_none` in the record"
    );
    assert!(super::look(&store, "../store/x").is_err());
}

/// The failure's row is found past the first page of the window's rows (review r1, B6): 300 other
/// failures settled after it do not hide its class.
#[test]
fn a_failures_class_is_found_past_the_first_page() {
    let d = tempfile::tempdir().unwrap();
    let store = Store::open(&d.path().join("store")).unwrap();
    put(&store, &action("act_ev_early", ActionState::Failed, None));
    let row = |id: &str, failure: &str| {
        LedgerRow::named(
            "action.failed",
            None,
            None,
            json!({"correlation_id": id, "failure": failure}),
        )
    };
    store
        .append_ledger(&row("act_ev_early", "never_started"))
        .unwrap();
    for i in 0..300 {
        store
            .append_ledger(&row(&format!("act_ev_other{i}"), "timeout"))
            .unwrap();
    }
    let said = super::look(&store, "act_ev_early").unwrap();
    assert!(said.contains("- ended: failed (never_started)"), "{said}");
}
