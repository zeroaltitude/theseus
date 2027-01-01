//! The owner steers the work from chat (`hold.rs`), through whole cores with the driver running: everything held and let
//! go in one act of the daemon's, whatever wakes a task meanwhile; quiet while it holds; through a restart; his alone.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use theseus_kernel::{ExecState, Execution};

use super::{words, Ask, ALL};
use crate::approval::{Answerer, Surface};
use crate::provider::{FakeProvider, Scripted};
use crate::rpc::Parts;
use crate::tests_tasks::{
    answers_a_call, arranged, exec, first_user, last_user, only_task, parent_session, posts, rig,
    turn, until, Rig, ASK,
};
use crate::Core;

fn him() -> Answerer {
    Answerer {
        label: "the CLI".into(),
        surface: Surface::Cli,
        discord: None,
        agent: None,
    }
}

/// A conversation that starts a task of `budget` dollars, whose first call is `call` and which reports once that is
/// answered; "HOLD" and "RESUME" in a message of his have the model call the tool.
fn rig_of(call: (&'static str, Value), budget: f64, say: usize) -> Rig {
    let r = rig(
        move |req| {
            let (first, last) = (first_user(req), last_user(req));
            if first.contains("CHILD:") {
                return match answers_a_call(req) || last.contains("resumed by the owner") {
                    true => Scripted::text("Counted to three."),
                    false => {
                        Scripted::tools(&"word ".repeat(say), &[("c1", call.0, call.1.clone())])
                    }
                };
            }
            if answers_a_call(req) {
                return Scripted::text("It is done.");
            }
            let act = ["HOLD", "RESUME"].iter().find(|a| last.starts_with(*a));
            if let Some(a) = act {
                let act = if *a == "HOLD" { "pause" } else { "resume" };
                return Scripted::tools("", &[("t_hold", "task_hold", json!({"act": act}))]);
            }
            if last.starts_with("START") {
                let task = json!({"brief": "CHILD: count to three", "title": "Tide count", "budget_usd": budget,
                                  "arrangement": arranged()});
                return Scripted::tools("Starting it.", &[("t_task", "task_create", task)]);
            }
            Scripted::text("Fine.")
        },
        |_| {},
    );
    *r.model.hold.lock().unwrap() = Some("CHILD".into());
    r
}

fn counting() -> Rig {
    rig_of(("proc_run", json!({"argv": ["true"]})), 1.5, 1)
}

async fn started(r: &mut Rig) -> (String, Execution) {
    let parent = parent_session(&r.core);
    turn(&r.core, &parent, ASK).await;
    r.entered.recv().await.unwrap();
    (parent.clone(), only_task(&r.core, &parent))
}

fn child_calls(r: &Rig) -> usize {
    let asked = r.model.requests.lock().unwrap();
    asked
        .iter()
        .filter(|q| first_user(q).contains("CHILD:"))
        .count()
}

async fn ends(r: &Rig, task: &Execution) {
    until("the task completes", || {
        exec(&r.core, &task.id).state == ExecState::Complete
    })
    .await;
}

/// More than two of the driver's ticks.
async fn a_while() {
    tokio::time::sleep(Duration::from_millis(1_300)).await;
}

#[test]
fn the_commands_are_exact_words() {
    let all = || ALL.to_string();
    for t in [
        "pause everything",
        "Pause everything.",
        "/pause",
        "pause all running tasks",
    ] {
        assert_eq!(words(t), Some(Ask::Pause(all())), "{t}");
    }
    assert_eq!(words("resume"), Some(Ask::Resume(all())));
    assert_eq!(words("pause 1a2b3c"), Some(Ask::Pause("1a2b3c".into())));
    assert_eq!(
        words("stop Tide count"),
        Some(Ask::Stop("Tide count".into()))
    );
    for t in [
        "stop",
        "stop everything",
        "please pause",
        "I want to pause",
        "pause\nthe rest",
        "",
    ] {
        assert_eq!(words(t), None, "{t}");
    }
}

/// Seen live on 2026-12-31: "pause all" could not be done, and the work went on.
#[tokio::test]
async fn everything_is_held_without_a_model_and_resume_lets_it_go() {
    let mut r = counting();
    let (_, task) = started(&mut r).await;
    let asked = r.model.requests.lock().unwrap().len();
    let said = r
        .core
        .steer_words("pause everything", &him())
        .await
        .unwrap();
    assert!(
        said.contains("Everything is paused. Held: \"Tide count\""),
        "{said}"
    );
    assert!(
        said.contains("Still finishing: 1 call(s) to a model"),
        "{said}"
    );
    assert!(said.contains("`resume`"), "{said}");
    assert_eq!(
        r.model.requests.lock().unwrap().len(),
        asked,
        "no model was asked"
    );
    r.model.gate.add_permits(2);
    until("the task parks", || {
        crate::task::parked_on_hold(&exec(&r.core, &task.id))
    })
    .await;
    a_while().await;
    assert_eq!(child_calls(&r), 1);
    // A restart holds it still.
    let again = restarted(&r.core);
    assert!(again.kernel.held_since().is_some() && again.runner.task_paused(&task.session_id));
    let said = r.core.steer_words("resume", &him()).await.unwrap();
    assert!(said.starts_with("▶️ Going on: \"Tide count\""), "{said}");
    ends(&r, &task).await;
    assert!(
        r.core.steer_words("resume", &him()).await.is_none(),
        "nothing is held: no command"
    );
}

fn restarted(c: &Core) -> Arc<Core> {
    let state = std::path::Path::new(&c.cfg.server.state_dir);
    let to = state.join("store-again");
    let copied = std::process::Command::new("cp")
        .arg("-r")
        .args([&state.join("store"), &to])
        .status();
    assert!(copied.unwrap().success());
    let store = crate::store::Store::open(&to).unwrap();
    let cfg = (*c.cfg).clone();
    Core::build(Parts::for_tests(
        cfg,
        Arc::new(FakeProvider::default()),
        store,
    ))
    .unwrap()
}

/// Seen live on 2026-12-31: three declined cards woke three tasks during the pause.
#[tokio::test]
async fn an_answered_card_wakes_no_held_task() {
    let question =
        json!({"question": "Which tide?", "options": [{"label": "High"}, {"label": "Low"}]});
    let mut r = rig_of(("owner_ask", question), 1.5, 1);
    let (_, task) = started(&mut r).await;
    r.model.gate.add_permits(1);
    let waits = || r.core.pending_confirms(&task.session_id).unwrap();
    until("the task asks", || !waits().is_empty()).await;
    r.core
        .steer_words("pause everything", &him())
        .await
        .unwrap();
    r.model.gate.add_permits(1);
    let q = waits()[0].correlation_id.clone();
    r.core.confirm_action(&q, false, None, "test").unwrap();
    a_while().await;
    assert_eq!(child_calls(&r), 1, "the answer waits for the resume");
    r.core.steer_words("resume", &him()).await.unwrap();
    ends(&r, &task).await;
    assert_eq!(child_calls(&r), 2);
}

/// Seen live on 2026-12-31: four notes queued before the pause still moved his threads after it.
#[tokio::test]
async fn nothing_is_posted_while_it_holds_and_the_resume_says_it_once() {
    let mut r = counting();
    let (parent, task) = started(&mut r).await;
    let target = r.core.outbox.target(&parent).unwrap();
    let note = |text: &str| json!({"kind": "notice", "text": text});
    let out = |t: &str| r.core.outbox.open_for(t).len();
    r.core
        .outbox
        .to_operator(None, note("ℹ️ FYI · the tide turned"))
        .unwrap();
    let before = out(&target);
    r.core
        .steer_words("pause everything", &him())
        .await
        .unwrap();
    r.core
        .outbox
        .to_operator(None, note("ℹ️ FYI · the tide turned"))
        .unwrap();
    r.core
        .outbox
        .post(&task.session_id, &task.id, &target, note("a reef was seen"))
        .unwrap();
    assert_eq!(out(crate::outbox::OPERATOR_TARGET), 0);
    // A conversation's answer, and words under his own message, go out.
    let mut mine = note("here");
    mine["reply_to"] = json!("1");
    r.core.outbox.post(&parent, "", &target, mine).unwrap();
    assert_eq!(out(&target), before + 1);
    let said = r.core.steer_words("resume", &him()).await.unwrap();
    assert!(
        said.ends_with("While it was paused:\n- ℹ️ FYI · the tide turned\n- a reef was seen"),
        "{said}"
    );
    assert_eq!(
        out(crate::outbox::OPERATOR_TARGET),
        0,
        "said once, never posted"
    );
    r.model.gate.add_permits(2);
    ends(&r, &task).await;
}

#[tokio::test]
async fn one_task_is_paused_let_go_and_stopped_by_its_title() {
    let mut r = counting();
    let (_, task) = started(&mut r).await;
    assert!(
        r.core
            .steer_words("pause the music", &him())
            .await
            .is_none(),
        "no such task"
    );
    let said = r
        .core
        .steer_words("pause tide count", &him())
        .await
        .unwrap();
    assert!(said.starts_with("⏸️ Paused: \"Tide count\""), "{said}");
    // Everything held over it leaves it as he had it.
    r.core
        .steer_words("pause everything", &him())
        .await
        .unwrap();
    let said = r.core.steer_words("resume", &him()).await.unwrap();
    assert!(
        said.contains("Still paused, each by itself: \"Tide count\""),
        "{said}"
    );
    assert!(r.core.runner.task_paused(&task.session_id));
    // One let go by itself while everything is held.
    r.core
        .steer_words("pause everything", &him())
        .await
        .unwrap();
    let said = r
        .core
        .steer_words("resume tide count", &him())
        .await
        .unwrap();
    assert!(said.starts_with("▶️ Going on"), "{said}");
    assert!(!r.core.runner.task_paused(&task.session_id));
    let said = r.core.steer_words("stop tide count", &him()).await.unwrap();
    assert!(said.starts_with("⏹️ Stopped"), "{said}");
    assert_eq!(exec(&r.core, &task.id).state, ExecState::Cancelled);
}

/// The act is his: a guest, an agent's process and a task's turn do nothing; a model he asked does it at once, and the
/// daemon tells him.
#[tokio::test]
async fn it_is_his_alone_and_a_model_he_asks_does_it_at_once() {
    let mut r = counting();
    let (parent, task) = started(&mut r).await;
    let guest = Answerer {
        label: "discord:777".into(),
        surface: Surface::Discord,
        discord: Some(theseus_protocol::DiscordOrigin {
            user_id: "777".into(),
            channel_id: "9001".into(),
            guild_id: Some("7".into()),
        }),
        agent: None,
    };
    let agent = Answerer {
        agent: Some("claude".into()),
        ..him()
    };
    for who in [guest, agent] {
        assert!(r.core.steer_words("pause everything", &who).await.is_none());
    }
    assert!(!r.core.work_held().on);
    turn(&r.core, &parent, "HOLD all you are at, would you").await;
    assert!(r.core.work_held().on && r.core.runner.task_paused(&task.session_id));
    let told = |t: &str| {
        let all = posts(&r.core, "notice");
        all.iter().any(|p| {
            crate::outbox::body_of(p)["text"]
                .as_str()
                .is_some_and(|x| x.contains(t))
        })
    };
    assert!(told("Everything is paused."));
    turn(&r.core, &parent, "RESUME it all").await;
    assert!(!r.core.work_held().on && told("▶️ Going on"));
    r.model.gate.add_permits(2);
    ends(&r, &task).await;
}

#[tokio::test]
async fn a_tasks_own_model_cannot_hold_or_let_go() {
    let mut r = rig_of(("task_hold", json!({"act": "pause"})), 1.5, 1);
    let (_, task) = started(&mut r).await;
    r.model.gate.add_permits(2);
    ends(&r, &task).await;
    assert!(!r.core.work_held().on);
}

/// Seen live on 2026-12-31: a task of $12 spent $50, told of at each multiple.
#[tokio::test]
async fn at_twice_its_budget_a_task_is_held_with_one_question() {
    // About $0.30 a call, of a budget of ten cents.
    let mut r = rig_of(("proc_run", json!({"argv": ["true"]})), 0.1, 30_000);
    let (_, task) = started(&mut r).await;
    r.model.gate.add_permits(1);
    let asked = || exec(&r.core, &task.id).budget.question;
    until("the task asks", || asked().is_some()).await;
    until("its turn ends", || {
        exec(&r.core, &task.id).state == ExecState::Waiting
    })
    .await;
    assert_eq!(child_calls(&r), 1);
    assert!(
        r.core.runner.held_itself(&task.session_id),
        "and all below it with it"
    );
    let q = asked().unwrap();
    let a = r.core.kernel.action(&q).unwrap().unwrap();
    let card = r.core.question_request(&a, None).unwrap().unwrap();
    assert!(
        card.reason.contains("twice its budget, and is paused"),
        "{}",
        card.reason
    );
    assert_eq!(posts(&r.core, "card").len(), 1);
    // A plain resume is no answer to it; his yes with a sum is.
    let said = r
        .core
        .steer_words("resume tide count", &him())
        .await
        .unwrap();
    assert!(said.contains("waits on your answer"), "{said}");
    r.model.gate.add_permits(1);
    r.core
        .confirm_action(&q, true, Some("$20"), "test")
        .unwrap();
    ends(&r, &task).await;
    assert_eq!(exec(&r.core, &task.id).budget.limit_micros, 20_000_000);
}
