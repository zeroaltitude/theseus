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

/// The identity's key (372) is a file his own command can read, as it can read `~/.ssh`. What it prints of it is in no file of
/// the state afterwards, not in the record and not in the kept output of a long one, and so in no copy; the rest is there.
#[tokio::test]
async fn his_command_that_prints_the_identity_key_leaves_it_in_no_record() {
    let o = rig_once();
    let r = &o.r;
    let parent = work::conversation(r).await;
    let apart = tempfile::tempdir().unwrap();
    let mut cfg = (*r.core.cfg).clone();
    cfg.server.identity_dir = Some(apart.path().join("who").to_string_lossy().into_owned());
    r.core.take_identity(crate::identity::start(&cfg));
    let file = apart.path().join("who/key.json");
    let kept: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    let seeds = [0, 1].map(|n| kept["keys"][n]["seed"].as_str().unwrap().to_string());
    let line = format!(
        "readlink /proc/self/ns/user; cat {0}; base64 {0}; seq 1 40000; cat {0}; echo the tide is in",
        file.display()
    );
    r.steps(
        &parent,
        vec![("proc_run", json!({"argv": ["sh", "-c", line]}))],
    )
    .await;
    let text = said(r, &parent);
    let ends = || text.lines().take(12).collect::<Vec<_>>().join("\n");
    assert!(open(&text), "it ran under a mask: {}", ends());
    assert!(
        text.contains("[redacted:identity-key-ed25519]"),
        "{}",
        ends()
    );
    assert!(text.contains("the tide is in"), "{}", ends());
    let holding = |w: &str| {
        let mut hits = Vec::new();
        crate::tests_sudo::files_holding(&r.state, w.as_bytes(), &mut hits);
        hits
    };
    for s in &seeds {
        assert!(!text.contains(s.as_str()));
        assert!(holding(s).is_empty(), "{:?}", holding(s));
    }
    // The long output is kept, without it.
    assert!(holding("\n39999\n")
        .iter()
        .any(|p| p.to_string_lossy().contains("outputs")));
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

/// A wake by which the harness goes on with his work is his, and a retry of a task of his has the first try's rights.
#[tokio::test]
async fn his_work_goes_on_as_his_after_a_failure() {
    use crate::exchange::cause;
    let o = rig_once();
    let r = &o.r;
    let parent = work::conversation(r).await;
    let exec = crate::tests_tasks::parent_exec(&r.core, &parent).id;
    let now = theseus_kernel::NewWake {
        due_at_ms: 1,
        note: "go on".into(),
        ..Default::default()
    };
    let (k, s) = (&r.core.kernel, &r.core.store);
    cause::go_on((k, s), (&parent, &exec), now, "pur_again").unwrap();
    k.fire_due(&exec).unwrap();
    r.steps_next(vec![whose(0)]);
    r.try_continue(&parent).await.unwrap();
    assert!(open(&said(r, &parent)), "{}", said(r, &parent));
    // The retry's own call is in no transcript: the record leads to the first one's.
    let task = work::task(r, &parent, "Chart the reef", None);
    opened_by_the_call_in(r, &parent, &task.session_id);
    s.update_session(
        &task.session_id,
        |rec: &mut crate::session::SessionRecord| {
            let of = rec.task.as_mut().unwrap();
            let first = cause::Cause::Call(std::mem::replace(&mut of.by, "act_retry".into()));
            Ok(vec![cause::record("act_retry", &[first])?])
        },
    )
    .unwrap();
    r.steps_of_a_task(&task.session_id, vec![whose(0)]).await;
    let text = said(r, &task.session_id);
    assert!(open(&text), "{text}");
}

/// A task whose very first call failed goes on as his, and so does the turn that reads the report of a retry.
#[tokio::test]
async fn a_first_failure_and_a_retrys_report_leave_his_work_his() {
    use crate::exchange::cause;
    let o = rig_once();
    let r = &o.r;
    let parent = work::conversation(r).await;
    let task = work::task(r, &parent, "Chart the reef", None);
    opened_by_the_call_in(r, &parent, &task.session_id);
    let (k, s) = (&r.core.kernel, &r.core.store);
    let now = theseus_kernel::NewWake {
        due_at_ms: 1,
        note: "go on".into(),
        ..Default::default()
    };
    cause::go_on((k, s), (&task.session_id, &task.id), now, "pur_first").unwrap();
    r.steps_of_a_task(&task.session_id, vec![whose(0)]).await;
    let text = said(r, &task.session_id);
    assert!(open(&text), "{text}");
    s.update_session(
        &task.session_id,
        |rec: &mut crate::session::SessionRecord| {
            let of = rec.task.as_mut().unwrap();
            let first = cause::Cause::Call(std::mem::replace(&mut of.by, "act_retry".into()));
            Ok(vec![cause::record("act_retry", &[first])?])
        },
    )
    .unwrap();
    let origin = crate::node::Origin::Harness;
    let report =
        crate::node::Node::relayed(&parent, Some("turn_r"), origin, "task:reef", "Charted.");
    let made = cause::of_task(s, &report.id, &task.session_id)
        .unwrap()
        .unwrap();
    s.append(&[report.record().unwrap(), made]).unwrap();
    assert!(cause::owners(s, &parent, "turn_r"));
}

/// "Ask again" on a question that expired gives the turn the rights of the one that asked: his stay his, and a guest's are not
/// made his by his press, whatever he wrote since.
#[tokio::test]
async fn asking_again_makes_nobodys_work_his() {
    for his in [true, false] {
        let o = rig_once();
        let r = &o.r;
        trust(r);
        let sid = r.session_at(TRUSTED);
        r.arrives_as(Some(mark_of(if his { OWNER } else { GUEST }, his)));
        let ask = json!({"question": "Which?", "options": [{"label": "A"}, {"label": "B"}]});
        r.steps(&sid, vec![("owner_ask", ask)]).await;
        let id = r.core.kernel.pending_confirms().unwrap()[0]
            .correlation_id
            .clone();
        assert_eq!(r.core.expire_questions(u64::MAX / 2), 1);
        r.steps_next(vec![]);
        r.try_continue(&sid).await.unwrap();
        r.arrives_as(Some(mark_of(OWNER, true)));
        r.steps(&sid, vec![]).await;
        r.arrives_as(None);
        let him = crate::tests_m3::surface("sock#1", crate::approval::Surface::Cli);
        let press = json!({"question_id": id, "option": "ask_again"});
        let method = theseus_protocol::method::WORK_ANSWER;
        crate::tests_m3::rpc_as(&r.core, him, method, press)
            .await
            .unwrap();
        let exec = crate::tests_tasks::parent_exec(&r.core, &sid).id;
        r.core.kernel.fire_due(&exec).unwrap();
        r.steps_next(vec![whose(0)]);
        r.try_continue(&sid).await.unwrap();
        assert_eq!(open(&said(r, &sid)), his, "{}", said(r, &sid));
    }
}
