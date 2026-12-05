//! The conversation that attached a server is told when it did not come up
//! (issue 54): a server that refuses every connection after the yes ends
//! `failed`, and that session's next turn reads one line saying so, with the
//! HTTP status and the standard code and none of the server's own words. A
//! server that comes up tells nothing; a server no session attached tells no
//! session; a failure is told once, not once per try. A server ready again
//! after its conversation was told it failed is told once more, that it is
//! connected again, across a restart too (issue 74).

use std::time::Duration;

use serde_json::json;

use super::tests::{rig, Rig};
use crate::mcp::attached::NOTE_AUTHOR;
use crate::node::Body;
use crate::Core;

/// The words the note says the server is in.
const TOLD: &str = "is attached but not connected";

/// Attach the HTTP server `name` from a new session and say yes; the session.
async fn attach(r: &Rig, name: &str) -> String {
    r.core.proofs.open_stand_in_window("cli");
    let sid = r.session();
    r.turn(
        &sid,
        "mcp_attach",
        json!({"name": name, "url": "https://docs.example.invalid:8443/mcp", "auth_secret": "wc_key"}),
    )
    .await;
    let q = r.asked().remove(0);
    assert!(
        r.core
            .confirm_action(&q.correlation_id, true, None, "cli")
            .unwrap()
            .approved
    );
    sid
}

/// The notes in `sid` that say a server is not connected.
fn told(r: &Rig, sid: &str) -> Vec<String> {
    r.core
        .store
        .session_nodes(sid)
        .unwrap()
        .into_iter()
        .filter_map(|(_, n)| match n.body {
            Body::UserMessage { text, .. } if text.contains(TOLD) => Some(text),
            _ => None,
        })
        .collect()
}

fn state(r: &Rig, name: &str) -> String {
    r.core
        .mcp
        .status()
        .into_iter()
        .find(|s| s.name == name)
        .map(|s| s.state)
        .unwrap_or_default()
}

/// Wait, on tokio's clock (paused or not), for `f`; at most 20 s of real time.
async fn until(what: &str, mut f: impl FnMut() -> bool) {
    let t0 = std::time::Instant::now();
    while !f() {
        assert!(t0.elapsed() < Duration::from_secs(20), "no {what} in 20 s");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// The owner's case: the server answers 401 after the yes, and after three
/// tries the board holds it `failed`. The session that attached it reads one
/// line in its next turn: the server, that it is not connected, the status
/// and the code, and what the owner can do; never the body's own words. A
/// server from the file that fails too tells no session.
#[tokio::test]
async fn a_server_refused_after_the_yes_is_told_to_the_session_that_attached_it() {
    let r = rig();
    let sid = attach(&r, "docs").await;
    r.refuse("docs");
    r.refuse("base");
    tokio::time::pause();
    r.core.mcp.start();
    until("a failed server", || state(&r, "docs") == "failed").await;
    until("a failed file server", || state(&r, "base") == "failed").await;
    until("the note", || !told(&r, &sid).is_empty()).await;
    tokio::time::resume();
    let notes = told(&r, &sid);
    assert_eq!(notes.len(), 1, "{notes:?}");
    let note = &notes[0];
    assert!(note.contains("`docs`"), "{note}");
    assert!(note.contains("HTTP 401 (invalid_token)"), "{note}");
    assert!(note.contains("`theseus mcp restart docs`"), "{note}");
    assert!(note.contains("sign-in in a browser"), "{note}");
    assert!(
        !note.contains("harbour portal"),
        "the server's words: {note}"
    );
    assert!(
        !note.contains("base"),
        "a server no session attached: {note}"
    );
    let given = r.says(&sid, "is it up?").await;
    assert_eq!(given.matches(TOLD).count(), 1, "{given}");
    assert!(given.contains("HTTP 401 (invalid_token)"), "{given}");
    assert!(!given.contains("harbour portal"), "{given}");
}

/// Of a refusal's body only a standard code or a JSON-RPC number is said: a
/// code of the server's own, its other words, and any other failure's reason
/// are not.
#[test]
fn only_the_status_and_a_standard_code_are_said() {
    use crate::mcp::attached::failed_note;
    let said = |why: &str| failed_note("docs", why);
    let own = said(r#"HTTP 401: {"error":"visit_the_harbour_portal"}"#);
    assert!(own.contains("with HTTP 401, and"), "{own}");
    assert!(!own.contains("harbour"), "{own}");
    let plain = said("HTTP 503: the harbour is closed today");
    assert!(plain.contains("with HTTP 503, and"), "{plain}");
    assert!(
        !plain.contains("harbour") && !plain.contains("sign-in"),
        "{plain}"
    );
    let rpc = said("the server answered error -32001: the harbour wants a pass");
    assert!(rpc.contains("with JSON-RPC error -32001, and"), "{rpc}");
    assert!(!rpc.contains("harbour"), "{rpc}");
    let other = said("the server exited with status 2: HARBOUR_KEY is not set");
    assert!(other.contains("its connection did not come up"), "{other}");
    assert!(!other.contains("HARBOUR"), "{other}");
}

/// A server that comes up tells nothing.
#[tokio::test]
async fn a_server_that_comes_up_tells_nothing() {
    let r = rig();
    let sid = attach(&r, "docs").await;
    r.core.mcp.start();
    until("a ready server", || state(&r, "docs") == "ready").await;
    let given = r.says(&sid, "is it up?").await;
    assert!(!given.contains(TOLD), "{given}");
    assert!(told(&r, &sid).is_empty());
}

/// Three tries make one failure and one line; a restart that fails again
/// makes one line more, not three.
#[tokio::test]
async fn a_second_failure_after_a_restart_is_told_once_more() {
    let r = rig();
    let sid = attach(&r, "docs").await;
    r.refuse("docs");
    tokio::time::pause();
    r.core.mcp.start();
    until("the first note", || told(&r, &sid).len() == 1).await;
    tokio::time::sleep(Duration::from_secs(3_600)).await;
    assert_eq!(told(&r, &sid).len(), 1, "once for three tries");
    assert!(r.core.mcp.restart("docs").is_some());
    until("the second note", || told(&r, &sid).len() == 2).await;
    tokio::time::sleep(Duration::from_secs(3_600)).await;
    assert_eq!(told(&r, &sid).len(), 2, "once more, not per try");
    tokio::time::resume();
    let given = r.says(&sid, "is it up now?").await;
    assert_eq!(given.matches(TOLD).count(), 2, "{given}");
}

/// The words a note says a server is back in (issue 74).
const BACK: &str = "is connected again";

/// The notes in `sid`, by the board's own author, that say `words`.
fn said(core: &Core, sid: &str, words: &str) -> Vec<String> {
    core.store
        .session_nodes(sid)
        .unwrap()
        .into_iter()
        .filter(|(_, n)| n.author.as_deref() == Some(NOTE_AUTHOR))
        .filter_map(|(_, n)| match n.body {
            Body::UserMessage { text, .. } if text.contains(words) => Some(text),
            _ => None,
        })
        .collect()
}

/// The newest note in `sid` about `docs`: the conversation's last word on it.
fn last_word(core: &Core, sid: &str) -> String {
    said(core, sid, "`docs`").pop().unwrap_or_default()
}

/// `docs` as `theseus mcp` shows it.
fn docs(core: &Core) -> theseus_protocol::mcp::McpServerStatus {
    core.mcp
        .status()
        .into_iter()
        .find(|s| s.name == "docs")
        .expect("docs")
}

/// How many times `docs` has been ready, by its ledger rows.
fn readies(core: &Core) -> usize {
    core.store
        .ledger_tail::<crate::ledger::LedgerRow>(100_000)
        .unwrap()
        .into_iter()
        .filter(|(_, r)| r.kind == "mcp.ready" && r.data["server"] == "docs")
        .count()
}

/// How many times the board read a conversation's notes for a server's last word.
fn reads(core: &Core) -> u64 {
    core.mcp
        .last_word_reads
        .load(std::sync::atomic::Ordering::Relaxed)
}

/// Issue 74: a server that failed and was told to its conversation comes back
/// (the owner restarts it once it answers), and the conversation is told once
/// that it is connected again, with when. Its next ready tells nothing more,
/// and `last_error` no longer stands beside `ready`. The model reads the
/// failure and then the return, in that order.
#[tokio::test]
async fn a_server_ready_again_tells_its_conversation_once() {
    let r = rig();
    let sid = attach(&r, "docs").await;
    r.refuse("docs");
    tokio::time::pause();
    r.core.mcp.start();
    until("the note", || told(&r, &sid).len() == 1).await;
    assert!(docs(&r.core).last_error.is_some());
    assert!(said(&r.core, &sid, BACK).is_empty(), "not back yet");
    r.admit("docs");
    assert!(r.core.mcp.restart("docs").is_some());
    until("the note it is back", || {
        said(&r.core, &sid, BACK).len() == 1
    })
    .await;
    let s = docs(&r.core);
    assert_eq!(
        (s.state.as_str(), s.last_error.as_deref()),
        ("ready", None),
        "{s:?}"
    );
    // Its next ready says nothing: the conversation's last word is that it is back.
    let before = readies(&r.core);
    assert!(r.core.mcp.restart("docs").is_some());
    until("ready again", || readies(&r.core) > before).await;
    tokio::time::sleep(Duration::from_secs(3_600)).await;
    tokio::time::resume();
    let back = said(&r.core, &sid, BACK);
    assert_eq!(back.len(), 1, "once, not once per ready: {back:?}");
    assert!(
        back[0].contains("`docs`") && back[0].contains(" since 20"),
        "{}",
        back[0]
    );
    assert!(
        last_word(&r.core, &sid).contains(BACK),
        "{}",
        last_word(&r.core, &sid)
    );
    assert_eq!(told(&r, &sid).len(), 1);
    // The board wrote both notes, so it knew the last word each time and read nothing back.
    assert_eq!(reads(&r.core), 0, "the conversation was read back");
    let given = r.says(&sid, "is it up?").await;
    let (down, up) = (given.find(TOLD), given.find(BACK));
    assert!(matches!((down, up), (Some(d), Some(u)) if d < u), "{given}");
}

/// Issue 74 across a restart, which is the owner's case: the daemon that told
/// the conversation the server failed is gone, and the next one starts the
/// server ready. It knows the conversation was told so from that conversation's
/// own notes, since nothing of the first daemon's memory is left, and it tells
/// it once; its next ready tells nothing more.
#[tokio::test]
async fn a_failure_told_before_a_restart_is_answered_after_it() {
    let r = rig();
    let sid = attach(&r, "docs").await;
    r.refuse("docs");
    tokio::time::pause();
    r.core.mcp.start();
    until("the note", || told(&r, &sid).len() == 1).await;
    tokio::time::resume();
    r.admit("docs");
    let again = r.restarted();
    assert_eq!(said(&again, &sid, TOLD).len(), 1, "the first daemon's note");
    assert!(said(&again, &sid, BACK).is_empty());
    tokio::time::pause();
    again.mcp.start();
    until("the note it is back", || {
        said(&again, &sid, BACK).len() == 1
    })
    .await;
    // Nothing of the first daemon's memory: the conversation is read once, at the first ready.
    assert_eq!(reads(&again), 1);
    let before = readies(&again);
    assert!(again.mcp.restart("docs").is_some());
    until("ready again", || readies(&again) > before).await;
    tokio::time::sleep(Duration::from_secs(3_600)).await;
    tokio::time::resume();
    let back = said(&again, &sid, BACK);
    assert_eq!(back.len(), 1, "exactly once across the restart: {back:?}");
    assert!(
        last_word(&again, &sid).contains(BACK),
        "{}",
        last_word(&again, &sid)
    );
    assert_eq!(reads(&again), 1, "read once per start, not once per ready");
    let s = docs(&again);
    assert_eq!(
        (s.state.as_str(), s.last_error.as_deref()),
        ("ready", None),
        "{s:?}"
    );
}

/// Issue 74, round 1's B5: a server back while its conversation's turn runs
/// for longer than any other note waits (an hour) is still told, once, when
/// the turn ends, with no other ready to write it; and never inside the turn.
#[tokio::test]
async fn a_return_waits_out_a_long_turn_and_is_told_when_it_ends() {
    let r = rig();
    let sid = attach(&r, "docs").await;
    r.refuse("docs");
    tokio::time::pause();
    r.core.mcp.start();
    until("the note", || told(&r, &sid).len() == 1).await;
    let rec: crate::session::SessionRecord = r.core.store.get_session(&sid).unwrap().unwrap();
    let exec = rec.execution_id.expect("the conversation's execution");
    let held = r.core.kernel.hold_turn(&exec).expect("a turn holds it");
    r.admit("docs");
    let before = readies(&r.core);
    assert!(r.core.mcp.restart("docs").is_some());
    until("ready again", || readies(&r.core) > before).await;
    tokio::time::sleep(Duration::from_secs(7_200)).await;
    assert!(
        said(&r.core, &sid, BACK).is_empty(),
        "written inside the turn"
    );
    drop(held);
    until("the note it is back", || {
        said(&r.core, &sid, BACK).len() == 1
    })
    .await;
    tokio::time::sleep(Duration::from_secs(3_600)).await;
    tokio::time::resume();
    assert_eq!(said(&r.core, &sid, BACK).len(), 1);
    assert!(last_word(&r.core, &sid).contains(BACK));
}
