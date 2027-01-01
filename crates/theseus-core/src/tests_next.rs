//! What comes next (issue 157), on a whole daemon with a scripted model: a project from which Theseus takes the next task by
//! itself, what it does not take, the budget it keeps to; what is open, next and late; what is said once; and what a closed
//! project lets go of.

use serde_json::{json, Value};
use theseus_protocol::next::{NextAsk, NextParams};
use theseus_protocol::stage::Stage;
use theseus_protocol::tasks::{TaskRecord, TaskState};

use crate::project::{doing, more, told};
use crate::task_graph as graph;
use crate::tests_drive::{act, carrying, he_says, his, news, put, runs, says, stands, task, until};
use crate::tests_tasks::{parent_session, Rig};

const DAY: u64 = 86_400_000;

async fn project(r: &Rig, title: &str) -> String {
    let made = his(r, json!({"do": "new", "title": title})).await;
    made.changed[0].id.clone()
}

async fn add(r: &Rig, to: &str, title: &str, more: Value) -> String {
    let mut a = json!({"do": "add", "to": to, "title": title, "acceptance": ["it is lit"]});
    for (k, v) in more.as_object().into_iter().flatten() {
        a[k] = v.clone();
    }
    his(r, a).await.changed[0].id.clone()
}

async fn take(r: &Rig, project: &str, usd: f64, at_once: u32) -> String {
    let a = json!({"do": "take", "id": project, "budget_usd": usd, "at_once": at_once});
    his(r, a).await.said
}

fn titles(r: &Rig, ask: NextAsk, project: Option<&str>) -> Vec<String> {
    let p = NextParams {
        ask,
        project: project.map(Into::into),
        limit: None,
    };
    let rows = r.core.project_next(&p).unwrap().rows;
    rows.into_iter().map(|x| x.title).collect()
}

fn done(r: &Rig, id: &str) -> bool {
    task(r, id).state == TaskState::Done
}

/// When the first run under `id` was opened.
fn begun(r: &Rig, id: &str) -> u64 {
    let all = graph::all(&r.core.store).unwrap();
    let run = |t: &&TaskRecord| t.session.is_some() && t.parent.as_deref() == Some(id);
    let mut at: Vec<u64> = all.iter().filter(run).map(|t| t.created_at_ms).collect();
    at.sort_unstable();
    at[0]
}

/// KEY: he lets a project have Theseus take its next task by itself: they are done one after another in the order of what comes
/// next, and what is his own, what has a start to come and what is in another project stays.
#[tokio::test(flavor = "multi_thread")]
async fn a_project_has_its_tasks_taken_one_after_another() {
    let r = carrying(false, json!({}), says("done"));
    let harbour = project(&r, "Harbour survey").await;
    let pier = project(&r, "Pier").await;
    let last = add(&r, &harbour, "Paint", json!({"priority": "later"})).await;
    let second = add(&r, &harbour, "Rope", json!({})).await;
    let first = add(&r, &harbour, "Lamp", json!({"priority": "first"})).await;
    let mine = add(&r, &harbour, "Oars", json!({"owner": "owner"})).await;
    let not_yet = add(&r, &harbour, "Buoys", json!({"start": "in 3d"})).await;
    let other = add(&r, &pier, "Planks", json!({})).await;
    r.core.drive();
    let ids = [&last, &second, &first, &mine, &not_yet, &other];
    assert!(
        ids.iter().all(|id| runs(&r, id) == 0),
        "off until he says so"
    );
    assert_eq!(
        titles(&r, NextAsk::Next, Some(&harbour)),
        ["Lamp", "Rope", "Oars", "Paint"]
    );
    let said = take(&r, &harbour, 20.0, 1).await;
    assert_eq!(
        said,
        "“Harbour survey” is worked on by Theseus by itself now, 1 task at a time, for up to $20 in all."
    );
    until(&r, "the three are done", || {
        [&first, &second, &last].iter().all(|id| done(&r, id))
    })
    .await;
    assert!(begun(&r, &first) <= begun(&r, &second) && begun(&r, &second) <= begun(&r, &last));
    assert!([&mine, &not_yet, &other].iter().all(|id| runs(&r, id) == 0));
    assert_eq!(stands(&r, &mine).stage, Stage::WithYou);
    assert_eq!(stands(&r, &not_yet).stage, Stage::Scheduled);
    let kept = doing::get(&r.core.store, &first).unwrap().unwrap();
    assert_eq!(kept.taken.map(|t| t.project), Some(harbour.clone()));
    // What came of it may land (issue 334), and it is no request of his for anything else.
    let run = kept.run.unwrap();
    let nodes = r.core.store.session_nodes(&run).unwrap();
    let turn = nodes.iter().rev().find_map(|(_, n)| n.turn_id.clone());
    let (s, turn) = (&r.core.store, turn.unwrap());
    assert!(crate::exchange::cause::given(s, &run, &turn));
    assert!(!crate::exchange::cause::owners(s, &run, &turn));
    assert_eq!(
        kept.budget_micros,
        Some(5_000_000),
        "a task gets what a task gets"
    );
    // What he adds by his own hand is taken too; what stops it is one word.
    let more = add(&r, &harbour, "Flag", json!({})).await;
    until(&r, "it is done as well", || done(&r, &more)).await;
    his(&r, json!({"do": "take", "id": harbour})).await;
    let after = add(&r, &harbour, "Bell", json!({})).await;
    assert_eq!((runs(&r, &after), stands(&r, &after).unsaid), (0, true));
}

/// One at a time is one at a time: while a task of the project has a run at work, also one that he holds, no other is taken.
#[tokio::test(flavor = "multi_thread")]
async fn so_many_at_once_and_no_more() {
    let how = says("needs");
    let r = carrying(false, json!({}), how.clone());
    let harbour = project(&r, "Harbour survey").await;
    let a = add(&r, &harbour, "Lamp", json!({})).await;
    let b = add(&r, &harbour, "Rope", json!({})).await;
    take(&r, &harbour, 20.0, 1).await;
    // The first ends by asking for something: that is no work, and the next is taken.
    until(&r, "both have asked", || {
        [&a, &b]
            .iter()
            .all(|id| stands(&r, id).line.contains("the key"))
    })
    .await;
    assert_eq!((runs(&r, &a), runs(&r, &b)), (1, 1));
    // Held as at work: nothing is opened beside it.
    let c = {
        let mut d = doing::get(&r.core.store, &a).unwrap().unwrap();
        d.settled = false;
        d.left = None;
        r.core
            .store
            .append(&[doing::record(&a, &d).unwrap()])
            .unwrap();
        put(&r, &a, |t| t.state = TaskState::Suspended);
        add(&r, &harbour, "Bell", json!({})).await
    };
    r.core.drive();
    assert_eq!(runs(&r, &c), 0);
    let v = stands(&r, &c);
    assert_eq!(
        (v.stage, v.asks, v.line.as_str()),
        (
            Stage::Ready,
            false,
            "Ready, Theseus takes it in its turn in “Harbour survey”"
        )
    );
}

/// KEY: what must not be taken: a task that a model wrote down, one it reworded, moved or gave another start after his yes, one
/// that had ended, and one whose end he took back. Each asks him, as it would without the project.
#[tokio::test(flavor = "multi_thread")]
async fn a_project_takes_only_what_he_said_yes_to() {
    let asks = json!({"title": "Sound the bell", "parent": "inbox"});
    let r = carrying(false, asks, says("done"));
    let harbour = project(&r, "Harbour survey").await;
    let s = parent_session(&r.core);
    he_says(&r, &s, "note that the bell should be sounded").await;
    let noted = || {
        let all = graph::all(&r.core.store).unwrap();
        all.iter()
            .find(|t| t.title == "Sound the bell")
            .map(|t| t.id.clone())
    };
    until(&r, "it is noted", || noted().is_some()).await;
    let noted = noted().unwrap();
    // The project's budget comes after what stands in it is changed, so that nothing starts meanwhile.
    let reworded = add(&r, &harbour, "Lamp", json!({})).await;
    let moved = add(&r, "inbox", "Rope", json!({})).await;
    let earlier = add(&r, &harbour, "Paint", json!({"start": "in 3d"})).await;
    let ended = add(&r, &harbour, "Flag", json!({})).await;
    let undone = add(&r, &harbour, "Oars", json!({"start": "in 3d"})).await;
    let takes = json!({"do": "take", "id": harbour, "budget_usd": 20.0});
    let held = add(&r, &harbour, "Held", json!({"start": "in 3d"})).await;
    // His yes, then nothing of it left to start: all wait for a day to come but the ones that are changed below.
    let far = |id: &str| json!({"do": "edit", "id": id, "patch": {"start": "in 3d"}});
    for id in [&reworded, &ended] {
        his(&r, far(id)).await;
    }
    his(&r, takes).await;
    r.core.drive();
    // By another hand than his, each of them.
    let hand = crate::project::acts::Hand {
        by: "Theseus".into(),
        turn: Some(("ses_other".into(), "turn_other".into())),
        ..Default::default()
    };
    let other = |a: Value| {
        let act = serde_json::from_value(a).unwrap();
        r.core.act_by(&act, &hand).unwrap();
    };
    other(json!({"do": "edit", "id": reworded, "patch": {"title": "Buy a lamp", "start": "none"}}));
    other(json!({"do": "move", "ids": [moved, noted], "to": harbour}));
    other(json!({"do": "edit", "id": earlier, "patch": {"start": "none"}}));
    his(&r, json!({"do": "done", "ids": [ended]})).await;
    his(&r, json!({"do": "reopen", "ids": [ended]})).await;
    his(
        &r,
        json!({"do": "edit", "id": ended, "patch": {"start": "none"}}),
    )
    .await;
    let u = his(&r, json!({"do": "done", "ids": [undone]})).await.undo;
    his(&r, json!({"do": "undo", "id": u})).await;
    his(
        &r,
        json!({"do": "edit", "id": undone, "patch": {"start": "none"}}),
    )
    .await;
    r.core.drive();
    for id in [&noted, &reworded, &moved, &earlier, &ended, &undone] {
        let v = stands(&r, id);
        assert_eq!(
            (runs(&r, id), v.unsaid),
            // What a conversation noted is Theseus's own by default, and is not asked about (build 318).
            (0, *id != noted),
            "{}: {}",
            task(&r, id).title,
            v.line
        );
    }
    assert_eq!(stands(&r, &held).stage, Stage::Scheduled);
    // His own hand on it is a yes that goes with the task.
    his(
        &r,
        json!({"do": "edit", "id": held, "patch": {"start": "none", "title": "Hold the line"}}),
    )
    .await;
    until(&r, "it is taken and done", || done(&r, &held)).await;
}

/// KEY: only his own hand turns it on, and the same press twice is one budget.
#[tokio::test(flavor = "multi_thread")]
async fn only_his_own_hand_gives_a_project_a_budget() {
    let r = carrying(false, json!({}), says("done"));
    let harbour = project(&r, "Harbour survey").await;
    let hand = crate::project::acts::Hand {
        by: "Theseus".into(),
        there: true,
        turn: Some(("ses_other".into(), "turn_other".into())),
        ..Default::default()
    };
    let take = json!({"do": "take", "id": harbour, "budget_usd": 3.0});
    let act_ = serde_json::from_value(take.clone()).unwrap();
    let no = r.core.act_by(&act_, &hand).unwrap_err().to_string();
    assert!(no.contains("Only the owner"), "{no}");
    let mut p = theseus_protocol::plan::PlanActParams::of(act_);
    p.key = Some("one press".into());
    let cli = || crate::approval::Answerer {
        label: "the CLI".into(),
        surface: crate::approval::Surface::Cli,
        discord: None,
        agent: None,
    };
    r.core.project_act(&p, cli()).await.unwrap();
    let first = more::get(&r.core.store, &harbour).unwrap().takes.unwrap();
    r.core.project_act(&p, cli()).await.unwrap();
    assert_eq!(
        more::get(&r.core.store, &harbour).unwrap().takes,
        Some(first)
    );
    for bad in [
        json!({"do": "take", "id": harbour, "budget_usd": 0.0}),
        json!({"do": "take", "id": harbour, "budget_usd": 3.0, "at_once": 0}),
        json!({"do": "take", "id": harbour, "budget_usd": 3.0, "at_once": 99}),
    ] {
        assert!(act(&r, bad.clone()).await.is_err(), "{bad}");
    }
}

/// KEY: the budget is a promise. What is spent of it is kept apart from every act; what is left bounds the next task; with too
/// little left nothing is taken, no task asks, and the project says so once. A new budget starts at nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_projects_budget_is_kept_to_and_said_once() {
    let r = carrying(false, json!({}), says("done"));
    let harbour = project(&r, "Harbour survey").await;
    take(&r, &harbour, 8.0, 1).await;
    let grant = more::get(&r.core.store, &harbour).unwrap().takes.unwrap();
    let spent = |micros: u64| {
        let rec = more::pot_record(&grant.id, micros).unwrap();
        r.core.store.append(&[rec]).unwrap();
    };
    spent(5_500_000);
    let a = add(&r, &harbour, "Lamp", json!({})).await;
    until(&r, "it is done", || done(&r, &a)).await;
    let d = doing::get(&r.core.store, &a).unwrap().unwrap();
    assert_eq!(d.budget_micros, Some(2_500_000), "no more than is left");
    spent(7_600_000);
    let b = add(&r, &harbour, "Rope", json!({})).await;
    let v = stands(&r, &b);
    assert_eq!(
        (runs(&r, &b), v.stage, v.asks, v.line.as_str()),
        (
            0,
            Stage::Blocked,
            false,
            "Blocked: the budget of “Harbour survey” is used up"
        )
    );
    let owed = || {
        let words = r.core.plan_owed_words().unwrap();
        words.iter().map(|w| w.kind).collect::<Vec<_>>()
    };
    assert_eq!(owed(), [told::Kind::UsedUp]);
    let l = r.core.project_list(&Default::default()).unwrap().projects;
    let line = &l[0].takes.as_ref().unwrap().line;
    assert!(
        line.contains("$7.60 of $8.00 spent") && line.contains("used up"),
        "{line}"
    );
    take(&r, &harbour, 6.0, 1).await;
    until(&r, "the new budget takes it", || done(&r, &b)).await;
    assert!(owed().is_empty());
}

/// "What is open", "what is next", "what is late": the one order, his own first, with what waits left out of what is next.
#[tokio::test(flavor = "multi_thread")]
async fn what_is_open_next_and_late_is_answered_from_the_records() {
    let r = carrying(false, json!({}), says("done"));
    let harbour = project(&r, "Harbour survey").await;
    let rope = add(&r, &harbour, "Rope", json!({})).await;
    let lamp = add(&r, &harbour, "Lamp", json!({"waits_for": [rope]})).await;
    let paint = add(&r, &harbour, "Paint", json!({"priority": "first"})).await;
    let milk = add(&r, "inbox", "Milk", json!({"owner": "owner"})).await;
    add(&r, &paint, "Scrape", json!({})).await;
    // A part comes before its whole can be begun.
    assert_eq!(titles(&r, NextAsk::Next, None), ["Rope", "Milk", "Scrape"]);
    assert_eq!(titles(&r, NextAsk::Open, Some("inbox")), ["Milk"]);
    let all = ["Paint", "Rope", "Lamp", "Scrape"];
    assert_eq!(titles(&r, NextAsk::Open, Some("Harbour survey")), all);
    let said = his(&r, json!({"do": "order", "id": lamp, "before": paint})).await;
    assert_eq!(
        said.said,
        "“Lamp” is right before “Paint” in your order now."
    );
    assert_eq!(
        titles(&r, NextAsk::Open, Some(&harbour))[..2],
        ["Lamp", "Paint"]
    );
    let now = r.core.kernel.now_ms();
    put(&r, &milk, |t| t.due_at_ms = Some(now - 2 * DAY));
    put(&r, &rope, |t| t.due_at_ms = Some(now - 1000));
    let late = titles(&r, NextAsk::Late, None);
    // What was due a moment ago may be of yesterday, at midnight.
    assert!(late.first().is_some_and(|t| t == "Milk"), "{late:?}");
    let l = r.core.task_list(Default::default()).unwrap();
    assert!(l.late.contains(&milk) && l.next.contains(&lamp));
    assert_eq!(l.more[&paint].priority.map(|p| p.word()), Some("first"));
}

/// What is late or stuck is said once, in one message; what that message did not bring is said again, and so is a task that
/// changed since.
#[tokio::test(flavor = "multi_thread")]
async fn what_is_late_or_stuck_is_said_once() {
    let r = carrying(false, json!({}), says("done"));
    let milk = add(&r, "inbox", "Milk", json!({"owner": "owner"})).await;
    let rope = add(&r, "inbox", "Rope", json!({})).await;
    let fresh = add(&r, "inbox", "Lamp", json!({})).await;
    let now = r.core.kernel.now_ms();
    put(&r, &milk, |t| t.due_at_ms = Some(now - 2 * DAY));
    for id in [&rope, &fresh] {
        put(&r, id, |t| t.state = TaskState::Blocked);
    }
    // What a conversation noted for itself rests, and is no news however long.
    let noted = add(&r, "inbox", "Chain", json!({})).await;
    put(&r, &noted, |t| t.origin.by_model = true);
    assert!(stands(&r, &noted).line.contains("Theseus's own"));
    assert!(!told::stands_blocked(&r.core, &noted) && told::stands_blocked(&r.core, &rope));
    let owed = || r.core.plan_owed_words().unwrap();
    let ids = |w: &[told::Word]| w.iter().map(|w| w.id.clone()).collect::<Vec<_>>();
    assert_eq!(
        ids(&owed()),
        [milk.as_str()],
        "what is blocked now may have been so for a minute"
    );
    // The look of three days ago found the rope standing so.
    r.core
        .store
        .append(&[told::stood_since(&r.core, &[&rope], now - 3 * DAY)])
        .unwrap();
    assert_eq!(ids(&owed()), [milk.clone(), rope.clone()]);
    assert!(!ids(&owed()).contains(&fresh));
    // A message that nobody has is no word said.
    let rec = r.core.plan_words_said(&owed(), "act_nowhere").unwrap();
    r.core.store.append(&[rec]).unwrap();
    assert_eq!(owed().len(), 2);
    let text = told::words(&owed());
    let (post, more) = (r.core.outbox)
        .stage_to_operator(None, json!({"kind": "notice", "text": text}))
        .unwrap();
    let mut frame = vec![r
        .core
        .plan_words_said(&owed(), &post.correlation_id)
        .unwrap()];
    frame.extend(more);
    r.core.store.append(&frame).unwrap();
    assert!(owed().is_empty());
    // Late and told so; that it stands blocked as well is news of its own, once.
    r.core
        .store
        .append(&[told::stood_since(
            &r.core,
            &[&rope, &fresh],
            now - 5 * DAY / 2,
        )])
        .unwrap();
    assert_eq!(
        ids(&owed()),
        [rope, fresh],
        "each stands since another day than was said"
    );
}

/// KEY (review 8): that a project's budget is used up is said of the project, and not days later of each of its tasks again.
#[tokio::test(flavor = "multi_thread")]
async fn a_budget_that_is_used_up_is_said_of_the_project_alone() {
    let r = carrying(false, json!({}), says("done"));
    let harbour = project(&r, "Harbour survey").await;
    take(&r, &harbour, 5.0, 1).await;
    // All of it is spent.
    let pot = crate::project::more::get(&r.core.store, &harbour)
        .unwrap()
        .takes
        .unwrap()
        .id;
    let rec = crate::project::more::pot_record(&pot, 5_000_000).unwrap();
    r.core.store.append(&[rec]).unwrap();
    let rope = add(&r, &harbour, "Rope", json!({})).await;
    assert!(
        stands(&r, &rope).line.contains("used up"),
        "{:?}",
        stands(&r, &rope)
    );
    let owed = r.core.plan_owed_words().unwrap();
    assert_eq!(
        owed.iter().map(|w| w.id.clone()).collect::<Vec<_>>(),
        [harbour.as_str()]
    );
    assert!(!told::stands_blocked(&r.core, &rope));
    assert_eq!(
        r.core.plan_owed_words().unwrap().len(),
        1,
        "the project's word alone"
    );
}

/// A project that is closed collects nothing: the conversations under it are let go, and he is told how many.
#[tokio::test(flavor = "multi_thread")]
async fn a_closed_project_lets_its_conversations_go() {
    let r = carrying(false, json!({}), says("done"));
    let harbour = project(&r, "Harbour survey").await;
    let pier = project(&r, "Pier").await;
    let (a, b) = (parent_session(&r.core), parent_session(&r.core));
    for (s, p) in [(&a, &harbour), (&b, &pier)] {
        r.core
            .store
            .update_session(s, |rec| {
                rec.project = Some(p.clone());
                Ok(vec![])
            })
            .unwrap();
    }
    let said = his(&r, json!({"do": "close", "id": harbour, "how": "done"}))
        .await
        .said;
    assert!(
        said.contains("One conversation filed its work there"),
        "{said}"
    );
    let of = |s: &str| {
        let rec: crate::session::SessionRecord = r.core.store.get_session(s).unwrap().unwrap();
        rec.project
    };
    assert_eq!((of(&a), of(&b)), (None, Some(pier)));
}

/// KEY: a task that a turn left in the Inbox goes to the project the judge is sure of: he is told, his Undo puts it back into
/// the Inbox and leaves the task; one that he touched meanwhile, and one the judge is not sure of, stays.
#[tokio::test(flavor = "multi_thread")]
async fn a_task_is_filed_with_an_undo_of_its_own() {
    let r = carrying(false, json!({}), says("done"));
    let harbour = project(&r, "Harbour survey").await;
    let rope = add(&r, "inbox", "Rope", json!({})).await;
    let was = task(&r, &rope);
    r.core.filed_for_test("ses_talk", &was, &harbour).unwrap();
    assert_eq!(task(&r, &rope).parent.as_deref(), Some(harbour.as_str()));
    let c = r.core.project_changes(&Default::default()).unwrap().changes;
    assert_eq!(c[0].said(), "“Rope” is in “Harbour survey” now.");
    his(&r, json!({"do": "undo", "id": c[0].undo()})).await;
    let back = task(&r, &rope);
    assert_eq!(
        (back.parent.as_deref(), back.state),
        (Some("tsk_inbox"), TaskState::Accepted)
    );
    // As it was when it was asked about: he has touched it since.
    assert!(r.core.filed_for_test("ses_talk", &was, &harbour).is_err());
    assert!(news(&r).is_empty());
}

/// KEY (review 1): what a task still holds of a project's budget is let go where it waits for his word, and another is taken;
/// and what comes first goes first, whether it was given to Theseus or its project gives it.
#[tokio::test(flavor = "multi_thread")]
async fn a_task_that_waits_for_his_word_holds_no_money() {
    let r = carrying(false, json!({}), says("needs"));
    let harbour = project(&r, "Harbour survey").await;
    let a = add(&r, &harbour, "Lamp", json!({})).await;
    let b = add(&r, &harbour, "Rope", json!({})).await;
    // No more than one task's worth.
    take(&r, &harbour, 5.0, 1).await;
    until(&r, "both have asked", || {
        [&a, &b]
            .iter()
            .all(|id| stands(&r, id).line.contains("the key"))
    })
    .await;
    assert_eq!((runs(&r, &a), runs(&r, &b)), (1, 1));
}

/// KEY (review 1): only what the turn itself wrote, as it left it, is asked about for a project, and once.
#[test]
fn a_task_is_asked_about_for_the_turn_that_wrote_it() {
    use crate::project::filing::Ended;
    let q = Ended::default();
    let t = |id: &str, version, parent: &str| TaskRecord {
        id: id.into(),
        version,
        parent: Some(parent.into()),
        ..Default::default()
    };
    q.noted("ses_a", &t("tsk_new", 1, "tsk_inbox"), true);
    q.noted("ses_a", &t("tsk_new", 2, "tsk_inbox"), false);
    q.noted("ses_a", &t("tsk_old", 7, "tsk_inbox"), false);
    q.noted("ses_a", &t("tsk_moved", 1, "tsk_inbox"), true);
    q.noted("ses_a", &t("tsk_moved", 2, "tsk_harbour"), false);
    assert!(q.taken().is_empty(), "its turn is at work still");
    q.push("ses_b");
    q.push("ses_a");
    assert_eq!(
        q.taken(),
        [("ses_a".to_string(), vec![("tsk_new".to_string(), 2)])]
    );
    q.push("ses_a");
    assert!(q.taken().is_empty(), "once");
}
