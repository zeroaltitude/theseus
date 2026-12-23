//! What is shown now and what is in a drawer, through the whole core (issue 166): who a conversation is with (issue 165),
//! and a run's own steps, which end with it (issue 164). The rule itself is tested row by row in the protocol
//! (`work::shelf`).

use std::sync::Arc;

use serde_json::{json, Value};
use theseus_protocol::tasks::{TaskKind, TaskRecord, TaskState};
use theseus_protocol::work::shelf::Shelf;
use theseus_protocol::{method, Message, Request, SessionInfo, SessionListResult};
use tokio::io::{
    AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, Lines, ReadHalf, WriteHalf,
};

use crate::approval::{Client, Surface};
use crate::peer_proc::Behind;
use crate::provider::{ProviderRequest, Scripted};
use crate::shelves::{of_execution, Beside, Window};
use crate::task_graph::{self as g, steps, NewTask, TaskOrigin};
use crate::test_support::{turn, until};
use crate::tests_tasks::{answers_a_call, first_user, last_user, parent_session, rig, Rig};
use crate::Core;

/// One client's connection, held open.
struct Wire {
    w: WriteHalf<DuplexStream>,
    r: Lines<BufReader<ReadHalf<DuplexStream>>>,
    id: u64,
}

impl Wire {
    fn new(core: &Arc<Core>, label: &str, surface: Surface, behind: Behind) -> Self {
        let (ours, theirs) = tokio::io::duplex(1 << 20);
        let (sr, sw) = tokio::io::split(theirs);
        let client = Client::new(label, surface).behind(behind);
        tokio::spawn(core.clone().serve_connection(sr, sw, client));
        let (r, w) = tokio::io::split(ours);
        Self {
            w,
            r: BufReader::new(r).lines(),
            id: 0,
        }
    }

    async fn call(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        let req = Request::new(theseus_protocol::Id::Num(self.id), method, params);
        let line = serde_json::to_string(&req).unwrap() + "\n";
        self.w.write_all(line.as_bytes()).await.unwrap();
        loop {
            let l = self.r.next_line().await.unwrap().unwrap();
            if let Message::Response(r) = serde_json::from_str(&l).unwrap() {
                return r
                    .result
                    .unwrap_or_else(|| panic!("{method}: {:?}", r.error));
            }
        }
    }
}

fn agent(core: &Arc<Core>) -> Wire {
    Wire::new(core, "sock#1", Surface::Cli, Behind::Agent("claude".into()))
}

fn his(core: &Arc<Core>, label: &str, surface: Surface) -> Wire {
    Wire::new(core, label, surface, Behind::Owner)
}

async fn info(w: &mut Wire, sid: &str) -> SessionInfo {
    let v = w.call(method::SESSION_LIST, json!({"ids": [sid]})).await;
    let mut l: SessionListResult = serde_json::from_value(v).unwrap();
    l.sessions.pop().expect("the session is listed")
}

fn others(i: &SessionInfo) -> bool {
    i.started.as_ref().is_some_and(|s| s.others)
}

fn quiet_rig() -> Rig {
    rig(|_| Scripted::text("ok"), |_| {})
}

async fn opened_by(w: &mut Wire) -> String {
    let v = w.call(method::SESSION_OPEN, json!({})).await;
    v["session_id"].as_str().unwrap().to_string()
}

async fn says(w: &mut Wire, sid: &str, words: &str) {
    w.call(
        method::TURN_SUBMIT,
        json!({"session_id": sid, "input": words}),
    )
    .await;
}

/// An agent's conversation is in the drawer Agents; the moment the owner writes in it, it is with Humans, and what the
/// agent does there later does not take it back. The work board says the same of it.
#[tokio::test]
async fn an_agents_conversation_is_a_persons_once_he_writes_in_it() {
    let r = quiet_rig();
    let (mut a, mut me) = (agent(&r.core), his(&r.core, "web#9", Surface::Web));
    let sid = opened_by(&mut a).await;
    says(&mut a, &sid, "count the boats").await;
    let i = info(&mut me, &sid).await;
    assert_eq!((others(&i), i.shelf), (true, Some(Shelf::Agents)));

    says(&mut me, &sid, "and the buoys").await;
    let i = info(&mut me, &sid).await;
    assert_eq!((others(&i), i.shelf), (false, Some(Shelf::Conversation)));
    says(&mut a, &sid, "again").await;
    assert!(!others(&info(&mut me, &sid).await), "it stays with him");

    // His own is his from the start, and an agent that writes in it does not take it.
    let mine = opened_by(&mut me).await;
    says(&mut a, &mine, "hello").await;
    assert_eq!(info(&mut me, &mine).await.shelf, Some(Shelf::Conversation));
}

/// A terminal or a page he has it open in puts it with Humans for as long; an agent that says it has it open does not, and
/// a board that only follows it does not.
#[tokio::test]
async fn one_he_has_open_is_with_him_while_it_is() {
    let r = quiet_rig();
    let (mut a, mut me) = (agent(&r.core), his(&r.core, "sock#8", Surface::Cli));
    let sid = opened_by(&mut a).await;
    says(&mut a, &sid, "count the boats").await;
    let open = json!({"session_id": sid, "open": true});
    a.call(method::SESSION_WATCH, open.clone()).await;
    me.call(method::SESSION_WATCH, json!({"session_id": sid}))
        .await;
    assert!(others(&info(&mut me, &sid).await), "nobody has it open");
    me.call(method::SESSION_WATCH, open.clone()).await;
    assert!(!others(&info(&mut a, &sid).await), "he has it open");
    me.call(method::SESSION_UNWATCH, json!({"session_id": sid}))
        .await;
    assert!(others(&info(&mut a, &sid).await), "he left it");
    // A terminal that goes away leaves it too.
    me.call(method::SESSION_WATCH, open).await;
    drop(me);
    until("his terminal is gone", || !r.core.bus.opened(&sid)).await;
    assert!(others(&info(&mut a, &sid).await));
}

/// Sessions from before the mark are told by who wrote their first message, once; one that cannot be told, and one whose
/// record names a connection and no agent (`web#1`), are with Humans.
#[tokio::test]
async fn old_conversations_are_sorted_by_their_first_messages_mark() {
    let r = quiet_rig();
    let (mut a, mut me) = (agent(&r.core), his(&r.core, "web#9", Surface::Web));
    let unmarked = |principal: &str| {
        let authority = theseus_kernel::Authority {
            principal: principal.into(),
            ..Default::default()
        };
        let rec = r.core.open_session_as(Default::default(), authority, None);
        rec.unwrap().session_id
    };
    let (agents, joined, unknown, page) = (
        unmarked("operator"),
        unmarked("operator"),
        unmarked("operator"),
        unmarked("web#1"),
    );
    says(&mut a, &agents, "count the boats").await;
    says(&mut a, &joined, "count the boats").await;
    // As the builds before the mark left it: his message is there and no record says a person wrote.
    says(&mut me, &joined, "and the buoys").await;
    for sid in [&agents, &joined, &unknown, &page] {
        assert_eq!(info(&mut me, sid).await.started, None, "nothing says who");
    }
    crate::once::run_all(&r.core).unwrap();
    let started = |i: SessionInfo| i.started.map(|s| (s.name, s.others));
    let claude = Some("claude".to_string());
    assert_eq!(
        started(info(&mut me, &agents).await),
        Some((claude.clone(), true))
    );
    assert_eq!(started(info(&mut me, &joined).await), Some((claude, false)));
    assert_eq!(started(info(&mut me, &unknown).await), None);
    assert_eq!(started(info(&mut me, &page).await), None);
}

/// The numbers beside the list count every conversation, in the list or a drawer, and a page has none.
#[tokio::test]
async fn the_whole_list_counts_each_drawer() {
    let r = quiet_rig();
    let (mut a, mut me) = (agent(&r.core), his(&r.core, "web#9", Surface::Web));
    for w in [&mut a, &mut me] {
        let sid = opened_by(w).await;
        says(w, &sid, "count the boats").await;
    }
    let v = me.call(method::SESSION_LIST, Value::Null).await;
    assert_eq!(v["shelves"], json!({"conversation": 1, "agents": 1}));
    let page = me.call(method::SESSION_LIST, json!({"n": 5})).await;
    assert!(page.get("shelves").is_none(), "{page}");
}

/// The clock alone puts a person's conversation in Quiet, and nothing that waits for him.
#[test]
fn a_conversation_goes_quiet_after_the_settings_days() {
    let mut x: theseus_protocol::ExecutionView = serde_json::from_value(json!({
        "position": 1, "at_ms": 1, "execution_id": "exe_1", "session_id": "ses_1", "kind": "conversation",
        "state": "waiting", "waiting_on": {"on": "input"}, "turns": 2, "outstanding": 0, "spent_usd": 0.0,
        "limit_usd": 1.0, "attention": {"level": "ready", "label": "ready", "since_ms": 1}
    }))
    .unwrap();
    let day = 86_400_000;
    let at = |now_ms| Window {
        now_ms,
        quiet_ms: 3 * day,
        empty_ms: 3_600_000,
    };
    let b = Beside {
        last_ms: day,
        ..Beside::default()
    };
    assert_eq!(
        of_execution(&x, b, at(4 * day - 1)),
        Some(Shelf::Conversation)
    );
    assert_eq!(of_execution(&x, b, at(4 * day)), Some(Shelf::Quiet));
    let woken = Beside {
        waits_ahead: true,
        ..b
    };
    assert_eq!(
        of_execution(&x, woken, at(9 * day)),
        Some(Shelf::Conversation)
    );
    x.attention.level = theseus_protocol::Level::NeedsYou;
    assert_eq!(of_execution(&x, b, at(9 * day)), Some(Shelf::NeedsYou));
}

const BRIEF: &str = "Chart the reef from the north";

/// A task's model that lists two steps, closes none, and reports; told of them, it reports again.
fn lists_and_forgets(req: &ProviderRequest) -> Scripted {
    if !first_user(req).contains(BRIEF) || last_user(req).contains("steps you listed") {
        return Scripted::text("Charted the reef.\nNot done: the south side was not sounded.");
    }
    if answers_a_call(req) {
        return Scripted::text("Charted the reef.");
    }
    let step = |t: &str| json!({ "title": t });
    Scripted::tools(
        "Two steps.",
        &[
            ("t_1", "task_create", step("Sound the north side")),
            ("t_2", "task_create", step("Sound the south side")),
        ],
    )
}

fn records(core: &Core) -> Vec<TaskRecord> {
    g::all(&core.store).unwrap()
}

async fn a_run_that_forgot(r: &Rig) -> theseus_protocol::TaskInfo {
    let p = crate::tests_task_brief::params(BRIEF, None);
    r.core
        .task_start(&p, crate::tests_task_brief::cli())
        .unwrap();
    until("the run ended", || {
        let t = r.core.tasks(None, None).unwrap();
        t.first().is_some_and(|t| t.state == "complete")
    })
    .await;
    r.core.tasks(None, None).unwrap().remove(0)
}

/// A run's open steps end with it, marked; the run was told of them once before it reported; and they are in no list.
#[tokio::test]
async fn a_runs_open_steps_end_with_it_and_it_was_told_once() {
    let r = rig(lists_and_forgets, |_| {});
    let run = a_run_that_forgot(&r).await;
    let all = records(&r.core);
    let own: Vec<&TaskRecord> = all.iter().filter(|t| t.session.is_none()).collect();
    assert_eq!(own.len(), 2);
    for t in &own {
        assert_eq!(t.state, TaskState::Abandoned, "{}", t.title);
        assert!(steps::was_left_open(t), "{:?}", t.evidence);
        assert_eq!(
            steps::run_of(t, &crate::shelves::by_id(&all)),
            Some(run.task_id.as_str())
        );
    }
    let nodes = r.core.store.session_nodes(&run.task_id).unwrap();
    let told = nodes
        .iter()
        .filter(|(_, n)| n.author.as_deref() == Some("open-steps"))
        .count();
    assert_eq!(told, 1, "told once");
    let listed = r.core.task_list(Default::default()).unwrap();
    assert_eq!(listed.tasks[0].shelf, Some(Shelf::Done));
    assert!(listed.shelves.is_empty(), "{:?}", listed.shelves);
    let left = listed.tasks[0].card.as_ref().and_then(|c| c.left.clone());
    assert!(left.is_some_and(|l| l.contains("south side was not sounded")));
}

fn planned(id: &str, title: &str, parent: Option<&str>, origin: TaskOrigin) -> TaskRecord {
    NewTask {
        id: id.into(),
        title,
        objective: title.into(),
        acceptance: vec![],
        parent: parent.map(str::to_string),
        deps: vec![],
        session: None,
        origin,
        state: TaskState::Accepted,
    }
    .build(1)
}

/// A run that is told and says nothing of its steps has them on its card all the same.
#[tokio::test]
async fn a_card_names_the_steps_a_run_left_open_when_its_report_does_not() {
    let r = rig(
        |req| match lists_and_forgets(req) {
            s if last_user(req).contains("steps you listed") => {
                drop(s);
                Scripted::text("Charted the reef.")
            }
            s => s,
        },
        |_| {},
    );
    a_run_that_forgot(&r).await;
    let card = r.core.tasks(None, None).unwrap().remove(0).card.unwrap();
    let left = "left open by the run: Sound the north side; Sound the south side";
    assert_eq!(card.left.as_deref(), Some(left));
}

/// The steps that stood open under a run that ended before this are closed once, each in the ledger; what the owner added,
/// what is a project's, and what someone else took part in are not touched, and neither is a conversation's plan.
#[tokio::test]
async fn what_stands_open_under_an_ended_run_is_closed_once_and_nothing_else() {
    let r = rig(lists_and_forgets, |_| {});
    let run = a_run_that_forgot(&r).await;
    let talk = parent_session(&r.core);
    turn(&r.core, &talk, "hello").await;
    let by = |session: &str, by_model| TaskOrigin {
        session: session.into(),
        principal: "operator".into(),
        by_model,
        ..Default::default()
    };
    let own = g::of_session(&run.task_id);
    let mut project = planned("tsk_project", "Map the coast", None, by(&talk, false));
    project.kind = TaskKind::Project;
    let mut touched = planned(
        "tsk_touched",
        "Ask the pilot",
        Some(&own),
        by(&run.task_id, true),
    );
    touched
        .evidence
        .push(theseus_protocol::tasks::TaskEvidence {
            identity: "a note".into(),
            by: talk.clone(),
            ..Default::default()
        });
    let kept = [
        planned(
            "tsk_his",
            "Buy a chart",
            Some(&own),
            by(&run.task_id, false),
        ),
        planned(
            "tsk_item",
            "Sound the bar",
            Some("tsk_project"),
            by(&run.task_id, true),
        ),
        planned("tsk_plan", "A talk's plan", None, by(&talk, true)),
        touched,
        project,
    ];
    let stands = planned(
        "tsk_stands",
        "Sound the west side",
        Some(&own),
        by(&run.task_id, true),
    );
    for t in kept.iter().chain([&stands]) {
        r.core.store.append(&[g::record(t).unwrap()]).unwrap();
    }
    crate::once::run_all(&r.core).unwrap();
    let state = |id: &str| g::get(&r.core.store, id).unwrap().unwrap().state;
    assert_eq!(state("tsk_stands"), TaskState::Abandoned);
    for t in &kept {
        assert_eq!(state(&t.id), TaskState::Accepted, "{}", t.title);
    }
    let rows = crate::test_support::rows(&r.core, "task.closed");
    assert!(
        rows.iter()
            .any(|d| d["task"] == "tsk_stands" && d["by"] == "run"),
        "{rows:?}"
    );
    // Once: one that comes to stand later is the run's end's to close, not this pass's.
    let later = planned("tsk_later", "Later", Some(&own), by(&run.task_id, true));
    r.core.store.append(&[g::record(&later).unwrap()]).unwrap();
    crate::once::run_all(&r.core).unwrap();
    assert_eq!(state("tsk_later"), TaskState::Accepted);
    // What is planned is open, and the project is as urgent as what is under it.
    let shelves = r.core.task_list(Default::default()).unwrap().shelves;
    for id in [
        "tsk_his",
        "tsk_item",
        "tsk_plan",
        "tsk_touched",
        "tsk_project",
    ] {
        assert_eq!(shelves.get(id), Some(&Shelf::Open), "{id}");
    }
    assert_eq!(shelves.get("tsk_stands"), None, "its run's card tells it");
}
