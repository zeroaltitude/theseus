//! The engine that carries Theseus's tasks to an end (issue 167, `project/drive.rs`), on a whole daemon with a scripted model:
//! what starts, what does not, how a run's end ends its task, and that no task is left that nothing moves.

use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use theseus_protocol::method;
use theseus_protocol::plan::{PlanAct, PlanActParams, PlanActResult};
use theseus_protocol::stage::{Stage, TaskStage};
use theseus_protocol::tasks::{TaskRecord, TaskState};

use crate::approval::{Answerer, Surface};
use crate::project::doing::{self, Doing};
use crate::provider::Scripted;
use crate::task_graph as graph;
use crate::tests_tasks::{answers_a_call, first_user, parent_session, rig, Rig};

/// What the runs do: each closes its task so, or says nothing of it.
pub(crate) type Says = Arc<Mutex<&'static str>>;

/// The id in a run's brief.
fn told_id(brief: &str) -> String {
    let at = brief.find("it is tsk_").expect("the brief names its task") + 6;
    brief[at..]
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .next()
        .unwrap()
        .to_string()
}

/// A daemon whose conversation makes the call in `asks` once, and whose runs say of their task what `says` holds.
pub(crate) fn carrying(auto: bool, asks: Value, says: Says) -> Rig {
    rig(
        move |req| {
            let first = first_user(req);
            if answers_a_call(req) {
                return Scripted::text("Done with that.");
            }
            if !first.contains("Carry this task") {
                return Scripted::tools("", &[("t_ask", "task_create", asks.clone())]);
            }
            let id = told_id(&first);
            let close = |outcome: &str, note: &str| {
                let one = json!({"identity": "seen", "note": note});
                let shown = match outcome {
                    "done" => json!([one, one]),
                    _ => json!([one]),
                };
                let close = json!({"id": id, "version": 1, "outcome": outcome, "evidence": shown});
                Scripted::tools("", &[("t_close", "task_close", close)])
            };
            match *says.lock().unwrap() {
                "done" => close("done", "all six lit"),
                "failed" => close("failed", "the site did not answer"),
                "needs" => {
                    let patch = json!({"needs": "the key to the boathouse"});
                    let it = json!({"id": id, "version": 1, "patch": patch});
                    Scripted::tools("", &[("t_needs", "task_update", it)])
                }
                _ => Scripted::text("I looked at the buoys."),
            }
        },
        move |c| {
            if auto {
                c.tasks.start = crate::config::Start::Auto;
            }
        },
    )
}

/// Waits for `is`; else says what the runs were told and what stands.
pub(crate) async fn until(r: &Rig, what: &str, is: impl Fn() -> bool) {
    for _ in 0..1000 {
        if is() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let l = r.core.task_list(Default::default()).unwrap();
    let mut said = String::new();
    for t in &l.tasks {
        for (_, n) in r.core.store.session_nodes(&t.task_id).unwrap() {
            said.push_str(&format!("{:?}\n", n.body));
        }
    }
    let kept: Vec<_> = (l.records.iter())
        .filter_map(|t| doing::get(&r.core.store, &t.id).unwrap())
        .collect();
    panic!("not so in 10 s: {what}\n{:#?}\n{kept:#?}\n{said}", l.stages);
}

pub(crate) fn says(what: &'static str) -> Says {
    Arc::new(Mutex::new(what))
}

fn cli() -> Answerer {
    Answerer {
        label: "the CLI".into(),
        surface: Surface::Cli,
        discord: None,
        agent: None,
    }
}

pub(crate) async fn act(r: &Rig, act: Value) -> Result<PlanActResult, String> {
    let act: PlanAct = serde_json::from_value(act).unwrap();
    let done = r.core.project_act(&PlanActParams::of(act), cli()).await;
    done.map_err(|e| e.message)
}

/// The owner's own hand.
pub(crate) async fn his(r: &Rig, a: Value) -> PlanActResult {
    act(r, a.clone())
        .await
        .unwrap_or_else(|e| panic!("{a}: {e}"))
}

/// A task he wrote down himself, whose it is left open.
pub(crate) async fn written(r: &Rig, title: &str) -> TaskRecord {
    let add = json!({"do": "add", "to": "inbox", "title": title, "acceptance": ["it is lit"]});
    his(r, add).await.changed.remove(0)
}

pub(crate) fn task(r: &Rig, id: &str) -> TaskRecord {
    graph::get(&r.core.store, id).unwrap().unwrap()
}

pub(crate) fn runs(r: &Rig, id: &str) -> usize {
    let all = graph::all(&r.core.store).unwrap();
    let under = |t: &&TaskRecord| t.session.is_some() && t.parent.as_deref() == Some(id);
    all.iter().filter(under).count()
}

pub(crate) fn stands(r: &Rig, id: &str) -> TaskStage {
    let l = r.core.task_list(Default::default()).unwrap();
    l.stages
        .get(id)
        .cloned()
        .unwrap_or_else(|| panic!("{id} has no stage"))
}

pub(crate) fn news(r: &Rig) -> Vec<String> {
    let c = r.core.project_changes(&Default::default()).unwrap().changes;
    c.iter()
        .map(theseus_protocol::plan::PlanChange::said)
        .collect()
}

pub(crate) fn keep(r: &Rig, id: &str, how: impl FnOnce(&mut Doing)) {
    let mut d = doing::get(&r.core.store, id).unwrap().unwrap_or_default();
    how(&mut d);
    let rec = doing::record(id, &d).unwrap();
    r.core.store.append(&[rec]).unwrap();
}

pub(crate) fn put(r: &Rig, id: &str, how: impl FnOnce(&mut TaskRecord)) {
    let mut t = task(r, id);
    how(&mut t);
    r.core.store.append(&[graph::record(&t).unwrap()]).unwrap();
}

/// He says it at his own desk, in a private conversation.
pub(crate) async fn he_says(r: &Rig, session: &str, words: &str) {
    let at_desk =
        crate::tests_m3::surface("sock#1", Surface::Cli).behind(crate::peer_proc::Behind::Owner);
    let p = json!({"session_id": session, "input": words});
    crate::tests_m3::rpc_as(&r.core, at_desk, method::TURN_SUBMIT, p)
        .await
        .unwrap();
}

/// KEY: what he asks for in his own words is done with no press: written down, run, closed with what shows it, told with
/// Undo; and an Undo opens it again and starts nothing.
#[tokio::test(flavor = "multi_thread")]
async fn what_he_asks_for_is_carried_to_its_end() {
    let asks =
        json!({"title": "Light the buoys", "owner": "theseus", "acceptance": ["all six are lit"]});
    let r = carrying(true, asks, says("done"));
    let s = parent_session(&r.core);
    he_says(&r, &s, "light the buoys, please").await;
    let done = || {
        let all = graph::all(&r.core.store).unwrap();
        let t = all
            .iter()
            .find(|t| t.title == "Light the buoys" && t.session.is_none());
        t.filter(|t| t.state == TaskState::Done)
            .map(|t| t.id.clone())
    };
    until(&r, "the task is done", || done().is_some()).await;
    let id = done().unwrap();
    let t = task(&r, &id);
    let shown = |t: &TaskRecord| {
        t.evidence
            .iter()
            .any(|e| e.note.as_deref() == Some("all six lit"))
    };
    assert!(shown(&t), "{:?}", t.evidence);
    assert_eq!((runs(&r, &id), stands(&r, &id).stage), (1, Stage::Done));
    let all = r
        .core
        .project_changes(&theseus_protocol::plan::ChangesParams {
            all: true,
            session: None,
        });
    let told = all.unwrap().changes;
    let end = told
        .iter()
        .find(|c| c.said().contains("is done"))
        .expect("he is told of the end");
    let post = end.post.as_deref().expect("where he asked for it, too");
    let post = r.core.kernel.outbox_action(post).unwrap().unwrap();
    assert!(format!("{post:?}").contains("is done"), "{post:?}");
    his(&r, json!({"do": "undo", "id": end.undo()})).await;
    let v = stands(&r, &id);
    assert_eq!((v.stage, v.asks), (Stage::Blocked, true), "{v:?}");
    r.core.drive();
    assert_eq!(runs(&r, &id), 1, "taking an end back starts nothing");
    // The run's report waits before his next message: the turn is his all the same, and his word is his word.
    he_says(&r, &s, "and light them again, please").await;
    let again = || {
        let all = graph::all(&r.core.store).unwrap();
        let mut two = all.into_iter().filter(|t| t.session.is_none());
        two.any(|t| t.id != id && t.title == "Light the buoys" && t.state == TaskState::Done)
    };
    until(&r, "the second is done, with no press", again).await;
}

/// A Theseus that lacks one of the four things it needs takes no task: a run would only wait, and use up the task's tries.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_taken_while_one_of_the_four_things_is_lacking() {
    let r = rig(
        |_| Scripted::text("I looked at the buoys."),
        |c| c.lacks = Some("Theseus is not set up".into()),
    );
    let id = written(&r, "Light the buoys").await.id;
    // His yes is kept, and the act looks at the tasks at once, as every act does.
    his(&r, json!({"do": "start", "ids": [id], "budget_usd": 4.0})).await;
    r.core.drive();
    assert_eq!(runs(&r, &id), 0);
    assert!(!doing::all(&r.core.store)
        .unwrap()
        .get(&id)
        .is_some_and(|d| d.at_work().is_some()));
}

/// KEY: two tries out of one budget and no third; then the task has failed, says why, and asks once. His word tries again.
#[tokio::test(flavor = "multi_thread")]
async fn a_task_that_does_not_hold_is_tried_twice_and_then_failed() {
    let how = says("failed");
    let r = carrying(true, json!({}), how.clone());
    let id = written(&r, "Ask the harbour's site").await.id;
    let started = his(&r, json!({"do": "start", "ids": [id], "budget_usd": 4.0})).await;
    assert!(
        started.said.contains("Theseus's to do now"),
        "{}",
        started.said
    );
    until(&r, "it has failed", || {
        task(&r, &id).state == TaskState::Failed
    })
    .await;
    assert_eq!(runs(&r, &id), 2);
    let v = stands(&r, &id);
    assert_eq!(v.line, "Failed: the site did not answer");
    assert!(v.asks && !v.offers.is_empty(), "{v:?}");
    assert!(
        news(&r).iter().any(|n| n.contains("failed")),
        "{:?}",
        news(&r)
    );
    let d = doing::get(&r.core.store, &id).unwrap().unwrap();
    assert_eq!((d.tries, d.budget_micros), (2, Some(4_000_000)));
    // The second run was told what went wrong with the first.
    let briefs: Vec<String> = (r.model.requests.lock().unwrap().iter())
        .map(first_user)
        .filter(|b| b.contains("An earlier try ended without it: the site did not answer"))
        .collect();
    assert!(!briefs.is_empty());
    *how.lock().unwrap() = "done";
    // Given again with no sum, it keeps the one it had.
    let again = his(&r, json!({"do": "start", "ids": [id]})).await;
    assert!(again.said.contains("with a budget of $4"), "{}", again.said);
    until(&r, "it is done", || task(&r, &id).state == TaskState::Done).await;
}

/// What only he can give is named and asked, and his answer goes into the next run; a run that says nothing of its task
/// leaves the question to him.
#[tokio::test(flavor = "multi_thread")]
async fn what_is_missing_is_asked_and_his_answer_goes_with_the_next_run() {
    let how = says("needs");
    let r = carrying(true, json!({}), how.clone());
    let id = written(&r, "Open the boathouse").await.id;
    his(&r, json!({"do": "start", "ids": [id]})).await;
    let line = |l: &'static str| {
        let (r, id) = (&r, &id);
        move || stands(r, id).line == l
    };
    until(
        &r,
        "it is asked",
        line("Blocked: it needs the key to the boathouse"),
    )
    .await;
    *how.lock().unwrap() = "";
    his(
        &r,
        json!({"do": "start", "ids": [id], "say": "It is under the mat."}),
    )
    .await;
    until(&r, "it asks", line("Theseus is back: is it done?")).await;
    let told = r
        .model
        .requests
        .lock()
        .unwrap()
        .iter()
        .any(|q| first_user(q).contains("The owner says with it: It is under the mat."));
    assert!(told, "his answer is in the brief");
    assert_eq!(runs(&r, &id), 2);
    his(&r, json!({"do": "done", "ids": [id]})).await;
    assert_eq!(stands(&r, &id).stage, Stage::Done);
}

/// KEY: what must not start by itself, each with what he is asked.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_starts_that_he_did_not_ask_for() {
    let r = carrying(
        true,
        json!({"title": "Sweep the pier", "owner": "theseus"}),
        says("done"),
    );
    let theseus = |t: &mut TaskRecord| t.owner = "theseus".into();
    let now = r.core.kernel.now_ms();
    const DAY: u64 = 86_400_000;
    // Nobody said whose.
    let unsaid = written(&r, "Paint").await.id;
    // A name in the record, and nobody's word.
    let named = written(&r, "Tar").await.id;
    put(&r, &named, theseus);
    // A word a week old and more; one that was changed since by another hand; one he paused.
    let old = written(&r, "Caulk").await.id;
    put(&r, &old, theseus);
    keep(&r, &old, |d| (d.at_ms, d.settled) = (now - 8 * DAY, true));
    let changed = written(&r, "Rig").await.id;
    put(&r, &changed, theseus);
    keep(&r, &changed, |d| {
        (d.at_ms, d.settled, d.first) = (now, true, Some(doing::CHANGED.into()));
    });
    let paused = written(&r, "Sail").await.id;
    put(&r, &paused, |t| {
        t.owner = "theseus".into();
        t.state = TaskState::Suspended;
    });
    keep(&r, &paused, |d| (d.at_ms, d.settled) = (now, true));
    r.core.drive();
    for (id, line) in [
        (&unsaid, "Yours to do, or Theseus's?"),
        (&named, doing::SHALL_IT),
        (&changed, doing::CHANGED),
    ] {
        assert_eq!((runs(&r, id), stands(&r, id).line.as_str()), (0, line));
        // Nobody's is told beside it, and waits for no answer (build 318).
        assert_eq!(stands(&r, id).asks, *id != unsaid, "{line}");
    }
    assert!(stands(&r, &old)
        .line
        .ends_with("Shall Theseus still do it?"));
    assert_eq!(stands(&r, &paused).stage, Stage::Paused);
    assert_eq!((runs(&r, &old), runs(&r, &paused)), (0, 0));
    // A turn that he did not begin asks.
    let s = parent_session(&r.core);
    crate::tests_tasks::turn(&r.core, &s, "a wake").await;
    let all = graph::all(&r.core.store).unwrap();
    let swept = all
        .iter()
        .find(|t| t.title == "Sweep the pier")
        .unwrap()
        .id
        .clone();
    r.core.drive();
    assert_eq!(
        (runs(&r, &swept), stands(&r, &swept).line.as_str()),
        (0, doing::SHALL_IT)
    );
}

/// Where Theseus asks before every start, what he asks for in words waits for his press, and the press is enough.
#[tokio::test(flavor = "multi_thread")]
async fn where_it_asks_each_time_a_press_starts_it_once() {
    let r = carrying(
        false,
        json!({"title": "Sweep the pier", "owner": "theseus"}),
        says("done"),
    );
    let s = parent_session(&r.core);
    he_says(&r, &s, "sweep the pier").await;
    let all = graph::all(&r.core.store).unwrap();
    let t = all
        .iter()
        .find(|t| t.title == "Sweep the pier")
        .unwrap()
        .clone();
    r.core.drive();
    assert_eq!(
        (runs(&r, &t.id), stands(&r, &t.id).line.as_str()),
        (0, doing::SHALL_IT)
    );
    *r.model.hold.lock().unwrap() = Some("Carry this task".into());
    his(&r, json!({"do": "start", "ids": [t.id]})).await;
    let again = act(&r, json!({"do": "start", "ids": [t.id]})).await;
    assert!(again.unwrap_err().contains("works on"), "pressed twice");
    assert_eq!(runs(&r, &t.id), 1);
    // The other doors to the same work are shut.
    let all = graph::all(&r.core.store).unwrap();
    let it = all.iter().find(|x| x.id == t.id).unwrap();
    assert!(crate::project::planned::takes_a_run(it).is_err());
    r.model.gate.add_permits(100);
}

/// KEY: a date and another task are waited for, and then it is ready by itself; one that waits for what will not be done asks.
#[tokio::test(flavor = "multi_thread")]
async fn what_it_waited_for_makes_it_ready() {
    let r = carrying(true, json!({}), says("done"));
    let (chart, buoy) = (written(&r, "Chart").await.id, written(&r, "Buoy").await.id);
    for t in [&chart, &buoy] {
        his(&r, json!({"do": "mine", "ids": [t]})).await;
    }
    let after = |id: &str| json!({"do": "edit", "id": id, "patch": {"waits_for": [chart]}});
    let lamp = written(&r, "Lamp").await.id;
    his(&r, after(&lamp)).await;
    his(&r, json!({"do": "start", "ids": [lamp]})).await;
    assert_eq!(
        (runs(&r, &lamp), stands(&r, &lamp).line.as_str()),
        (0, "Blocked by “Chart”")
    );
    his(&r, json!({"do": "done", "ids": [chart]})).await;
    until(&r, "the lamp is lit", || {
        task(&r, &lamp).state == TaskState::Done
    })
    .await;
    // Dead: it is asked, and never waited for in vain.
    let bell = written(&r, "Bell").await.id;
    let rope = written(&r, "Rope").await.id;
    let bell_waits = json!({"do": "edit", "id": bell, "patch": {"waits_for": [buoy, rope]}});
    his(&r, bell_waits).await;
    his(&r, json!({"do": "start", "ids": [bell]})).await;
    his(&r, json!({"do": "drop", "ids": [buoy, rope]})).await;
    // One answer lets go of the one it was asked about, and of no other; without a name, of none.
    for (without, title) in [(None, "Buoy"), (Some(&buoy), "Buoy"), (Some(&rope), "Rope")] {
        let v = stands(&r, &bell);
        let line = format!("Blocked: “{title}” won't be done. Go on without it?");
        assert_eq!((v.line, v.asks, runs(&r, &bell)), (line, true, 0));
        let press = json!({"do": "start", "ids": [bell], "without": without});
        his(&r, press).await;
    }
    until(&r, "the bell", || task(&r, &bell).state == TaskState::Done).await;
    // A date: nothing before it, and a run once it has come, also where the daemon was down then.
    let horn = written(&r, "Horn").await.id;
    his(
        &r,
        json!({"do": "edit", "id": horn, "patch": {"due": "in 3d"}}),
    )
    .await;
    his(&r, json!({"do": "start", "ids": [horn]})).await;
    assert_eq!(
        (runs(&r, &horn), stands(&r, &horn).stage),
        (0, Stage::Scheduled)
    );
    put(&r, &horn, |t| t.due_at_ms = Some(t.created_at_ms));
    r.core.plans_settled().await;
    until(&r, "the horn", || task(&r, &horn).state == TaskState::Done).await;
}

/// KEY (the owner, 2027-01-01: "all we need here is working"): while Theseus does a task of his, that is work, once, wherever it is
/// counted; and when it has ended the task tells of it, and not its run too.
#[tokio::test(flavor = "multi_thread")]
async fn the_run_of_his_task_is_work_until_it_ends() {
    use theseus_protocol::stage::Pill;
    use theseus_protocol::work::shelf::Shelf;
    let r = carrying(true, json!({}), says("done"));
    let id = written(&r, "Moor").await.id;
    r.core.push.ensure(&r.core).await.unwrap();
    *r.model.hold.lock().unwrap() = Some("Carry this task".into());
    his(&r, json!({"do": "start", "ids": [id]})).await;
    let list = || {
        let p = theseus_protocol::TaskListParams {
            needs: true,
            ..Default::default()
        };
        r.core.task_list(p).unwrap()
    };
    let begun = || list().at_work.iter().any(|w| w.pill == Pill::Working);
    until(&r, "its run has begun", begun).await;
    let working = || r.core.push.status_short().working;
    until(&r, "`theseus status` counts it", || working() == 1).await;
    let l = list();
    let run = &l.tasks[0];
    let at_work: Vec<_> = l.at_work.iter().map(|w| (&w.id, w.pill)).collect();
    assert_eq!(at_work, [(&run.task_id, Pill::Working)], "one entry");
    assert_eq!(run.shelf, Some(Shelf::InFlight));
    assert_eq!(l.stages[&id].run.as_ref(), Some(&run.task_id));
    let said = r.core.work_now().await;
    assert!(said.starts_with("**Running: 1 task**"), "{said}");
    r.model.gate.add_permits(100);
    until(&r, "the end", || task(&r, &id).state == TaskState::Done).await;
    until(&r, "its run is over", || working() == 0).await;
    let l = list();
    let listed = (l.shelves[&id], l.tasks[0].shelf);
    assert_eq!(listed, (Shelf::Done, Some(Shelf::Agents)));
}

/// He alone pauses; what its run comes to meanwhile is worked in when he resumes it.
#[tokio::test(flavor = "multi_thread")]
async fn a_paused_task_stands_until_he_resumes_it() {
    let r = carrying(true, json!({}), says("done"));
    let id = written(&r, "Moor").await.id;
    *r.model.hold.lock().unwrap() = Some("Carry this task".into());
    his(&r, json!({"do": "start", "ids": [id]})).await;
    until(&r, "its run is at work", || {
        stands(&r, &id).stage == Stage::InProgress
    })
    .await;
    his(&r, json!({"do": "pause", "ids": [id]})).await;
    let v = stands(&r, &id);
    assert_eq!(v.stage, Stage::Paused);
    assert!(v.line.starts_with("Paused since "), "{}", v.line);
    r.model.gate.add_permits(100);
    let run = doing::get(&r.core.store, &id)
        .unwrap()
        .unwrap()
        .run
        .unwrap();
    assert!(r.core.runner.task_paused(&run), "its run is held with it");
    r.core.drive();
    assert_eq!(task(&r, &id).state, TaskState::Suspended);
    his(&r, json!({"do": "resume", "ids": [id]})).await;
    until(&r, "it goes on to its end", || {
        task(&r, &id).state == TaskState::Done
    })
    .await;
    assert_eq!(runs(&r, &id), 1);
}

/// A stop between: a run that ended and was not worked in, and one that is gone, are found by the next look.
#[tokio::test(flavor = "multi_thread")]
async fn what_a_stop_cut_off_is_found_at_the_next_look() {
    let r = carrying(true, json!({}), says("done"));
    let id = written(&r, "Sound the depth").await.id;
    his(&r, json!({"do": "start", "ids": [id]})).await;
    until(&r, "it is done", || task(&r, &id).state == TaskState::Done).await;
    // As if the stop came after the run's end and before the task's.
    put(&r, &id, |t| t.state = TaskState::Accepted);
    keep(&r, &id, |d| d.settled = false);
    r.core.plans_settled().await;
    until(&r, "it is found", || task(&r, &id).state == TaskState::Done).await;
    assert_eq!(runs(&r, &id), 1);
    let lost = written(&r, "Lost").await.id;
    put(&r, &lost, |t| t.owner = "theseus".into());
    keep(&r, &lost, |d| {
        (d.at_ms, d.run, d.settled) = (r.core.kernel.now_ms(), Some("ses_gone".into()), false);
    });
    r.core.drive();
    let v = stands(&r, &lost);
    assert_eq!(v.line, "Its run was stopped. Go on with it?");
    assert!(v.asks && runs(&r, &lost) == 0);
}

/// KEY: the date of a task that is his reminds him, once, in Home; it follows the task, and goes with it.
#[tokio::test(flavor = "multi_thread")]
async fn a_dated_task_of_his_reminds_him() {
    let r = carrying(true, json!({}), says("done"));
    let id = written(&r, "Buy milk").await.id;
    his(&r, json!({"do": "mine", "ids": [id]})).await;
    his(
        &r,
        json!({"do": "edit", "id": id, "patch": {"due": "in 3d"}}),
    )
    .await;
    let wake = |id: &str| {
        let all = r.core.kernel.pending_wakes().unwrap();
        let of = crate::project::remind::due_id(id);
        all.into_iter().find(|(_, w)| w.id == of).map(|(_, w)| w)
    };
    let w = wake(&id).expect("a reminder is set");
    assert_eq!(
        (w.note.as_str(), Some(w.due_at_ms)),
        ("⚑ Buy milk", task(&r, &id).due_at_ms)
    );
    assert_eq!(stands(&r, &id).stage, Stage::Scheduled);
    let done = his(&r, json!({"do": "done", "ids": [id]})).await;
    assert!(wake(&id).is_none(), "what is done reminds of nothing");
    his(&r, json!({"do": "undo", "id": done.undo.unwrap()})).await;
    assert!(wake(&id).is_some(), "taken back, it reminds again");
    // Theseus's is when it starts, and reminds nobody.
    his(&r, json!({"do": "start", "ids": [id]})).await;
    assert!(wake(&id).is_none());
}

/// KEY: a date said in chat waits for its day; what is shown before a start is what starts, and nothing else does; and while a
/// run works, its task stays what it was told.
#[tokio::test(flavor = "multi_thread")]
async fn what_was_agreed_is_what_runs() {
    let asks = json!({"title": "Ring the harbour office", "owner": "theseus", "due": "in 3d",
                      "budget_usd": 0.25, "acceptance": ["they answered"]});
    let r = carrying(true, asks, says("done"));
    let s = parent_session(&r.core);
    he_says(
        &r,
        &s,
        "on Saturday, ring the harbour office, for a quarter at most",
    )
    .await;
    let all = graph::all(&r.core.store).unwrap();
    let ring = all
        .iter()
        .find(|t| t.title == "Ring the harbour office")
        .expect("written down");
    assert_eq!(
        (runs(&r, &ring.id), stands(&r, &ring.id).stage),
        (0, Stage::Scheduled)
    );
    let kept = doing::get(&r.core.store, &ring.id).unwrap().unwrap();
    assert_eq!(kept.budget_micros, Some(250_000), "the figure he named");
    assert_eq!(kept.asked_in.as_ref(), Some(&s), "its end is told there");
    // Shown at one version, changed, and pressed: nothing starts.
    let t = written(&r, "Tar the hull").await;
    let look = json!({"act": {"do": "start", "ids": [t.id]}, "look": true});
    let look: PlanActParams = serde_json::from_value(look).unwrap();
    let shown = r.core.project_act(&look, cli()).await.unwrap();
    assert!(shown.brief.unwrap().contains("# Tar the hull"));
    assert_eq!(task(&r, &t.id).version, t.version, "a look changes nothing");
    his(
        &r,
        json!({"do": "edit", "id": t.id, "patch": {"title": "Sink the hull"}}),
    )
    .await;
    let mut press =
        PlanActParams::of(serde_json::from_value(json!({"do": "start", "ids": [t.id]})).unwrap());
    press.versions = shown
        .changed
        .iter()
        .map(|x| (x.id.clone(), x.version))
        .collect();
    let said = r.core.project_act(&press, cli()).await.unwrap_err().message;
    assert!(said.contains("changed since you looked"), "{said}");
    // At work, it is changed by nobody, given to nobody, and its start is not taken back.
    *r.model.hold.lock().unwrap() = Some("Carry this task".into());
    let started = his(&r, json!({"do": "start", "ids": [t.id]})).await;
    until(&r, "its run is at work", || {
        stands(&r, &t.id).stage == Stage::InProgress
    })
    .await;
    for a in [
        json!({"do": "edit", "id": t.id, "patch": {"title": "Raise the hull"}}),
        json!({"do": "mine", "ids": [t.id]}),
        json!({"do": "done", "ids": [t.id]}),
        json!({"do": "undo", "id": started.undo.unwrap()}),
    ] {
        assert!(act(&r, a.clone()).await.is_err(), "{a}");
    }
    assert_eq!(task(&r, &t.id).owner, "theseus");
    // A run that is not its own is held where it is shown, and by no press on the task.
    let own = doing::get(&r.core.store, &t.id).unwrap().unwrap();
    keep(&r, &t.id, |d| d.run = None);
    assert_eq!(stands(&r, &t.id).offers, []);
    let said = act(&r, json!({"do": "pause", "ids": [t.id]})).await;
    assert!(said.unwrap_err().contains("pause or stop that run itself"));
    keep(&r, &t.id, |d| *d = own);
    // A hold on its run, from wherever, is a pause of the task, and so is its end.
    let run = doing::get(&r.core.store, &t.id)
        .unwrap()
        .unwrap()
        .run
        .unwrap();
    for (method, state) in [
        (method::TASK_PAUSE, TaskState::Suspended),
        (method::TASK_RESUME, TaskState::Accepted),
    ] {
        let at_desk = crate::tests_m3::surface("sock#1", Surface::Cli)
            .behind(crate::peer_proc::Behind::Owner);
        let p = json!({"task": run});
        crate::tests_m3::rpc_as(&r.core, at_desk, method, p)
            .await
            .unwrap();
        assert_eq!(task(&r, &t.id).state, state, "{method}");
        assert_eq!(
            r.core.runner.task_paused(&run),
            state == TaskState::Suspended
        );
    }
    r.model.gate.add_permits(100);
}

/// KEY: more than a task gets anyway is the figure he named, in the words of this turn; he is told of it beside whose it is.
/// And what is shown twice shows one line of what done means.
#[tokio::test(flavor = "multi_thread")]
async fn a_larger_budget_is_his_to_name() {
    let asks = json!({"title": "Dredge", "owner": "theseus", "due": "in 3d", "budget_usd": 40,
                      "acceptance": ["it is deep", "it is wide"]});
    let r = carrying(true, asks, says("done"));
    let find = || {
        let all = graph::all(&r.core.store).unwrap();
        all.into_iter().find(|t| t.title == "Dredge")
    };
    let s = parent_session(&r.core);
    for words in [
        "dredge the harbour",
        "dredge the harbour for $5, not $40",
        "dredge the harbour, and look into the charge for $40",
        "dredge the harbour; which $40 charge matters most?",
    ] {
        he_says(&r, &s, words).await;
        assert!(find().is_none(), "{words}: no task at that price");
    }
    he_says(&r, &s, "dredge the harbour, for $40 at most").await;
    let id = find().expect("written down").id;
    let told = news(&r).join(" ");
    assert!(
        told.contains("and Theseus's to do on ") && told.contains(", with a budget of $40"),
        "{told}"
    );
    his(
        &r,
        json!({"do": "edit", "id": id, "patch": {"due": "none"}}),
    )
    .await;
    until(&r, "it asks", || {
        stands(&r, &id).line == "Theseus is back: is it done?"
    })
    .await;
}

/// A step a conversation left is paused, given away and taken by one press each; and what the run of a task writes or starts is
/// named in no place that others read, wherever it hangs.
#[tokio::test(flavor = "multi_thread")]
async fn a_loose_step_takes_every_answer_and_a_runs_words_stay_private() {
    let r = carrying(true, json!({"title": "Sound the bell"}), says("done"));
    let s = parent_session(&r.core);
    crate::tests_tasks::turn(&r.core, &s, "a wake").await;
    let all = graph::all(&r.core.store).unwrap();
    let bell = all
        .iter()
        .find(|t| t.title == "Sound the bell")
        .unwrap()
        .id
        .clone();
    assert_eq!(
        stands(&r, &bell).stage,
        Stage::InProgress,
        "its conversation is at it"
    );
    for (a, stage) in [
        ("pause", Stage::Paused),
        ("resume", Stage::Blocked),
        ("mine", Stage::WithYou),
    ] {
        his(&r, json!({"do": a, "ids": [bell]})).await;
        assert_eq!(stands(&r, &bell).stage, stage, "{a}");
    }
    his(&r, json!({"do": "start", "ids": [bell]})).await;
    until(&r, "it is done", || {
        task(&r, &bell).state == TaskState::Done || runs(&r, &bell) > 0
    })
    .await;
    let all = graph::all(&r.core.store).unwrap();
    let run = all
        .iter()
        .find(|t| t.session.is_some() && t.parent.as_deref() == Some(&bell))
        .unwrap();
    let mut step = all.iter().find(|t| t.id == bell).unwrap().clone();
    step.id = "tsk_step".into();
    step.parent = None;
    step.origin.session = run.session.clone().unwrap();
    let seen = crate::project::planned::unplanned(all.iter().cloned().chain([step]).collect());
    assert!(
        seen.iter().all(|t| t.id != "tsk_step" && t.id != run.id),
        "{seen:?}"
    );
}
