//! `task.not_this` through whole cores: the task ends, nothing else is kept,
//! a task that has ended is answered, and only the owner says it.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use serde_json::json;
use theseus_kernel::ExecState;
use theseus_protocol::task_not_this::TaskNotThisParams;

use crate::approval::{Answerer, Surface};
use crate::provider::Scripted;
use crate::tests_tasks::{
    answers_a_call, arranged, exec, first_user, only_task, parent_session, rig, turn, Rig, ASK,
};

fn cli() -> Answerer {
    Answerer {
        label: "the CLI".into(),
        surface: Surface::Cli,
        discord: None,
        agent: None,
    }
}

/// A person in a shared channel nobody bound as private.
fn stranger() -> Answerer {
    Answerer {
        label: "discord:777".into(),
        surface: Surface::Discord,
        discord: Some(theseus_protocol::DiscordOrigin {
            user_id: "777".into(),
            channel_id: "9001".into(),
            guild_id: Some("7".into()),
        }),
        agent: None,
    }
}

/// A conversation whose every turn starts one task, whose brief is named by
/// how many it has started (`CHILD: alpha`, then `CHILD: beta`), and which
/// the model holds in its first call, so each task is running when it is told.
fn rig_with_tasks() -> Rig {
    let started = Arc::new(AtomicUsize::new(0));
    let r = rig(
        move |req| {
            if first_user(req).contains("CHILD:") {
                return Scripted::text("finished anyway");
            }
            if answers_a_call(req) {
                return Scripted::text("Started it.");
            }
            let name = ["alpha", "beta", "gamma"][started.fetch_add(1, Ordering::SeqCst) % 3];
            Scripted::tools(
                "Starting it.",
                &[(
                    "t_task",
                    "task_create",
                    json!({"brief": format!("CHILD: {name}"), "budget_usd": 1.5,
                           "arrangement": arranged()}),
                )],
            )
        },
        |_| {},
    );
    *r.model.hold.lock().unwrap() = Some("CHILD".into());
    r
}

/// A task started and running: its parent's turn done, its first call held.
async fn a_running_task(r: &mut Rig) -> theseus_kernel::Execution {
    let parent = parent_session(&r.core);
    turn(&r.core, &parent, ASK).await;
    let task = only_task(&r.core, &parent);
    r.entered.recv().await.unwrap();
    task
}

fn params(task: &str, reason: Option<&str>) -> TaskNotThisParams {
    TaskNotThisParams {
        task: task.into(),
        reason: reason.map(Into::into),
        author: None,
        discord: None,
    }
}

#[tokio::test]
async fn not_this_cancels_the_task_and_keeps_no_rule() {
    let mut r = rig_with_tasks();
    let task = a_running_task(&mut r).await;
    let said = r
        .core
        .task_not_this(&params(&task.id, Some("too noisy")), cli())
        .await
        .unwrap();
    assert_eq!(said.task.state, "cancelled", "{said:?}");
    assert_eq!(exec(&r.core, &task.id).state, ExecState::Cancelled);
    assert_eq!(said.labeled, None, "no offer produced it");
    assert!(r
        .core
        .store
        .ledger_tail::<crate::ledger::LedgerRow>(200)
        .unwrap()
        .iter()
        .all(|(_, r)| !r.kind.starts_with("standing.")));
}

#[tokio::test]
async fn not_this_on_an_ended_task_is_answered_not_refused() {
    let mut r = rig_with_tasks();
    let task = a_running_task(&mut r).await;
    r.core.task_cancel_by(&task.id, "the CLI").await.unwrap();
    let said = r
        .core
        .task_not_this(&params(&task.id, None), cli())
        .await
        .unwrap();
    assert_eq!(said.task.state, "cancelled");
    // And once more: the same answer.
    let again = r
        .core
        .task_not_this(&params(&task.id, None), cli())
        .await
        .unwrap();
    assert_eq!(again.task.state, "cancelled");
}

#[tokio::test]
async fn a_stranger_cancels_nothing() {
    let mut r = rig_with_tasks();
    let task = a_running_task(&mut r).await;
    let refused = r
        .core
        .task_not_this(&params(&task.id, None), stranger())
        .await;
    assert!(refused.is_err());
    assert_ne!(exec(&r.core, &task.id).state, ExecState::Cancelled);
}

#[tokio::test]
async fn an_unknown_task_is_not_found() {
    let r = rig_with_tasks();
    let e = r
        .core
        .task_not_this(&params("nosuch", None), cli())
        .await
        .unwrap_err();
    assert_eq!(e.code, theseus_protocol::error_code::NOT_FOUND, "{e:?}");
}
