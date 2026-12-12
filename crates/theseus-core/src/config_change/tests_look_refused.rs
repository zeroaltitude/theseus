//! The wall's "no" from a look is the look's own answer, not a fault of ours: its ledger row is classed `refused`,
//! so the nightly read files no cause for it (`action.failed:async:host.info` was filed for a task that asked).

use serde_json::json;

use super::tests::rig;
use crate::node::ResultStatus;

/// A task's session calls each look, the two on the machine included, and is refused at the wall: the call
/// fails in the look's words, and its `action.failed` row says `refused`.
#[tokio::test]
async fn a_look_the_wall_refuses_is_a_refusal_on_the_ledger() {
    for tool in [
        "look_work",
        "look_vault",
        "look_theseus",
        "proc_list",
        "host_info",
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
        r.turn_with(tool, &rec.session_id, json!({})).await;
        let (status, text) = r.result(&rec.session_id);
        assert_eq!(status, ResultStatus::Error, "{tool}: {text}");
        assert!(text.contains("not for a task's session"), "{tool}: {text}");
        let failed = r.rows("action.failed");
        assert_eq!(failed.len(), 1, "{tool}: {failed:?}");
        assert_eq!(failed[0]["failure"], "refused", "{tool}: {:?}", failed[0]);
    }
}
