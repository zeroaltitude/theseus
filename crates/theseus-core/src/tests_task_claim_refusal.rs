//! A task tool's refusal is its answer to the model, not a fault of ours: a claim on a task
//! another session holds fails its call, and the call's `action.failed` row says `refused`, so
//! the nightly read files no `action.failed:harness:task.claim` cause for it.

use serde_json::json;

use crate::node::ResultStatus;
use crate::task_graph::TaskRecord;
use crate::tests_task_graph::{plan, results, rig, rows, session, turn, Rig};

async fn claim(r: &Rig, sid: &str, t: &TaskRecord, version: u64) -> (ResultStatus, String) {
    r.calls(&[("task_claim", json!({"id": t.id, "version": version}))]);
    turn(&r.core, sid, "claim it").await;
    results(&r.core, sid, "task.claim")
        .pop()
        .expect("its result")
}

#[tokio::test]
async fn a_claim_on_a_held_task_is_a_refusal_and_no_cause() {
    let r = rig();
    let c = &r.core;
    c.warm_leases();
    let a = session(c);
    r.calls(&[plan("Chart the reef")]);
    turn(c, &a, "plan it").await;
    let t = r.by_title("Chart the reef");
    let b = session(c);

    let (status, text) = claim(&r, &a, &t, 1).await;
    assert_eq!(status, ResultStatus::Ok, "{text}");
    let (status, text) = claim(&r, &b, &t, 1).await;
    assert_eq!(status, ResultStatus::Error, "{text}");
    assert!(text.starts_with("blocked: claimed by session"), "{text}");

    let failed: Vec<_> = rows(c, "action.failed")
        .into_iter()
        .filter(|r| r.data["producer"] == "harness:task.claim")
        .collect();
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert_eq!(failed[0].data["failure"], "refused", "{:?}", failed[0]);
    assert!(
        failed[0].data["detail"]["error"]
            .as_str()
            .is_some_and(|e| e.starts_with("blocked: claimed by session")),
        "{:?}",
        failed[0]
    );
}
