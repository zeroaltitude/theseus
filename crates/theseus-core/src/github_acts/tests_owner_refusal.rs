//! A GitHub act refused by the owner's wall is recorded as his wall's refusal (`owner: …`), not
//! the place rule's (`place: …`): a task he did not start is refused in a private place, and the
//! record, the narration and the nightly read once all called it a shared place's refusal, or the
//! model sending invalid input.

use serde_json::json;
use theseus_protocol::SessionKind;

use super::tests_core::{rig, Rig, REPO};
use crate::node::ResultStatus;
use crate::provider::Scripted;
use crate::session::SessionRecord;

/// A task session of `parent` whose task the model started, not the owner.
fn self_started_task(r: &Rig, parent: &str) -> String {
    let mut rec = SessionRecord::new(SessionKind::Task, None);
    rec.task = Some(crate::session::TaskOf {
        parent_session: parent.into(),
        parent_execution: "exe_none".into(),
        by: "call_none".into(),
        target: None,
        arrangement: None,
        check: None,
        notify_done: false,
    });
    r.core.store.put_session(&rec.session_id, &rec).unwrap();
    let t = theseus_protocol::tasks::TaskRecord {
        id: crate::task_graph::of_session(&rec.session_id),
        title: "Answer the review".into(),
        session: Some(rec.session_id.clone()),
        owner: "agent".into(),
        origin: theseus_protocol::tasks::TaskOrigin {
            session: parent.into(),
            principal: crate::turn::OPERATOR.into(),
            self_started: true,
            by_model: true,
            ..Default::default()
        },
        ..Default::default()
    };
    r.core
        .store
        .append(&[crate::task_graph::record(&t).unwrap()])
        .unwrap();
    rec.session_id
}

/// The sentence `tool.invalid_input` narrates for a call refused with `reason`.
fn narrated(reason: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::store::Store::open(&dir.path().join("store")).unwrap();
    let narrator = crate::narrative::Narrator::new(true);
    let call = crate::provider::ToolUse {
        id: "call_1".into(),
        name: super::REPLY.into(),
        input: json!({}),
    };
    crate::fact::Rec {
        narrator: &narrator,
        session: Some("ses_task"),
        turn: None,
        to: crate::fact::To::Nobody,
        store: &store,
    }
    .announce(&crate::fact::tool::InvalidInput {
        tool: super::REPLY,
        call: &call,
        reason,
    });
    let lines = narrator.tail();
    assert_eq!(lines.len(), 1, "{lines:?}");
    lines[0].text.clone()
}

#[tokio::test]
async fn the_owners_wall_is_recorded_as_his_and_not_as_a_places() {
    let reply = json!({"repo": REPO, "pr": 12, "thread": "PRRT_a", "body": "Fixed."});
    let script = vec![
        Scripted::tools("Replying.", &[("t1", "github_thread_reply", reply)]),
        Scripted::text("Refused."),
    ];
    let r = rig(script, |_| {}).await;
    let sid = r.dm();
    let task = self_started_task(&r, &sid);
    r.owners_turn(&task, "work through the review").await;
    let last = r.results(&task).pop().unwrap();
    assert_eq!(last.0, ResultStatus::Declined, "{}", last.1);
    assert!(
        last.1.contains("not started from the owner's own turn"),
        "{}",
        last.1
    );
    assert!(
        r.gh.st().threads["PRRT_a"].comments.len() <= 1,
        "nothing posted"
    );

    let rows = r.rows("tool.invalid_input");
    assert_eq!(rows.len(), 1, "{rows:?}");
    let reason = rows[0]["reason"].as_str().unwrap().to_string();
    assert!(reason.starts_with("owner: "), "{reason}");
    assert!(!reason.starts_with("place: "), "{reason}");

    let said = narrated(&reason);
    assert!(said.contains("the owner's own act"), "{said}");
    assert!(!said.contains("this place is shared"), "{said}");
    assert!(!said.contains("the input is invalid"), "{said}");
}
