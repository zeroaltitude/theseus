//! The owner steers the work from chat (`hold.rs`), through whole cores with the driver running: everything held and let
//! go in one act of the daemon's, whatever wakes a task meanwhile; quiet while it holds; through a restart; his alone.

use std::time::Duration;

use serde_json::{json, Value};
use theseus_kernel::{ExecState, Execution};

use super::{words, Act, ALL};
use crate::approval::{Answerer, Surface};
use crate::outbox::OPERATOR_TARGET;
use crate::provider::{FakeProvider, Scripted};
use crate::rpc::task_pause::tests::{restarted, restarted_on};
use crate::tests_tasks::{
    answers_a_call, arranged, exec, first_user, last_user, only_task, parent_session, posts, rig,
    turn, until, Rig, ASK,
};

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
                return Scripted::tools("", &[("t_hold", "work_hold", json!({"act": act}))]);
            }
            if last.starts_with("START") {
                let task = json!({"brief": "CHILD: count to three", "title": "Tide count", "budget_usd": budget,
                                  "arrangement": arranged()});
                return Scripted::tools("Starting it.", &[("t_task", "task_create", task)]);
            }
            Scripted::text("Fine.")
        },
        |c| c.self_improve.mode = theseus_protocol::rsi::SelfMode::Act,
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
    let is = |t: &str| words(t).map(|a| (a.act, a.what));
    for t in [
        "pause everything",
        "Pause everything.",
        "/pause",
        "pause all running tasks",
    ] {
        assert_eq!(is(t), Some((Act::Pause, ALL.into())), "{t}");
    }
    assert_eq!(is("resume"), Some((Act::Resume, ALL.into())));
    assert_eq!(is("pause 1a2b3c"), Some((Act::Pause, "1a2b3c".into())));
    assert_eq!(
        is("stop Tide count"),
        Some((Act::Stop, "Tide count".into()))
    );
    for t in [
        "stop",
        "stop everything",
        "I want to pause",
        "pause the\nrest",
        "",
    ] {
        assert_eq!(is(t), None, "{t}");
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
    let turns = || exec(&r.core, &task.id).turns;
    let before = turns();
    r.core.confirm_action(&q, false, None, "test").unwrap();
    a_while().await;
    assert_eq!(turns(), before, "no turn is taken for it");
    assert_eq!(child_calls(&r), 1, "the answer waits for the resume");
    r.core.steer_words("resume", &him()).await.unwrap();
    ends(&r, &task).await;
    assert_eq!(child_calls(&r), 2);
}

/// While it holds he asks how the work stands and what waits for him: the text says first that all is paused, it goes out,
/// and so does the card he asked for. Neither is an answer `Outbox::waits` keeps back.
#[tokio::test]
async fn while_it_holds_he_hears_how_it_stands_and_gets_the_card_he_asks_for() {
    let question =
        json!({"question": "Which tide?", "options": [{"label": "High"}, {"label": "Low"}]});
    let mut r = rig_of(("owner_ask", question), 1.5, 1);
    let (parent, task) = started(&mut r).await;
    let target = r.core.outbox.target(&parent).unwrap();
    let out = || r.core.outbox.open_for(&target).len();
    let before = out();
    let hold = r.core.steer_words("pause everything", &him()).await;
    assert!(hold.is_some());
    r.model.gate.add_permits(1);
    let waits = || r.core.pending_confirms(&task.session_id).unwrap();
    until("the task asks", || !waits().is_empty()).await;
    let q = waits()[0].correlation_id.clone();
    assert_eq!(out(), before, "the card waits for the resume");

    let now = r.core.work_now().await;
    assert!(now.starts_with("**Everything is paused since "), "{now}");
    assert!(now.contains("**Running: no task**"), "{now}");
    assert!(now.contains("**Waits for you: 1 "), "{now}");
    assert!(now.contains("may still finish"), "{now}");
    // As `/needs` asks: a card posted in the last two minutes is at the bottom still, and this one is not out.
    assert!(r.core.outbox.bring_card(&q, &target, 120_000).unwrap());
    assert_eq!(out(), before + 1, "the card he asked for is out");

    r.core.steer_words("resume", &him()).await.unwrap();
    let now = r.core.work_now().await;
    assert!(!now.contains("paused since"), "{now}");
}

/// A turn of self-improvement's own in `role`, as the loop opens one: its first call is under way.
async fn self_turn(r: &mut Rig, role: crate::rsi::roles::Role) -> tokio::task::JoinHandle<()> {
    let own = theseus_kernel::Authority {
        principal: crate::rsi::SELF_PRINCIPAL.into(),
        ..Default::default()
    };
    let p = theseus_protocol::SessionOpenParams::default();
    let in_role = |rec: &crate::session::SessionRecord| Ok(vec![role.record(&rec.session_id)?]);
    let rec = r.core.open_session_with(p, (own, None), &in_role).unwrap();
    r.core.tools.self_pr.remember_role(&rec.session_id, role);
    let core = r.core.clone();
    let runs = tokio::spawn(async move {
        turn(&core, &rec.session_id, "CHILD: self work").await;
    });
    r.entered.recv().await.unwrap();
    runs
}

/// Seen live on 2026-12-31, 20:28: a restart during the pause woke a self review and two self builds, which are
/// conversations and no tasks. Under way they stand still at their next loop, and a restart calls no model for them.
#[tokio::test]
async fn self_work_under_way_stands_still_through_a_restart_too() {
    let mut r = counting();
    let builds = self_turn(&mut r, crate::rsi::roles::Role::Builder).await;
    r.core
        .steer_words("pause everything", &him())
        .await
        .unwrap();
    r.model.gate.add_permits(2);
    a_while().await;
    assert_eq!(child_calls(&r), 1, "its next loop waits");
    let model = std::sync::Arc::new(FakeProvider::scripted(vec![Scripted::text("Built.")]));
    let again = restarted_on(&r.core, model.clone());
    tokio::spawn(crate::harness::drive(again.clone()));
    a_while().await;
    assert!(model.requests().is_empty(), "the restart woke it");
    again.steer_words("resume", &him()).await.unwrap();
    until("it goes on after the restart", || {
        !model.requests().is_empty()
    })
    .await;
    r.core.steer_words("resume", &him()).await.unwrap();
    builds.await.unwrap();
    assert_eq!(child_calls(&r), 2);
}

/// Seen live on 2026-12-31, 20:28 to 21:15: a halt stopped all but a fixer's turn, which went on for 47 minutes. A hold of
/// everything and a halt of self-improvement each hold a turn of every role at its next loop, and a restart wakes none.
#[tokio::test]
async fn a_hold_and_a_halt_hold_a_turn_of_every_self_role() {
    use crate::rsi::roles::Role;
    for role in [Role::Builder, Role::Reviewer, Role::Fixer] {
        for halt in [false, true] {
            let mut r = counting();
            let runs = self_turn(&mut r, role).await;
            match halt {
                true => drop(r.core.self_halt(&Default::default(), &him()).unwrap()),
                false => drop(
                    r.core
                        .steer_words("pause everything", &him())
                        .await
                        .unwrap(),
                ),
            }
            r.model.gate.add_permits(2);
            a_while().await;
            assert_eq!(child_calls(&r), 1, "{role:?}, halt {halt}");
            let model = std::sync::Arc::new(FakeProvider::scripted(vec![Scripted::text("On.")]));
            let again = restarted_on(&r.core, model.clone());
            tokio::spawn(crate::harness::drive(again.clone()));
            a_while().await;
            assert!(
                model.requests().is_empty(),
                "{role:?}, halt {halt}: woken by a restart"
            );
            match halt {
                true => drop(r.core.self_resume(&Default::default(), &him()).unwrap()),
                false => drop(r.core.steer_words("resume", &him()).await.unwrap()),
            }
            runs.await.unwrap();
            assert_eq!(child_calls(&r), 2, "{role:?}, halt {halt}: it goes on");
        }
    }
}

/// A wait of its own ends with the hold: the task parks at once, not when the ten minutes are over.
#[tokio::test]
async fn a_wait_of_a_held_task_ends() {
    let mut r = rig_of(("time_wait", json!({"secs": 600})), 1.5, 1);
    let (_, task) = started(&mut r).await;
    r.model.gate.add_permits(1);
    let waits = || !exec(&r.core, &task.id).outstanding.is_empty();
    until("the task waits", || child_calls(&r) == 1 && waits()).await;
    a_while().await;
    r.core
        .steer_words("pause everything", &him())
        .await
        .unwrap();
    until("the task parks", || {
        crate::task::parked_on_hold(&exec(&r.core, &task.id))
    })
    .await;
    assert_eq!(child_calls(&r), 1);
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
        .post("", "", OPERATOR_TARGET, note("ℹ️ FYI · the tide turned"))
        .unwrap();
    let before = out(&target);
    r.core
        .steer_words("pause everything", &him())
        .await
        .unwrap();
    r.core
        .outbox
        .post("", "", OPERATOR_TARGET, note("ℹ️ FYI · the tide turned"))
        .unwrap();
    r.core
        .outbox
        .post(&task.session_id, &task.id, &target, note("a reef was seen"))
        .unwrap();
    // A pursuit's line stands in his conversation and is a task's all the same.
    let mut line = note("a reef was seen");
    line["pursuit"] = json!(task.id);
    r.core.outbox.post(&parent, "", &target, line).unwrap();
    assert_eq!(out(OPERATOR_TARGET), 0);
    // What is said in his conversation is about his own turn, and goes out.
    let mine = note("⚠️ his turn failed");
    r.core.outbox.post(&parent, "", &target, mine).unwrap();
    assert_eq!(out(&target), before + 1);
    r.core.steer_words("resume", &him()).await.unwrap();
    let posts = r.core.outbox.open_for(OPERATOR_TARGET);
    let said: Vec<&str> = (posts.iter())
        .filter_map(|p| crate::outbox::body_of(p)["text"].as_str())
        .collect();
    let want = "While everything was paused:\n- ℹ️ FYI · the tide turned\n- a reef was seen";
    assert_eq!(said, [want], "said once, in one post");
    r.model.gate.add_permits(2);
    ends(&r, &task).await;
}

/// A serious alert is no note: at level 2 or lower, or for a hard signal, it goes out while all is held. Another waits.
#[tokio::test]
async fn a_serious_defcon_alert_goes_out_while_it_holds() {
    let r = counting();
    r.core
        .steer_words("pause everything", &him())
        .await
        .unwrap();
    let mut out = 0;
    for (level, hard, goes) in [
        (3, false, false),
        (2, false, true),
        (1, false, true),
        (3, true, true),
    ] {
        let alert = json!({"kind": "defcon", "text": "⚠️ DEFCON", "level": level, "hard": hard});
        r.core.outbox.post("", "", OPERATOR_TARGET, alert).unwrap();
        out += usize::from(goes);
        let now = r.core.outbox.open_for(OPERATOR_TARGET).len();
        assert_eq!(now, out, "level {level}, hard {hard}");
    }
    r.core.steer_words("resume", &him()).await.unwrap();
    let all = r.core.outbox.open_for(OPERATOR_TARGET);
    assert_eq!(all.len(), out + 1, "the one that waited is posted whole");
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
    assert!(said.contains("Still paused: \"Tide count\""), "{said}");
    assert!(r.core.runner.task_paused(&task.session_id));
    let said = r.core.steer_words("resume", &him()).await.unwrap();
    assert!(said.starts_with("▶️ Going on: \"Tide count\""), "{said}");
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
    let mut r = rig_of(("work_hold", json!({"act": "pause"})), 1.5, 1);
    let (_, task) = started(&mut r).await;
    r.model.gate.add_permits(2);
    ends(&r, &task).await;
    assert!(!r.core.work_held().on);
}

/// Seen live on 2026-12-31: a task of $12 spent $50, told of at each multiple.
#[tokio::test]
async fn at_twice_its_budget_a_task_is_held_with_one_question() {
    // About $0.45 a call, of a budget of twenty cents.
    let mut r = rig_of(("proc_run", json!({"argv": ["true"]})), 0.2, 45_000);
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
        r.core.runner.task_paused(&task.session_id),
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
    // A sum that is no more than it spent is no yes to another one: the question stays.
    let low = r.core.confirm_action(&q, true, Some("0.10"), "test");
    assert!(format!("{:#}", low.unwrap_err()).contains("is no sum it can go on with"));
    assert!(asked().is_some() && r.core.runner.task_paused(&task.session_id));
    r.core
        .confirm_action(&q, true, Some("$20"), "test")
        .unwrap();
    ends(&r, &task).await;
    assert_eq!(exec(&r.core, &task.id).budget.limit_micros, 20_000_000);
}

/// The budget page's raise withdraws the question, and the hold goes with it.
#[tokio::test]
async fn a_raise_on_the_budget_page_lets_a_task_held_at_twice_its_budget_go_on() {
    let mut r = rig_of(("proc_run", json!({"argv": ["true"]})), 0.2, 45_000);
    let (_, task) = started(&mut r).await;
    r.model.gate.add_permits(2);
    until("the task asks", || {
        let e = exec(&r.core, &task.id);
        e.budget.question.is_some() && e.state == ExecState::Waiting
    })
    .await;
    let p = theseus_protocol::ops::TaskBudgetParams {
        task: task.session_id.clone(),
        limit_usd: 20.0,
        author: None,
        discord: None,
    };
    let me = crate::test_support::owner_cli();
    r.core.task_budget(&p, &me).unwrap();
    ends(&r, &task).await;
}
