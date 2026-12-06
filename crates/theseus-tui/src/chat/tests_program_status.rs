//! The chat tells the terminal what its conversation is doing (issue 78), over
//! the scripted daemon of `tests.rs`: the exact bytes of each report, read back
//! from what the chat wrote, in order with its own frames. A rig reports only
//! when it is given a reporter, as the binary gives one wherever colour is.

use std::sync::Arc;

use crossterm::event::KeyCode;
use serde_json::json;
use theseus_client::program_status::{Reporter, Sink};
use theseus_protocol::{
    ConfirmRequest, ConfirmResolved, Event, EventsLost, ToolEnded, ToolProposed, TurnFailed,
    TurnStarted,
};

use super::state::Start;
use super::tests::{Rig, SID, T0};
use super::tests_ask::script;
use super::tests_tasks::{asking, board, conversation, push, script_with, task, view};
use crate::tests::{Answer, Script};

const EXE: &str = "exe_0123456789ab";

/// The base64 of each message below, computed by `base64 -w0`.
const THINKING: &str = "dGhpbmtpbmc=";
const READ_README: &str = "UmVhZCBSRUFETUUubWQ=";
const ALL_DONE: &str = "QWxsIGRvbmUu";
const WANTS_TO_RUN: &str = "VGhlc2V1cyB3YW50cyB0byBydW4gY2FyZ28gdGVzdA==";
const WHICH_BRANCH: &str = "V2hpY2ggYnJhbmNoIHNob3VsZCBJIHVzZT8=";

async fn rig() -> Rig {
    let reporter = Reporter::new(Sink::new(true, false), None);
    let mut r = Rig::with_all(100, 24, script(), |_| {}, reporter).await;
    r.ready().await;
    r
}

fn seq(keys: &str) -> String {
    format!("\x1b]7501;{keys}\x07")
}

/// Every report the chat has written, each as its exact bytes.
fn reports(r: &Rig) -> Vec<String> {
    let raw = String::from_utf8_lossy(&r.term.lock().unwrap().raw).into_owned();
    let mut found = Vec::new();
    let mut rest = raw.as_str();
    while let Some(at) = rest.find("\x1b]7501;") {
        let tail = &rest[at..];
        let end = tail.find('\x07').expect("a report ends with BEL") + 1;
        found.push(tail[..end].to_string());
        rest = &tail[end..];
    }
    found
}

fn working(msg: &str) -> String {
    seq(&format!("state=working:app=theseus:msg={msg}"))
}

fn proposed() -> Event {
    Event::ToolProposed(ToolProposed {
        session_id: SID.into(),
        tool_use_id: "tu_1".into(),
        tool: "fs.read".into(),
        input: json!({"path": "README.md"}),
        ..Default::default()
    })
}

fn tool_ended() -> Event {
    Event::ToolEnded(ToolEnded {
        session_id: SID.into(),
        tool_use_id: "tu_1".into(),
        tool: "fs.read".into(),
        status: "ok".into(),
        ..Default::default()
    })
}

fn approval(corr: &str, tool: &str, input: serde_json::Value) -> ConfirmRequest {
    ConfirmRequest {
        correlation_id: corr.into(),
        session_id: SID.into(),
        execution_id: EXE.into(),
        tool: tool.into(),
        input,
        reason: "run cargo test".into(),
        by: "the model".into(),
        requested_at_ms: T0,
        expires_at_ms: T0 + 300_000,
        plain: Some(theseus_protocol::plain::PlainWords {
            who: "Theseus".into(),
            what: "run cargo test".into(),
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// A screen the owner sits at is `idle` at its start, and a turn goes through its
/// states in order: working, the call in words, thinking, then `done` with the
/// reply's first line.
#[tokio::test(start_paused = true)]
async fn a_conversation_goes_through_its_states_in_order() {
    let mut r = rig().await;
    assert_eq!(reports(&r), [seq("state=idle:app=theseus")]);
    r.tell(Event::TurnStarted(TurnStarted {
        session_id: SID.into(),
        turn_id: "trn_1".into(),
        ..Default::default()
    }));
    r.settle().await;
    r.tell(proposed());
    r.settle().await;
    r.tell(tool_ended());
    r.settle().await;
    r.ends_turn("trn_1", "All done.\nA second line.");
    r.settle().await;
    assert_eq!(
        reports(&r),
        [
            seq("state=idle:app=theseus"),
            working(THINKING),
            working(READ_README),
            working(THINKING),
            seq(&format!("state=done:app=theseus:msg={ALL_DONE}")),
        ]
    );
}

/// An approval blocks the conversation with kind `permission` and its one line;
/// the answer lets the turn go on.
#[tokio::test(start_paused = true)]
async fn an_approval_blocks_the_conversation_until_it_is_answered() {
    let mut r = rig().await;
    r.starts_turn("trn_1");
    r.settle().await;
    r.tell(Event::ConfirmRequested(approval(
        "act_1",
        "proc.run",
        json!({"argv": ["cargo", "test"]}),
    )));
    r.shows("y yes").await;
    r.tell(Event::ConfirmResolved(ConfirmResolved {
        session_id: SID.into(),
        correlation_id: "act_1".into(),
        approved: true,
        ..Default::default()
    }));
    r.settle().await;
    assert_eq!(
        reports(&r)[1..],
        [
            working(THINKING),
            seq(&format!(
                "state=blocked:kind=permission:app=theseus:msg={WANTS_TO_RUN}"
            )),
            working(THINKING),
        ]
    );
}

/// The model's own question blocks it with kind `question`, and says the question.
#[tokio::test(start_paused = true)]
async fn an_owner_question_blocks_the_conversation_with_the_question() {
    let mut r = rig().await;
    r.starts_turn("trn_1");
    r.settle().await;
    r.tell(Event::ConfirmRequested(approval(
        "act_2",
        "owner_ask",
        json!({"question": "Which branch should I use?",
               "options": [{"label": "main"}, {"label": "dev"}]}),
    )));
    // The chat draws no card for the model's own question here (a task's is a
    // card of the board); the terminal is told all the same.
    r.settle().await;
    assert_eq!(
        reports(&r)[2],
        seq(&format!(
            "state=blocked:kind=question:app=theseus:msg={WHICH_BRANCH}"
        ))
    );
}

/// Esc during a turn stops it, and the owner's interrupt is `idle` at once.
#[tokio::test(start_paused = true)]
async fn the_owners_interrupt_is_idle() {
    let mut r = rig().await;
    r.type_text("explain how tides are predicted, at length")
        .await;
    r.press(KeyCode::Enter).await;
    r.starts_turn("trn_1");
    r.shows("◐ thinking").await;
    r.press(KeyCode::Esc).await;
    r.asked("execution.stop", 1).await;
    // The daemon tells the aborted turn as a failure of class `stopped`: no error.
    r.tell(Event::TurnFailed(TurnFailed {
        session_id: SID.into(),
        class: Some("stopped".into()),
        error: "stopped by theseus chat".into(),
        ..Default::default()
    }));
    r.settle().await;
    assert_eq!(
        reports(&r),
        [
            seq("state=idle:app=theseus"),
            working(THINKING),
            seq("state=idle:app=theseus"),
        ]
    );
}

/// Another session's events (a task's, shown in a view, or a thread of the same
/// connection) are not the conversation's, and report nothing.
#[tokio::test(start_paused = true)]
async fn another_sessions_turn_reports_nothing() {
    let mut r = rig().await;
    r.tell(Event::TurnStarted(TurnStarted {
        session_id: "ses_task_other".into(),
        turn_id: "trn_9".into(),
        ..Default::default()
    }));
    r.settle().await;
    assert_eq!(reports(&r), [seq("state=idle:app=theseus")]);
}

/// Leaving clears the conversation's record, once; a chat that was never given a
/// reporter writes no report at all.
#[tokio::test(start_paused = true)]
async fn leaving_clears_the_record_and_a_quiet_rig_writes_none() {
    let mut r = rig().await;
    r.runner.leave();
    assert_eq!(
        reports(&r),
        [
            seq("state=idle:app=theseus"),
            seq("state=clear:app=theseus")
        ]
    );
    let mut quiet = Rig::new(100, 24).await;
    quiet.ready().await;
    quiet.starts_turn("trn_1");
    quiet.ends_turn("trn_1", "All done.");
    quiet.settle().await;
    quiet.runner.leave();
    assert!(reports(&quiet).is_empty());
}

/// A conversation this directory's last one, as `session.list` answers it.
fn earlier() -> serde_json::Value {
    json!({
        "session_id": SID, "kind": "conversation", "label": null, "title": "the earlier work",
        "created_at_unix_ms": T0 - 1000, "last_active_ms": T0 - 500, "turns": 3,
        "cost_usd": 0.42, "dir": "/home/ada/work/harbour-tides", "started_on": "cli",
        "first_text": "the earlier work", "last_text": "done",
    })
}

/// A daemon whose session list holds that conversation and whose history says
/// whether a turn runs and which cards wait.
fn reading(running: bool, cards: Vec<ConfirmRequest>) -> Script {
    let base = script();
    Arc::new(move |m, p| -> Answer {
        match m {
            "session.list" => Ok(json!({"sessions": [earlier()]})),
            "session.history" => Ok(json!({
                "session": earlier(), "nodes": [], "pending_confirms": cards,
                "turn_running": running,
            })),
            _ => base(m, p),
        }
    })
}

/// A chat that continues a conversation already under way tells the terminal what
/// the read says, not `idle`: a turn that runs is `working`, a card that waits is
/// `blocked` on it.
#[tokio::test(start_paused = true)]
async fn a_conversation_opened_under_way_is_told_as_it_stands() {
    let reporter = || Reporter::new(Sink::new(true, false), None);
    let card = approval("act_1", "proc.run", json!({"argv": ["cargo", "test"]}));
    for (running, cards, want) in [
        (true, vec![], working(THINKING)),
        (
            true,
            vec![card.clone()],
            seq(&format!(
                "state=blocked:kind=permission:app=theseus:msg={WANTS_TO_RUN}"
            )),
        ),
        (
            false,
            vec![card],
            seq(&format!(
                "state=blocked:kind=permission:app=theseus:msg={WANTS_TO_RUN}"
            )),
        ),
    ] {
        let mut r = Rig::with_all(
            100,
            30,
            reading(running, cards),
            |c| c.start = Start::Continue,
            reporter(),
        )
        .await;
        r.asked("session.watch", 1).await;
        r.settle().await;
        assert_eq!(reports(&r), [seq("state=idle:app=theseus"), want]);
    }
}

/// Events were lost while a card waited, and the owner answered it elsewhere: the
/// chat reads the conversation again and takes that read, and the record that
/// said `blocked` says what the read does, here `idle`.
#[tokio::test(start_paused = true)]
async fn a_card_answered_elsewhere_while_events_were_lost_is_cleared_by_the_read() {
    let reporter = Reporter::new(Sink::new(true, false), None);
    let mut r = Rig::with_all(100, 24, reading(false, vec![]), |_| {}, reporter).await;
    r.ready().await;
    r.starts_turn("trn_1");
    r.settle().await;
    r.tell(Event::ConfirmRequested(approval(
        "act_1",
        "proc.run",
        json!({"argv": ["cargo", "test"]}),
    )));
    r.shows("y yes").await;
    let lost: EventsLost =
        serde_json::from_value(json!({"dropped": 1, "streams": [format!("session:{SID}")]}))
            .unwrap();
    r.tell(Event::EventsLost(lost));
    r.asked("session.history", 1).await;
    r.settle().await;
    assert_eq!(
        reports(&r),
        [
            seq("state=idle:app=theseus"),
            working(THINKING),
            seq(&format!(
                "state=blocked:kind=permission:app=theseus:msg={WANTS_TO_RUN}"
            )),
            seq("state=idle:app=theseus"),
        ]
    );
}

// ------------------------------------------------------------ children

const PAINT_LOG: &str = "UGFpbnQgbG9n";
const CARGO_TEST: &str = "Y2FyZ28gdGVzdCAtcCBjb3Jl";
const PAINT_WRITES: &str = "UGFpbnQgbG9nOiB3cml0ZSByZWdhdHRhL3BhaW50LWxvZy5tZCAoMzcgQik=";
const WRITE_LINE: &str = "d3JpdGUgcmVnYXR0YS9wYWludC1sb2cubWQgKDM3IEIp";

/// The chat with a reporter, and its board's snapshot.
async fn board_rig(snapshot: &[theseus_protocol::work::WorkView]) -> Rig {
    let reporter = Reporter::new(Sink::new(true, false), None);
    let mut r = Rig::with_all(100, 30, script_with(board(snapshot)), |_| {}, reporter).await;
    r.ready().await;
    r.asked("work.watch", 1).await;
    r.settle().await;
    r
}

/// Each running task is a record under the conversation's, with its title, a
/// progress once its plan says, and a `clear` when it ends.
#[tokio::test(start_paused = true)]
async fn each_running_task_is_a_record_until_it_ends() {
    let mut r = board_rig(&[conversation()]).await;
    push(&r, 10, vec![task(0, "Paint log", 10)]);
    r.settle().await;
    let moved = view(json!({"id": "exe_t0", "session_id": "ses_task0abc0f",
        "title": "Paint log", "position": 11,
        "progress": {"steps_done": 2, "steps_total": 5, "at_ms": T0}}));
    push(&r, 11, vec![moved]);
    r.settle().await;
    let ended = view(json!({"id": "exe_t0", "session_id": "ses_task0abc0f",
        "title": "Paint log", "position": 12, "state": "done",
        "attention": {"level": "idle", "label": "complete", "since_ms": T0}}));
    push(&r, 12, vec![ended]);
    r.settle().await;
    assert_eq!(
        reports(&r),
        [
            seq("state=idle:app=theseus"),
            seq(&format!(
                "state=working:id=tasks/t0:app=theseus:title={PAINT_LOG}"
            )),
            seq(&format!(
                "state=working:id=tasks/t0:progress=40:app=theseus:title={PAINT_LOG}"
            )),
            seq("state=clear:id=tasks/t0:app=theseus"),
        ]
    );
}

/// A job is a record with its command, and the snapshot at the chat's start is
/// told as the board stands.
#[tokio::test(start_paused = true)]
async fn a_job_is_a_record_and_the_snapshot_is_told_at_the_start() {
    let job = view(
        json!({"id": "act_j1", "kind": "job", "title": "cargo test -p core",
        "position": 3, "state": "running"}),
    );
    let r = board_rig(&[conversation(), job]).await;
    assert_eq!(
        reports(&r),
        [
            seq("state=idle:app=theseus"),
            seq(&format!(
                "state=working:id=jobs/j1:app=theseus:title={CARGO_TEST}"
            )),
        ]
    );
}

/// A task that asks blocks its record and the conversation, and answered, both
/// go back.
#[tokio::test(start_paused = true)]
async fn a_task_that_asks_blocks_the_conversation_until_it_is_answered() {
    let mut r = board_rig(&[conversation()]).await;
    push(&r, 20, vec![asking(20, false)]);
    r.settle().await;
    let answered = view(json!({"id": "exe_paint", "session_id": "ses_paint2a329e",
        "title": "Paint log", "position": 21}));
    push(&r, 21, vec![answered]);
    r.settle().await;
    assert_eq!(
        reports(&r)[1..],
        [
            seq(&format!(
                "state=blocked:kind=permission:app=theseus:msg={PAINT_WRITES}"
            )),
            seq(&format!(
                "state=blocked:id=tasks/paint:kind=permission:app=theseus:title={PAINT_LOG}:msg={WRITE_LINE}"
            )),
            seq("state=idle:app=theseus"),
            seq(&format!(
                "state=working:id=tasks/paint:app=theseus:title={PAINT_LOG}"
            )),
        ]
    );
}
