//! `task.create`'s refusal is its answer to the model, not a fault of ours: a call with no
//! arrangement fails, and its `action.failed` row says `refused` and why, so the nightly read
//! files no `action.failed:harness:task.create` cause for it.

use serde_json::json;

use crate::node::ResultStatus;
use crate::tests_task_graph::{results, rig, rows, session, turn};

#[tokio::test]
async fn a_refused_task_create_is_no_cause() {
    let r = rig();
    let c = &r.core;
    let a = session(c);
    r.calls(&[("task_create", json!({"brief": "Chart the reef"}))]);
    turn(c, &a, "have it charted").await;
    let (status, text) = results(c, &a, "task.create").pop().expect("its result");
    assert_eq!(status, ResultStatus::Error, "{text}");

    let failed: Vec<_> = rows(c, "action.failed")
        .into_iter()
        .filter(|r| r.data["producer"] == "harness:task.create")
        .collect();
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert_eq!(failed[0].data["failure"], "refused", "{:?}", failed[0]);
    let why = failed[0].data["detail"]["error"].as_str().unwrap_or("");
    assert!(why.contains("arrangement"), "{:?}", failed[0]);
}

#[test]
fn a_fault_of_the_harness_is_not_a_refusal() {
    let done = Err(crate::task::fault("the store is closed"));
    let detail = crate::task::completion_detail(crate::task::CREATE, 3, &done);
    assert!(detail["meta"].is_null(), "{detail}");
    assert_eq!(
        detail["error"],
        "Not started, the harness failed: the store is closed"
    );
}

/// A harness tool's failure keeps its words: without them its `action.failed` row said only that it failed.
#[test]
fn any_harness_tools_failure_keeps_its_words() {
    let done = Err("the form lacks a verdict".to_string());
    let detail = crate::task::completion_detail(crate::verdict_form::TOOL, 3, &done);
    assert_eq!(detail["error"], "the form lacks a verdict");
}
