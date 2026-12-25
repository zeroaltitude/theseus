//! A task given to a named running task or panel (issue 157, `project/given.rs`), on a whole daemon with a scripted model: it
//! hears of it once, closes it or hands it back, and whatever ends without it gives it back to the owner.

use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use theseus_protocol::method;
use theseus_protocol::plan_more::TakersResult;
use theseus_protocol::stage::Stage;
use theseus_protocol::tasks::TaskState;

use crate::approval::Surface;
use crate::content::{ContentFlags, Flag, ItemKind, Label};
use crate::project::acts::Hand;
use crate::project::doing;
use crate::provider::Scripted;
use crate::session::SessionRecord;
use crate::task_message::{all, pending, GIVEN, GIVEN_BACK};
use crate::tests_drive::{act, his, news, stands, task, until, written};
use crate::tests_m3::{rpc_as, surface};
use crate::tests_tasks::{answers_a_call, first_user, last_user, rig, Rig};

/// What the run does with the task it is given: the call, by its tool's wire name and its input.
type Does = Arc<Mutex<Option<(&'static str, Value)>>>;

/// A daemon whose runs sleep for an hour, and, told that they are given a task, make the call in `does`.
fn harbour(does: Does) -> Rig {
    rig(
        move |req| {
            let last = last_user(req);
            if last.contains("Go on.") || last.contains("Make the call") {
                if let Some((tool, input)) = does.lock().unwrap().take() {
                    return Scripted::tools("", &[("t_given", tool, input)]);
                }
            }
            if answers_a_call(req) || !first_user(req).contains("Carry this task") {
                return Scripted::text("Waiting for the tide.");
            }
            let sleep = json!({"after": "1h", "note": "the tide"});
            Scripted::tools("", &[("t_wake", "wake_at", sleep)])
        },
        |c| c.tasks.start = crate::config::Start::Auto,
    )
}

/// The session of a run of "Paint the buoys", asleep between two turns.
async fn asleep(r: &Rig) -> String {
    sleeps(r, "Paint the buoys").await
}

async fn sleeps(r: &Rig, title: &str) -> String {
    let id = written(r, title).await.id;
    his(r, json!({"do": "start", "ids": [id], "budget_usd": 4.0})).await;
    let run = || {
        let run = doing::get(&r.core.store, &id).unwrap()?.run?;
        let exec = run.replacen("ses_", "exe_", 1);
        let e = r.core.kernel.execution(&exec).unwrap()?;
        (e.wakes.len() == 1 && e.state == theseus_kernel::ExecState::Waiting).then_some(run)
    };
    until(r, "the run sleeps", || run().is_some()).await;
    run().unwrap()
}

async fn give(r: &Rig, id: &str, to: &str) -> theseus_protocol::plan::PlanActResult {
    his(r, json!({"do": "give", "ids": [id], "to": to})).await
}

fn waiting(r: &Rig, run: &str, kind: &str) -> usize {
    let m = pending(&r.core.store, run).unwrap();
    m.iter().filter(|m| m.kind == kind).count()
}

async fn goes_on(r: &Rig, run: &str) {
    crate::tests_check::turn(&r.core, run, "Go on.").await;
}

async fn stop(r: &Rig, run: &str) {
    let short = crate::task::short(run);
    r.core.task_cancel_by(&short, "test").await.unwrap();
}

/// KEY: given to a running task by its name, the task says who has it; that run hears of it once, with the labels of where its
/// words came from; and what it closes is done, told with Undo, and is no news to the run that closed it.
#[tokio::test(flavor = "multi_thread")]
async fn a_running_task_hears_of_it_once_and_closes_it() {
    let does: Does = Arc::default();
    let r = harbour(does.clone());
    let run = asleep(&r).await;
    let id = written(&r, "Order the rope").await.id;
    // Its words came from Home, which holds a label.
    let home = r.core.home().unwrap().session_id;
    let mut rec: SessionRecord = r.core.store.get_session(&home).unwrap().unwrap();
    let mut flags = ContentFlags::default();
    flags.raise(Label {
        flag: Flag::Confidential,
        node: None,
        kind: ItemKind::ToolResult,
        source: "a letter".into(),
        confidence: 0.9,
        band: theseus_judge::band::Band::Act,
        at_ms: 1,
        judgment: String::new(),
    });
    rec.data = Some(Box::new(flags));
    r.core.store.put_session(&home, &rec).unwrap();

    let said = give(&r, &id, "paint the buoys").await.said;
    assert_eq!(
        said,
        "\u{201c}Order the rope\u{201d} is with \u{201c}Paint the buoys\u{201d} now."
    );
    let v = stands(&r, &id);
    assert_eq!(v.stage, Stage::InProgress);
    assert_eq!(v.line, "In progress, with \u{201c}Paint the buoys\u{201d}");
    r.core.drive();
    r.core.drive();
    assert_eq!(waiting(&r, &run, GIVEN), 1, "told once");
    // It cannot read the task: what its call needs is in the message.
    let m = pending(&r.core.store, &run).unwrap().remove(0);
    let (text, v) = (crate::task_message::node_text(&m), task(&r, &id).version);
    assert!(
        text.contains(&format!("`task_close` {id}, `version` {v},")),
        "{text}"
    );
    let no = act(&r, json!({"do": "give", "ids": [id], "to": run}))
        .await
        .unwrap_err();
    assert!(
        no.contains("has \u{201c}Order the rope\u{201d} already"),
        "{no}"
    );

    let version = task(&r, &id).version;
    let shown = json!([{"identity": "seen", "note": "the rope is ordered"}]);
    let close = json!({"id": id, "version": version, "outcome": "done", "evidence": shown});
    *does.lock().unwrap() = Some(("task_close", close));
    goes_on(&r, &run).await;
    until(&r, "it is closed", || {
        task(&r, &id).state == TaskState::Done
    })
    .await;
    assert!(
        news(&r).iter().any(|n| n.contains("is done")),
        "{:?}",
        news(&r)
    );
    let of: SessionRecord = r.core.store.get_session(&run).unwrap().unwrap();
    let held = of
        .data
        .is_some_and(|d| d.label(Flag::Confidential).is_some());
    assert!(held, "the labels came with the words");
    r.core.drive();
    let kinds: Vec<String> = (all(&r.core.store, &run).into_iter().map(|m| m.kind)).collect();
    assert_eq!(
        kinds,
        [GIVEN],
        "who closed it is not told that it has ended"
    );
    // He takes that end back: it is with the run again, which has read the first word, and hears another.
    let all_news = theseus_protocol::plan::ChangesParams {
        all: true,
        session: None,
    };
    let told = r.core.project_changes(&all_news).unwrap().changes;
    let end = told.iter().find(|c| c.said().contains("is done")).unwrap();
    his(&r, json!({"do": "undo", "id": end.undo()})).await;
    assert_eq!(stands(&r, &id).stage, Stage::InProgress);
    assert_eq!(waiting(&r, &run, GIVEN), 1, "told again");
}

/// KEY: what ends without closing it gives it back: it is the owner's again, he is told in one line, and it is not told twice.
#[tokio::test(flavor = "multi_thread")]
async fn what_ends_without_it_gives_it_back() {
    let r = harbour(Arc::default());
    let run = asleep(&r).await;
    let id = written(&r, "Order the rope").await.id;
    give(&r, &id, &run).await;
    stop(&r, &run).await;
    r.core.drive();
    let v = stands(&r, &id);
    assert_eq!((v.stage, v.line.as_str()), (Stage::WithYou, "Yours"));
    r.core.drive();
    let told: Vec<String> = (crate::tests_tasks::posts(&r.core, "notice").iter())
        .map(|a| format!("{a:?}"))
        .filter(|a| a.contains("is still open"))
        .collect();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("Order the rope") && told[0].contains("yours again"));
    // It can be given to nobody that has ended.
    let no = act(&r, json!({"do": "give", "ids": [id], "to": run}))
        .await
        .unwrap_err();
    assert!(no.contains("No task and no panel is running"), "{no}");
}

/// KEY: he takes it back by saying that he does it, by an Undo, or by ending it, and the run hears that too; a run can hand it
/// back itself.
#[tokio::test(flavor = "multi_thread")]
async fn it_is_taken_back_and_handed_back() {
    let does: Does = Arc::default();
    let r = harbour(does.clone());
    let run = asleep(&r).await;
    let id = written(&r, "Order the rope").await.id;
    let given = give(&r, &id, &run).await;
    his(&r, json!({"do": "undo", "id": given.undo.unwrap()})).await;
    assert_eq!(stands(&r, &id).line, "Yours to do, or Theseus's?");
    assert_eq!(waiting(&r, &run, GIVEN_BACK), 1);
    give(&r, &id, &run).await;
    let mine = his(&r, json!({"do": "mine", "ids": [id]})).await.said;
    assert_eq!(mine, "\u{201c}Order the rope\u{201d} is yours to do again.");
    assert_eq!(stands(&r, &id).stage, Stage::WithYou);
    assert_eq!(
        (waiting(&r, &run, GIVEN), waiting(&r, &run, GIVEN_BACK)),
        (2, 2)
    );
    give(&r, &id, &run).await;
    his(&r, json!({"do": "drop", "ids": [id]})).await;
    assert_eq!(waiting(&r, &run, GIVEN_BACK), 3);
    // The run says that it cannot.
    let other = written(&r, "Order the tar").await.id;
    give(&r, &other, &run).await;
    let version = task(&r, &other).version;
    let back = json!({"id": other, "version": version, "patch": {"owner": "owner"}});
    *does.lock().unwrap() = Some(("task_update", back));
    goes_on(&r, &run).await;
    until(&r, "it is his", || {
        stands(&r, &other).stage == Stage::WithYou
    })
    .await;
    r.core.drive();
    let back = all(&r.core.store, &run).into_iter();
    let back = back.filter(|m| m.kind == GIVEN_BACK).count();
    assert_eq!(back, 3, "what it did itself it is not told");
}

/// KEY: a run that claims what it was given holds it against others, and not against him: he takes it back all the same, and
/// where the run ends its hold ends too.
#[tokio::test(flavor = "multi_thread")]
async fn its_hold_is_no_hindrance_to_him() {
    let does: Does = Arc::default();
    let r = harbour(does.clone());
    let run = asleep(&r).await;
    let id = written(&r, "Order the rope").await.id;
    let claims = || async {
        give(&r, &id, &run).await;
        let version = task(&r, &id).version;
        *does.lock().unwrap() = Some(("task_claim", json!({"id": id, "version": version})));
        goes_on(&r, &run).await;
        until(&r, "it is claimed", || task(&r, &id).claim.is_some()).await;
    };
    claims().await;
    his(&r, json!({"do": "mine", "ids": [id]})).await;
    assert_eq!(stands(&r, &id).line, "Yours");
    claims().await;
    // Another cannot take it meanwhile.
    let cfg = &r.core.cfg;
    let known = (&r.core.store, &*r.core.kernel);
    let kept = |s: &str| crate::project::given::kept_for(cfg, known, &id, s);
    assert!(kept("ses_other").is_some_and(|w| w.contains("Paint the buoys")));
    assert_eq!(kept(&run), None);
    let back = his(&r, json!({"do": "mine", "ids": [id]})).await;
    his(&r, json!({"do": "undo", "id": back.undo.unwrap()})).await;
    assert_eq!(stands(&r, &id).stage, Stage::InProgress, "it has it again");
    stop(&r, &run).await;
    r.core.drive();
    assert_eq!(stands(&r, &id).line, "Yours");
}

/// KEY: an Undo of the giving takes the run's hold with it.
#[tokio::test(flavor = "multi_thread")]
async fn an_undo_takes_its_hold_too() {
    let does: Does = Arc::default();
    let r = harbour(does.clone());
    let run = asleep(&r).await;
    let id = written(&r, "Order the rope").await.id;
    let given = give(&r, &id, &run).await;
    let version = task(&r, &id).version;
    *does.lock().unwrap() = Some(("task_claim", json!({"id": id, "version": version})));
    goes_on(&r, &run).await;
    until(&r, "it is claimed", || task(&r, &id).claim.is_some()).await;
    his(&r, json!({"do": "undo", "id": given.undo.unwrap()})).await;
    assert!(task(&r, &id).claim.is_none());
    his(&r, json!({"do": "done", "ids": [id]})).await;
    assert_eq!(stands(&r, &id).stage, Stage::Done);
}

/// KEY: whom it is never offered to: a run that could not close it, and one that another program started.
#[tokio::test(flavor = "multi_thread")]
async fn who_cannot_take_one_is_not_listed() {
    use theseus_protocol::work::card::{Started, StartedBy};
    let r = harbour(Arc::default());
    let (reads, agents, own) = (
        sleeps(&r, "Read the log").await,
        sleeps(&r, "Write the log").await,
        sleeps(&r, "Draw the chart").await,
    );
    let only = [String::from("fs.read")];
    let agent = Started::new(StartedBy::Agent, Some("claude".into()));
    r.core
        .store
        .append(&[
            crate::tool_allow::task_record(&reads, &only).unwrap(),
            crate::started::record(&agents, &agent).unwrap(),
        ])
        .unwrap();
    let there = r.core.given_look(|l| l.takers()).unwrap();
    let there: Vec<&str> = there.iter().map(|g| g.to.as_str()).collect();
    assert_eq!(there, [own.as_str()]);
}

/// KEY: who gives one away, and to whom: he alone, in person; to a run that goes on, and never to one whose words others read.
#[tokio::test(flavor = "multi_thread")]
async fn who_gives_one_away_and_to_whom() {
    let r = harbour(Arc::default());
    let run = asleep(&r).await;
    let id = written(&r, "Order the rope").await.id;
    let no = |a: Value| {
        let r = &r;
        async move { act(r, a).await.unwrap_err() }
    };
    let given = |to: &str| json!({"do": "give", "ids": [id], "to": to});
    let said = no(given("the harbour master")).await;
    assert!(
        said.contains("Running now: \u{201c}Paint the buoys\u{201d}"),
        "{said}"
    );
    // A run does not get the task it is the run of.
    let paint = doing::all(&r.core.store).unwrap();
    let paint = paint.keys().next().unwrap().clone();
    let said = no(json!({"do": "give", "ids": [paint], "to": run})).await;
    assert!(said.contains("already"), "{said}");
    // Theseus by itself, with nobody there.
    let alone = Hand {
        by: "Theseus".into(),
        turn: Some(("ses_talk".into(), "trn_1".into())),
        ..Hand::default()
    };
    let act_of = serde_json::from_value(given(&run)).unwrap();
    let e = r.core.act_by(&act_of, &alone).unwrap_err();
    assert!(format!("{e:#}").contains("Only the owner gives"), "{e:#}");
    // Whom there is, for his own terminal, and for no agent's.
    let at = |how| surface("sock#1", Surface::Cli).behind(how);
    let own = at(crate::peer_proc::Behind::Owner);
    let list = rpc_as(&r.core, own, method::PROJECT_TAKERS, json!({})).await;
    let list: TakersResult = serde_json::from_value(list.unwrap()).unwrap();
    let names: Vec<&str> = list.takers.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["Paint the buoys"]);
    // Where others read, nothing of his is told.
    let above: SessionRecord = r.core.store.get_session(&run).unwrap().unwrap();
    let above = above.task.unwrap().parent_session;
    r.core
        .outbox
        .bind_place("discord:channel:77", &above)
        .unwrap();
    let said = no(given(&run)).await;
    assert!(said.contains("No task and no panel is running"), "{said}");
    his(&r, json!({"do": "pause", "ids": [id]})).await;
    assert!(
        no(given(&run)).await.contains("No task"),
        "nobody is there to take it"
    );
}

/// What a run has cannot be paused under it, and Theseus's own is taken from it by nobody's name.
#[tokio::test(flavor = "multi_thread")]
async fn what_a_run_has_is_not_paused_under_it() {
    let r = harbour(Arc::default());
    let run = asleep(&r).await;
    let id = written(&r, "Order the rope").await.id;
    give(&r, &id, &run).await;
    let no = act(&r, json!({"do": "pause", "ids": [id]}))
        .await
        .unwrap_err();
    assert!(no.contains("take it back first"), "{no}");
    // To have Theseus do it takes it back too.
    his(&r, json!({"do": "start", "ids": [id], "budget_usd": 2.0})).await;
    until(&r, "its own run is open", || {
        crate::tests_drive::runs(&r, &id) == 1
    })
    .await;
    r.core.drive();
    assert_eq!(waiting(&r, &run, GIVEN_BACK), 1);
}

/// KEY: of a panel one role hears of it: the first at work that checks nobody; when that has ended, the next; and when the panel
/// has ended, it is the owner's again. The panel is listed once, and its roles are not.
#[tokio::test(flavor = "multi_thread")]
async fn of_a_panel_one_role_at_a_time_hears_of_it() {
    use crate::task_panel::{put, Panel, Role, Run};
    let r = harbour(Arc::default());
    let (checker, writer, second) = (
        sleeps(&r, "Read the log").await,
        sleeps(&r, "Write the log").await,
        sleeps(&r, "Draw the chart").await,
    );
    let role = |name: &str, check_of: Option<&str>| Role {
        name: name.into(),
        brief: name.into(),
        profile: None,
        arrangement: None,
        may_message: vec![],
        after: vec![],
        check_of: check_of.map(Into::into),
    };
    let run = |role: &str, session: &str| Run {
        role: role.into(),
        round: 1,
        session: session.into(),
        execution: session.replacen("ses_", "exe_", 1),
    };
    let mut p = Panel {
        id: "act_reef".into(),
        title: "Reef survey".into(),
        session: "ses_talk".into(),
        rounds: 1,
        round: 1,
        roles: vec![
            role("checker", Some("writer")),
            role("writer", None),
            role("second", None),
        ],
        waves: vec![vec!["checker".into(), "writer".into(), "second".into()]],
        wave: 1,
        rerun: vec![],
        open: vec![],
        runs: vec![
            run("checker", &checker),
            run("writer", &writer),
            run("second", &second),
        ],
        verdicts: vec![],
        each_usd: 1.0,
        ended: None,
        objective: None,
    };
    put(&r.core.store, &p);
    let there = r.core.given_look(|l| l.takers()).unwrap();
    let there: Vec<String> = there.iter().map(|g| g.said()).collect();
    assert_eq!(there, ["the panel \u{201c}Reef survey\u{201d}"]);
    let id = written(&r, "Order the rope").await.id;
    give(&r, &id, "Reef survey").await;
    let heard = || [&checker, &writer, &second].map(|s| all(&r.core.store, s).len());
    assert_eq!(heard(), [0, 1, 0]);
    let line = "In progress, with the panel \u{201c}Reef survey\u{201d}";
    assert_eq!(stands(&r, &id).line, line);
    stop(&r, &writer).await;
    r.core.drive();
    assert_eq!(heard(), [0, 1, 1]);
    assert_eq!(stands(&r, &id).line, line);
    // Between two waves it is still the panel's, and nobody is told.
    stop(&r, &second).await;
    r.core.drive();
    assert_eq!((heard(), stands(&r, &id).line.as_str()), ([0, 1, 1], line));
    p.ended = Some("passed".into());
    put(&r.core.store, &p);
    r.core.drive();
    assert_eq!(stands(&r, &id).stage, Stage::WithYou);
}

/// KEY: what he changes of it after he gave it is told to the run, whole and with its version now; what changes nothing of its
/// words is not; and a call at the old version says what to do.
#[tokio::test(flavor = "multi_thread")]
async fn what_he_changes_since_is_told_again() {
    let does: Does = Arc::default();
    let r = harbour(does.clone());
    let run = asleep(&r).await;
    let id = written(&r, "Order the rope").await.id;
    give(&r, &id, &run).await;
    let old = task(&r, &id).version;
    let first = json!({"do": "edit", "id": id, "patch": {"priority": "first"}});
    his(&r, first).await;
    assert_eq!(waiting(&r, &run, crate::task_message::GIVEN_NEW), 0);
    let notes = json!({"do": "edit", "id": id, "patch": {"notes": "the blue one"}});
    his(&r, notes).await;
    let m = pending(&r.core.store, &run).unwrap();
    let [_, new] = &m[..] else { panic!("{m:?}") };
    let text = crate::task_message::node_text(new);
    assert!(
        text.contains("was changed") && text.contains("the blue one"),
        "{text}"
    );
    assert!(
        text.contains(&format!("`version` {},", task(&r, &id).version)),
        "{text}"
    );
    // It closes at the version of the first telling: refused, and told why.
    let shown = json!([{"identity": "seen", "note": "ordered"}]);
    let close = json!({"id": id, "version": old, "outcome": "done", "evidence": shown});
    *does.lock().unwrap() = Some(("task_close", close));
    goes_on(&r, &run).await;
    assert!(!task(&r, &id).state.is_closed());
    let nodes = r.core.store.session_nodes(&run).unwrap();
    let said = |w: &str| {
        nodes
            .iter()
            .any(|(_, n)| format!("{:?}", n.body).contains(w))
    };
    assert!(said("still yours to do: name that version"));
}

/// KEY: one that could not be closed is not given: with a part that is open, or waiting for another.
#[tokio::test(flavor = "multi_thread")]
async fn what_cannot_be_closed_yet_is_not_given() {
    let r = harbour(Arc::default());
    let run = asleep(&r).await;
    let id = written(&r, "Order the rope").await.id;
    let part = json!({"do": "add", "to": id, "title": "Measure the rope"});
    let part = his(&r, part).await.changed.remove(0).id;
    let given = json!({"do": "give", "ids": [id], "to": run});
    let no = act(&r, given.clone()).await.unwrap_err();
    assert!(
        no.contains("Measure the rope") && no.contains("Give those"),
        "{no}"
    );
    his(&r, json!({"do": "done", "ids": [part]})).await;
    let tar = written(&r, "Order the tar").await.id;
    let waits = json!({"do": "edit", "id": id, "patch": {"waits_for": [tar]}});
    his(&r, waits).await;
    let no = act(&r, given.clone()).await.unwrap_err();
    assert!(
        no.contains("waits for \u{201c}Order the tar\u{201d}"),
        "{no}"
    );
    his(&r, json!({"do": "done", "ids": [tar]})).await;
    his(&r, given).await;
    // A part that is put there since is in what it is told.
    his(&r, json!({"do": "add", "to": id, "title": "Cut the rope"})).await;
    let m = pending(&r.core.store, &run).unwrap();
    assert!(m.last().unwrap().text.contains("Cut the rope"), "{m:?}");
}

/// KEY: what he gave to one is not taken by another: its claim is refused, and says who has the task.
#[tokio::test(flavor = "multi_thread")]
async fn another_run_does_not_take_what_one_has() {
    let does: Does = Arc::default();
    let r = harbour(does.clone());
    let (run, other) = (asleep(&r).await, sleeps(&r, "Draw the chart").await);
    let id = written(&r, "Order the rope").await.id;
    give(&r, &id, &run).await;
    let version = task(&r, &id).version;
    *does.lock().unwrap() = Some(("task_claim", json!({"id": id, "version": version})));
    crate::tests_check::turn(&r.core, &other, "Make the call.").await;
    assert!(does.lock().unwrap().is_none(), "it was made");
    assert!(task(&r, &id).claim.is_none());
    let nodes = r.core.store.session_nodes(&other).unwrap();
    let said = nodes.iter().any(|(_, n)| {
        let text = format!("{:?}", n.body);
        text.contains("which the owner has given it to") && text.contains("Paint the buoys")
    });
    assert!(said, "the refusal says who has it");
}

/// KEY: what the run makes of it itself is no news to it: it splits the task, hears nothing of that, and closes its parts and
/// the task. A part that he puts there it is told of, with its id.
#[tokio::test(flavor = "multi_thread")]
async fn its_own_parts_are_no_news_to_it() {
    let does: Does = Arc::default();
    let r = harbour(does.clone());
    let run = asleep(&r).await;
    let id = written(&r, "Prepare the boat").await.id;
    give(&r, &id, &run).await;
    let call = |tool: &'static str, input: Value| {
        *does.lock().unwrap() = Some((tool, input));
        goes_on(&r, &run)
    };
    let v = || task(&r, &id).version;
    call(
        "task_split",
        json!({"id": id, "version": v(), "into": ["Bail it", "Rig it"]}),
    )
    .await;
    let parts = || {
        let all = crate::task_graph::all(&r.core.store).unwrap();
        let of = all
            .into_iter()
            .filter(|t| t.parent.as_deref() == Some(id.as_str()));
        of.filter(|t| !t.state.is_closed()).collect::<Vec<_>>()
    };
    assert_eq!(parts().len(), 2);
    r.core.drive();
    let kinds = || (all(&r.core.store, &run).into_iter().map(|m| m.kind)).collect::<Vec<_>>();
    assert_eq!(kinds(), [GIVEN]);
    let shown = json!([{"identity": "seen", "note": "so it is"}]);
    let close =
        |id: &str, v: u64| json!({"id": id, "version": v, "outcome": "done", "evidence": shown});
    for p in parts() {
        call("task_close", close(&p.id, p.version)).await;
    }
    r.core.drive();
    assert_eq!(
        (parts().len(), kinds().len()),
        (0, 1),
        "nothing of its own is told"
    );
    let his_part = his(&r, json!({"do": "add", "to": id, "title": "Oil the oars"})).await;
    let his_part = his_part.changed[0].id.clone();
    let m = pending(&r.core.store, &run).unwrap().remove(0);
    let text = crate::task_message::node_text(&m);
    assert!(
        text.contains(&format!("Oil the oars ({his_part}, version 1)")),
        "{text}"
    );
    call("task_close", close(&his_part, 1)).await;
    call("task_close", close(&id, v())).await;
    assert_eq!(task(&r, &id).state, TaskState::Done);
}
