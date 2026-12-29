//! A task whose turn the daemon's own stop cuts short is not failed: its turn's
//! end leaves it queued, and the next start's driver goes on with it. A failed
//! turn ends a task, since no one waits on its input, and the call a stop keeps
//! back is settled as a failure: a restart ended whatever task was between two
//! calls, and it was reported failed.

use theseus_kernel::ExecState;

use crate::provider::{ProviderError, Scripted};
use crate::tests_tasks::{
    answers_a_call, arranged, exec, first_user, only_task, parent_session, posts, rig, rows, turn,
    until, Rig, ASK,
};

/// A task held at its first call, which then answers `first`.
async fn held_task(first: fn() -> Scripted) -> (Rig, String) {
    let mut r = rig(
        move |req| {
            if first_user(req).contains("CHILD") {
                return first();
            }
            if answers_a_call(req) {
                return Scripted::text("Started it.");
            }
            let input = serde_json::json!({"brief": "CHILD: chart the reef",
                "arrangement": arranged()});
            Scripted::tools("Starting it.", &[("t_task", "task_create", input)])
        },
        |c| c.model.retries.transient = 0,
    );
    *r.model.hold.lock().unwrap() = Some("CHILD".into());
    let parent = parent_session(&r.core);
    turn(&r.core, &parent, ASK).await;
    let task = only_task(&r.core, &parent).id;
    r.entered.recv().await.unwrap();
    (r, task)
}

fn busy() -> Scripted {
    Scripted::Fail(ProviderError::Overloaded {
        message: "busy".into(),
    })
}

fn lists() -> Scripted {
    let input = serde_json::json!({"path": "."});
    Scripted::tools("Looking.", &[("t_list", "fs_list", input)])
}

/// The task's turn has ended, and the task has not: it is queued for the
/// driver, says so in its row, and reports nothing.
async fn is_left_queued(r: &Rig, task: &str) {
    until("end of the turn", || {
        exec(&r.core, task).state != ExecState::Running
    })
    .await;
    let e = exec(&r.core, task);
    assert_eq!(
        (e.state, e.resume_pending),
        (ExecState::Queued, true),
        "the next start's driver takes it: {:?}",
        e.ended_reason
    );
    let queued = rows(&r.core, "execution.queued");
    assert!(
        queued
            .iter()
            .any(|q| q["execution_id"] == task && q["why"] == "stopping"),
        "{queued:?}"
    );
    assert!(posts(&r.core, "report").is_empty(), "it reported an end");
}

/// The stop begins while the task's first call runs. That call's answer asks
/// for a tool, the tool runs, and the next call is kept back.
#[tokio::test]
async fn a_task_whose_next_call_the_stop_kept_back_goes_on_at_the_next_start() {
    let (r, task) = held_task(lists).await;
    r.core.stopping_on("SIGTERM");
    r.model.gate.add_permits(1);
    is_left_queued(&r, &task).await;
}

/// The stop begins while the task's call runs, and the call then fails for a
/// reason that passes with time. The stop lets the turn make no retry.
#[tokio::test]
async fn a_task_whose_retry_the_stop_kept_back_goes_on_at_the_next_start() {
    let (r, task) = held_task(busy).await;
    r.core.stopping_on("SIGTERM");
    r.model.gate.add_permits(1);
    is_left_queued(&r, &task).await;
}

/// With no stop, the same failure ends the task, which reports it.
#[tokio::test]
async fn a_tasks_failure_while_the_daemon_serves_still_ends_it() {
    let (r, task) = held_task(busy).await;
    r.model.gate.add_permits(1);
    until("end of the task", || {
        exec(&r.core, &task).state == ExecState::Failed
    })
    .await;
    assert_eq!(posts(&r.core, "report").len(), 1);
}
