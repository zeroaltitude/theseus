//! A task asks the owner (theseus-j7cje): `owner_ask` from a background task
//! parks the task on a question, the owner answers it from the CLI by
//! number, and the task resumes with the option; the task was started with
//! `notify_done`, so its report interrupts where a plain one informs. A
//! sibling of `tests_tasks`, whose model and helpers it uses.

use serde_json::{json, Value};
use theseus_kernel::ExecState;
use theseus_protocol::notices::{Urgency, Why};

use crate::provider::{ProviderRequest, Scripted};
use crate::tests_tasks::{
    answers_a_call, arranged, exec, first_user, only_task, parent_session, posts, rig, turn, until,
    ASK,
};

/// The text of the tool result the request's last message carries.
fn result_text(req: &ProviderRequest) -> String {
    let last = req.messages.last().cloned().unwrap_or_default();
    let block = &last["content"][0]["content"];
    match block {
        Value::String(s) => s.clone(),
        Value::Array(b) => b
            .iter()
            .filter_map(|b| b["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// `theseus answer <id> <option>`: `work.answer` from the CLI.
pub(crate) async fn answer_from_cli(core: &std::sync::Arc<crate::Core>, id: &str, option: &str) {
    crate::tests_m3::rpc_as(
        core,
        crate::tests_m3::surface("sock#1", crate::approval::Surface::Cli),
        theseus_protocol::method::WORK_ANSWER,
        json!({"question_id": id, "option": option}),
    )
    .await
    .expect("the answer counts");
}

/// The task's report notice, once the board has applied the frame that made it.
async fn report_notice(
    r: &crate::tests_tasks::Rig,
    task: &theseus_kernel::Execution,
) -> theseus_protocol::notices::Notice {
    let find = || {
        r.core
            .push
            .notices_since(0)
            .0
            .into_iter()
            .find(|n| n.why == Why::Reported && n.work.id == task.id)
    };
    until("the report's notice", || find().is_some()).await;
    find().unwrap()
}

fn model(notify_done: bool) -> impl Fn(&ProviderRequest) -> Scripted + Send + Sync + 'static {
    move |req| {
        if first_user(req).contains("CHILD:") {
            if answers_a_call(req) {
                return Scripted::text(&format!("Went with: {}", result_text(req)));
            }
            return Scripted::tools(
                "",
                &[(
                    "t_ask",
                    "owner_ask",
                    json!({"question": "Which plan?",
                           "options": [{"label": "Careful"}, {"label": "Fast", "detail": "skips the check"}],
                           "default": 1}),
                )],
            );
        }
        if answers_a_call(req) {
            return Scripted::text("Started it.");
        }
        Scripted::tools(
            "Starting it.",
            &[(
                "t_task",
                "task_create",
                json!({"brief": "CHILD: pick a plan, asking the owner",
                       "arrangement": arranged(), "notify_done": notify_done}),
            )],
        )
    }
}

/// The task parks on its question, the CLI's `work.answer` by number sets it
/// going with the choice, and its finish interrupts because the owner asked
/// to hear when it was done.
#[tokio::test]
async fn a_task_asks_the_owner_and_resumes_with_the_choice() {
    let r = rig(model(true), |_| {});
    r.core.push.ensure(&r.core).await.unwrap();
    let parent = parent_session(&r.core);
    turn(&r.core, &parent, ASK).await;
    let task = only_task(&r.core, &parent);
    until("the task's question", || {
        r.core.confirm_list().unwrap().len() == 1
    })
    .await;
    let q = r.core.confirm_list().unwrap().remove(0);
    assert_eq!(q.tool, "owner_ask");
    assert_eq!(q.session_id, task.session_id);
    assert_eq!(
        q.task.as_ref().map(|t| t.task_id.as_str()),
        Some(task.session_id.as_str())
    );
    assert!(q.options.iter().any(|o| o.id == "choice:1"));
    assert_ne!(exec(&r.core, &task.id).state, ExecState::Complete);
    // The brief says what a question is for.
    let child = r
        .model
        .requests
        .lock()
        .unwrap()
        .iter()
        .find(|q| first_user(q).contains("CHILD:"))
        .cloned()
        .unwrap();
    assert!(
        first_user(&child).contains("ask with `owner_ask`"),
        "{}",
        first_user(&child)
    );
    // The owner answers from the CLI: the second option.
    answer_from_cli(&r.core, &q.correlation_id, "2").await;
    until("the task completes", || {
        exec(&r.core, &task.id).state == ExecState::Complete
    })
    .await;
    let reports = posts(&r.core, "report");
    assert_eq!(reports.len(), 1);
    let said = r
        .core
        .outbox
        .said(
            crate::outbox::body_of(&reports[0])["node"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
    assert_eq!(said, "Went with: The owner chose 2, \"Fast\".");
    // `notify_done`: its report interrupts.
    let told = report_notice(&r, &task).await;
    assert_eq!(told.urgency, Urgency::Interrupt);
}

/// A task not flagged is told as it always was: its report informs.
#[tokio::test]
async fn an_unflagged_task_reports_as_an_inform() {
    let r = rig(model(false), |_| {});
    r.core.push.ensure(&r.core).await.unwrap();
    let parent = parent_session(&r.core);
    turn(&r.core, &parent, ASK).await;
    let task = only_task(&r.core, &parent);
    until("the task's question", || {
        r.core.confirm_list().unwrap().len() == 1
    })
    .await;
    let q = r.core.confirm_list().unwrap().remove(0);
    answer_from_cli(&r.core, &q.correlation_id, "1").await;
    until("the task completes", || {
        exec(&r.core, &task.id).state == ExecState::Complete
    })
    .await;
    let told = report_notice(&r, &task).await;
    assert_eq!(told.urgency, Urgency::Inform);
}

/// A task that waits on an `owner_ask` carries that question whole on its own view, the one
/// `theseus tasks` and the Discord board read: its kind is `Ask`, its `choices` are the model's,
/// and its options are `choice:0`, `choice:1` and `choice:other`, not the approve and decline a
/// pending call has in brief (the live run: a needs-you row said "approve · decline").
#[tokio::test]
async fn a_waiting_owner_ask_is_its_tasks_own_question_with_its_choices() {
    use theseus_protocol::work::QuestionKind;
    let r = rig(model(false), |_| {});
    r.core.push.ensure(&r.core).await.unwrap();
    let parent = parent_session(&r.core);
    turn(&r.core, &parent, ASK).await;
    let task = only_task(&r.core, &parent);
    let asked = || {
        r.core
            .push
            .work_all()
            .remove(&task.id)
            .and_then(|v| v.question)
    };
    until("the task's own view holds its question", || {
        asked().is_some()
    })
    .await;
    let q = asked().unwrap();
    let ids: Vec<&str> = q.options.iter().map(|o| o.id.as_str()).collect();
    assert_eq!(
        (q.kind, q.choices.as_slice(), ids.as_slice()),
        (
            QuestionKind::Ask,
            ["Careful".to_string(), "Fast".to_string()].as_slice(),
            ["choice:0", "choice:1", "choice:other"].as_slice()
        ),
        "{q:?}"
    );
    assert_eq!(q.prompt, "Which plan?");
    // The question's own view says the same.
    let own = r
        .core
        .push
        .work_all()
        .into_values()
        .find(|v| v.id == q.id)
        .and_then(|v| v.question)
        .expect("the question's own view");
    assert_eq!((own.kind, own.choices), (q.kind, q.choices));
}

/// A conversation with a task at work asks and goes on: its call is answered at once, the question stands on its card, and the
/// answer, or the end of its life, comes to it as a wake that is due. Nothing of the call is left open.
#[tokio::test]
async fn who_has_others_at_work_asks_and_goes_on() {
    for answered in [true, false] {
        let r = crate::tests_tasks::rig(
            |req| {
                if first_user(req).contains("CHILD:") {
                    return Scripted::text("Charted.");
                }
                let done = Value::Array(req.messages.clone()).to_string();
                match done.matches("\"tool_result\"").count() {
                    _ if done.contains("about your question") => Scripted::text("Heard him."),
                    0 => Scripted::tools(
                        "",
                        &[(
                            "t_task",
                            "task_create",
                            json!({"brief": "CHILD: chart", "budget_usd": 1.0, "arrangement": arranged()}),
                        )],
                    ),
                    1 => Scripted::tools(
                        "",
                        &[(
                            "t_ask",
                            "owner_ask",
                            json!({"question": "Which plan?",
                            "options": [{"label": "Careful"}, {"label": "Fast"}], "default": 1}),
                        )],
                    ),
                    _ => Scripted::text("Going on."),
                }
            },
            |c| c.discord.enabled = false,
        );
        *r.model.hold.lock().unwrap() = Some("CHILD: chart".into());
        let parent = crate::tests_tasks::parent_session(&r.core);
        let res = crate::test_support::turn(&r.core, &parent, ASK).await;
        assert_eq!(res.awaiting_confirm, None, "it goes on: {res:?}");
        let open = r.core.kernel.pending_confirms().unwrap();
        assert_eq!(open.len(), 1, "the question stands");
        let now = r.core.work_now().await;
        assert!(now.contains("**Waits for you: 1 "), "{now}");
        let id = open[0].correlation_id.clone();
        let want = match answered {
            true => {
                answer_from_cli(&r.core, &id, "2").await;
                "The owner chose 2"
            }
            false => {
                assert_eq!(r.core.expire_questions(u64::MAX / 2), 1);
                // With no card left in his direct messages, a word says what it went on with.
                let told = r.core.outbox.open_for(crate::outbox::OPERATOR_TARGET);
                let told: Vec<String> = (told.iter())
                    .filter_map(|a| {
                        crate::outbox::body_of(a)["text"]
                            .as_str()
                            .map(str::to_string)
                    })
                    .filter(|t| t.contains("Which plan?"))
                    .collect();
                assert!(
                    told.len() == 1 && told[0].contains("so I went on with: "),
                    "{told:?}"
                );
                "the default applied"
            }
        };
        let a = r.core.kernel.action(&id).unwrap().unwrap();
        assert_eq!(a.state, theseus_kernel::ActionState::Succeeded);
        let said = || {
            let nodes = r.core.store.session_nodes(&parent).unwrap();
            format!(
                "{:?}",
                nodes.iter().map(|(_, n)| &n.body).collect::<Vec<_>>()
            )
        };
        until("the answer is read", || said().contains("Heard him.")).await;
        assert!(
            said().contains("about your question") && said().contains(want),
            "{}",
            said()
        );
    }
}
