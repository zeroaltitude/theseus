//! What his request led to (`wall::his`, build 325): its commands run as in his own terminal, in his conversation and in a task
//! below it, and everybody else's under the mask; and the owner-only tools are a task's of his as they are his own.

use serde_json::{json, Value};

use super::tests_once::rig_once;
use super::tests_once_read::{guest, opened_by_the_call_in};
use crate::config_change::tests::{Rig, OWNER};
use crate::config_change::tests_wall::{mark_of, trust, GUEST, TRUSTED};
use crate::config_change::tests_work_global as work;
use crate::node::ResultStatus;

/// A command that prints the user namespace it runs in, and ends with `exit`.
fn whose(exit: u8) -> (&'static str, Value) {
    let line = format!("readlink /proc/self/ns/user; exit {exit}");
    ("proc_run", json!({"argv": ["sh", "-c", line]}))
}

/// Whether the command whose result is `text` ran with no mask: in this very process's user namespace.
fn open(text: &str) -> bool {
    let own = std::fs::read_link("/proc/self/ns/user").unwrap();
    text.contains(&*own.to_string_lossy())
}

/// What its latest call came to.
fn said(r: &Rig, sid: &str) -> String {
    let nodes = r.core.store.session_nodes(sid).unwrap();
    let last = nodes.iter().rev().find_map(|(_, n)| match &n.body {
        crate::node::Body::ToolResult { content, .. } => Some(content.clone()),
        _ => None,
    });
    last.expect("a call's result")
}

#[tokio::test]
async fn his_commands_run_unmasked_in_his_conversation_and_in_his_tasks_and_a_guests_do_not() {
    let o = rig_once();
    let r = &o.r;
    let parent = work::conversation(r).await;
    r.steps(&parent, vec![whose(0)]).await;
    assert!(open(&said(r, &parent)), "{}", said(r, &parent));
    let task = work::task(r, &parent, "Chart the reef", None);
    opened_by_the_call_in(r, &parent, &task.session_id);
    r.steps_of_a_task(&task.session_id, vec![whose(0)]).await;
    let text = said(r, &task.session_id);
    assert!(open(&text), "a task of his: {text}");
    // A guest's turn in a channel he trusts.
    trust(r);
    let there = r.session_at(TRUSTED);
    r.arrives_as(Some(mark_of(GUEST, false)));
    r.steps(&there, vec![whose(1)]).await;
    r.arrives_as(Some(mark_of(OWNER, true)));
    let text = said(r, &there);
    assert!(!open(&text), "a guest's: {text}");
    assert!(!text.contains("read outside text"), "{text}");
}

/// A turn that read outside text runs its commands under the mask; one that fails there says so, one that does not says nothing;
/// and the next turn has no mask.
#[tokio::test]
async fn outside_text_masks_the_turn_that_read_it_and_no_other() {
    let o = rig_once();
    let r = &o.r;
    let sid = work::conversation(r).await;
    r.steps(&sid, vec![guest(r), whose(1), whose(0)]).await;
    let (failed, well) = (r.result_of(&sid, "p2").1, r.result_of(&sid, "p3").1);
    assert!(!open(&failed) && !open(&well), "{failed}{well}");
    assert!(
        failed.contains("this turn has read outside text") && failed.contains("proc.sudo"),
        "{failed}"
    );
    assert!(!well.contains("read outside text"), "{well}");
    r.steps(&sid, vec![whose(1)]).await;
    let next = said(r, &sid);
    assert!(open(&next) && !next.contains("read outside text"), "{next}");
}

/// The wall of the owner-only tools: a task of his passes it, one that a guest's turn began does not.
#[tokio::test]
async fn a_task_of_his_has_his_tools() {
    let o = rig_once();
    let r = &o.r;
    let parent = work::conversation(r).await;
    let task = work::task(r, &parent, "Chart the reef", None);
    opened_by_the_call_in(r, &parent, &task.session_id);
    let look = || vec![("config_history", json!({}))];
    r.steps_of_a_task(&task.session_id, look()).await;
    let (status, text) = r.result(&task.session_id);
    assert_eq!(status, ResultStatus::Ok, "{text}");
    trust(r);
    let there = r.session_at(TRUSTED);
    r.arrives_as(Some(mark_of(GUEST, false)));
    r.turn_with("proc_run", &there, json!({"argv": ["true"]}))
        .await;
    let theirs = work::task(r, &there, "Sound the bay", None);
    opened_by_the_call_in(r, &there, &theirs.session_id);
    r.arrives_as(None);
    r.steps_of_a_task(&theirs.session_id, look()).await;
    let (_, text) = r.result(&theirs.session_id);
    assert!(text.contains("own request did not lead to"), "{text}");
}

/// A message that his own conversation sends a task of his leaves the task his; one from a guest's turn does not.
#[tokio::test]
async fn a_message_to_a_task_of_his_counts_as_who_sent_it() {
    let o = rig_once();
    let r = &o.r;
    let parent = work::conversation(r).await;
    trust(r);
    let there = r.session_at(TRUSTED);
    r.arrives_as(Some(mark_of(GUEST, false)));
    r.turn_with("proc_run", &there, json!({"argv": ["true"]}))
        .await;
    r.arrives_as(None);
    for (title, from, his) in [
        ("Chart the reef", &parent, true),
        ("Sound the bay", &there, false),
    ] {
        let task = work::task(r, &parent, title, None);
        opened_by_the_call_in(r, &parent, &task.session_id);
        let nodes = r.core.store.session_nodes(from).unwrap();
        let words = nodes
            .iter()
            .rev()
            .find(|(_, n)| matches!(n.body, crate::node::Body::AssistantMessage { .. }));
        let m = crate::task_message::Sent {
            id: "tmsg_tide".into(),
            from: from.clone(),
            from_short: "abcdef".into(),
            role: None,
            kind: "message".into(),
            text: "mind the tide".into(),
            at_ms: 1,
            source: words.map(|(_, n)| n.id.clone()),
            say: None,
        };
        crate::task_message::put(&r.core.kernel, &task.id, &m, vec![]).unwrap();
        r.steps_of_a_task(&task.session_id, vec![whose(0)]).await;
        let text = said(r, &task.session_id);
        assert_eq!(open(&text), his, "{text}");
    }
}
