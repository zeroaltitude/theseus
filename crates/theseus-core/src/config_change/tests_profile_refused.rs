//! The wall's "no" from a profile tool is the tool's own answer, not a fault of ours: its ledger row is
//! classed `refused`, so the nightly read files no cause for it. A call that got past the wall and failed
//! is still a fault.

use serde_json::json;

use super::tests::rig;
use crate::node::ResultStatus;

/// A task's session calls each profile tool and is refused at the wall: the call fails in the tool's
/// words, and its `action.failed` row says `refused`.
#[tokio::test]
async fn a_profile_tool_the_wall_refuses_is_a_refusal_on_the_ledger() {
    for (tool, input) in [
        (
            "profile_ask",
            json!({"profile": "haiku", "question": "Say hello."}),
        ),
        ("profile_hold", json!({"profile": "haiku"})),
        (
            "profile_run",
            json!({"profile": "haiku", "work": "Say hello."}),
        ),
    ] {
        let r = rig();
        let parent = r.session();
        let mut rec =
            crate::session::SessionRecord::new(theseus_protocol::SessionKind::Conversation, None);
        rec.task = Some(crate::session::TaskOf {
            parent_session: parent,
            parent_execution: "exe_x".into(),
            by: "tool_x".into(),
            target: None,
            arrangement: None,
            check: None,
            notify_done: false,
        });
        r.core.store.put_session(&rec.session_id, &rec).unwrap();
        r.turn_with(tool, &rec.session_id, input).await;
        let (status, text) = r.result(&rec.session_id);
        assert_eq!(status, ResultStatus::Error, "{tool}: {text}");
        assert!(text.contains("not for a task's session"), "{tool}: {text}");
        let failed = r.rows("action.failed");
        assert_eq!(failed.len(), 1, "{tool}: {failed:?}");
        assert_eq!(failed[0]["failure"], "refused", "{tool}: {:?}", failed[0]);
    }
}

/// The owner's own call passes the wall, so what stops it after that is not the wall's refusal, and its
/// row is not classed as one.
#[tokio::test]
async fn a_failure_past_the_wall_is_not_a_refusal() {
    let r = rig();
    let sid = r.session();
    r.turn_with(
        "profile_ask",
        &sid,
        json!({"profile": "no-such-profile", "question": "Say hello."}),
    )
    .await;
    let (status, text) = r.result(&sid);
    assert_eq!(status, ResultStatus::Error, "{text}");
    assert!(!text.contains("not for a task's session"), "{text}");
    let failed = r.rows("action.failed");
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert_ne!(failed[0]["failure"], "refused", "{:?}", failed[0]);
}
