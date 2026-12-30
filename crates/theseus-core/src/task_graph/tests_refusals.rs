//! `task.ask`'s own "no" is its answer and no fault: its `action.failed` row is classed `refused`, so no cause is filed
//! for it. An ask that was made and failed at the provider is a fault, and is not classed so.

use serde_json::{json, Value};

use crate::provider::{ProviderError, ProviderRequest, Scripted};
use crate::test_support::{rows, turn};
use crate::tests_places::{answers_a_call, last_user, rig_scripted, session, Rig};

/// A model that, told `ASK <task> <times>`, asks that task so many times in one answer. The asks themselves fail at the
/// provider when `down`.
fn rig(down: bool) -> Rig {
    rig_scripted(
        |_| {},
        move |req: &ProviderRequest| {
            let said = last_user(req);
            if said.contains("A conversation asks you one question") {
                return match down {
                    true => Scripted::Fail(ProviderError::InvalidRequest {
                        status: 400,
                        message: "the line is cut".into(),
                    }),
                    false => Scripted::text("The tide was out."),
                };
            }
            if answers_a_call(req) {
                return Scripted::text("Done.");
            }
            let Some((_, order)) = said.split_once("ASK ") else {
                return Scripted::text("ok");
            };
            let mut words = order.split_whitespace();
            let task = words.next().unwrap().to_string();
            let times: usize = words.next().unwrap().parse().unwrap();
            let ids: Vec<String> = (0..times).map(|i| format!("t_{i}")).collect();
            let calls: Vec<(&str, &str, Value)> = (ids.iter())
                .map(|id| {
                    let input = json!({"id": task, "question": "why this order?"});
                    (id.as_str(), "task_ask", input)
                })
                .collect();
            Scripted::tools("Asking.", &calls)
        },
    )
}

/// A conversation, a task's session and the task.
fn made(r: &Rig) -> (String, String, String) {
    let parent = session(&r.core, None);
    let (sid, task) =
        crate::tests_self_budget::principal_session(&r.core, &parent, "operator", None);
    (parent, sid, task)
}

/// The class and words of each failed `task.ask`.
fn failed(r: &Rig) -> Vec<(Value, String)> {
    (rows(&r.core, "action.failed").into_iter())
        .filter(|d| d.to_string().contains("task.ask"))
        .map(|d| (d["failure"].clone(), d.to_string()))
        .collect()
}

#[tokio::test]
async fn a_task_that_asks_a_task_is_refused_on_the_ledger() {
    let r = rig(false);
    let (_, sid, task) = made(&r);
    turn(&r.core, &sid, &format!("ASK {task} 1")).await;
    let f = failed(&r);
    assert_eq!(f.len(), 1, "{f:?}");
    assert!(f[0].1.contains("a task does not ask a task"), "{f:?}");
    assert_eq!(f[0].0, "refused", "{f:?}");
}

#[tokio::test]
async fn an_ask_that_names_no_task_is_refused_on_the_ledger() {
    let r = rig(false);
    let (parent, ..) = made(&r);
    turn(&r.core, &parent, "ASK tsk_nosuchtask 1").await;
    let f = failed(&r);
    assert_eq!(f.len(), 1, "{f:?}");
    assert!(f[0].1.contains("no task is named"), "{f:?}");
    assert_eq!(f[0].0, "refused", "{f:?}");
}

/// A task that is written down and not begun has nobody to answer.
#[tokio::test]
async fn an_ask_of_a_task_not_begun_is_refused_on_the_ledger() {
    let r = rig(false);
    let (parent, _, task) = made(&r);
    let mut waiting = super::get(&r.core.store, &task).unwrap().unwrap();
    waiting.id = "tsk_lanternwaiting".into();
    waiting.session = None;
    let record = super::record(&waiting).unwrap();
    r.core.store.append(&[record]).unwrap();
    turn(&r.core, &parent, "ASK tsk_lanternwaiting 1").await;
    let f = failed(&r);
    assert_eq!(f.len(), 1, "{f:?}");
    assert!(f[0].1.contains("has not started"), "{f:?}");
    assert_eq!(f[0].0, "refused", "{f:?}");
}

/// The third ask of a turn: the task is found, so its words are outside text, and it is a refusal all the same.
#[tokio::test]
async fn an_ask_past_the_turns_allowance_is_refused_on_the_ledger() {
    let r = rig(false);
    let (parent, _, task) = made(&r);
    turn(&r.core, &parent, &format!("ASK {task} 3")).await;
    let f = failed(&r);
    assert_eq!(f.len(), 1, "{f:?}");
    assert!(f[0].1.contains("allowance of asks is used"), "{f:?}");
    assert_eq!(f[0].0, "refused", "{f:?}");
}

/// The line that must not move: a real failure still files a cause.
#[tokio::test]
async fn an_ask_the_provider_failed_is_no_refusal() {
    let r = rig(true);
    let (parent, _, task) = made(&r);
    turn(&r.core, &parent, &format!("ASK {task} 1")).await;
    let f = failed(&r);
    assert!(!f.is_empty(), "the ask failed");
    assert!(f.iter().all(|(class, _)| class != "refused"), "{f:?}");
}
