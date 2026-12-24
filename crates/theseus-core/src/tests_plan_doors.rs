//! Every door to what the owner plans (issue 157), through the daemon: whoever comes through it, the act is done by the
//! one rule and he is told of it, or it is refused and nothing changed. And that there is no other door: a census of the
//! files that write a task's record, each with why it writes none of his.

use std::collections::BTreeMap;

use serde_json::{json, Value};
use theseus_protocol::method;
use theseus_protocol::plan::{PlanAct, PlanActParams, INBOX};
use theseus_protocol::tasks::TaskState;

use crate::approval::{Answerer, Surface};
use crate::tests_task_graph::{results, rig, session, turn, until, Rig};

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
    let p = json!({"session_id": s, "input": "close the harbour, the rest to my inbox"});
    let at_desk =
        crate::tests_m3::surface("sock#1", Surface::Cli).behind(crate::peer_proc::Behind::Owner);
    crate::tests_m3::rpc_as(&r.core, at_desk, method::TURN_SUBMIT, p)
        .await
        .unwrap();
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
    ("rsi/join/reviewing.rs", "the self loop's own list"),
    ("rsi/pr.rs", "the self loop's own list"),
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
