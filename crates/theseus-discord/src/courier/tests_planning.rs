//! A reply's post folds its turn's planning away (issue 153), at the lane
//! alone: no place stands here, as at a start, whose lanes send what waited
//! before any place does. Each test stops the process between two of the
//! post's steps, by what the lane before it left on Discord, and lets a new
//! lane send the post: the planning is always in one of two places, its own
//! message or a fold with a button.

use serde_json::json;
use theseus_core::node::{Body, Node, ResultStatus};
use theseus_core::Core;
use theseus_sim::fake_discord::{FakeDiscord, Mode, Msg};

use super::tests_bound::{lane, upsert, CHANNEL};
use super::Lane;

const TURN: &str = "turn_reef";
const SESSION: &str = "sess_harbor";
const PLANNING: &str = "Let me look at the tide table first.";
const REPLY: &str = "High tide is at 7.";

fn said(li: u32, text: &str) -> Node {
    let body = Body::AssistantMessage {
        blocks: vec![json!({"type": "text", "text": text})],
        model: "glm-x".into(),
        provider: "zed".into(),
        stop_reason: None,
        usage: Default::default(),
        cost_usd: None,
        catalog_version: None,
        request_id: None,
        correlation_id: None,
        compilation_id: None,
        request_digest: None,
        effort: None,
    };
    Node::assistant(SESSION, TURN, li, body)
}

/// The turn's nodes: planning, a read, and the reply. Its reply's post waits.
fn turn_over(core: &Core, target: &str) {
    let gate = serde_json::from_value(json!({"result": {"gate": "allow"}})).unwrap();
    let call = Body::ToolCall {
        tool_use_id: "u1".into(),
        tool: "fs.read".into(),
        wire_name: "fs_read".into(),
        input: json!({"path": "tides.txt"}),
        assistant_node: "msg_1".into(),
        correlation_id: None,
        gate: Some(Box::new(gate)),
    };
    let result = Body::ToolResult {
        tool_use_id: "u1".into(),
        tool: "fs.read".into(),
        status: ResultStatus::Ok,
        is_error: false,
        content: "x".into(),
        correlation_id: None,
        bytes_total: 1,
        truncated: false,
        full_ref: None,
        duration_ms: Some(3),
        late: false,
        meta: json!(null),
        image: None,
        external: None,
        payload: None,
        parts: Vec::new(),
    };
    let nodes = [
        said(0, PLANNING),
        Node::tool_call(SESSION, Some(TURN), Some(0), call),
        Node::tool_result(SESSION, Some(TURN), Some(0), result),
        said(1, REPLY),
    ];
    let records: Vec<_> = nodes.iter().map(|n| n.record().unwrap()).collect();
    core.store.append(&records).unwrap();
    let mut body = crate::tests_cite::reply_body(TURN, &nodes[3].id, SESSION, vec![]);
    body["loops"] = json!([[0, nodes[0].id], [1, nodes[3].id]]);
    body["planning"] = json!([0]);
    core.outbox.post(SESSION, "", target, body).unwrap();
}

/// A lane as a new process has it, over what the last one left.
fn restarted(l: &Lane) -> Lane {
    // Its creates' rows are written soon after them, off its path.
    l.shared.core.store.flush_waiting();
    Lane::new(
        l.shared.clone(),
        l.target.clone(),
        "channel",
        "#harbor".into(),
        Some(CHANNEL),
        None,
    )
}

/// The stream's messages, as the lane that ran the turn wrote them.
async fn streamed(l: &mut Lane, parts: &[(&str, &str)]) {
    for (key, words) in parts {
        l.take(upsert(&format!("{TURN}:{key}"), words));
        l.apply_live().await;
    }
    let rows = || {
        l.shared
            .core
            .store
            .ledger_tail::<theseus_core::ledger::LedgerRow>(100)
    };
    for _ in 0..200 {
        l.shared.core.store.flush_waiting();
        let n = rows().unwrap();
        let n = n.iter().filter(|(_, r)| r.kind == "discord.message.out");
        if n.count() >= parts.len() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the creates' rows were not written");
}

fn buttons(m: &Msg) -> Vec<&str> {
    m.buttons.iter().map(|b| b.label.as_str()).collect()
}

const CLOSED: &str = "-# 1 step: 1 read · 1 planning note";
const BOTH: [&str; 2] = ["Show steps", "Show planning"];

/// Stopped before the post did anything: the planning's message, the steps'
/// fold and the reply were streamed. The post, sent by the next process,
/// gives the fold its button and only then lets the planning go.
#[tokio::test]
async fn a_restart_before_the_post_folds_what_the_stream_wrote() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let mut l = lane(d.path(), &fake);
    let stream = [
        ("L0:p0", PLANNING),
        ("fold", "-# 1 step: 1 read"),
        ("L1:p0", REPLY),
    ];
    streamed(&mut l, &stream).await;
    turn_over(&l.shared.core, &l.target);
    let mut l = restarted(&l);
    assert!(l.deliver_posts().await);
    let all = fake.messages(CHANNEL);
    assert_eq!(all.len(), 2, "{all:#?}");
    assert_eq!(
        (all[0].content.as_str(), buttons(&all[0])),
        (CLOSED, BOTH.to_vec())
    );
    assert!(all[1].content.starts_with(REPLY), "{all:#?}");
}

/// The lane took a state of the turn's fold, and the reply's post came before
/// it was written: that state has no planning, and is older than the fold the
/// post writes. Once the planning is folded no version of the fold is without
/// it: written, the older state would take the button away with the planning
/// already deleted, until the place's next state gave it back.
#[tokio::test]
async fn a_waiting_older_state_never_takes_the_planning_out_of_its_fold() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let mut l = lane(d.path(), &fake);
    let made = "-# 💭 thinking";
    streamed(&mut l, &[("L0:p0", PLANNING), ("fold", made)]).await;
    l.take(upsert(&format!("{TURN}:fold"), "-# 1 step: 1 read"));
    turn_over(&l.shared.core, &l.target);
    // The lane's own order: the posts, then what waits of the stream.
    assert!(l.deliver_posts().await);
    l.apply_live().await;
    let all = fake.messages(CHANNEL);
    assert_eq!(all.len(), 2, "{all:#?}");
    assert_eq!(all[0].versions, [made, CLOSED], "{all:#?}");
    assert_eq!(buttons(&all[0]), BOTH);
}

/// Stopped once the fold was written and the planning not yet deleted, and
/// again once it was: each time the post is sent again and ends the same.
#[tokio::test]
async fn a_restart_between_the_fold_and_the_end_ends_the_same() {
    for deleted in [false, true] {
        let d = tempfile::tempdir().unwrap();
        let fake = FakeDiscord::start();
        let mut l = lane(d.path(), &fake);
        streamed(&mut l, &[("L0:p0", PLANNING), ("fold", CLOSED)]).await;
        turn_over(&l.shared.core, &l.target);
        if deleted {
            l.folding.gone = vec![format!("{TURN}:L0:p0")];
            l.clear_planning().await.unwrap();
            assert_eq!(fake.messages(CHANNEL).len(), 1);
        }
        let mut l = restarted(&l);
        assert!(l.deliver_posts().await);
        let all = fake.messages(CHANNEL);
        assert_eq!(all.len(), 2, "deleted {deleted}: {all:#?}");
        assert_eq!(
            (all[0].content.as_str(), buttons(&all[0])),
            (CLOSED, BOTH.to_vec())
        );
        assert!(all[1].content.starts_with(REPLY), "{all:#?}");
    }
}

/// With no fold's message, the planning's own becomes it; stopped after that,
/// the next process finds the message by its first key and does it again.
#[tokio::test]
async fn a_plannings_message_becomes_the_fold_once_and_again() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let mut l = lane(d.path(), &fake);
    streamed(&mut l, &[("L0:p0", PLANNING), ("L1:p0", REPLY)]).await;
    turn_over(&l.shared.core, &l.target);
    let waits = l.next_post().unwrap();
    // The plan writes the fold; the process stops before the post is sent.
    l.plan(&waits).await.unwrap();
    let first = fake.messages(CHANNEL);
    assert_eq!(
        (first.len(), buttons(&first[0])),
        (2, BOTH.to_vec()),
        "{first:#?}"
    );
    // A press may find the fold before the post is sent again (a lane takes
    // its presses first): the message is still never one of those that go.
    let at = (CHANNEL, first[0].id.parse().unwrap());
    let fold = format!("{TURN}:fold");
    for pressed in [false, true] {
        let mut l = restarted(&l);
        if pressed {
            assert_eq!(l.fold_at(&fold, at).await, Ok(()));
        }
        l.plan(&waits).await.unwrap();
        l.clear_planning().await.unwrap();
        let now = fake.messages(CHANNEL);
        let kept = (now.len(), &now[0].id);
        assert_eq!(kept, (2, &first[0].id), "pressed {pressed}: {now:#?}");
    }
    let mut l = restarted(&l);
    assert_eq!(l.fold_at(&fold, at).await, Ok(()));
    assert!(l.deliver_posts().await);
    let all = fake.messages(CHANNEL);
    assert_eq!(all.len(), 2, "{all:#?}");
    assert_eq!(
        (&all[0].id, buttons(&all[0])),
        (&first[0].id, BOTH.to_vec())
    );
    // A press after another restart finds it by its own row, and takes no
    // other message for it: not the reply, though it is a text part of the
    // turn too, and not another turn's.
    let reply = (CHANNEL, all[1].id.parse().unwrap());
    let mut l = restarted(&l);
    assert!(l.fold_at(&fold, reply).await.is_err());
    assert_eq!(l.fold_at(&fold, at).await, Ok(()));
    for (key, at) in [(fold.as_str(), reply), ("turn_kelp:fold", at)] {
        assert!(!l.fold_row(key, at).await, "{key} {at:?}");
    }
    assert!(l.fold_row(&fold, at).await);
}

/// Discord away through the whole turn: nothing was streamed, so the fold and
/// the reply are made in order, and no planning is ever in sight.
#[tokio::test]
async fn a_reply_after_an_outage_makes_its_fold_first() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let mut l = lane(d.path(), &fake);
    turn_over(&l.shared.core, &l.target);
    fake.set_mode(Mode::Down);
    assert!(!l.deliver_posts().await, "the post waits");
    fake.set_mode(Mode::Up);
    l.retry_at = None;
    assert!(l.deliver_posts().await);
    let all = fake.messages(CHANNEL);
    assert_eq!(all.len(), 2, "{all:#?}");
    assert_eq!(
        (all[0].content.as_str(), buttons(&all[0])),
        (CLOSED, BOTH.to_vec())
    );
}

/// A turn whose nodes cannot be read has no fold to hold its planning: the
/// reply is written with it, as it was before.
#[tokio::test]
async fn planning_that_cannot_be_folded_stays_in_sight() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let mut l = lane(d.path(), &fake);
    let core = l.shared.core.clone();
    let a = crate::tests_cite::assistant(&core, "sess_other", PLANNING);
    let b = crate::tests_cite::assistant(&core, "sess_other", REPLY);
    let mut body = crate::tests_cite::reply_body(TURN, &b, SESSION, vec![]);
    body["loops"] = json!([[0, a], [1, b]]);
    body["planning"] = json!([0]);
    core.outbox.post(SESSION, "", &l.target, body).unwrap();
    assert!(l.deliver_posts().await);
    let all = fake.messages(CHANNEL);
    assert_eq!(all.len(), 2, "{all:#?}");
    assert_eq!(all[0].content, PLANNING);
    assert!(all.iter().all(|m| m.buttons.is_empty()));
}

/// A post never leaves a reply empty: when every loop it has is called
/// planning, none is.
#[test]
fn a_reply_that_would_be_empty_folds_nothing() {
    let texts = [(0, PLANNING.to_string()), (1, "  ".to_string())];
    let body = json!({"planning": [0]});
    assert!(super::planning::planning_of(&body, &texts).is_empty());
    let texts = [(0, PLANNING.to_string()), (1, REPLY.to_string())];
    assert_eq!(super::planning::planning_of(&body, &texts).len(), 1);
}
