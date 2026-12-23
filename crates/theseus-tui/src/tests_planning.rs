//! A turn's planning in the detail pane (issue 153): in sight while the turn runs, one row once its reply is there, and
//! whole again with `v`. A turn's last words are never folded.

use crossterm::event::KeyCode;
use serde_json::json;

use crate::tests::{harbour_rig, open_dm, pane, Daemon};

const SID: &str = "ses_dm0001";

/// A loop: its words, its answer, and the tool it calls, if any.
fn turn_loop(d: &Daemon, i: u32, words: &str, tool: Option<&str>) {
    let at = |v: serde_json::Value| {
        let mut p = json!({"turn_id": "turn_b2", "loop_index": i});
        p.as_object_mut()
            .unwrap()
            .extend(v.as_object().unwrap().clone());
        p
    };
    d.notify(
        "loop.started",
        at(json!({"model": "m", "tools_offered": 1})),
    );
    d.notify("model.delta", at(json!({"text": words})));
    d.notify(
        "model.answered",
        at(json!({"text": words, "plans": tool.is_some()})),
    );
    if let Some(tool) = tool {
        d.notify(
            "tool.started",
            json!({"session_id": SID, "turn_id": "turn_b2", "tool": tool, "tool_use_id": format!("tu_{i}"),
                "correlation_id": "act_1", "backend": "inproc"}),
        );
    }
}

fn ended(d: &Daemon, loops: &[u32]) {
    let mut r = serde_json::to_value(theseus_protocol::TurnSubmitResult {
        session_id: SID.into(),
        turn_id: "turn_b2".into(),
        stop_reason: "no_tool_calls".into(),
        ..Default::default()
    })
    .unwrap();
    if !loops.is_empty() {
        r["planned"] = json!({"loops": loops, "reply": ""});
    }
    d.notify("turn.ended", r);
}

#[tokio::test]
async fn planning_folds_when_the_reply_is_there_and_v_opens_it() {
    let mut rig = harbour_rig(120, 40);
    open_dm(&mut rig).await;
    let d = rig.daemon();
    d.notify(
        "turn.started",
        json!({"session_id": SID, "turn_id": "turn_b2", "execution_id": "exe_ses_dm0001"}),
    );
    turn_loop(
        &d,
        0,
        "Let me look at the tide table.\nIt is a long one.",
        Some("fs.read"),
    );
    rig.shows("→ fs.read").await;
    let text = pane(&rig.screen(), 120).join("\n");
    assert!(
        text.contains("It is a long one."),
        "in sight while the turn runs: {text}"
    );
    turn_loop(&d, 1, "High tide is at 7. Saving it.", Some("fs.write"));
    turn_loop(&d, 2, "", None);
    ended(&d, &[0]);
    rig.shows("▸ planning: 2 lines · v shows it").await;
    let text = pane(&rig.screen(), 120).join("\n");
    assert!(!text.contains("It is a long one."), "{text}");
    assert!(
        text.contains("High tide is at 7. Saving it."),
        "the last words are the reply: {text}"
    );
    assert_eq!(text.matches("▸ planning").count(), 1, "{text}");
    rig.press(&[KeyCode::Char('v')]).await;
    rig.shows("▾ planning · v folds it").await;
    assert!(pane(&rig.screen(), 120)
        .join("\n")
        .contains("It is a long one."));
    rig.press(&[KeyCode::Char('v')]).await;
    rig.shows("▸ planning: 2 lines · v shows it").await;
}

/// A session opened while its turn works, or after a turn a stop or a failure
/// ended at its tools, shows every word: there is no reply to fold them under.
#[test]
fn a_history_folds_only_a_turn_that_answered() {
    let node = |pos: u64, kind: &str, i: Option<u32>, text: &str| {
        json!({"node_id": format!("nod_{pos}"), "kind": kind, "session_id": SID, "position": pos, "at_unix_ms": 0,
            "turn_id": "turn_b2", "loop_index": i, "text": text, "detail": {"tool": "fs.read", "input": {}}})
    };
    let rows = |nodes: Vec<serde_json::Value>| {
        let mut d = crate::detail::Detail::new(SID);
        let session = json!({"session_id": SID, "kind": "conversation", "label": null, "created_at_unix_ms": 0, "turns": 1});
        let h = json!({"session": session, "nodes": nodes, "pending_confirms": []});
        d.history(&serde_json::from_value(h).unwrap());
        let lines = d.lines().iter();
        lines
            .filter(|(t, _)| *t == theseus_client::render::Tag::Planning)
            .count()
    };
    let mut nodes = vec![
        node(1, "user_message", None, "When is high tide?"),
        node(2, "assistant_message", Some(0), "Let me look."),
        node(3, "tool_call", Some(0), ""),
        node(4, "assistant_message", Some(1), "Now the chart."),
        node(5, "tool_call", Some(1), ""),
    ];
    assert_eq!(rows(nodes.clone()), 0, "at its tools");
    nodes.push(node(6, "assistant_message", Some(2), "High tide is at 7."));
    assert_eq!(rows(nodes), 2, "answered");
}
