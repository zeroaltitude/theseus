//! A cancel, or a `/stop`, that lands while a turn runs ends that turn; it is no failure of it. The kernel refuses
//! the turn's next step, and wherever the turn meets the refusal (a tool call it plans, a later call of the same
//! response, its next model call) it closes as a stopped turn does, with no `turn.failed` row.

use std::time::Duration;

use serde_json::json;
use theseus_kernel::ExecState;

use crate::node::{Body, ResultStatus};
use crate::provider::Scripted;
use crate::tests_tasks::{
    answers_a_call, arranged, exec, first_user, only_task, parent_session, posts, rig, rows, turn,
    until, Rig, ASK,
};

/// A program that runs until its marker is gone.
const RUNS: &str = "while [ -e running.marker ]; do sleep 0.05; done";

/// A task's two answers: `calls`, then words nobody should ask it for.
fn a_task_that_calls(calls: Vec<(&'static str, &'static str, serde_json::Value)>) -> Rig {
    rig(
        move |req| {
            if first_user(req).contains("CHILD") {
                return match answers_a_call(req) {
                    true => Scripted::text("went on"),
                    false => Scripted::tools("", &calls),
                };
            }
            if answers_a_call(req) {
                return Scripted::text("Started.");
            }
            let input = json!({"brief": "CHILD: work", "arrangement": arranged()});
            Scripted::tools("Starting it.", &[("t_task", "task_create", input)])
        },
        |_| {},
    )
}

fn marker(r: &Rig) -> std::path::PathBuf {
    let root = r.core.cfg.tools.projects_dir.clone().unwrap();
    std::path::Path::new(&root).join("running.marker")
}

/// Each result in the session: its call, how it ended, its words.
fn results(r: &Rig, sid: &str) -> Vec<(String, ResultStatus, String)> {
    let nodes = r.core.store.session_nodes(sid).unwrap();
    nodes
        .into_iter()
        .filter_map(|(_, n)| match n.body {
            Body::ToolResult {
                tool_use_id,
                status,
                content,
                ..
            } => Some((tool_use_id, status, content)),
            _ => None,
        })
        .collect()
}

/// The model's calls for the task so far.
fn child_calls(r: &Rig) -> usize {
    let requests = r.model.requests.lock().unwrap();
    requests
        .iter()
        .filter(|q| first_user(q).contains("CHILD"))
        .count()
}

/// The turn has ended: no row says it failed, and one says it ended, stopped.
async fn ended_as_stopped(r: &Rig, id: &str, sid: &str) {
    until("the turn ended", || !r.core.kernel.is_held(id)).await;
    let ended = || {
        let all = r
            .core
            .store
            .ledger_tail::<crate::ledger::LedgerRow>(100_000)
            .unwrap();
        all.into_iter()
            .filter(|(_, w)| w.session_id.as_deref() == Some(sid))
            .filter(|(_, w)| w.is_kind("turn.ended") || w.is_kind("turn.failed"))
            .map(|(_, w)| (w.kind.to_string(), w.data))
            .collect::<Vec<_>>()
    };
    until("the turn's books", || !ended().is_empty()).await;
    let ended = ended();
    assert_eq!(ended.len(), 1, "{ended:?}");
    assert_eq!(ended[0].0, "turn.ended", "{ended:?}");
    assert_eq!(ended[0].1["stop_reason"], "stopped", "{ended:?}");
}

/// The cancel lands while the model answers, and its answer asks for a tool: the call is never planned.
#[tokio::test]
async fn a_cancel_before_a_tool_call_is_planned_ends_the_turn_as_stopped() {
    let mut r = a_task_that_calls(vec![("c1", "fs_list", json!({"path": "."}))]);
    *r.model.hold.lock().unwrap() = Some("CHILD".into());
    let parent = parent_session(&r.core);
    turn(&r.core, &parent, ASK).await;
    let task = only_task(&r.core, &parent);
    r.entered.recv().await.unwrap();
    r.core
        .task_cancel_by(&task.session_id, "tester")
        .await
        .unwrap();
    r.model.gate.add_permits(4);
    ended_as_stopped(&r, &task.id, &task.session_id).await;
    // An answer that came after the cancel is not in the transcript, so it leaves no call there to answer.
    let nodes = r.core.store.session_nodes(&task.session_id).unwrap();
    let calls = |b: &Body| matches!(b, Body::ToolCall { .. } | Body::ToolResult { .. });
    assert!(!nodes.iter().any(|(_, n)| calls(&n.body)), "{nodes:?}");
    assert_eq!(exec(&r.core, &task.id).state, ExecState::Cancelled);
    assert_eq!(child_calls(&r), 1);
    let reports = posts(&r.core, "report");
    assert_eq!(reports.len(), 1, "reported once, by the cancel");
}

/// Start the task, wait until its program runs, then cancel it and let the program end.
async fn cancelled_while_its_program_runs(r: &Rig) -> theseus_kernel::Execution {
    std::fs::write(marker(r), "").unwrap();
    let parent = parent_session(&r.core);
    turn(&r.core, &parent, ASK).await;
    let task = only_task(&r.core, &parent);
    let program = || {
        let e = exec(&r.core, &task.id);
        e.outstanding.iter().any(|c| {
            let a = r.core.kernel.action(c).unwrap();
            a.is_some_and(|a| a.tool == "proc.run")
        })
    };
    until("the program runs", program).await;
    let core = r.core.clone();
    let id = task.id.clone();
    let cancel = tokio::spawn(async move { core.cancel_execution(&id, "tester").await });
    until("the cancel", || {
        exec(&r.core, &task.id).state == ExecState::Cancelled
    })
    .await;
    std::fs::remove_file(marker(r)).unwrap();
    cancel.await.unwrap().unwrap();
    task
}

/// The cancel lands while a program runs, and a later call of the same response waits for it: that one never runs.
#[tokio::test]
async fn a_cancel_between_two_calls_of_a_response_ends_the_turn_as_stopped() {
    let r = a_task_that_calls(vec![
        ("c1", "proc_run", json!({"argv": ["bash", "-c", RUNS]})),
        (
            "c2",
            "fs_write",
            json!({"path": "after.txt", "content": "x"}),
        ),
    ]);
    let task = cancelled_while_its_program_runs(&r).await;
    ended_as_stopped(&r, &task.id, &task.session_id).await;
    assert!(!marker(&r).with_file_name("after.txt").exists());
    until("the second call's answer", || {
        results(&r, &task.session_id).contains(&(
            "c2".into(),
            ResultStatus::Cancelled,
            "Not run: the execution was cancelled by tester.".into(),
        ))
    })
    .await;
    assert_eq!(child_calls(&r), 1, "the model was not asked again");
}

/// The cancel lands while the turn's only program runs: the model is not called again, and nothing failed.
#[tokio::test]
async fn a_cancel_before_the_next_model_call_ends_the_turn_as_stopped() {
    let r = a_task_that_calls(vec![(
        "c1",
        "proc_run",
        json!({"argv": ["bash", "-c", RUNS]}),
    )]);
    let task = cancelled_while_its_program_runs(&r).await;
    ended_as_stopped(&r, &task.id, &task.session_id).await;
    assert_eq!(child_calls(&r), 1, "the model was not asked again");
}

/// A `/stop` between two calls of a response is the same: the turn ends stopped, and the session takes its next
/// message.
#[tokio::test]
async fn a_stop_between_two_calls_of_a_response_ends_the_turn_as_stopped() {
    let r = rig(
        |req| match crate::tests_tasks::last_user(req).contains("go on") {
            true => Scripted::text("Resumed."),
            false => Scripted::tools(
                "",
                &[
                    ("c1", "proc_run", json!({"argv": ["bash", "-c", RUNS]})),
                    (
                        "c2",
                        "fs_write",
                        json!({"path": "after.txt", "content": "x"}),
                    ),
                ],
            ),
        },
        |_| {},
    );
    std::fs::write(marker(&r), "").unwrap();
    let sid = parent_session(&r.core);
    let (core, s) = (r.core.clone(), sid.clone());
    let first = tokio::spawn(async move { turn(&core, &s, "work").await });
    until("the program runs", || {
        !rows(&r.core, "action.dispatched")
            .iter()
            .all(|d| d["tool"] != "proc.run")
    })
    .await;
    let id = crate::tests_tasks::parent_exec(&r.core, &sid).id;
    let (core, on) = (r.core.clone(), id.clone());
    let stop = tokio::spawn(async move { core.stop_execution(&on, "tester").await });
    until("the stop", || {
        exec(&r.core, &id).stopped.is_some() || first.is_finished()
    })
    .await;
    std::fs::remove_file(marker(&r)).unwrap();
    stop.await.unwrap().unwrap();
    let res = tokio::time::timeout(Duration::from_secs(20), first).await;
    assert_eq!(res.expect("the turn ended").unwrap().stop_reason, "stopped");
    assert!(rows(&r.core, "turn.failed").is_empty());
    assert!(!marker(&r).with_file_name("after.txt").exists());
    let next = turn(&r.core, &sid, "go on").await;
    assert_eq!(next.output, "Resumed.");
}
