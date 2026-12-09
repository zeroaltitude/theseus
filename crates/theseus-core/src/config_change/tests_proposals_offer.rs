//! The answering cards' wall (theseus-p4k9), played through the whole core: cards name people, so a
//! turn offers them only on the owner's own turn in a private place. Another person's DM, another
//! speaker's turn in a trusted channel, and a task's session are each refused, and no card is
//! posted. The words per clause are `proposals_offer::tests`.

use serde_json::json;

use super::tests::{rig, Rig, OWNER};
use crate::node::ResultStatus;
use crate::session::{SessionRecord, TaskOf};

const TOOL: &str = "ontology_proposals_offer";

/// The owner's own DM.
fn owners_dm() -> String {
    format!("dm:{OWNER}")
}

/// How many cards wait for the owner.
fn cards(r: &Rig) -> usize {
    r.core
        .outbox
        .open_for(crate::outbox::OPERATOR_TARGET)
        .iter()
        .filter(|a| crate::outbox::kind_of(a) == "proposal_card")
        .count()
}

/// The turn is refused in the cards' words and posts nothing.
async fn refused(r: &Rig, sid: &str, why: &str) {
    r.turn_with(TOOL, sid, json!({})).await;
    let (status, text) = r.result(sid);
    assert_eq!(status, ResultStatus::Error, "{text}");
    assert!(text.contains("proposal cards"), "{text}");
    assert!(text.contains(why), "{text}");
    assert_eq!(cards(r), 0, "no card was posted");
}

#[tokio::test]
async fn another_persons_dm_is_declined_before_the_tool_runs_and_no_card_is_posted() {
    let r = rig();
    let sid = r.session_at(&format!("dm:{}", OWNER + 1));
    r.turn_with(TOOL, &sid, json!({})).await;
    let (status, text) = r.result(&sid);
    assert_eq!(status, ResultStatus::Declined, "{text}");
    assert!(text.contains("not offered in a shared place"), "{text}");
    assert_eq!(cards(&r), 0, "no card was posted");
}

/// A channel the owner trusts has others in it: a turn another person drives there is refused and no
/// card is posted (the owner's own turn there is not, issue 91: the next test).
#[tokio::test]
async fn a_private_channel_with_others_in_it_is_refused_and_no_card_is_posted() {
    use super::tests_wall::{mark_of, trust, GUEST, TRUSTED};
    let r = rig();
    trust(&r);
    r.arrives_as(Some(mark_of(GUEST, false)));
    let sid = r.session_at(TRUSTED);
    refused(&r, &sid, "another participant's").await;
}

/// A channel the owner trusts is his on his own turn (issue 91): the wall does not call it shared,
/// and the offer goes as in his DM.
#[tokio::test]
async fn a_trusted_channel_is_the_owners_on_his_own_turn() {
    use super::tests_wall::{mark_of, trust, TRUSTED};
    let r = rig();
    trust(&r);
    r.arrives_as(Some(mark_of(OWNER, true)));
    let sid = r.session_at(TRUSTED);
    r.turn_with(TOOL, &sid, json!({})).await;
    let (status, text) = r.result(&sid);
    assert_eq!(status, ResultStatus::Ok, "{text}");
}

#[tokio::test]
async fn a_task_session_is_refused_and_no_card_is_posted() {
    let r = rig();
    let parent = r.session();
    let mut rec = SessionRecord::new(theseus_protocol::SessionKind::Conversation, None);
    rec.task = Some(TaskOf {
        parent_session: parent,
        parent_execution: "exe_x".into(),
        by: "tool_x".into(),
        target: None,
        arrangement: None,
        check: None,
        notify_done: false,
    });
    r.core.store.put_session(&rec.session_id, &rec).unwrap();
    r.core
        .outbox
        .bind_place(&owners_dm(), &rec.session_id)
        .unwrap();
    refused(&r, &rec.session_id, "not for a task").await;
}

/// The control: the owner's own DM is not refused. With nothing waiting it says so and posts no
/// card, and with a wall of one clause too many this would fail.
#[tokio::test]
async fn the_owners_own_dm_is_not_refused() {
    let r = rig();
    let sid = r.session_at(&owners_dm());
    r.turn_with(TOOL, &sid, json!({})).await;
    let (status, text) = r.result(&sid);
    assert_eq!(status, ResultStatus::Ok, "{text}");
    assert_eq!(cards(&r), 0, "{text}");
}
