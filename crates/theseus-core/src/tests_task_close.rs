//! A task's own close (theseus-ay0yx): the task's record is the task's own, so
//! its `task.close` in its own session runs without the owner's yes; and the task's brief tells it the task
//! graph is the system's business, so its report leads with the result.
//!
//! And a close from another session: it ends the task's run, whatever kind of task it is, and what the run
//! was asking the owner is settled with it, off the lists the chat and the cockpit read.

use std::sync::{Arc, Mutex};

use serde_json::json;
use theseus_kernel::{ActionState, ExecState, BUDGET_TOOL};

use crate::node::{Body, ResultStatus};
use crate::provider::{ProviderRequest, Scripted};
use crate::session::SessionRecord;
use crate::task_graph::{TaskRecord, TaskState};
use crate::test_support::{rows_100k as rows, turn, until_within};
use crate::tests_promise_guard::{answered, first_user, last_user, rig_parts, Rig};
use crate::tests_task_report::{closing, run};
use crate::tests_tasks::exec;

#[tokio::test]
async fn a_tasks_own_close_runs_without_asking() {
    let id: Arc<Mutex<String>> = Arc::default();
    let evidence = json!([{"identity": "boats.txt", "note": "counted 14"}]);
    let mut r = closing(id.clone(), evidence, Some("Counted 14 boats."));
    // `run` waits for the task to end and reads its record closed: a close
    // that waited for the owner would never let it end.
    let (started, report) = run(&mut r, &id, "Close first, then count the boats").await;
    let eid = started.session_id.replacen("ses_", "exe_", 1);
    assert_eq!(exec(&r.core, &eid).state, ExecState::Complete);
    assert_eq!(report.as_deref(), Some("Counted 14 boats."));
    let pending = r.core.tasks(None, None).unwrap();
    assert!(
        pending.iter().all(|t| t.pending_confirms == 0),
        "{pending:?}"
    );
}

#[test]
fn the_brief_says_the_task_graph_is_the_systems_business() {
    for text in [
        crate::task::brief_text_for_tests("ses_aaaaaaaa", "ses_bbbbbbbb", "Count the boats"),
        crate::rpc::task_start::brief_text_for_tests(
            "ses_aaaaaaaa",
            "ses_bbbbbbbb",
            "Count the boats",
        ),
    ] {
        assert!(
            text.contains("task graph is the system's business"),
            "{text}"
        );
        assert!(text.contains("open your report with the result"), "{text}");
    }
}

/// The conversation in `open|<title>|<brief>` starts a task, and in `close|<id>|<version>` closes one. A task whose brief
/// says SPENDS passes its budget with a call still to make, so it asks; one that says TOMORROW sleeps a day before
/// it starts; any other reports at once.
fn closes(req: &ProviderRequest, mode: &str) -> Scripted {
    let first = first_user(req);
    if first.contains("TASKBRIEF") {
        if !first.contains("SPENDS") || answered(req).is_some() {
            return Scripted::text("Counted 14 boats.");
        }
        let usage = theseus_protocol::Usage {
            input_tokens: 1_000,
            output_tokens: 450_000,
            ..Default::default()
        };
        let write = json!({"path": "boats.txt", "content": "14"});
        return Scripted::Billed {
            usage,
            then: Box::new(Scripted::tools(
                "Counting them.",
                &[("w_boats", "fs_write", write)],
            )),
        };
    }
    // A cancelled call's answer stands in one message with what was said next.
    if answered(req).is_some() && !last_user(req).contains("close that one") {
        return Scripted::text("Done.");
    }
    match mode.split('|').collect::<Vec<_>>().as_slice() {
        ["open", title, brief] => {
            let mut input = json!({"brief": brief, "title": title, "budget_usd": 2.0, "fidelity_ack": true,
                "arrangement": {"pieces": [{"quote": format!("count the boats of the harbour: {title}"), "role": "objective"}]}});
            if brief.contains("TOMORROW") {
                input["start_after"] = json!("1d");
            }
            let id = format!("t_{title}");
            Scripted::tools("Starting it.", &[(&id, "task_create", input)])
        }
        ["close", id, version] => Scripted::tools(
            "Closing it.",
            &[(
                "t_close",
                "task_close",
                json!({"id": id, "version": version.parse::<u64>().unwrap(), "outcome": "done",
                       "evidence": [{"identity": "boats.txt"}]}),
            )],
        ),
        _ => Scripted::text("Noted."),
    }
}

/// A driven core whose spend limits ask, and the owner's conversation, with one task opened for each
/// `(title, brief)`.
async fn with_tasks(tasks: &[(&str, &str)]) -> (Rig, String) {
    let r = rig_parts(
        closes,
        true,
        |c| c.kernel.spend_limit_mode = crate::config::SpendLimitMode::Ask,
        |_| {},
    );
    r.core.push.ensure(&r.core).await.unwrap();
    let sid = r.owners();
    for (title, brief) in tasks {
        let mode = format!("open|{title}|TASKBRIEF {brief}");
        let said = format!("count the boats of the harbour: {title}");
        r.turn(&sid, &mode, &said).await;
    }
    (r, sid)
}

fn titled(r: &Rig, title: &str) -> TaskRecord {
    let all = crate::task_graph::all(&r.core.store).unwrap();
    all.into_iter()
        .find(|t| t.title == title)
        .expect("the task's record")
}

fn run_of(r: &Rig, t: &TaskRecord) -> theseus_kernel::Execution {
    exec(&r.core, &crate::task_graph::execution_of(t).unwrap())
}

/// The cards that wait: what `confirm.list` answers the chat and the CLI, and what the work board shows the cockpit.
fn waiting(r: &Rig) -> (Vec<String>, Vec<String>) {
    let list = r.core.confirm_list().unwrap();
    assert!(list.iter().all(|q| q.tool == BUDGET_TOOL), "{list:?}");
    let mut list: Vec<String> = list.into_iter().map(|q| q.correlation_id).collect();
    let board = r.core.push.open_questions();
    let mut board: Vec<String> = board.into_iter().map(|q| q.id).collect();
    list.sort();
    board.sort();
    (list, board)
}

async fn waiting_are(r: &Rig, what: &str, cards: &[&String]) {
    let mut want: Vec<String> = cards.iter().map(|c| c.to_string()).collect();
    want.sort();
    until_within(what, 30, || waiting(r) == (want.clone(), want.clone())).await;
}

/// The question the task's run waits on.
async fn card_of(r: &Rig, t: &TaskRecord) -> String {
    let asks = || run_of(r, t).budget.question;
    until_within("its budget question", 30, || asks().is_some()).await;
    asks().unwrap()
}

async fn close_it(r: &Rig, sid: &str, t: &TaskRecord) -> TaskRecord {
    let mode = format!("close|{}|{}", t.id, titled(r, &t.title).version);
    r.turn(sid, &mode, "close that one").await;
    titled(r, &t.title)
}

/// The defect: a task that waits on its budget is closed by its conversation. Its run ends, its card is settled
/// and leaves both lists, and another task's card stays as it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_close_ends_the_tasks_run_and_withdraws_its_card_and_no_other() {
    let (r, sid) = with_tasks(&[("North", "SPENDS north"), ("South", "SPENDS south")]).await;
    let (north, south) = (titled(&r, "North"), titled(&r, "South"));
    let (its, other) = (card_of(&r, &north).await, card_of(&r, &south).await);
    waiting_are(&r, "both cards on both lists", &[&its, &other]).await;

    let after = close_it(&r, &sid, &north).await;
    assert_eq!(after.state, TaskState::Done);
    until_within("end of the closed task's run", 10, || {
        run_of(&r, &north).state == ExecState::Cancelled
    })
    .await;
    waiting_are(&r, "the other card alone on both lists", &[&other]).await;
    let state = |id: &str| r.core.kernel.action(id).unwrap().unwrap().state;
    assert_eq!(state(&its), ActionState::Cancelled);
    assert_eq!(state(&other), ActionState::Planned);
    assert!(!run_of(&r, &south).state.is_terminal());
    // The close stands as it was said: the end of the run writes nothing over it.
    let now = titled(&r, "North");
    assert_eq!((now.state, now.version), (TaskState::Done, after.version));
    assert_eq!(rows(&r.core, "execution.cancelled").len(), 1);
}

/// A task with no card open: its run waits on nothing of the owner's, and ends all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_close_ends_a_run_that_asks_nothing() {
    let (r, sid) = with_tasks(&[("Later", "TOMORROW")]).await;
    let t = titled(&r, "Later");
    assert!(!run_of(&r, &t).state.is_terminal());
    assert_eq!(waiting(&r), (vec![], vec![]));
    close_it(&r, &sid, &t).await;
    until_within("end of its run", 10, || {
        run_of(&r, &t).state == ExecState::Cancelled
    })
    .await;
}

/// A program that a closed terminal of the task's session left running, as `term::left` keeps it.
fn left_running(r: &Rig, t: &TaskRecord) -> std::process::Child {
    let child = std::process::Command::new("sleep")
        .arg("300")
        .spawn()
        .unwrap();
    let pid = child.id();
    let start = theseus_kernel::tree::stat(pid).unwrap().start;
    r.core.tools.terms.left.add([crate::term::left::Left {
        session: t.session.clone().unwrap(),
        terminal: "t1".into(),
        terminal_program: "bash".into(),
        kept: crate::term::pty::Kept {
            proc: theseus_kernel::tree::Proc { pid, start },
            program: "sleep".into(),
            why: crate::term::pty::WHY_BACKGROUND,
        },
        since_ms: 0,
    }]);
    child
}

/// How many times the session's narrative says its execution was cancelled.
fn said_cancelled(r: &Rig, t: &TaskRecord) -> usize {
    let lines = r.core.narrator.tail().into_iter();
    lines
        .filter(|l| l.session_id == t.session && l.text.contains(" cancelled by "))
        .count()
}

/// A record left open beside a run that ended, as a person's cancel leaves it: the close closes the record, and does
/// nothing to the run, nor to what it left running. The hook has run by the time the next task's close has ended its run.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_close_beside_a_run_that_ended_leaves_what_it_left_running() {
    let (r, sid) = with_tasks(&[("North", "TOMORROW"), ("South", "TOMORROW")]).await;
    let (north, south) = (titled(&r, "North"), titled(&r, "South"));
    let id = run_of(&r, &north).id;
    r.core.cancel_execution(&id, "a person").await.unwrap();
    assert!(!titled(&r, "North").state.is_closed(), "still open");
    assert_eq!(said_cancelled(&r, &north), 1);
    let mut child = left_running(&r, &north);
    let session = north.session.clone().unwrap();

    let after = close_it(&r, &sid, &north).await;
    assert_eq!(after.state, TaskState::Done);
    close_it(&r, &sid, &south).await;
    until_within("the end of the live task's run", 10, || {
        said_cancelled(&r, &south) == 1
    })
    .await;
    assert_eq!(said_cancelled(&r, &north), 1, "cancelled once");
    let run = run_of(&r, &north);
    assert_eq!(run.ended_reason.as_deref(), Some("cancelled by a person"));
    assert!(r.core.tools.terms.left.holds(&session), "it runs on");

    // A person's cancel of the ended run still ends what it left.
    r.core.cancel_execution(&id, "a person").await.unwrap();
    assert!(!r.core.tools.terms.left.holds(&session));
    child.wait().unwrap();
}

/// The hand-off: the close has decided to end a run that was going on, and the run finishes before the cancel comes to
/// it. The cancel finds it finished, and leaves it and what it left running.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_that_finishes_before_the_closes_cancel_is_left_as_it_finished() {
    let (r, _) = with_tasks(&[("Quick", "report at once")]).await;
    let t = titled(&r, "Quick");
    until_within("its report", 30, || titled(&r, "Quick").state.is_closed()).await;
    let run = run_of(&r, &t);
    assert_eq!(run.state, ExecState::Complete);
    let mut child = left_running(&r, &t);
    let by = "task_close by another";
    assert!(!r.core.cancel_if_open(&run.id, by).await.unwrap());
    assert_eq!(run_of(&r, &t).state, ExecState::Complete);
    assert_eq!(said_cancelled(&r, &t), 0);
    let session = t.session.clone().unwrap();
    assert!(r.core.tools.terms.left.holds(&session), "it runs on");
    child.kill().unwrap();
    child.wait().unwrap();
}

/// The conversation's calls named `tool`, each with how its result ended and what it says.
fn answers(r: &Rig, sid: &str, tool: &str) -> Vec<(ResultStatus, String)> {
    let nodes = r.core.store.session_nodes(sid).unwrap();
    let said = nodes.into_iter().filter_map(|(_, n)| match n.body {
        Body::ToolResult {
            tool: t,
            status,
            content,
            ..
        } if t == tool => Some((status, content)),
        _ => None,
    });
    said.collect()
}

/// A turn of `sid` in `mode`, whose conversation is cancelled while its `task_close` waits for the lock `held` names: after its
/// dispatch, before its completion.
async fn cancelled_in_its_call(r: &Rig, sid: &str, mode: &str, held: &str) {
    let lock = r.core.store.lock_task(held);
    r.model.mode(mode);
    let (core, s) = (r.core.clone(), sid.to_string());
    let turn = tokio::spawn(async move { turn(&core, &s, "do that now").await });
    // Once dispatched it cannot complete while the lock is held here.
    until_within("the call's dispatch", 30, || {
        let all = r.core.kernel.actions().unwrap();
        all.iter().any(|a| {
            a.session_id == sid && a.tool == "task.close" && a.state == ActionState::Dispatched
        })
    })
    .await;
    let caller: SessionRecord = r.core.store.get_session(sid).unwrap().unwrap();
    let caller = caller.execution_id.unwrap();
    let (_, told) = r.core.cancel_execution(&caller, "test").await.unwrap();
    let [call] = told.as_slice() else {
        panic!("one call was out: {told:?}")
    };
    let state = || r.core.kernel.action(call).unwrap().unwrap().state;
    assert_eq!(state(), ActionState::Cancelled);
    drop(lock);
    // The turn's own end is its cancelled execution's: refused or empty, it says nothing here.
    let _ = turn.await;
    assert_eq!(state(), ActionState::Cancelled);
}

/// The caller is cancelled while its `task_close` runs, so the frame that closes the task is not written: the task's
/// record, its run and its card stay as they were, and the call's result says that nothing was closed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_close_whose_caller_was_cancelled_closes_and_stops_nothing() {
    let (r, sid) = with_tasks(&[("North", "SPENDS north")]).await;
    let was = titled(&r, "North");
    let card = card_of(&r, &was).await;
    waiting_are(&r, "its card on both lists", &[&card]).await;
    let was = titled(&r, "North");

    let mode = format!("close|{}|{}", was.id, was.version);
    cancelled_in_its_call(&r, &sid, &mode, &was.id).await;
    let now = titled(&r, "North");
    assert_eq!((now.state, now.version), (was.state, was.version));
    assert!(now.evidence.is_empty(), "{:?}", now.evidence);
    assert!(rows(&r.core, "task.closed").is_empty());

    // Closed again from another of his conversations, it is this close that ends the run, and no earlier one.
    let other = r.owners();
    assert!(!run_of(&r, &was).state.is_terminal(), "it goes on");
    waiting_are(&r, "its card, still on both lists", &[&card]).await;
    let after = close_it(&r, &other, &was).await;
    assert_eq!(
        (after.state, after.version),
        (TaskState::Done, was.version + 1)
    );
    waiting_are(&r, "no card", &[]).await;
    let ended = run_of(&r, &was);
    assert_eq!(
        (ended.state, ended.ended_reason.as_deref()),
        (
            ExecState::Cancelled,
            Some(format!("cancelled by task_close by {other}").as_str())
        )
    );

    // And the call says so.
    let got = answers(&r, &sid, "task.close");
    assert_eq!(got.len(), 1, "one answer to the call: {got:?}");
    assert_eq!(got[0].0, ResultStatus::Cancelled, "{got:?}");
    assert!(got[0].1.starts_with("Not applied: "), "{got:?}");
}

/// A call that did its work itself, or was refused, has no change that rode in the lost frame: its result is what it said.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cancelled_callers_other_call_says_what_it_did() {
    let (r, sid) = with_tasks(&[("North", "TOMORROW")]).await;
    let t = titled(&r, "North");
    let mode = format!("close|{}|{}", t.id, t.version + 7);
    cancelled_in_its_call(&r, &sid, &mode, &t.id).await;
    let got = answers(&r, &sid, "task.close");
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, ResultStatus::Error, "{got:?}");
    assert!(got[0].1.contains(&format!("v{}", t.version)), "{got:?}");
}
