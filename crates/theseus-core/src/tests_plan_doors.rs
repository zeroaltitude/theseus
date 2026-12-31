//! Every door to what the owner plans (issue 157), through the daemon: whoever comes through it, the act is done by the
//! one rule and he is told of it, or it is refused and nothing changed. And that there is no other door: a census of the
//! files that write a task's record, each with why it writes none of his.

use std::collections::BTreeMap;

use serde_json::{json, Value};
use theseus_protocol::method;
use theseus_protocol::plan::{PlanAct, PlanActParams, INBOX};
use theseus_protocol::tasks::TaskState;

use crate::approval::{Answerer, Surface};
use crate::tests_task_graph::{plan as noted, results, rig, session, turn, until, Rig};

fn cli(agent: Option<&str>) -> Answerer {
    Answerer {
        label: match agent {
            Some(a) => format!("agent:{a}"),
            None => "the CLI".into(),
        },
        surface: Surface::Cli,
        discord: None,
        agent: agent.map(Into::into),
    }
}

async fn his(r: &Rig, act: Value) -> theseus_protocol::plan::PlanActResult {
    let act: PlanAct = serde_json::from_value(act).unwrap();
    let p = PlanActParams::of(act);
    r.core.project_act(&p, cli(None)).await.unwrap()
}

/// A project with two milestones and a task, and a task in the Inbox.
async fn plan(r: &Rig) -> String {
    let new = json!({"do": "new", "title": "Harbour", "milestones": [{"title": "Spring"}]});
    let id = his(r, new).await.changed[0].id.clone();
    for (to, title) in [(id.as_str(), "Chart"), ("inbox", "Rope")] {
        his(r, json!({"do": "add", "to": to, "title": title})).await;
    }
    assert!(news(r).is_empty(), "his own acts are no news to him");
    id
}

fn news(r: &Rig) -> Vec<String> {
    let c = r.core.project_changes(&Default::default()).unwrap().changes;
    c.iter()
        .map(theseus_protocol::plan::PlanChange::said)
        .collect()
}

/// KEY: each of a model's tools, in a turn he did not begin: the record changed, and the line for him says what became of
/// it. The turns are apart, so each has a line of its own, the newest first.
#[tokio::test(flavor = "multi_thread")]
async fn each_tool_does_it_and_he_is_told() {
    let r = rig();
    let project = plan(&r).await;
    let s = session(&r.core);
    let id = |t: &str| r.by_title(t).id;
    let calls: Vec<(&str, Value, &str)> = vec![
        (
            "task_update",
            json!({"id": id("Chart"), "version": 1, "patch": {"title": "Chart it"}}),
            "“Chart” is called “Chart it” now.",
        ),
        (
            "task_update",
            json!({"id": id("Rope"), "version": 1, "patch": {"parent": project}}),
            "“Rope” is in “Harbour” now.",
        ),
        (
            "task_split",
            json!({"id": id("Chart"), "version": 2, "into": ["North", "South"]}),
            "2 tasks are added to “Harbour › Chart it”: “North”, “South”.",
        ),
        (
            "task_create",
            json!({"title": "Salt", "parent": "inbox"}),
            "“Salt” is added to the Inbox.",
        ),
        (
            "task_create",
            json!({"title": "Lit", "kind": "milestone", "parent": project, "due": "2h"}),
            "“Lit” is added to “Harbour”.",
        ),
        (
            "task_create",
            json!({"title": "Lamp", "kind": "project"}),
            "“Lamp” is a project now.",
        ),
        (
            "task_close",
            json!({"id": id("Rope"), "version": 2, "outcome": "done", "evidence": [{"identity": "seen"}]}),
            "“Rope” is done.",
        ),
        (
            "task_update",
            json!({"id": id("Rope"), "version": 3, "patch": {"reopen": true}}),
            "“Rope” is open again.",
        ),
        (
            "task_close",
            json!({"id": id("Rope"), "version": 4, "outcome": "abandoned"}),
            "“Rope” won't be done.",
        ),
    ];
    let mut told = 0;
    for (tool, input, said) in calls {
        r.calls(&[(tool, input)]);
        turn(&r.core, &s, "a wake").await;
        let (_, text) = results(&r.core, &s, &tool.replace('_', ".")).pop().unwrap();
        assert!(text.starts_with(said), "{tool}: {text}");
        assert!(text.contains("changed since you looked"), "{tool}: {text}");
        told += 1;
        let news = news(&r);
        assert_eq!((news.len(), news[0].as_str()), (told, said), "{tool}");
    }
    assert!(
        r.core.confirm_list().unwrap().is_empty(),
        "nobody was asked"
    );
    // A split used up its task's version: the same version splits nothing again.
    let chart = r.by_title("Chart it");
    assert_eq!(chart.version, 3);
    r.calls(&[(
        "task_split",
        json!({"id": chart.id, "version": 2, "into": ["North"]}),
    )]);
    let before = r.tasks().len();
    turn(&r.core, &s, "a wake").await;
    assert_eq!(r.tasks().len(), before);
    // What it showed for it is in the history as it gave it.
    let shown = &r.by_title("Rope").evidence;
    assert!(
        shown.iter().any(|e| e.identity == "seen" && e.by == s),
        "{shown:?}"
    );
}

/// KEY: with nobody there a project is not closed, and he is asked in words; in a turn his own message began it is, and one
/// press opens it again.
#[tokio::test(flavor = "multi_thread")]
async fn a_close_is_done_where_he_can_be_asked() {
    let r = rig();
    let project = plan(&r).await;
    let s = session(&r.core);
    let close = json!({"id": project, "version": 1, "outcome": "done", "open": "inbox",
                       "evidence": [{"identity": "he said so"}]});
    r.calls(&[("task_close", close.clone())]);
    turn(&r.core, &s, "a wake").await;
    let (_, text) = results(&r.core, &s, "task.close").pop().unwrap();
    assert!(text.contains("asked first"), "{text}");
    assert_eq!(r.task(&project).state, TaskState::Accepted);
    assert!(news(&r).is_empty());
    r.calls(&[("task_close", close)]);
    says(&r, &s, "close the harbour, the rest to my inbox").await;
    until("the close", || r.task(&project).state == TaskState::Done).await;
    assert_eq!(r.by_title("Chart").parent.as_deref(), Some(INBOX));
    assert_eq!(r.by_title("Spring").state, TaskState::Abandoned);
    let c = r
        .core
        .project_changes(&Default::default())
        .unwrap()
        .changes
        .remove(0);
    assert_eq!(
        c.said(),
        "“Harbour” is closed as done. “Spring” won't be done. “Chart” is in the Inbox now."
    );
    his(&r, json!({"do": "undo", "id": c.undo()})).await;
    assert_eq!(r.task(&project).state, TaskState::Accepted);
    assert_eq!(
        r.by_title("Chart").parent.as_deref(),
        Some(project.as_str())
    );
}

/// KEY: an agent's process at his terminal does what it could before, and he is told of it by its name; it takes nothing
/// back and says nothing is seen. An MCP client gets none of it.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_at_his_terminal_is_told_of_by_its_name() {
    let r = rig();
    plan(&r).await;
    let id = r.by_title("Rope").id;
    let act = |a: Value| PlanActParams::of(serde_json::from_value(a).unwrap());
    let done = act(json!({"do": "done", "ids": [id]}));
    r.core
        .project_act(&done, cli(Some("claude")))
        .await
        .unwrap();
    assert_eq!(news(&r), ["“Rope” is done."]);
    let c = r
        .core
        .project_changes(&Default::default())
        .unwrap()
        .changes
        .remove(0);
    assert_eq!(c.by, "an agent (claude)");
    for no in [
        json!({"do": "undo", "id": c.id}),
        json!({"do": "seen", "changes": {(c.id.clone()): 1}}),
    ] {
        let e = r
            .core
            .project_act(&act(no), cli(Some("claude")))
            .await
            .unwrap_err();
        assert!(e.message.contains("Only the owner"), "{}", e.message);
    }
    let mut mcp = cli(None);
    mcp.surface = Surface::Mcp;
    assert!(r.core.project_act(&done, mcp).await.is_err());
    his(&r, json!({"do": "undo", "id": c.id})).await;
    assert_eq!(r.by_title("Rope").state, TaskState::Accepted);
}

/// A press asked twice, as a browser does when an answer is lost, is one task.
#[tokio::test(flavor = "multi_thread")]
async fn one_press_is_one_task() {
    let r = rig();
    let mut p = PlanActParams::of(
        serde_json::from_value(json!({"do": "add", "to": "inbox", "title": "Salt"})).unwrap(),
    );
    p.key = Some("press-1".into());
    for _ in 0..2 {
        r.core.project_act(&p, cli(None)).await.unwrap();
    }
    let again = r.core.project_act(&p, cli(None)).await.unwrap();
    assert_eq!(r.tasks().len(), 1);
    assert_eq!(again.changed[0].title, "Salt", "it is told which it is");
    assert!(again.undo.is_some(), "and can be taken back");
    // Another line sent with the same key, after an answer that was lost, is another task.
    p.act = serde_json::from_value(json!({"do": "add", "to": "inbox", "title": "Oil"})).unwrap();
    r.core.project_act(&p, cli(None)).await.unwrap();
    assert_eq!(r.tasks().len(), 2);
}

/// He writes it, at his own terminal.
async fn says(r: &Rig, session: &str, words: &str) {
    says_as(r, session, words, crate::peer_proc::Behind::Owner).await;
}

async fn says_as(r: &Rig, session: &str, words: &str, who: crate::peer_proc::Behind) {
    let p = json!({"session_id": session, "input": words});
    let from = crate::tests_m3::surface("sock#1", Surface::Cli).behind(who);
    crate::tests_m3::rpc_as(&r.core, from, method::TURN_SUBMIT, p)
        .await
        .unwrap();
}

/// What stands in his Inbox, as every surface lists it.
fn inbox(r: &crate::Core) -> Vec<String> {
    let plans = theseus_protocol::plan::Plans::from(r.task_list(Default::default()).unwrap());
    let mut v: Vec<String> = plans.inbox().iter().map(|t| t.title.clone()).collect();
    v.sort();
    v
}

/// The messages that tell him of a change, by what a press on each takes back: what each says last.
fn messages(r: &Rig) -> BTreeMap<String, Value> {
    let all = r.core.kernel.outbox_actions().unwrap();
    let mut told: Vec<_> = (all.iter())
        .filter(|a| crate::outbox::kind_of(a) == crate::project::asked::KIND)
        .collect();
    told.sort_by(|a, b| a.correlation_id.cmp(&b.correlation_id));
    let body = |a: &theseus_kernel::Action| crate::outbox::body_of(a).clone();
    let of = |b: Value| (b["undo"].as_str().unwrap().to_string(), b);
    told.into_iter().map(|a| of(body(a))).collect()
}

fn close(r: &Rig, title: &str, outcome: &str) -> (&'static str, Value) {
    let t = r.by_title(title);
    let shown = json!([{"identity": "commit:0a1b2c3d"}]);
    let call = json!({"id": t.id, "version": t.version, "outcome": outcome, "evidence": shown});
    ("task_close", call)
}

/// KEY, issue 169, the owner's own case: two tasks that a conversation wrote down for itself stand in his Inbox; he says in
/// his direct messages that both are done. One message tells him, with one Undo, and it opens both again, where they were.
#[tokio::test(flavor = "multi_thread")]
async fn two_tasks_he_calls_done_are_one_message_and_one_undo() {
    let r = rig();
    let s = session(&r.core);
    let (one, two) = ("Read the soundings", "Design the light");
    r.calls(&[noted(one), noted(two)]);
    turn(&r.core, &s, "a wake").await;
    assert_eq!(inbox(&r.core), [two, one]);
    assert!(news(&r).is_empty() && messages(&r).is_empty());

    r.calls(&[close(&r, one, "done"), close(&r, two, "done")]);
    says(&r, &s, "both of those are done").await;
    let is = |t: &str, state| r.by_title(t).state == state;
    until("both are done", || {
        is(one, TaskState::Done) && is(two, TaskState::Done)
    })
    .await;
    assert!(inbox(&r.core).is_empty());
    let said = format!("2 tasks are done: “{one}”, “{two}”.");
    let told: Vec<Value> = messages(&r).into_values().collect();
    assert_eq!(told.len(), 1, "one message: {told:?}");
    assert_eq!(told[0]["text"], said);
    let c = (r.core.project_changes(&Default::default()).unwrap()).changes;
    assert_eq!((c.len(), c[0].said()), (1, said));
    assert_eq!(told[0]["back"], c[0].undo(), "and its Undo is the turn's");
    // Beside the answer, and what was shown for each is in its history as it was given.
    let (_, text) = results(&r.core, &s, "task.close").pop().unwrap();
    assert!(
        text.contains("one Undo takes back all that this turn"),
        "{text}"
    );
    let shown = r.by_title(one).evidence;
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(shown[0].identity, "commit:0a1b2c3d");

    his(&r, json!({"do": "undo", "id": c[0].undo()})).await;
    for t in [one, two] {
        let t = r.by_title(t);
        assert_eq!((t.state, t.parent), (TaskState::Accepted, None));
    }
    assert_eq!(inbox(&r.core), [two, one]);
}

/// KEY: every way a tool has to change a task that stands in his Inbox, though a conversation wrote it down: he is told of
/// each, and it stays in that conversation's own checklist, at its number and under its name.
#[tokio::test(flavor = "multi_thread")]
async fn each_tool_tells_him_of_a_conversations_own_task_too() {
    let r = rig();
    let s = session(&r.core);
    r.calls(&[noted("Rope"), noted("Salt"), noted("Oil"), noted("Tar")]);
    turn(&r.core, &s, "a wake").await;
    let steps = || crate::task_graph::plan::items_of(&r.core.store, &s).unwrap();
    let id = |t: &str| r.by_title(t).id;
    let calls: Vec<(&str, Value, &str)> = vec![
        (
            "task_update",
            json!({"id": id("Rope"), "version": 1, "patch": {"title": "New rope"}}),
            "“Rope” is called “New rope” now.",
        ),
        (
            "task_split",
            json!({"id": id("Rope"), "version": 2, "into": ["North", "South"]}),
            "2 tasks are added to “Inbox › New rope”: “North”, “South”.",
        ),
        (
            "task_create",
            json!({"title": "West", "parent": id("Rope")}),
            "“West” is added to “Inbox › New rope”.",
        ),
        (
            "plan_step",
            json!({"index": 2, "state": "done"}),
            "“Salt” is done.",
        ),
        (
            "plan_step",
            json!({"index": 3, "state": "skipped"}),
            "“Oil” won't be done.",
        ),
        (
            "task_close",
            json!({"id": id("Tar"), "version": 1, "outcome": "abandoned"}),
            "“Tar” won't be done.",
        ),
    ];
    for (n, (tool, input, said)) in calls.into_iter().enumerate() {
        r.calls(&[(tool, input)]);
        turn(&r.core, &s, "a wake").await;
        let (_, text) = results(&r.core, &s, &tool.replacen('_', ".", 1))
            .pop()
            .or_else(|| results(&r.core, &s, tool).pop())
            .unwrap();
        assert!(text.starts_with(said), "{tool}: {text}");
        let news = news(&r);
        assert_eq!((news.len(), news[0].as_str()), (n + 1, said), "{tool}");
    }
    let titles: Vec<String> = steps().into_iter().map(|t| t.title).collect();
    assert_eq!(titles, ["New rope", "Salt", "Oil", "Tar"]);
    assert_eq!(inbox(&r.core), ["New rope", "North", "South", "West"]);
    // That it has begun is no change of the plan.
    r.calls(&[noted("Pitch")]);
    turn(&r.core, &s, "a wake").await;
    let told = news(&r).len();
    r.calls(&[("plan_step", json!({"index": 5, "state": "doing"}))]);
    turn(&r.core, &s, "a wake").await;
    let pitch = r.by_title("Pitch");
    assert_eq!(pitch.state, TaskState::InProgress);
    assert_eq!(news(&r).len(), told);
    // Whoever began it has it; when the hold runs out, its history says who had it, and lists do (issue 164).
    let on = || (r.core.task_list(Default::default()).unwrap().shelves)[&pitch.id];
    use theseus_protocol::work::shelf::Shelf;
    let held = pitch.claim.clone().unwrap();
    assert_eq!((held.session.as_str(), on()), (s.as_str(), Shelf::InFlight));
    r.core.free_expired_leases(held.until_ms);
    let pitch = r.task(&pitch.id);
    assert_eq!(pitch.left(), Some((s.as_str(), held.until_ms)));
    assert_eq!(on(), Shelf::InFlight);
}

/// A run's own step that another conversation closes is the run's still: it is closed as before, what shows it is kept, and
/// it is no news, since no list of his held it. What is his goes no other way than by the act.
#[tokio::test(flavor = "multi_thread")]
async fn a_runs_own_step_is_closed_from_elsewhere_as_before() {
    let r = rig();
    let s = session(&r.core);
    let hold = |on| {
        let held = &r.model.hold_tasks;
        held.store(on, std::sync::atomic::Ordering::SeqCst);
    };
    hold(true);
    let quote = crate::tests_task_graph::QUOTE;
    let start = json!({"brief": "Chart every buoy of the outer harbour and report the depths.",
                       "title": "Chart the harbour",
                       "arrangement": {"pieces": [{"quote": quote, "role": "objective"}]}});
    r.calls(&[("task_create", start)]);
    turn(&r.core, &s, crate::tests_task_graph::ASK).await;
    let run = r.by_title("Chart the harbour");
    let step = crate::task_graph::NewTask {
        id: "tsk_step01".into(),
        title: "Sound the bar",
        objective: String::new(),
        acceptance: vec![],
        parent: Some(run.id.clone()),
        deps: vec![],
        session: None,
        origin: theseus_protocol::tasks::TaskOrigin {
            session: run.session.clone().unwrap(),
            principal: "operator".into(),
            by_model: true,
            ..Default::default()
        },
        state: TaskState::Accepted,
    }
    .build(1);
    let step = crate::task_graph::record(&step).unwrap();
    r.core.store.append(&[step]).unwrap();
    r.calls(&[close(&r, "Sound the bar", "done")]);
    turn(&r.core, &s, "a wake").await;
    let (_, text) = results(&r.core, &s, "task.close").pop().unwrap();
    let step = r.by_title("Sound the bar");
    assert_eq!(step.state, TaskState::Done, "{text}");
    assert!(text.contains("no message with Undo"), "{text}");
    assert_eq!(step.evidence.len(), 1);
    assert!(news(&r).is_empty());
    hold(false);
}

/// KEY: what no list of his shows goes its own quiet way: an agent's conversation's own checklist. The moment he has that
/// conversation open its tasks stand in his lists, and he is told of what is done to them.
#[tokio::test(flavor = "multi_thread")]
async fn an_agents_own_checklist_is_quiet_while_no_list_of_his_shows_it() {
    use theseus_protocol::work::card::{Started, StartedBy};
    let r = rig();
    let rec = crate::session::SessionRecord::new(theseus_protocol::SessionKind::Conversation, None);
    let s = rec.session_id.clone();
    let by = Started::new(StartedBy::Agent, Some("claude".into()));
    let by = crate::started::record(&s, &by).unwrap();
    r.core.store.append(&[by]).unwrap();
    r.core.store.put_session(&s, &rec).unwrap();
    r.calls(&[noted("Lead"), noted("Line")]);
    let claude = || crate::peer_proc::Behind::Agent("claude".into());
    let done = |t: &'static str| {
        let tasks = r.tasks();
        let state = tasks.iter().find(|x| x.title == t).map(|x| x.state);
        state == Some(TaskState::Done)
    };
    says_as(&r, &s, "count the boats", claude()).await;
    until("both are noted", || r.tasks().len() == 2).await;
    assert!(inbox(&r.core).is_empty());
    r.calls(&[close(&r, "Lead", "done")]);
    says_as(&r, &s, "the lead is out", claude()).await;
    until("the first is done", || done("Lead")).await;
    assert!(news(&r).is_empty() && messages(&r).is_empty());
    r.core.bus.open(&s, "his page");
    assert_eq!(inbox(&r.core), ["Line"]);
    r.calls(&[close(&r, "Line", "done")]);
    says_as(&r, &s, "and the line", claude()).await;
    until("the second is done", || done("Line")).await;
    assert_eq!(news(&r), ["“Line” is done."]);
}

/// KEY: a turn that lists its work and ticks it off tells him nothing of that; what it leaves open stands in his Inbox, and
/// the next change of it is told.
#[tokio::test(flavor = "multi_thread")]
async fn a_turns_own_list_is_quiet_until_it_is_left_to_him() {
    use crate::provider::Scripted;
    use crate::tests_tasks::{answers_a_call, last_user, parent_session};
    let ids = |text: &str| -> Vec<String> {
        let mut v: Vec<String> = (text.match_indices("Recorded task "))
            .map(|(at, w)| {
                let rest = &text[at + w.len()..];
                rest.split(' ').next().unwrap().to_string()
            })
            .collect();
        v.dedup();
        v
    };
    let done = move |id: &str| {
        let call =
            json!({"id": id, "version": 1, "outcome": "done", "evidence": [{"identity": "seen"}]});
        ("t_9", "task_close", call)
    };
    let r = crate::tests_tasks::rig(
        move |req| {
            let last = serde_json::to_string(&req.messages.last()).unwrap();
            let made = ids(&last);
            match (answers_a_call(req), made.is_empty()) {
                (true, false) => Scripted::tools("One is done.", &[done(&made[0])]),
                (true, true) => Scripted::text("Done."),
                (false, _) if last_user(req).starts_with("tsk_") => {
                    let id = last_user(req).split(' ').next().unwrap().to_string();
                    Scripted::tools("And that.", &[done(&id)])
                }
                _ => Scripted::tools(
                    "Two steps.",
                    &[
                        ("t_1", "task_create", json!({"title": "Lead"})),
                        ("t_2", "task_create", json!({"title": "Line"})),
                    ],
                ),
            }
        },
        |_| {},
    );
    let s = parent_session(&r.core);
    let news = || {
        let c = r.core.project_changes(&Default::default()).unwrap().changes;
        c.iter().map(|c| c.said()).collect::<Vec<_>>()
    };
    turn(&r.core, &s, "sound the bar").await;
    let all = crate::task_graph::all(&r.core.store).unwrap();
    let of = |t: &str| all.iter().find(|x| x.title == t).unwrap();
    assert_eq!(of("Lead").state, TaskState::Done, "{all:?}");
    let (_, text) = results(&r.core, &s, "task.close").pop().unwrap();
    assert!(text.contains("no message with Undo"), "{text}");
    assert!(news().is_empty(), "{:?}", news());
    assert_eq!(inbox(&r.core), ["Line"]);
    turn(&r.core, &s, &format!("{} is done", of("Line").id)).await;
    assert_eq!(news(), ["“Line” is done."]);
    assert!(inbox(&r.core).is_empty());
}

/// The files that write a task's record, each with why it is no other door to what he plans.
const WRITERS: &[(&str, &str)] = &[
    (
        "project/acts.rs",
        "the one rule: every change of what is planned",
    ),
    (
        "project/review.rs",
        "the frame of the rule's own act, with the review's name in the project",
    ),
    (
        "task_graph/tools.rs",
        "`Done::row` refuses a planned record; the others write a run's own proposal",
    ),
    (
        "task_graph/lease.rs",
        "a claim that lapsed: who holds it, and nothing of the plan",
    ),
    ("task_graph/mod.rs", "makes the record; writes none"),
    ("task.rs", "a run's own record, as it opens"),
    ("rpc/retry.rs", "a run's own record, as it is tried again"),
    ("rpc/task_start.rs", "a run's own record, as he starts it"),
    ("pursuit.rs", "a run's own steps and its own end"),
    ("rsi/backlog/word.rs", "the self loop's own list"),
    ("rsi/join/joining.rs", "the self loop's own list"),
    ("rsi/join/red.rs", "the self loop's own list"),
    ("rsi/join/contribute/talk.rs", "the self loop's own list"),
    ("rsi/join/reviewing.rs", "the self loop's own list"),
    ("rsi/pr.rs", "the self loop's own list"),
    ("rsi/owner_work.rs", "the self loop's own list"),
    ("rsi/backlog.rs", "the self loop's own list"),
    ("rsi/pipeline.rs", "the self loop's own list"),
];

/// Every source that makes a task's record is in [`WRITERS`]. A new one is read first: whether it can meet a
/// planned task, and if it can, it makes an act of it.
#[test]
fn no_other_file_writes_a_tasks_record() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found: BTreeMap<String, usize> = BTreeMap::new();
    let mut dirs = vec![src.clone()];
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(d).unwrap() {
            let p = e.unwrap().path();
            let name = p.strip_prefix(&src).unwrap().display().to_string();
            if p.is_dir() {
                dirs.push(p);
            } else if name.ends_with(".rs") && !name.contains("test") {
                let code = std::fs::read_to_string(&p).unwrap();
                let here = name.starts_with("task_graph/");
                let named = |w: &str| {
                    let word = w
                        .rsplit(|c: char| !(c.is_alphanumeric() || c == '_'))
                        .next();
                    matches!(word, Some("task_graph" | "graph" | "g"))
                };
                let calls = code.split("::record(").collect::<Vec<_>>();
                let made = calls[..calls.len() - 1].iter().filter(|w| named(w)).count();
                let own = ["record(&rec)?", "record(&t)?", "record(&c.task)"];
                let own = own.iter().map(|w| code.matches(w).count()).sum::<usize>();
                let raw = code.matches("NewRecord::json(kinds::TASK").count();
                let n = made + raw + if here { own } else { 0 };
                if n > 0 {
                    found.insert(name, n);
                }
            }
        }
    }
    let listed: Vec<&str> = WRITERS.iter().map(|(f, _)| *f).collect();
    let new: Vec<&String> = found
        .keys()
        .filter(|f| !listed.contains(&f.as_str()))
        .collect();
    assert!(
        new.is_empty(),
        "these write a task's record and are not in WRITERS: {new:?}"
    );
    let gone: Vec<&&str> = listed.iter().filter(|f| !found.contains_key(**f)).collect();
    assert!(
        gone.is_empty(),
        "these are in WRITERS and write none: {gone:?}"
    );
    assert!(
        found.len() >= 10,
        "the walk found almost nothing: {found:?}"
    );
}
