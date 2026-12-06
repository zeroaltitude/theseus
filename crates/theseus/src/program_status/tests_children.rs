//! A record for each running job and task (issue 78, line 2): a conversation's
//! work views in, the exact bytes of each report out. A report that changes
//! nothing is not in the output, so each step shows only what a terminal would be
//! told.

use serde_json::{json, Value};
use theseus_protocol::work::WorkView;

use super::*;

/// The base64 of each text below, computed by `base64 -w0`.
const PAINT_LOG: &str = "UGFpbnQgbG9n";
const CARGO_TEST: &str = "Y2FyZ28gdGVzdCAtcCBjb3Jl";
const WRITE_LINE: &str = "d3JpdGUgcmVnYXR0YS9wYWludC1sb2cubWQgKDM3IEIp";
const PAINT_WRITES: &str = "UGFpbnQgbG9nOiB3cml0ZSByZWdhdHRhL3BhaW50LWxvZy5tZCAoMzcgQik=";
const HULL_COLOUR: &str = "d2hpY2ggaHVsbCBjb2xvdXI/";
const PAINT_HULL: &str = "UGFpbnQgbG9nOiB3aGljaCBodWxsIGNvbG91cj8=";

/// A task's or a job's id as the daemon makes it: a prefix and a UUID's 32 digits.
const TASK: &str = "exe_0192a8b3c4d57e6f8091a2b3c4d5e6f7";
const JOB: &str = "act_0192a8b3c4d57e6f8091a2b3c4d5e6f8";

fn view(v: Value) -> WorkView {
    let mut base = json!({
        "id": TASK, "kind": "task", "position": 9, "at_ms": 9, "root": "exe_conv",
        "parent": "exe_conv", "title": "Paint log", "state": "running",
        "attention": {"level": "working", "label": "turn 1", "since_ms": 5},
        "started_at_ms": 1, "state_since_ms": 5
    });
    for (k, x) in v.as_object().unwrap() {
        base[k] = x.clone();
    }
    serde_json::from_value(base).unwrap()
}

fn job(state: &str) -> WorkView {
    view(json!({"id": JOB, "kind": "job", "title": "cargo test -p core", "state": state}))
}

fn asking(kind: &str, prompt: &str, since: u64) -> WorkView {
    view(json!({
        "state": "needs_you",
        "attention": {"level": "needs_you", "label": "asks", "since_ms": since},
        "question": {"id": "act_q1", "kind": kind, "prompt": prompt,
            "asked_by": {"id": TASK, "kind": "task", "title": "Paint log"},
            "options": [], "floor": false, "may_answer": true}
    }))
}

/// What a sync of `views` made of the records, as the terminal's bytes.
fn sync(s: &mut Status, views: &[WorkView]) -> String {
    let live: Vec<Child> = views.iter().filter_map(Child::of).collect();
    String::from_utf8(Sink::new(true, false).bytes(&s.children(&live))).unwrap()
}

fn bytes(keys: &str) -> String {
    format!("\x1b]7501;{keys}\x07")
}

fn status() -> Status {
    let mut s = Status::new(None);
    s.idle();
    s
}

/// A running task is a record with its title; its plan's progress is a
/// percentage; and it is cleared, once, when the task ends.
#[test]
fn a_running_task_is_a_record_with_its_title_and_progress_and_is_cleared_at_its_end() {
    let mut s = status();
    let id = "tasks/0192a8b3c4d57e6f8091a2b3c4d5e6f7";
    assert_eq!(
        sync(&mut s, &[view(json!({}))]),
        bytes(&format!(
            "state=working:id={id}:app=theseus:title={PAINT_LOG}"
        ))
    );
    // The plan's second step of five: 40 per cent.
    let moved = view(json!({"progress": {"steps_done": 2, "steps_total": 5, "at_ms": 6}}));
    assert_eq!(
        sync(&mut s, std::slice::from_ref(&moved)),
        bytes(&format!(
            "state=working:id={id}:progress=40:app=theseus:title={PAINT_LOG}"
        ))
    );
    assert_eq!(sync(&mut s, &[moved]), "", "the same views say nothing");
    let ended = view(json!({"state": "done",
        "attention": {"level": "idle", "label": "complete", "since_ms": 6}}));
    assert_eq!(
        sync(&mut s, std::slice::from_ref(&ended)),
        bytes(&format!("state=clear:id={id}:app=theseus"))
    );
    assert_eq!(sync(&mut s, &[ended]), "", "cleared once");
}

/// A running job is a record with its command for a title and no progress; a
/// plan with no steps has none either.
#[test]
fn a_running_job_is_a_record_with_its_command() {
    let mut s = status();
    assert_eq!(
        sync(&mut s, &[job("running")]),
        bytes(&format!(
            "state=working:id=jobs/0192a8b3c4d57e6f8091a2b3c4d5e6f8:app=theseus:title={CARGO_TEST}"
        ))
    );
    assert_eq!(
        sync(&mut s, &[job("done")]),
        bytes("state=clear:id=jobs/0192a8b3c4d57e6f8091a2b3c4d5e6f8:app=theseus")
    );
    let no_steps = view(json!({"progress": {"steps_done": 0, "steps_total": 0, "at_ms": 6}}));
    assert!(!sync(&mut s, &[no_steps]).contains("progress="));
}

/// Only running work is a record: queued and waiting work counts, and a task
/// that ended, was cancelled, failed or is paused, a conversation, a wake and a
/// question are none.
#[test]
fn only_running_work_is_a_record() {
    let records = |v: WorkView| sync(&mut status(), &[v]).matches("\x1b]7501").count();
    for running in ["queued", "running", "waiting"] {
        assert_eq!(records(view(json!({"state": running}))), 1, "{running}");
    }
    for ended in ["done", "failed", "cancelled", "expired"] {
        assert_eq!(records(view(json!({"state": ended}))), 0, "{ended}");
    }
    assert_eq!(records(view(json!({"paused": true}))), 0, "paused");
    for kind in ["conversation", "wake", "question", "step", "routine"] {
        assert_eq!(records(view(json!({"kind": kind}))), 0, "{kind}");
    }
}

/// A task that asks is `blocked` on its record, and the conversation is
/// `blocked` with it while it waits: the root says who asks and what, and the
/// task's record the question. Answered, both go back to working.
#[test]
fn a_task_that_asks_blocks_its_record_and_the_conversation() {
    let mut s = status();
    let asks = asking("approval", "write regatta/paint-log.md (37 B)", 100);
    assert_eq!(
        sync(&mut s, std::slice::from_ref(&asks)),
        bytes(&format!(
            "state=blocked:kind=permission:app=theseus:msg={PAINT_WRITES}"
        )) + &bytes(&format!(
            "state=blocked:id=tasks/0192a8b3c4d57e6f8091a2b3c4d5e6f7:kind=permission:app=theseus:title={PAINT_LOG}:msg={WRITE_LINE}"
        ))
    );
    assert_eq!(sync(&mut s, &[asks]), "");
    // Answered: the task works again, and the conversation is idle as it was.
    assert_eq!(
        sync(&mut s, &[view(json!({}))]),
        bytes("state=idle:app=theseus")
            + &bytes(&format!(
                "state=working:id=tasks/0192a8b3c4d57e6f8091a2b3c4d5e6f7:app=theseus:title={PAINT_LOG}"
            ))
    );
    // The model's own question to the owner is a question.
    let choice = asking("ask", "which hull colour?", 100);
    let said = sync(&mut s, &[choice]);
    assert!(
        said.starts_with(&bytes(&format!(
            "state=blocked:kind=question:app=theseus:msg={PAINT_HULL}"
        ))),
        "{said:?}"
    );
    assert!(said.contains(&format!(
        ":kind=question:app=theseus:title={PAINT_LOG}:msg={HULL_COLOUR}"
    )));
}

/// The conversation's own card comes before a task's, and of two tasks that ask
/// the one asked first shows.
#[test]
fn the_conversations_card_comes_first_then_the_oldest_task_question() {
    let mut s = status();
    let early = view(
        json!({"id": "exe_early", "title": "Early", "state": "needs_you",
        "attention": {"level": "needs_you", "label": "asks", "since_ms": 10},
        "question": {"id": "act_e", "kind": "approval", "prompt": "first",
            "asked_by": {"id": "exe_early", "kind": "task", "title": "Early"},
            "options": [], "floor": false, "may_answer": true}}),
    );
    let late = view(
        json!({"id": "exe_late", "title": "Late", "state": "needs_you",
        "attention": {"level": "needs_you", "label": "asks", "since_ms": 20},
        "question": {"id": "act_l", "kind": "approval", "prompt": "second",
            "asked_by": {"id": "exe_late", "kind": "task", "title": "Late"},
            "options": [], "floor": false, "may_answer": true}}),
    );
    // Listed late first: the older question is still the root's message.
    let said = sync(&mut s, &[late, early]);
    // "Early: first" in base64.
    assert!(said.starts_with(&bytes(
        "state=blocked:kind=permission:app=theseus:msg=RWFybHk6IGZpcnN0"
    )));
    // Now the conversation asks too: its card wins.
    let card = theseus_protocol::ConfirmRequest {
        correlation_id: "act_1".into(),
        tool: "proc.run".into(),
        reason: "run cargo test".into(),
        ..Default::default()
    };
    let own = s.event(&theseus_protocol::Event::ConfirmRequested(card));
    assert_eq!(
        String::from_utf8(Sink::new(true, false).bytes(&own)).unwrap(),
        bytes("state=blocked:kind=permission:app=theseus:msg=cnVuIGNhcmdvIHRlc3Q=")
    );
}

/// A task that is not under the conversation any more (not in the set) is
/// cleared, and the others stay: every sync is the whole set.
#[test]
fn every_sync_is_the_whole_set() {
    let mut s = status();
    let t = |n: &str| view(json!({"id": format!("exe_{n}"), "title": n}));
    let first = sync(&mut s, &[t("a"), t("b"), t("c")]);
    assert_eq!(
        first.matches("state=working:id=tasks/").count(),
        3,
        "{first:?}"
    );
    let second = sync(&mut s, &[t("a"), t("c")]);
    assert_eq!(second, bytes("state=clear:id=tasks/b:app=theseus"));
    assert_eq!(sync(&mut s, &[]).matches("state=clear").count(), 2);
    assert_eq!(sync(&mut s, &[]), "");
}

/// The children come after a root that exists: with no root sent yet, the sync
/// says it first.
#[test]
fn the_root_is_said_before_its_children() {
    let mut s = Status::new(None);
    let said = sync(&mut s, &[view(json!({}))]);
    assert!(
        said.starts_with(&bytes("state=idle:app=theseus")),
        "{said:?}"
    );
    assert_eq!(said.matches("\x1b]7501").count(), 2);
}

/// Past the terminal's 256 records nothing more is sent: 300 tasks are the root
/// and 255 records, and one that ends frees its place for the next.
#[test]
fn no_more_than_256_records_are_ever_sent() {
    let mut s = status();
    let tasks: Vec<WorkView> = (0..300)
        .map(|n| view(json!({"id": format!("exe_{n:032x}"), "title": format!("t{n}")})))
        .collect();
    let said = sync(&mut s, &tasks);
    assert_eq!(said.matches("state=working:id=tasks/").count(), 255);
    assert_eq!(sync(&mut s, &tasks), "", "the rest wait, and say nothing");
    // The first ends: its clear is sent, and the next waiting task takes its place.
    let said = sync(&mut s, &tasks[1..]);
    assert_eq!(said.matches("state=clear:").count(), 1, "{said:?}");
    assert_eq!(
        said.matches("state=working:id=tasks/").count(),
        1,
        "{said:?}"
    );
}
