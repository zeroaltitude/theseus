//! `theseus-tui panel ID` over a scripted daemon: it goes to the role at work by itself and to another at a key, says each
//! round's verdict, tells a role that waits for another from a panel that waits for its conversation, shows a question with
//! no key that answers it, keeps what it had when the connection goes, and asks the daemon for nothing but reads.

use std::sync::{Arc, Mutex};

use crossterm::event::KeyCode;
use serde_json::{json, Value};
use theseus_protocol::method;

use super::panel_pane::{READS, REFRESH_MS};
use super::tests::{Rig, T0};
use super::tests_tasks::{board, conversation, push, view};
use crate::tests::{Answer, Script};

const CONV: &str = "ses_conv01";

fn run(round: u32, end: &str, state: &str, more: Value) -> Value {
    let mut r = json!({"round": round, "task_id": format!("ses_{end}"), "execution_id": format!("exe_{end}"), "state": state,
        "spent_usd": 0.05});
    for (k, x) in more.as_object().unwrap() {
        r[k] = x.clone();
    }
    r
}

fn panel(round: u32, roles: Value) -> Value {
    json!({"id": "pnl_01cache", "title": "Cache design", "session_id": CONV, "root_session_id": CONV, "round": round,
        "rounds": 2, "roles": roles})
}

/// The architect has reported, the writer works, the reviewer waits for it.
fn writing() -> Value {
    panel(
        1,
        json!([
            {"role": "architect", "runs": [run(1, "archi1", "complete", json!({}))]},
            {"role": "writer", "runs": [run(1, "write1", "running", json!({}))]},
            {"role": "reviewer", "check_of": "writer", "waits_for": ["writer"], "runs": []}
        ]),
    )
}

/// Round 1 did not pass, and its review says why.
fn refused(round: u32, writer: Value, waits: Value) -> Value {
    let review = run(
        1,
        "revie1",
        "complete",
        json!({"passed": false, "verdict": "VERDICT: fail, a crash loses the set",
        "finding": "a crash loses the set", "report": "The set is only in memory.\n\nVERDICT: fail, a crash loses the set"}),
    );
    panel(
        round,
        json!([
            {"role": "architect", "runs": [run(1, "archi1", "complete", json!({}))]},
            {"role": "writer", "runs": writer},
            {"role": "reviewer", "check_of": "writer", "waits_for": waits, "runs": [review]}
        ]),
    )
}

/// A daemon that answers `panel.show` with what the test last put there.
fn daemon(now: &Arc<Mutex<Answer>>, asks: bool) -> Script {
    let now = now.clone();
    Arc::new(move |m, p| -> Answer {
        let sid = p["session_id"].as_str().unwrap_or_default();
        match m {
            method::PANEL_SHOW => now.lock().unwrap().clone(),
            method::WORK_WATCH => {
                let part = json!({"id": "pnl_01cache", "title": "Cache design", "role": "writer", "order": 1, "round": 1,
                    "at_round": 1, "rounds": 2});
                let mut w = json!({"id": "exe_write1", "session_id": "ses_write1", "title": "Writer ⧉ Cache design", "panel": part});
                if asks {
                    w["state"] = json!("needs_you");
                    w["question"] = json!({"id": "act_q1", "kind": "approval", "tool": "fs.write", "prompt": "write notes/cache.md (2 KB)",
                        "asked_by": {"id": "exe_write1", "kind": "task", "title": "Writer"}, "options": [], "choices": [],
                        "floor": false, "may_answer": true, "asked_at_ms": T0});
                }
                Ok(board(&[conversation(), view(w)]))
            }
            method::SESSION_HISTORY => Ok(json!({
                "session": {"session_id": sid, "kind": "task", "label": null, "title": "x", "created_at_unix_ms": T0, "turns": 1},
                "nodes": [{"node_id": format!("nod_{sid}"), "kind": "assistant_message", "session_id": sid, "position": 7,
                    "at_unix_ms": T0, "text": format!("words of {sid}"), "detail": null, "bytes": 0, "turn_id": "trn_1"}],
                "pending_confirms": [], "turn_running": false,
            })),
            method::SESSION_WATCH => Ok(json!({"watching": true})),
            _ => Err((-1, format!("this pane may not ask {m}"))),
        }
    })
}

async fn pane(first: Value, asks: bool) -> (Rig, Arc<Mutex<Answer>>) {
    let now = Arc::new(Mutex::new(Ok(first)));
    let mut r = Rig::with_cfg(100, 40, daemon(&now, asks), |c| {
        c.panel = Some("cache".into())
    })
    .await;
    r.asked(method::SESSION_HISTORY, 1).await;
    r.settle().await;
    (r, now)
}

/// What was asked of the daemon, by method, and that nothing but reads was.
fn only_reads(r: &Rig) {
    let all = r.daemon.requests.lock().unwrap();
    for q in all.iter() {
        let m = q["method"].as_str().unwrap_or_default();
        assert!(READS.contains(&m), "{q}");
    }
}

#[tokio::test(start_paused = true)]
async fn it_shows_the_role_at_work_and_goes_to_the_next_by_itself() {
    let (mut r, now) = pane(writing(), false).await;
    r.shows("⧉ Cache design · round 1 of 2 · Writer works · $0.10")
        .await;
    r.shows("Architect ✓ · [Writer ◐] · Reviewer waits for Writer …")
        .await;
    r.shows("words of ses_write1").await;
    assert_eq!(r.daemon.asked(method::PANEL_SHOW)[0]["panel"], "cache");
    let w = &r.daemon.asked(method::WORK_WATCH)[0];
    assert_eq!(
        (&w["roots"], w.get("interactive")),
        (&json!([CONV]), None),
        "no look of the owner's: {w}"
    );
    // The review failed the round, and the panel waits for its conversation.
    *now.lock().unwrap() = Ok(refused(
        1,
        json!([run(1, "write1", "complete", json!({}))]),
        json!([]),
    ));
    r.advance(REFRESH_MS).await;
    r.shows("waiting for the conversation to go on").await;
    r.shows("✗ round 1 · Reviewer did not pass it: a crash loses the set")
        .await;
    // Round 2 opens: it goes to the new writer.
    let two = json!([
        run(2, "write2", "running", json!({})),
        run(1, "write1", "complete", json!({}))
    ]);
    *now.lock().unwrap() = Ok(refused(2, two, json!(["writer"])));
    r.advance(REFRESH_MS).await;
    r.shows("[Writer · round 2 ◐] · Reviewer waits for Writer …")
        .await;
    r.shows("words of ses_write2").await;
    only_reads(&r);
}

#[tokio::test(start_paused = true)]
async fn n_and_p_stop_the_following_and_l_goes_back_to_it() {
    let (mut r, now) = pane(writing(), false).await;
    r.type_text("p").await;
    r.shows("words of ses_archi1").await;
    r.shows("[Architect ✓] · Writer ◐").await;
    r.shows("l follow again").await;
    // A read that comes meanwhile moves nothing.
    r.advance(REFRESH_MS).await;
    assert!(r.text().contains("[Architect ✓]"), "{}", r.text());
    r.type_text("l").await;
    r.shows("[Writer ◐]").await;
    r.shows("follows the role at work").await;
    // Shown again, what it said stands above already and is not said twice.
    assert_eq!(
        r.text().matches("words of ses_write1").count(),
        1,
        "{}",
        r.text()
    );
    // Its end is said, and nothing is read after it.
    let mut over = refused(
        1,
        json!([run(1, "write1", "complete", json!({}))]),
        json!([]),
    );
    over["ended"] = json!("its 2 rounds ran out with reviewer not passed");
    *now.lock().unwrap() = Ok(over);
    r.advance(REFRESH_MS).await;
    r.shows("ended: its 2 rounds ran out with reviewer not passed")
        .await;
    let reads = r.daemon.asked(method::PANEL_SHOW).len();
    r.advance(REFRESH_MS * 5).await;
    assert_eq!(r.daemon.asked(method::PANEL_SHOW).len(), reads);
    r.type_text("h").await;
    r.shows("── ♙ Reviewer · did not pass Writer ──").await;
    r.shows("The set is only in memory.").await;
    only_reads(&r);
}

/// A question is told and never answered: no key of the chat's does anything here, nor does a paste.
#[tokio::test(start_paused = true)]
async fn a_question_is_shown_and_no_key_or_paste_answers_it() {
    let (mut r, _now) = pane(writing(), true).await;
    r.shows("● Writer asks: write notes/cache.md (2 KB)").await;
    r.shows("answer it in Theseus: this view only shows").await;
    for k in ['y', 'a', 'j', 'd', 'x', 'f', 'i', '1', 't', '/', '!'] {
        r.type_text(&k.to_string()).await;
    }
    for c in ['t', 'o', 'j'] {
        r.ctrl(c).await;
    }
    r.press(KeyCode::Tab).await;
    r.press(KeyCode::Enter).await;
    r.press(KeyCode::BackTab).await;
    r.paste("/stop\n").await;
    r.press(KeyCode::Enter).await;
    only_reads(&r);
    assert!(!r.runner.quitting());
    r.type_text("q").await;
    assert!(r.runner.quitting());
    only_reads(&r);
}

/// The board's word of a role is a reason to read the panel again at once; one that comes with the connection gone keeps
/// what it had, and says from when.
#[tokio::test(start_paused = true)]
async fn it_reads_again_when_the_board_moves_and_says_when_it_could_not() {
    let (mut r, now) = pane(writing(), false).await;
    let part = json!({"id": "pnl_01cache", "title": "Cache design", "role": "writer", "order": 1, "round": 1, "at_round": 1, "rounds": 2});
    push(
        &r,
        20,
        vec![view(
            json!({"id": "exe_write1", "session_id": "ses_write1", "panel": part, "position": 20, "state": "done",
        "ended_at_ms": T0, "attention": {"level": "idle", "label": "done", "since_ms": T0},
        "card": {"outcome": "One page on the cache.", "changed": "changed nothing"}}),
        )],
    );
    r.asked(method::PANEL_SHOW, 2).await;
    r.shows("🏁 Writer reported: One page on the cache.").await;
    *now.lock().unwrap() = Err((-1, "the store is busy".into()));
    r.advance(REFRESH_MS).await;
    r.shows("could not read it again (the store is busy)").await;
    assert!(r.text().contains("Cache design"), "{}", r.text());
}

#[tokio::test(start_paused = true)]
async fn a_name_that_is_no_panel_is_said_and_it_leaves() {
    let now = Arc::new(Mutex::new(Err((
        -1,
        "no panel is named `cache`".to_string(),
    ))));
    let mut r = Rig::with_cfg(100, 40, daemon(&now, false), |c| {
        c.panel = Some("cache".into())
    })
    .await;
    r.settle().await;
    assert!(r.runner.quitting());
    assert!(
        r.text().contains("no panel is named `cache`"),
        "{}",
        r.text()
    );
}
