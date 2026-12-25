//! A form that is not taken is `verdict.give`'s answer to the model, not a fault of ours: the
//! model fills it in again. The call fails, and its `action.failed` row says `refused`, so the
//! nightly read files no `action.failed:harness:verdict.give` cause for it.

use serde_json::json;

use crate::node::ResultStatus;
use crate::rsi::roles::Role;
use crate::tests_task_graph::{results, rig, rows, session, turn};

#[tokio::test]
async fn a_form_that_is_not_taken_is_a_refusal_and_no_cause() {
    let r = rig();
    let c = &r.core;
    c.warm_leases();
    let s = session(c);
    c.tools.self_pr.remember_role(&s, Role::Reviewer);
    c.tools.self_pr.review_owes(&s, vec!["T1".to_string()]);

    // An accept that leaves a test unanswered, then a word this asker never offered.
    for (verdict, said) in [
        ("accept", "`tests` wants one answer"),
        ("pass", "`verdict` is"),
    ] {
        r.calls(&[(
            "verdict_give",
            json!({"verdict": verdict, "reasons": ["the figures hold"]}),
        )]);
        turn(c, &s, "give your verdict").await;
        let (status, text) = results(c, &s, "verdict.give").pop().expect("its result");
        assert_eq!(status, ResultStatus::Error, "{text}");
        assert!(text.starts_with(said), "{text}");
    }

    let failed: Vec<_> = rows(c, "action.failed")
        .into_iter()
        .filter(|r| r.data["producer"] == "harness:verdict.give")
        .collect();
    assert_eq!(failed.len(), 2, "{failed:?}");
    for row in &failed {
        assert_eq!(row.data["failure"], "refused", "{row:?}");
        assert!(
            row.data["detail"]["error"]
                .as_str()
                .is_some_and(|e| e.contains("Nothing was taken")),
            "{row:?}"
        );
    }
}
