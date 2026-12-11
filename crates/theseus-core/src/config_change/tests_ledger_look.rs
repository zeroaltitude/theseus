//! `look.theseus`'s `ledger` and `spend` parts (issue 86), through the whole core on the settings rig: the owner's
//! own turn reads the ledger's rows and a judgment, and the sessions' spend, behind the look's wall (a task is
//! refused, as for every part); a failure's words and a judgment's context mark the turn as holding text from
//! outside, a plain row does not, and no message text and no tool input is in what it reads, but a call's masked digest
//! (issue 103). Every name is invented.

use serde_json::{json, Value};
use theseus_store::{kinds, NewRecord};

use super::tests::{rig_with, Rig};
use crate::node::ResultStatus;

const ARGV: &str = "INVENTED-ARGV-SECRET";
const SAID: &str = "INVENTED-MESSAGE-TEXT";

fn rig() -> Rig {
    rig_with(|cfg, state| cfg.tools.cwd = Some(state.to_string_lossy().into_owned()))
}

fn put(r: &Rig, at: u64, kind: &str, session: &str, data: Value) {
    r.core
        .store
        .append_ledger(
            &json!({"at_unix_ms": at, "kind": kind, "session_id": session, "data": data}),
        )
        .unwrap();
}

/// One look, its result, and whether the turn's record marks it as text from outside.
async fn look(r: &Rig, sid: &str, input: Value) -> (ResultStatus, String, bool) {
    r.turn_with("look_theseus", sid, input).await;
    let (status, text) = r.result(sid);
    let nodes = format!("{:?}", r.core.store.session_nodes(sid).unwrap());
    (status, text, nodes.contains("look.theseus:"))
}

/// The owner's turn reads rows, counts them by tool, opens a judgment and reads the spend; a plain read is not
/// marked, one that prints a failure's words or a context is; and nothing of a tool's input or a message is read.
#[tokio::test]
async fn the_owner_reads_the_ledger_and_the_spend_and_text_from_outside_is_marked() {
    let r = rig();
    let t = theseus_protocol::now_unix_ms() - 120_000;
    put(
        &r,
        t,
        "tool.job_started",
        "ses_one",
        json!({"pid": 9, "argv": ["sh", "-c", ARGV]}),
    );
    put(
        &r,
        t + 1,
        "tool.notified",
        "ses_one",
        json!({"tool": "proc.run", "summary": SAID}),
    );
    put(
        &r,
        t + 2,
        "turn.ended",
        "ses_one",
        json!({"loops": 1, "tool_calls": 0, "cost_usd": 0.3, "elapsed_ms": 10, "stop_reason": "end_turn", "model": "m-big"}),
    );
    let sid = r.session();
    let (status, plain, outside) = look(&r, &sid, json!({"what": ["ledger"], "since": "1h"})).await;
    assert_eq!(status, ResultStatus::Ok, "{plain}");
    assert!(
        plain.contains("tool.job_started") && plain.contains("pid 9"),
        "{plain}"
    );
    // A job's argv is never read; a call's row shows its plan's line as the call's digest, in the owner's own
    // private turn only (issue 103), and that is not text from outside: it is the call the agent made.
    assert!(!plain.contains(ARGV), "{plain}");
    assert!(plain.contains(&format!("proc.run `{SAID}`")), "{plain}");
    assert!(!outside, "a plain row holds no text from outside");
    assert!(r.asked().is_empty(), "no card: {:?}", r.asked());

    put(
        &r,
        t + 3,
        "action.failed",
        "ses_one",
        json!({"producer": "harness:proc.run", "duration_ms": 4, "failure": "exit", "exit_code": 1, "detail": {"error": "INVENTED-FAILURE words"}}),
    );
    let sid = r.session();
    let (_, counted, outside) = look(
        &r,
        &sid,
        json!({"what": ["ledger"], "kind": "action.", "since": "1h", "by": "tool"}),
    )
    .await;
    assert!(
        counted.contains("- proc.run · 1 · newest action.failed")
            && counted.contains("\"INVENTED-FAILURE words\""),
        "{counted}"
    );
    assert!(outside, "a failure's words are text from outside");

    let row = json!({"at_unix_ms": t + 4, "kind": "judge.call", "session_id": "ses_one", "data": {
        "id": "jdg_0192abcd", "pack": "loop.v1", "version": 2, "mode": "shadow", "model": "jev-1",
        "outcome": {"outcome": "answered"}, "cost_micros": 500, "timing": {"total_ms": 30},
        "answers": [{"question": "work_state", "answer": {"type": "choice", "choice": "progressing", "probabilities": [], "confidence": 0.9},
            "band": {"band": "act", "top": {"choice": "progressing"}, "value": 0.9}}],
        "context": {"text": SAID}}});
    r.core
        .store
        .append(&[NewRecord::json(kinds::LEDGER, Some("jdg_0192abcd"), &row).unwrap()])
        .unwrap();
    let sid = r.session();
    let (_, opened, outside) =
        look(&r, &sid, json!({"what": ["ledger"], "id": "jdg_0192abcd"})).await;
    assert!(
        opened.contains("- work_state → progressing (90%) · band act 0.90")
            && opened.contains("\"INVENTED-MESSAGE-TEXT\""),
        "{opened}"
    );
    assert!(outside, "a judgment's context is text from outside");

    let sid = r.session();
    let (status, spent, outside) = look(
        &r,
        &sid,
        json!({"what": ["spend"], "by": "model", "since": "1h"}),
    )
    .await;
    assert_eq!(status, ResultStatus::Ok, "{spent}");
    assert!(
        spent.contains("- m-big · $0.3000 · 1 turn · 1 session"),
        "{spent}"
    );
    assert!(!outside);
}

/// A task is not given the look, the ledger and the spend with it, as for every part.
#[tokio::test]
async fn a_task_is_given_neither_the_ledger_nor_the_spend() {
    for part in ["ledger", "spend"] {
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
        r.turn_with("look_theseus", &rec.session_id, json!({"what": [part]}))
            .await;
        let (status, text) = r.result(&rec.session_id);
        assert_eq!(status, ResultStatus::Error, "{text}");
        assert!(text.contains("not for a task"), "{text}");
    }
}
