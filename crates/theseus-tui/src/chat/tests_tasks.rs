//! The chat's tasks (theseus-mnd9g) over a scripted daemon: the work board's
//! snapshot and pushes become a footer above the input line and a titled
//! line for each event; a task's question is answered with one key through
//! `work.answer` as `theseus chat`; and nothing repaints on a timer.

use std::sync::Arc;

use crossterm::event::KeyCode;
use serde_json::{json, Value};
use theseus_protocol::work::WorkView;
use theseus_protocol::{Event, WorkChanged};

use super::tests::{script, Rig, SID, T0};
use crate::tests::Script;

pub(super) fn view(v: Value) -> WorkView {
    let mut base = json!({
        "id": "exe_1", "kind": "task", "position": 9, "at_ms": T0, "root": "exe_conv",
        "parent": "exe_conv", "title": "", "state": "running",
        "attention": {"level": "working", "label": "turn 1", "since_ms": T0 - 20_000},
        "started_at_ms": T0 - 20_000, "state_since_ms": T0 - 20_000,
        "doing": {"what": "thinking", "label": "turn 1", "since_ms": T0 - 20_000, "turn": 1, "loop_index": 0}
    });
    for (k, x) in v.as_object().unwrap() {
        base[k] = x.clone();
    }
    serde_json::from_value(base).unwrap()
}

pub(super) fn conversation() -> WorkView {
    view(json!({
        "id": "exe_conv", "kind": "conversation", "session_id": SID, "parent": null,
        "root": "exe_conv", "title": "Regatta prep", "state": "waiting", "position": 1,
        "attention": {"level": "working", "label": "waiting on tasks", "since_ms": T0 - 90_000},
        "doing": null
    }))
}

pub(super) fn task(n: usize, title: &str, position: u64) -> WorkView {
    view(json!({
        "id": format!("exe_t{n}"), "session_id": format!("ses_task{n}abc{n}f"),
        "title": title, "position": position
    }))
}

fn options(ask: bool) -> Value {
    if ask {
        json!([
            {"id": "choice:0", "label": "Red", "style": "plain", "takes_note": false, "effect": "x"},
            {"id": "choice:1", "label": "Blue", "style": "plain", "takes_note": false, "effect": "x"},
            {"id": "choice:other", "label": "Something else", "style": "plain", "takes_note": true, "effect": "x"}
        ])
    } else {
        json!([
            {"id": "approve", "label": "Approve", "style": "primary", "takes_note": false, "effect": "the call runs"},
            {"id": "decline", "label": "Decline", "style": "plain", "takes_note": true, "effect": "the call does not run"}
        ])
    }
}

/// Paint log asks to write a file (or, with `ask`, which hull colour).
pub(super) fn asking(position: u64, ask: bool) -> WorkView {
    let (kind, prompt) = if ask {
        ("ask", "which hull colour?")
    } else {
        ("approval", "write regatta/paint-log.md (37 B)")
    };
    view(json!({
        "id": "exe_paint", "session_id": "ses_paint2a329e", "title": "Paint log",
        "state": "needs_you", "position": position,
        "attention": {"level": "needs_you", "label": "confirm fs.write", "since_ms": T0},
        "question": {
            "id": "act_x2a329e", "kind": kind, "tool": "fs.write", "prompt": prompt,
            "asked_by": {"id": "exe_paint", "kind": "task", "title": "Paint log"},
            "options": options(ask), "choices": if ask { json!(["Red", "Blue"]) } else { json!([]) },
            "floor": false, "may_answer": true, "asked_at_ms": T0,
            "input": {"path": "regatta/paint-log.md", "content": "the hull is red"}
        }
    }))
}

pub(super) fn board(views: &[WorkView]) -> Value {
    json!({"position": 5, "views": views, "total": 1})
}

pub(super) fn script_with(snapshot: Value) -> Script {
    let base = script();
    Arc::new(move |m, p| {
        match m {
            "work.watch" => Ok(snapshot.clone()),
            // The conversation's execution, which Esc and `/stop` stop.
            "session.open" => base(m, p).map(|mut v| {
                v["execution_id"] = json!("exe_conv");
                v
            }),
            _ => base(m, p),
        }
    })
}

pub(super) fn push(r: &Rig, position: u64, views: Vec<WorkView>) {
    r.tell(Event::WorkChanged(WorkChanged {
        position,
        at_ms: T0,
        views,
        gone: vec![],
    }));
}

async fn ready(w: u16, h: u16, snapshot: &[WorkView]) -> Rig {
    let mut r = Rig::with(w, h, script_with(board(snapshot))).await;
    r.ready().await;
    r.asked("work.watch", 1).await;
    r.settle().await;
    r
}

// ------------------------------------------------------------ the watch

#[tokio::test(start_paused = true)]
async fn the_chat_watches_its_own_tree_as_a_screen_a_person_looks_at() {
    let r = ready(80, 24, &[conversation()]).await;
    let w = &r.daemon.asked("work.watch")[0];
    assert_eq!(w["roots"], json!([SID]));
    assert_eq!(w["interactive"], json!(true));
}

#[tokio::test(start_paused = true)]
async fn five_tasks_print_five_titled_started_lines_and_a_footer() {
    let mut r = ready(80, 30, &[conversation()]).await;
    let names = [
        "Paint log",
        "Buoy survey",
        "Tide tables",
        "Rigging check",
        "Weather brief",
    ];
    for (i, n) in names.iter().enumerate() {
        push(&r, 10 + i as u64, vec![task(i, n, 10 + i as u64)]);
    }
    r.shows("◐ tasks · 5 working").await;
    let text = r.text();
    for n in names {
        assert!(
            text.contains(&format!("◐ started: {n} (")),
            "a started line for {n}:\n{text}"
        );
    }
    // The footer: the summary and a row each, the status line counts them.
    assert_eq!(text.matches("model <1m").count(), 5, "{text}");
    assert!(text.contains("◐ 5 tasks"), "{text}");
    // A second push of the same views says and draws nothing new.
    let mark = r.bytes();
    push(&r, 10, vec![task(0, "Paint log", 10)]);
    r.settle().await;
    assert_eq!(text.matches("started: Paint log").count(), 1);
    assert!(!r.written_since(mark).contains("started"), "said twice");
}

#[tokio::test(start_paused = true)]
async fn the_footer_shows_five_tasks_then_how_many_more() {
    let mut r = ready(80, 40, &[conversation()]).await;
    for i in 0..8 {
        push(
            &r,
            10 + i,
            vec![task(i as usize, &format!("Leg {i}"), 10 + i)],
        );
    }
    r.shows("+3 more · ctrl-t").await;
    let rows = r
        .screen()
        .iter()
        .filter(|l| l.contains("model <1m"))
        .count();
    assert_eq!(rows, 5, "{}", r.text());
}

#[tokio::test(start_paused = true)]
async fn a_snapshot_with_running_tasks_prints_no_started_lines() {
    let mut r = ready(80, 24, &[conversation(), task(1, "Buoy survey", 3)]).await;
    r.shows("◐ tasks · 1 working").await;
    assert!(!r.text().contains("started:"), "{}", r.text());
}

// ------------------------------------------------------------ one-key answers

#[tokio::test(start_paused = true)]
async fn a_task_asks_by_name_and_y_answers_it_as_theseus_chat() {
    let mut r = ready(100, 30, &[conversation()]).await;
    push(&r, 10, vec![asking(10, false)]);
    r.shows("[y] approve · [n] decline · [v] view").await;
    let text = r.text();
    assert!(
        text.contains("Paint log asks: write regatta/paint-log.md (37 B)?"),
        "{text}"
    );
    assert!(
        text.contains("● 2a329e  Paint log") || text.contains("2a329e"),
        "{text}"
    );
    r.press(KeyCode::Char('y')).await;
    r.asked("work.answer", 1).await;
    let a = &r.daemon.asked("work.answer")[0];
    assert_eq!(
        (
            a["question_id"].as_str(),
            a["option"].as_str(),
            a["author"].as_str()
        ),
        (Some("act_x2a329e"), Some("approve"), Some("theseus chat"))
    );
    r.shows("Paint log: approved (approve)").await;
}

#[tokio::test(start_paused = true)]
async fn a_digit_answers_an_ask_question_with_its_choice() {
    let mut r = ready(100, 30, &[conversation()]).await;
    push(&r, 10, vec![asking(10, true)]);
    r.shows("[1] red · [2] blue").await;
    r.press(KeyCode::Char('2')).await;
    r.asked("work.answer", 1).await;
    let a = &r.daemon.asked("work.answer")[0];
    assert_eq!(a["option"], json!("choice:1"));
    assert_eq!(a["author"], json!("theseus chat"));
    // And `1` is the first choice (every digit up to six is a row of `ASK_KEYS`).
    let mut r1 = ready(100, 30, &[conversation()]).await;
    push(&r1, 10, vec![asking(10, true)]);
    r1.shows("[1] red").await;
    r1.press(KeyCode::Char('1')).await;
    r1.asked("work.answer", 1).await;
    assert_eq!(
        r1.daemon.asked("work.answer")[0]["option"],
        json!("choice:0")
    );
    // `y` is no answer to a question with choices.
    let mut r2 = ready(100, 30, &[conversation()]).await;
    push(&r2, 10, vec![asking(10, true)]);
    r2.shows("[1] red").await;
    r2.press(KeyCode::Char('y')).await;
    assert!(r2.daemon.asked("work.answer").is_empty());
}

#[tokio::test(start_paused = true)]
async fn n_takes_a_note_and_esc_goes_back_to_the_question() {
    let mut r = ready(100, 30, &[conversation()]).await;
    push(&r, 10, vec![asking(10, false)]);
    r.shows("[n] decline").await;
    r.press(KeyCode::Char('n')).await;
    r.shows("no · say what to do instead").await;
    // Nothing is sent until the note is.
    assert!(r.daemon.asked("work.answer").is_empty());
    r.type_text("use the old log").await;
    r.press(KeyCode::Enter).await;
    r.asked("work.answer", 1).await;
    let a = &r.daemon.asked("work.answer")[0];
    assert_eq!(a["option"], json!("decline"));
    assert_eq!(a["note"], json!("use the old log"));
    // Enter with no note declines without one.
    let mut r = ready(100, 30, &[conversation()]).await;
    push(&r, 10, vec![asking(10, false)]);
    r.shows("[n] decline").await;
    r.press(KeyCode::Char('n')).await;
    r.press(KeyCode::Enter).await;
    r.asked("work.answer", 1).await;
    let a = &r.daemon.asked("work.answer")[0];
    assert_eq!(a["option"], json!("decline"));
    assert!(a.get("note").is_none(), "{a}");
    // Esc is chat-ask's: back to the question, nothing sent.
    let mut r = ready(100, 30, &[conversation()]).await;
    push(&r, 10, vec![asking(10, false)]);
    r.shows("[n] decline").await;
    r.press(KeyCode::Char('n')).await;
    r.press(KeyCode::Esc).await;
    r.shows("[y] approve").await;
    assert!(r.daemon.asked("work.answer").is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_message_that_starts_with_y_never_meets_a_one_key_answer() {
    // With the line holding text, `y` is text.
    let mut r = ready(100, 30, &[conversation()]).await;
    push(&r, 10, vec![asking(10, false)]);
    r.shows("[y] approve").await;
    r.type_text("so ").await;
    r.type_text("yes").await;
    assert!(r.daemon.asked("work.answer").is_empty());
    assert!(r.text().contains("› so yes"), "{}", r.text());
    // With esc, the line is for typing: the first `y` is text too, and the
    // question stays in the dock, one row high.
    let mut r = ready(100, 30, &[conversation()]).await;
    push(&r, 10, vec![asking(10, false)]);
    r.shows("[y] approve").await;
    r.press(KeyCode::Esc).await;
    r.shows("tab: answer it").await;
    r.type_text("yes, but call it log2").await;
    r.press(KeyCode::Enter).await;
    r.asked("turn.submit", 1).await;
    assert_eq!(
        r.daemon.asked("turn.submit")[0]["input"],
        json!("yes, but call it log2")
    );
    assert!(
        r.daemon.asked("work.answer").is_empty(),
        "a message answered"
    );
    // Tab gives the question its keys again.
    r.press(KeyCode::Tab).await;
    r.shows("[y] approve").await;
}

#[tokio::test(start_paused = true)]
async fn inside_a_job_a_key_answer_is_refused_and_sends_nothing() {
    let mut r = ready(100, 30, &[conversation()]).await;
    r.runner.chat.job_session = Some("ses_job0123456789".into());
    push(&r, 10, vec![asking(10, false)]);
    r.shows("[y] approve").await;
    r.press(KeyCode::Char('y')).await;
    r.shows("theseus answer refused").await;
    r.settle().await;
    assert!(r.daemon.asked("work.answer").is_empty());
}

#[tokio::test(start_paused = true)]
async fn tab_moves_to_the_next_question_and_v_shows_the_call() {
    let mut r = ready(100, 36, &[conversation()]).await;
    let second = view(json!({
        "id": "exe_buoy", "session_id": "ses_buoy5a877c", "title": "Buoy survey",
        "state": "needs_you", "position": 11,
        "attention": {"level": "needs_you", "label": "confirm", "since_ms": T0},
        "question": {"id": "act_y5a877c", "kind": "approval", "tool": "proc.run",
            "prompt": "run cargo build", "asked_by": {"id": "exe_buoy", "kind": "task", "title": "Buoy survey"},
            "options": options(false), "floor": false, "may_answer": true, "asked_at_ms": T0 + 1000}
    }));
    push(&r, 10, vec![asking(10, false)]);
    push(&r, 11, vec![second]);
    r.shows("tab next (1 more)").await;
    assert!(r.text().contains("? Paint log asks:"), "{}", r.text());
    r.press(KeyCode::Tab).await;
    r.shows("? Buoy survey asks: run cargo build?").await;
    r.press(KeyCode::Char('y')).await;
    r.asked("work.answer", 1).await;
    assert_eq!(
        r.daemon.asked("work.answer")[0]["question_id"],
        json!("act_y5a877c")
    );
    // The call in full.
    r.press(KeyCode::Tab).await;
    r.press(KeyCode::Char('v')).await;
    r.shows("\"content\": \"the hull is red\"").await;
}

// ------------------------------------------------------------ commands

#[tokio::test(start_paused = true)]
async fn tasks_and_ctrl_t_draw_the_tree_in_place() {
    let mut r = ready(100, 30, &[conversation(), task(1, "Buoy survey", 3)]).await;
    r.type_text("/tasks").await;
    r.press(KeyCode::Enter).await;
    r.shows("1 working").await;
    assert!(r.text().contains("Buoy survey"), "{}", r.text());
    let rows = r
        .screen()
        .iter()
        .filter(|l| l.contains("Regatta prep"))
        .count();
    assert_eq!(rows, 1);
    // Ctrl-T the same, again below the first.
    r.ctrl('t').await;
    let n = r.text().matches("1 working").count();
    assert!(n >= 2, "{}", r.text());
}

#[tokio::test(start_paused = true)]
async fn a_footer_row_says_what_its_task_has_spent() {
    let mut spending = task(1, "Buoy survey", 3);
    spending.cost = Some(theseus_protocol::work::Cost {
        spent_usd: 0.31,
        limit_usd: 5.0,
        turn_usd: None,
    });
    let mut r = ready(
        100,
        30,
        &[conversation(), spending, task(2, "Tide tables", 4)],
    )
    .await;
    r.shows("◐ tasks · 2 working").await;
    let screen = r.screen();
    let spent = screen.iter().find(|l| l.contains("Buoy survey")).unwrap();
    assert!(spent.contains("$0.31 of $5"), "{spent}");
    // A task with no cost on its view has no figure.
    let idle = screen.iter().find(|l| l.contains("Tide tables")).unwrap();
    assert!(!idle.contains('$'), "{idle}");
    r.type_text("/tasks").await;
    r.press(KeyCode::Enter).await;
    r.shows("2 working").await;
    // The tree has it now too (theseus-ypnxt.2): the footer's row and the tree's.
    assert_eq!(r.text().matches("$0.31 of $5").count(), 2, "{}", r.text());
}

#[tokio::test(start_paused = true)]
async fn tasks_lists_a_routine_a_watch_and_a_project_beside_the_tasks() {
    let routine = view(json!({
        "id": "exe_rout", "kind": "routine", "session_id": "ses_rout9d0939", "parent": null,
        "title": "Morning tide check", "state": "waiting", "paused": true,
        "attention": {"level": "idle", "label": "paused", "since_ms": T0}
    }));
    let mut r = ready(
        100,
        30,
        &[conversation(), task(1, "Buoy survey", 3), routine],
    )
    .await;
    r.type_text("/tasks").await;
    r.press(KeyCode::Enter).await;
    r.shows("routine · paused").await;
    assert!(
        r.text()
            .lines()
            .any(|l| l.contains("Morning tide check") && l.trim_end().ends_with("  9d0939")),
        "{}",
        r.text()
    );
    // And it is no task: the footer counts the one task that works.
    assert!(r.text().contains("◐ tasks · 1 working"), "{}", r.text());
}

#[tokio::test(start_paused = true)]
async fn cancel_and_stop_are_one_call_each() {
    let mut r = ready(100, 30, &[conversation(), task(1, "Buoy survey", 3)]).await;
    r.type_text("/cancel abc1f").await;
    r.press(KeyCode::Enter).await;
    r.asked("task.cancel", 1).await;
    assert_eq!(r.daemon.asked("task.cancel")[0]["task"], json!("abc1f"));
    r.type_text("/cancel ab").await;
    r.press(KeyCode::Enter).await;
    r.shows("at least four characters").await;
    r.type_text("/stop --tasks").await;
    r.press(KeyCode::Enter).await;
    r.asked("execution.stop", 1).await;
    let s = &r.daemon.asked("execution.stop")[0];
    // One command: Esc's stop (jobs that went to the background run on), and
    // with `--tasks` the conversation's tasks as well.
    assert_eq!(
        (
            s["execution_id"].as_str(),
            s["tasks"].as_bool(),
            s["keep_jobs"].as_bool()
        ),
        (Some("exe_conv"), Some(true), Some(true))
    );
}

// ------------------------------------------------------------ notices

#[tokio::test(start_paused = true)]
async fn only_an_interrupt_rings_the_bell() {
    let mut r = ready(100, 30, &[conversation()]).await;
    let notice = |urgency: &str, why: &str, position: u64| {
        json!({
            "urgency": urgency, "why": why,
            "work": {"id": "exe_paint", "kind": "task", "session_id": "ses_paint2a329e", "title": "Paint log"},
            "root": {"id": "exe_conv", "kind": "conversation", "session_id": SID, "title": ""},
            "line": "x", "position": position, "at_ms": T0
        })
    };
    let mark = r.bytes();
    r.daemon
        .notify("work.notice", notice("inform", "reported", 20));
    r.settle().await;
    assert!(!r.written_since(mark).contains('\x07'), "an inform rang");
    r.daemon
        .notify("work.notice", notice("interrupt", "asked", 21));
    r.settle().await;
    assert_eq!(r.written_since(mark).matches('\x07').count(), 1);
    // The conversation's own, on screen, rings nothing.
    let mut own = notice("interrupt", "asked", 22);
    own["work"] = json!({"id": "exe_conv", "kind": "conversation", "session_id": SID, "title": ""});
    let mark = r.bytes();
    r.daemon.notify("work.notice", own);
    r.settle().await;
    assert!(!r.written_since(mark).contains('\x07'));
}

// ------------------------------------------------------------ quiet by construction

#[tokio::test(start_paused = true)]
async fn the_footer_repaints_on_the_minute_and_on_no_timer() {
    let mut r = ready(100, 30, &[conversation()]).await;
    // Started 20 s before T0: its clock turns over 40 s from now.
    push(&r, 10, vec![task(1, "Buoy survey", 10)]);
    r.shows("◐ tasks · 1 working").await;
    r.settle().await;
    let frames = r.runner.frames;
    r.advance(30_000).await;
    assert_eq!(r.runner.frames, frames, "the footer repainted on a timer");
    r.advance(15_000).await;
    assert_eq!(r.runner.frames, frames + 1, "one repaint on the minute");
    assert!(r.text().contains("1m"), "{}", r.text());
    // And it goes quiet again until the next.
    let frames = r.runner.frames;
    r.advance(30_000).await;
    assert_eq!(r.runner.frames, frames);
}

#[tokio::test(start_paused = true)]
async fn nothing_waits_on_the_clock_when_no_task_works() {
    let mut r = ready(100, 30, &[conversation()]).await;
    let done = view(json!({
        "id": "exe_t1", "session_id": "ses_task1abc1f", "title": "Buoy survey", "position": 10,
        "state": "done", "attention": {"level": "idle", "label": "complete", "since_ms": T0},
        "report": {"outcome": "done", "first_line": "Charted."}
    }));
    push(&r, 10, vec![done]);
    r.shows("✓ Buoy survey reported: Charted.").await;
    r.settle().await;
    assert_eq!(
        r.runner.chat.deadline(),
        None,
        "a deadline with nothing running"
    );
    assert!(!r.text().contains("◐ tasks"), "{}", r.text());
}

// ------------------------------------------------- one question model

fn own_question() -> theseus_protocol::ConfirmRequest {
    theseus_protocol::ConfirmRequest {
        correlation_id: "act_own1".into(),
        session_id: SID.into(),
        tool: "proc.run".into(),
        input: json!({"argv": ["make", "tides"]}),
        reason: "build the tide tables".into(),
        by: "the model".into(),
        requested_at_ms: T0,
        expires_at_ms: T0 + 300_000,
        ..Default::default()
    }
}

fn resolved(id: &str) -> Event {
    Event::ConfirmResolved(theseus_protocol::ConfirmResolved {
        correlation_id: id.into(),
        session_id: SID.into(),
        option: Some("approve".into()),
        ..Default::default()
    })
}

/// The conversation's own question and a task's are one question in the
/// dock, not two: the own one first, answered by `action.confirm`; the
/// task's behind it, drawn and answered when its turn comes, by
/// `work.answer`. The keys are `keys::ASK_KEYS`, once.
#[tokio::test(start_paused = true)]
async fn the_conversations_question_and_a_tasks_share_one_dock() {
    let mut r = ready(100, 36, &[conversation()]).await;
    push(&r, 10, vec![asking(10, false)]);
    r.shows("Paint log asks").await;
    r.tell(Event::ConfirmRequested(own_question()));
    r.shows("Theseus asks").await;
    let text = r.text();
    // One question has the keys: the own one, with the other behind it.
    assert_eq!(
        r.screen()
            .iter()
            .filter(|l| l.starts_with("? ") && !l.starts_with("? help"))
            .count(),
        1,
        "{text}"
    );
    assert!(text.contains("tab next (1 more)"), "{text}");
    r.press(KeyCode::Char('y')).await;
    r.asked("action.confirm", 1).await;
    assert_eq!(
        r.daemon.asked("action.confirm")[0]["correlation_id"],
        json!("act_own1")
    );
    assert!(r.daemon.asked("work.answer").is_empty());
    // A second key while the answer is in flight is no second answer.
    r.press(KeyCode::Char('y')).await;
    r.settle().await;
    assert_eq!(r.daemon.asked("action.confirm").len(), 1);
    assert!(r.daemon.asked("work.answer").is_empty());
    // The own question resolved: the task's has the keys.
    r.tell(resolved("act_own1"));
    r.shows("? Paint log asks").await;
    r.press(KeyCode::Char('y')).await;
    r.asked("work.answer", 1).await;
    assert_eq!(
        r.daemon.asked("work.answer")[0]["question_id"],
        json!("act_x2a329e")
    );
    assert_eq!(r.daemon.asked("action.confirm").len(), 1);
}

/// A digit is an `ask` question's choice; on any other question it is text,
/// so a message that starts with a number is a message.
#[tokio::test(start_paused = true)]
async fn a_digit_is_text_on_a_question_without_choices() {
    let mut r = ready(100, 30, &[conversation()]).await;
    r.tell(Event::ConfirmRequested(own_question()));
    r.shows("y yes").await;
    r.press(KeyCode::Char('2')).await;
    r.settle().await;
    assert!(r.daemon.asked("action.confirm").is_empty());
    assert!(r.text().contains("› 2"), "{}", r.text());
    // The same for a task's approval.
    let mut r = ready(100, 30, &[conversation()]).await;
    push(&r, 10, vec![asking(10, false)]);
    r.shows("[y] approve").await;
    r.press(KeyCode::Char('1')).await;
    r.settle().await;
    assert!(r.daemon.asked("work.answer").is_empty());
    assert!(r.text().contains("› 1"), "{}", r.text());
}

/// Tab goes round the questions that wait, a task's after the
/// conversation's own, and back to the first.
#[tokio::test(start_paused = true)]
async fn tab_goes_round_the_questions() {
    let mut r = ready(100, 36, &[conversation()]).await;
    push(&r, 10, vec![asking(10, false)]);
    r.tell(Event::ConfirmRequested(own_question()));
    r.shows("tab next (1 more)").await;
    r.press(KeyCode::Tab).await;
    r.shows("? Paint log asks").await;
    r.press(KeyCode::Tab).await;
    r.shows("Theseus asks").await;
}

/// A question whose words wrap in the transcript is told once, by its
/// event's line; the snapshot's announcement skips what an event said (the
/// live check found it twice when the prompt was long).
#[tokio::test(start_paused = true)]
async fn a_long_question_is_told_once() {
    let mut r = ready(60, 40, &[conversation()]).await;
    let mut v = asking(10, false);
    v.question.as_mut().unwrap().prompt =
        "write regatta/paint-log.md under the committee boat's long project directory".into();
    push(&r, 10, vec![v]);
    r.shows("[y] approve").await;
    let told = r
        .screen()
        .iter()
        .filter(|l| l.starts_with("● Paint log asks"))
        .count();
    assert_eq!(told, 1, "{}", r.text());
}

/// A job's last line is sampled between frames: the view keeps its position and takes a later
/// time. The footer follows it (theseus-hwv3t).
#[tokio::test(start_paused = true)]
async fn the_footer_follows_a_running_jobs_last_line() {
    let job = |line: &str, at_ms: u64| {
        view(json!({
            "id": "act_job01", "kind": "job", "parent": "exe_t1", "title": "census", "position": 7,
            "at_ms": at_ms, "started_at_ms": T0 - 20_000,
            "doing": {"what": "job", "label": "running", "since_ms": T0 - 20_000, "turn": 1,
                      "loop_index": 0, "last_line": line}
        }))
    };
    let mut r = ready(
        100,
        30,
        &[
            conversation(),
            task(1, "Census run", 3),
            job("census step 2/9", T0),
        ],
    )
    .await;
    r.shows("census step 2/9").await;
    push(&r, 7, vec![job("census step 7/9", T0 + 1_000)]);
    r.shows("census step 7/9").await;
}

/// The chat's list (ctrl+t) shows a panel as one group: its heading, then a row a role; an ended one is its heading until
/// enter opens it; a search for one role keeps the panel whole; and a role that waits is in sight even folded (issue 156).
#[tokio::test(start_paused = true)]
async fn ctrl_t_groups_a_panel_folds_an_ended_one_and_a_search_keeps_it_whole() {
    let role = |n: u64, name: &str, order: u32, round: u32, state: &str, ended: bool| {
        let mut p = json!({"id": "pnl_1", "title": "Cache design", "role": name, "order": order, "round": round,
            "at_round": 2, "rounds": 2});
        if ended {
            p["ended"] = json!("every check passed in round 2");
        }
        let level = match state {
            "done" => "idle",
            "failed" => "needs_you",
            _ => "working",
        };
        view(
            json!({"id": format!("exe_r{n}"), "session_id": format!("ses_role0{n}"), "title": "x", "state": state,
            "position": n, "started_at_ms": T0 + n, "panel": p,
            "attention": {"level": level, "label": state, "since_ms": T0}}),
        )
    };
    let panel = |writer_one: &str, ended: bool| {
        let two = if ended { "done" } else { "running" };
        vec![
            conversation(),
            role(1, "architect", 0, 1, "done", ended),
            role(2, "writer", 1, 1, writer_one, ended),
            role(3, "writer", 1, 2, two, ended),
        ]
    };
    let list = |r: &Rig| {
        let all = r.text();
        let from = all.find("tasks · ").unwrap_or(0);
        all[from..].to_string()
    };
    let mut r = ready(110, 30, &panel("done", false)).await;
    r.ctrl('t').await;
    r.shows("⧉ Cache design · round 2 of 2 · Writer · round 2 works")
        .await;
    assert!(list(&r).contains("Architect"), "{}", r.text());
    assert_eq!(
        list(&r).matches("Writer · round 2 · running").count(),
        1,
        "{}",
        r.text()
    );
    r.type_text("/writer").await;
    r.settle().await;
    assert!(
        list(&r).contains("Architect"),
        "one role's match keeps the panel whole: {}",
        r.text()
    );

    let mut r = ready(110, 30, &panel("done", true)).await;
    r.ctrl('t').await;
    r.shows("⧉ Cache design · ended: every check passed in round 2")
        .await;
    assert!(!list(&r).contains("Architect"), "folded: {}", r.text());
    r.press(KeyCode::Enter).await;
    r.shows("Architect").await;

    let mut r = ready(110, 30, &panel("failed", true)).await;
    r.ctrl('t').await;
    r.shows("Writer needs you").await;
    assert!(
        list(&r).contains("Writer · failed"),
        "the failed round is in sight: {}",
        r.text()
    );
}

/// A panel older than what the board holds is still one group, from `task.list`; one the board holds a part of is not split;
/// and an earlier round is behind its role's row, which enter or a search shows (issue 156, review r2).
#[tokio::test(start_paused = true)]
async fn a_panel_from_the_history_is_one_group_and_its_earlier_rounds_can_be_seen() {
    let part = |name: &str, order: u32, round: u32| {
        json!({"id": "pnl_1", "title": "Cache design", "role": name, "order": order, "round": round, "at_round": 2,
            "rounds": 2, "ended": "every check passed in round 2"})
    };
    let past = |n: u32, name: &str, order: u32, round: u32, said: &str| {
        json!({"task_id": format!("ses_role0{n}"), "short": format!("role0{n}"), "execution_id": format!("exe_r{n}"),
            "parent_session_id": SID, "parent_execution_id": "exe_conv", "title": "x", "state": "complete",
            "spent_usd": 0.1, "limit_usd": 1.0, "cost_usd": 0.1, "turns": 1, "created_at_ms": T0 + u64::from(n),
            "updated_at_ms": T0 + 9, "panel": part(name, order, round), "card": {"outcome": said, "changed": "changed nothing"}})
    };
    let list = json!({"records": [], "tasks": [
        past(1, "architect", 0, 1, "Three ways."), past(2, "writer", 1, 1, "A harbour draft."), past(3, "writer", 1, 2, "The final.")]});
    // The board holds the newest writer alone.
    let held = view(
        json!({"id": "exe_r3", "session_id": "ses_role03", "title": "x", "state": "done", "position": 3,
        "started_at_ms": T0 + 3, "panel": part("writer", 1, 2),
        "attention": {"level": "idle", "label": "complete", "since_ms": T0}}),
    );
    let base = script_with(board(&[conversation(), held]));
    let mut r = Rig::with(
        110,
        30,
        Arc::new(move |m, p| match m {
            "task.list" => Ok(list.clone()),
            _ => base(m, p),
        }),
    )
    .await;
    r.ready().await;
    r.asked("work.watch", 1).await;
    r.ctrl('t').await;
    r.shows("⧉ Cache design · ended: every check passed in round 2 · $0.20")
        .await;
    assert_eq!(
        r.text().matches("⧉").count(),
        1,
        "one group, not split: {}",
        r.text()
    );
    r.press(KeyCode::Enter).await;
    r.shows("▸ 1 earlier round").await;
    assert!(
        r.text().contains("Architect") && !r.text().contains("A harbour draft."),
        "{}",
        r.text()
    );
    r.type_text("/harbour").await;
    r.shows("A harbour draft.").await;
}

/// A task that ended blocked or out of its budget is a failure as much as one that failed: `d` puts it out in the list and
/// in its view, and `theseus tasks` names the command. One that asks for more budget is a question, never dismissed.
#[tokio::test(start_paused = true)]
async fn a_task_that_ended_blocked_or_out_of_budget_is_dismissed_too() {
    for outcome in ["blocked", "budget_exhausted"] {
        let gulls = view(
            json!({"id": "exe_gulls", "session_id": "ses_gulls01", "title": "Count the gulls", "state": "needs_you",
            "position": 3, "ended_at_ms": T0, "report": {"outcome": outcome, "reason": "its limit was met"},
            "attention": {"level": "needs_you", "label": outcome, "since_ms": T0}}),
        );
        assert!(theseus_protocol::is_failure(&gulls));
        let mut r = ready(110, 30, &[conversation(), gulls.clone()]).await;
        r.ctrl('t').await;
        r.shows("Count the gulls").await;
        r.press(KeyCode::Char('d')).await;
        r.asked("execution.dismiss", 1).await;
        let mut r = ready(110, 30, &[conversation(), gulls]).await;
        r.ctrl('t').await;
        r.press(KeyCode::Enter).await;
        r.shows("d dismiss · f try again").await;
        r.press(KeyCode::Char('f')).await;
        r.asked("task.retry", 1).await;
        r.press(KeyCode::Char('d')).await;
        r.asked("execution.dismiss", 1).await;
    }
    // Dismissed, it is told so and counted nowhere; a paused one is told as paused.
    let row = |id: &str, state: &str, over: Value| {
        let mut v = json!({"id": id, "session_id": format!("ses_{id}"), "title": id, "state": state, "position": 3,
            "attention": {"level": "idle", "label": state, "since_ms": T0}});
        for (k, x) in over.as_object().unwrap() {
            v[k] = x.clone();
        }
        view(v)
    };
    let gulls = row(
        "gulls1",
        "failed",
        json!({"dismissed": true, "ended_at_ms": T0}),
    );
    let mouth = row("mouth1", "waiting", json!({"paused": true}));
    let mut r = ready(110, 30, &[conversation(), gulls, mouth]).await;
    r.ctrl('t').await;
    r.shows("gulls1 · failed, dismissed").await;
    r.shows("mouth1 · paused").await;
    assert!(!r.text().contains("1 failed"), "{}", r.text());
    let mut r = ready(110, 30, &[conversation(), asking(2, false)]).await;
    r.ctrl('t').await;
    r.press(KeyCode::Char('d')).await;
    r.shows("only a failure that asks for you is dismissed")
        .await;
    r.press(KeyCode::Enter).await;
    r.press(KeyCode::Char('f')).await;
    r.shows("the task has not ended").await;
}
