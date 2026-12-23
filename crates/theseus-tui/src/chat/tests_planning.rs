//! A turn's planning in the chat (issue 153): one dim row where it was written, whole under `/planning`, and never in the
//! place of a reply.

use crossterm::event::KeyCode;
use serde_json::json;
use theseus_protocol::planning::Planned;
use theseus_protocol::{Event, ModelDelta, TurnSubmitResult};

use super::tests::{script, Rig, SID};

fn answers(r: &Rig, i: u32, text: &str, plans: bool) {
    r.tell(Event::ModelAnswered(ModelDelta {
        turn_id: "turn_p".into(),
        loop_index: i,
        text: text.into(),
        plans,
    }));
}

fn ends(r: &Rig, planned: &[u32], reply: &str) {
    r.tell(Event::TurnEnded(TurnSubmitResult {
        session_id: SID.into(),
        turn_id: "turn_p".into(),
        output: "all of it".into(),
        stop_reason: "no_tool_calls".into(),
        model: "claude-sonnet-5-6".into(),
        elapsed_ms: 1234,
        planned: (!planned.is_empty()).then(|| Planned {
            loops: planned.to_vec(),
            reply: reply.into(),
        }),
        ..Default::default()
    }));
}

#[tokio::test(start_paused = true)]
async fn planning_is_one_row_and_the_command_shows_it_whole() {
    let mut r = Rig::with(80, 40, script()).await;
    r.ready().await;
    r.starts_turn("turn_p");
    answers(&r, 0, "Let me look first.", true);
    answers(&r, 1, "Now the chart.\nAnd then the pilot book.", true);
    answers(&r, 2, "High tide is at 7.", false);
    ends(&r, &[0, 1], "High tide is at 7.");
    r.shows("1.2 s").await;
    let text = r.text();
    assert!(text.contains("· Let me look first."), "{text}");
    assert!(text.contains("· Now the chart.… · /planning"), "{text}");
    assert!(!text.contains("pilot book"), "{text}");
    assert_eq!(text.matches("High tide is at 7.").count(), 1, "{text}");
    r.type_text("/planning").await;
    r.press(KeyCode::Enter).await;
    r.shows("And then the pilot book.").await;
}

/// The last words of a turn are its reply, though a tool came after them: the
/// row that stood for them is followed by them, whole.
#[tokio::test(start_paused = true)]
async fn words_the_result_does_not_call_planning_are_printed_as_the_reply() {
    let mut r = Rig::with(80, 40, script()).await;
    r.ready().await;
    r.starts_turn("turn_p");
    answers(&r, 0, "Let me look first.", true);
    answers(&r, 1, "High tide is at 7.\nLow tide is at 1.", true);
    ends(&r, &[0], "High tide is at 7.\nLow tide is at 1.");
    r.shows("Low tide is at 1.").await;
    assert_eq!(r.text().matches("Let me look first.").count(), 1);
}

/// A conversation read back shows each turn's planning on its row too.
#[test]
fn a_replay_folds_planning_as_the_turn_did() {
    let dir = tempfile::tempdir().unwrap();
    let mut chat = super::state::Chat::new(
        super::tests::cfg(dir.path().to_path_buf()),
        super::tests::T0,
    );
    chat.session = Some(SID.into());
    chat.resized(80, 40);
    let node = |pos: u64, kind: &str, i: Option<u32>, text: &str| {
        json!({"node_id": format!("nod_{pos}"), "kind": kind, "session_id": SID, "position": pos,
            "at_unix_ms": 0, "turn_id": "turn_p", "loop_index": i, "text": text,
            "detail": if kind == "tool_call" { json!({"tool": "fs.read", "input": {"path": "tides.txt"}}) } else { json!(null) }})
    };
    let nodes = [
        node(1, "user_message", None, "When is high tide?"),
        node(
            2,
            "assistant_message",
            Some(0),
            "Let me look first.\nThe table is long.",
        ),
        node(3, "tool_call", Some(0), ""),
        node(4, "assistant_message", Some(1), "High tide is at 7."),
    ];
    let session = json!({"session_id": SID, "kind": "conversation", "label": null, "created_at_unix_ms": 0, "turns": 1});
    let mut h =
        json!({"session": session, "nodes": nodes, "planning": ["nod_2"], "pending_confirms": []});
    let folded = serde_json::from_value(h.clone()).unwrap();
    chat.node_lines(&folded, 0, |_| true);
    let text = chat.out.join("\n");
    assert!(text.contains("· Let me look first.… · /planning"), "{text}");
    assert!(!text.contains("The table is long."), "{text}");
    assert!(text.contains("High tide is at 7."), "{text}");
    chat.out.clear();
    chat.show_planning();
    assert!(chat.out.join("\n").contains("The table is long."));
    // A turn whose end called nothing planning (it runs, it failed, it was
    // stopped) shows every word.
    h["planning"] = json!([]);
    chat.out.clear();
    chat.node_lines(&serde_json::from_value(h).unwrap(), 0, |_| true);
    assert!(chat.out.join("\n").contains("The table is long."));
}
