//! What is shown now and what is in a drawer, through the whole core (issue 166): who a conversation is with (issue 165),
//! and a run's own steps, which end with it (issue 164). The rule itself is tested row by row in the protocol
//! (`work::shelf`).

use std::sync::Arc;

use serde_json::{json, Value};
use theseus_protocol::tasks::{TaskKind, TaskRecord, TaskState};
use theseus_protocol::work::shelf::Shelf;
use theseus_protocol::{
    method, Message, Request, SessionInfo, SessionListResult, SessionOpenParams,
};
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

    /// The next notification.
    async fn next(&mut self) -> Value {
        let wait = std::time::Duration::from_secs(20);
        loop {
            let l = tokio::time::timeout(wait, self.r.next_line()).await;
            let v: Value = serde_json::from_str(&l.expect("one comes").unwrap().unwrap()).unwrap();
            if v.get("method").is_some() {
                return v;
            }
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

/// A task an agent's conversation started is with Agents by its parent alone; the owner's word in it makes it his, and it
/// stays so. A label's words say nothing of whose a conversation is.
#[tokio::test]
async fn a_word_of_his_in_an_agents_task_makes_it_his() {
    let r = rig(
        |req| match last_user(req).starts_with("START") {
            true => Scripted::tools(
                "On it.",
                &[(
                    "t_task",
                    "task_create",
                    json!({"brief": "Chart the reef", "arrangement": crate::tests_tasks::arranged()}),
                )],
            ),
            false => Scripted::text("ok"),
        },
        |_| {},
    );
    let (mut a, mut me) = (agent(&r.core), his(&r.core, "web#9", Surface::Web));
    let talk = opened_by(&mut a).await;
    says(&mut a, &talk, crate::tests_tasks::ASK).await;
    let task = r.core.tasks(None, None).unwrap().remove(0).task_id;
    assert_eq!(
        info(&mut me, &task).await.started.map(|s| s.others),
        Some(true)
    );
    // His message to it, as the frame that writes it writes this record beside it.
    let exec = r.core.tasks(None, None).unwrap().remove(0).execution_id;
    let wrote = |in_person| {
        let mark = crate::view_gate::test_mark(&r.core.runner, &task, in_person);
        crate::started::person_wrote((&r.core.store, &r.core.kernel), &exec, Some(&mark))
    };
    assert!(wrote(false).is_none(), "an agent's word is no person's");
    r.core.store.append(&[wrote(true).unwrap()]).unwrap();
    assert!(wrote(true).is_none(), "written once");
    let his = |i: SessionInfo| i.started.map(|s| s.others);
    assert_eq!(his(info(&mut me, &task).await), Some(false));
    says(&mut a, &talk, "go on").await;
    assert_eq!(his(info(&mut me, &task).await), Some(false));

    for label in ["self study", "Routine: my mornings"] {
        let old = SessionOpenParams {
            label: Some(label.into()),
            ..Default::default()
        };
        let rec = r.core.open_session(old).unwrap();
        crate::once::run_all(&r.core).unwrap();
        assert_eq!(
            info(&mut me, &rec.session_id).await.started,
            None,
            "{label}"
        );
    }
}

/// A fork is its maker's, though it carries its source's authority: the owner's of a conversation of Theseus's own is with
/// Humans with nobody looking at it, before and after he had it open, and on a board that is open; an agent's is with
/// Agents. One from before this was written is not known, so nothing hides it.
#[tokio::test]
async fn a_fork_is_with_who_made_it() {
    let r = rig(
        |req| match last_user(req) {
            said if said.starts_with("PLAN") => Scripted::tools(
                "Noted.",
                &[("t_plan", "task_create", json!({"title": "Paint the buoy"}))],
            ),
            said if said.starts_with("START") => Scripted::tools(
                "On it.",
                &[(
                    "t_task",
                    "task_create",
                    json!({"brief": "Chart the reef", "arrangement": crate::tests_tasks::arranged()}),
                )],
            ),
            _ => Scripted::text("ok"),
        },
        |c| c.self_improve.mode = theseus_protocol::rsi::SelfMode::Act,
    );
    let selfs = theseus_kernel::Authority {
        principal: crate::rsi::SELF_PRINCIPAL.into(),
        ..Default::default()
    };
    let opened = r
        .core
        .open_session_as(SessionOpenParams::default(), selfs, None);
    let source = opened.unwrap().session_id;
    let (mut a, mut me) = (agent(&r.core), his(&r.core, "sock#8", Surface::Cli));
    says(&mut a, &source, "count the boats").await;
    assert!(others(&info(&mut me, &source).await), "Theseus's own");
    me.call(method::WORK_WATCH, json!({})).await;

    let p = json!({"session": source, "at": "@9999999999"});
    let mine = me.call(method::SESSION_FORK, p.clone()).await;
    let mine = mine["session_id"].as_str().unwrap().to_string();
    let shelf = |i: &SessionInfo| (others(i), i.shelf);
    let with_him = (false, Some(Shelf::Conversation));
    assert_eq!(shelf(&info(&mut me, &mine).await), with_him);
    for open in [true, false] {
        let m = match open {
            true => method::SESSION_WATCH,
            false => method::SESSION_UNWATCH,
        };
        me.call(m, json!({"session_id": mine, "open": open})).await;
        assert_eq!(shelf(&info(&mut me, &mine).await), with_him, "open {open}");
    }

    // What is planned and started in it is his too, though it carries the loop's principal; the same in the loop's own
    // conversation is with Agents. The work board, open already, says so as well.
    for (sid, plan, theirs) in [
        (&mine, Shelf::InFlight, false),
        (&source, Shelf::Agents, true),
    ] {
        for words in ["PLAN", crate::tests_tasks::ASK] {
            let who = if theirs { &mut a } else { &mut me };
            says(who, sid, words).await;
        }
        let l = r.core.task_list(Default::default()).unwrap();
        let of = |t: &&TaskRecord| t.origin.session == *sid.as_str() && t.session.is_none();
        let rec = l.records.iter().find(of).expect("the plan is written");
        assert_eq!(l.shelves.get(&rec.id), Some(&plan), "theirs {theirs}");
        let up = |t: &&theseus_protocol::TaskInfo| t.parent_session_id == *sid;
        let run = l.tasks.iter().find(up).expect("the task runs");
        assert_eq!(others(&info(&mut me, &run.task_id).await), theirs);
        let held = || r.core.push.work_all().get(&rec.id).and_then(|v| v.shelf);
        until("the board says the same", || held() == Some(plan)).await;
    }

    let its = a.call(method::SESSION_FORK, p).await;
    let its = info(&mut me, its["session_id"].as_str().unwrap()).await;
    assert_eq!(shelf(&its), (true, Some(Shelf::Agents)));

    let key = format!("session.started.{mine}");
    let none: Option<theseus_protocol::work::card::Started> = None;
    let gone = theseus_store::NewRecord::json(theseus_store::kinds::META, Some(&key), &none);
    r.core.store.append(&[gone.unwrap()]).unwrap();
    let old = info(&mut me, &mine).await;
    assert_eq!((old.started.is_none(), shelf(&old)), (true, with_him));
}

/// A task he started himself is his, though it hangs under an agent's conversation, and with nobody looking at it.
#[tokio::test]
async fn a_task_he_started_under_an_agents_conversation_is_his() {
    let r = quiet_rig();
    let (mut a, mut me) = (agent(&r.core), his(&r.core, "web#9", Surface::Web));
    let talk = opened_by(&mut a).await;
    says(&mut a, &talk, "count the boats").await;
    let start = json!({"brief": "Chart the reef", "home": talk, "start_when": "in 90m"});
    let task = me.call(method::TASK_START, start.clone()).await;
    let task = info(&mut me, task["task_id"].as_str().unwrap()).await;
    assert_eq!((others(&task), task.shelf), (false, Some(Shelf::Scheduled)));
}

/// What needs the owner stands first on a page of a drawer, however many of the drawer's own are newer.
#[tokio::test]
async fn a_page_of_a_drawer_begins_with_what_needs_him() {
    let r = rig(
        |req| match first_user(req).starts_with("ASK") && !answers_a_call(req) {
            true => Scripted::tools(
                "May I?",
                &[(
                    "t_w",
                    "fs_write",
                    json!({"path": "note.txt", "content": "x"}),
                )],
            ),
            false => Scripted::text("ok"),
        },
        |c| {
            let ask = crate::policy::Posture::Approve;
            c.policy.tools.insert("fs.write".into(), ask);
        },
    );
    let (mut a, mut me) = (agent(&r.core), his(&r.core, "web#9", Surface::Web));
    let asks = opened_by(&mut a).await;
    says(&mut a, &asks, "ASK me").await;
    for _ in 0..4 {
        let sid = opened_by(&mut a).await;
        says(&mut a, &sid, "count the boats").await;
    }
    let p = json!({"n": 2, "shelves": ["needs_you", "agents"]});
    // Before any board is seeded, and with one.
    for seeded in [false, true] {
        if seeded {
            me.call(method::EXECUTIONS_WATCH, json!({})).await;
        }
        let v = me.call(method::SESSION_LIST, p.clone()).await;
        let l: SessionListResult = serde_json::from_value(v).unwrap();
        assert_eq!(l.sessions[0].session_id, asks, "seeded {seeded}");
        assert_eq!(l.sessions.len(), 3, "and a whole page of the drawer's own");
    }
}

/// What moves a conversation from one list to another is told to who watches already: each time at a position of its own, on
/// the executions' stream and on the work board's, with no turn in between.
#[tokio::test]
async fn a_change_of_whose_it_is_reaches_a_board_that_is_open() {
    let r = quiet_rig();
    let (mut a, mut me) = (agent(&r.core), his(&r.core, "sock#8", Surface::Cli));
    let sid = opened_by(&mut a).await;
    says(&mut a, &sid, "count the boats").await;
    let mut board = his(&r.core, "sock#9", Surface::Cli);
    board.call(method::EXECUTIONS_WATCH, json!({})).await;
    board.call(method::WORK_WATCH, json!({})).await;
    let mut last = 0;
    for (open, want) in [(true, "conversation"), (false, "agents")] {
        let m = match open {
            true => method::SESSION_WATCH,
            false => method::SESSION_UNWATCH,
        };
        me.call(m, json!({"session_id": sid, "open": open})).await;
        let (mut run, mut work) = (0, 0);
        while run == 0 || work == 0 {
            let n = board.next().await;
            let p = &n["params"];
            if n["method"] == "execution.changed" && p["session_id"] == *sid && p["shelf"] == want {
                run = p["position"].as_u64().unwrap();
            }
            for v in p["views"].as_array().into_iter().flatten() {
                if v["session_id"] == *sid && v["shelf"] == want {
                    work = v["position"].as_u64().unwrap();
                }
            }
        }
        assert!(run > last && work > last, "{run} {work} after {last}");
        last = run.max(work);
    }
}

/// What a conversation planned goes with it on a board that is open, to and from Agents, as `task.list` says it. It is Theseus's
/// own and rests: it does not wait for him (build 318).
#[tokio::test]
async fn the_steps_a_conversation_planned_go_with_it() {
    let r = quiet_rig();
    let (mut a, mut me) = (agent(&r.core), his(&r.core, "sock#8", Surface::Cli));
    let talk = opened_by(&mut a).await;
    says(&mut a, &talk, "count the boats").await;
    let by = TaskOrigin {
        session: talk.clone(),
        principal: "operator".into(),
        by_model: true,
        ..Default::default()
    };
    let step = planned("tsk_step", "Paint the buoy", None, by);
    r.core.store.append(&[g::record(&step).unwrap()]).unwrap();
    me.call(method::WORK_WATCH, json!({})).await;
    let open = json!({"session_id": talk, "open": true});
    for (m, want) in [
        ("", Shelf::Agents),
        (method::SESSION_WATCH, Shelf::Paused),
        (method::SESSION_UNWATCH, Shelf::Agents),
        (method::TURN_SUBMIT, Shelf::Paused),
    ] {
        match m {
            "" => {}
            method::TURN_SUBMIT => says(&mut me, &talk, "and the buoys").await,
            _ => drop(me.call(m, open.clone()).await),
        }
        let listed = || r.core.task_list(Default::default()).unwrap().shelves;
        assert_eq!(listed().get("tsk_step"), Some(&want), "after {m:?}");
        let held = || r.core.push.work_all().get("tsk_step").and_then(|v| v.shelf);
        until("the board says the same", || held() == Some(want)).await;
    }
}

/// The conversations a project can be given to, which Discord and Work list, are his: an agent's is found by its name.
#[tokio::test]
async fn the_conversations_a_project_is_offered_to_are_his() {
    let r = quiet_rig();
    let (mut a, mut me) = (agent(&r.core), his(&r.core, "web#9", Surface::Web));
    let theirs = opened_by(&mut a).await;
    says(&mut a, &theirs, "count the boats").await;
    let mine = opened_by(&mut me).await;
    says(&mut me, &mine, "hello").await;
    let ids = |v: Value| -> Vec<String> {
        let l = v["conversations"].as_array().unwrap().clone();
        l.iter()
            .map(|c| c["session"].as_str().unwrap().to_string())
            .collect()
    };
    let all = me.call(method::PROJECT_ATTACHMENTS, json!({})).await;
    assert_eq!(ids(all), [mine]);
    let one = me
        .call(method::PROJECT_ATTACHMENTS, json!({"session": theirs}))
        .await;
    assert_eq!(ids(one), [theirs]);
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
    // A role that reported is with its panel while that lives, and in Done once it has ended.
    x.attention.level = theseus_protocol::Level::Idle;
    (x.kind, x.state, x.waiting_on) =
        (theseus_protocol::SessionKind::Task, "complete".into(), None);
    let role = |panel_lives| Beside { panel_lives, ..b };
    assert_eq!(
        of_execution(&x, role(true), at(9 * day)),
        Some(Shelf::InFlight)
    );
    assert_eq!(
        of_execution(&x, role(false), at(9 * day)),
        Some(Shelf::Done)
    );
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
    // One that somebody else holds is theirs now.
    let mut claimed = planned(
        "tsk_claimed",
        "Read the log",
        Some(&own),
        by(&run.task_id, true),
    );
    claimed.claim = Some(theseus_protocol::tasks::TaskClaim {
        by: "exe_other".into(),
        session: talk.clone(),
        until_ms: u64::MAX,
    });
    let kept = [
        claimed,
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
    // Nobody said whose they are. What he wrote stands with him; what a conversation wrote down is Theseus's own, and rests.
    // Neither waits for him (build 318), and the project is as urgent as what is under it.
    for (id, on) in [
        ("tsk_his", Shelf::Open),
        ("tsk_item", Shelf::Paused),
        ("tsk_plan", Shelf::Paused),
        ("tsk_touched", Shelf::Paused),
        ("tsk_project", Shelf::Paused),
    ] {
        assert_eq!(shelves.get(id), Some(&on), "{id}");
    }
    assert_eq!(shelves.get("tsk_stands"), None, "its run's card tells it");
}

fn told_by(principal: &str) -> TaskOrigin {
    TaskOrigin {
        session: "ses_talk".into(),
        principal: principal.into(),
        by_model: true,
        ..Default::default()
    }
}

/// How `t` stands by its record alone, as the stages say it.
fn stands(t: &TaskRecord) -> theseus_protocol::stage::TaskStage {
    use theseus_protocol::stage::{StageFacts, ToDo, Why};
    Why::of(&StageFacts {
        state: t.state,
        whose: ToDo::of(&t.owner),
        held: t.claim.as_ref().map(|c| c.session.clone()),
        ..Default::default()
    })
    .view()
}

/// KEY (build 318): whatever state an item of the self loop's own list is in, and whatever its evidence says, it is never listed
/// under what needs the owner: what the loop wants of him it asks on a card, which is a question of its own.
#[test]
fn the_loops_own_list_never_needs_him_by_itself() {
    let mut loops = planned(
        "tsk_loop",
        "Flaky test: the harbour light",
        None,
        told_by(crate::rsi::SELF_PRINCIPAL),
    );
    loops.origin.session = "self:backlog".into();
    let part = planned("tsk_part", "part", Some("tsk_loop"), told_by("operator"));
    for state in TaskState::ALL {
        for proposal in [None, Some(theseus_protocol::tasks::TaskProposal::default())] {
            loops.state = state;
            loops.proposal = proposal;
            let all = [loops.clone(), part.clone()];
            for agents in [false, true] {
                let on = crate::shelves::Records {
                    all: &crate::shelves::by_id(&all),
                    agents: &|_| agents,
                    stages: &Default::default(),
                    run: &|_| None,
                }
                .every();
                assert!(
                    on.values().all(|s| *s != Shelf::NeedsYou),
                    "{state:?}: {on:?}"
                );
            }
        }
    }
}

/// A task of his that failed or that an old mark holds asks him, each with its answers; what the self loop holds does not, in any
/// state, and neither does a project by itself: it is where the most urgent thing under it is, a run of one of its tasks among
/// them.
#[test]
fn a_record_that_waits_for_him_is_never_put_away_and_a_project_follows_its_runs() {
    let at = |id: &str, state, principal: &str| TaskRecord {
        state,
        ..planned(id, id, None, told_by(principal))
    };
    let mut coast = at("tsk_coast", TaskState::Accepted, "operator");
    coast.kind = TaskKind::Project;
    let mut quay = TaskRecord {
        id: "tsk_quay".into(),
        ..coast.clone()
    };
    quay.state = TaskState::WaitingHuman;
    let mut offered = TaskRecord {
        id: "tsk_offered_project".into(),
        ..coast.clone()
    };
    offered.state = TaskState::Proposed;
    // An agent's run wrote it, and he took it over.
    let mut taken = at("tsk_taken", TaskState::Accepted, "operator");
    taken.owner = "operator".into();
    // One another conversation holds and has begun, and one that was begun and that nobody holds.
    let left = at("tsk_left", TaskState::InProgress, "operator");
    let mut held = at("tsk_held", TaskState::InProgress, "operator");
    held.claim = Some(theseus_protocol::tasks::TaskClaim {
        by: "exe_1".into(),
        session: "ses_other1".into(),
        until_ms: u64::MAX,
    });
    assert_eq!(held.stands(Shelf::InFlight), "held by session other1");
    assert_eq!(left.stands(Shelf::Open), "started, nobody on it");
    assert_eq!(
        at("tsk_x", TaskState::Accepted, "operator").stands(Shelf::Open),
        "yours"
    );
    let mut filed = at("tsk_loops", TaskState::Proposed, crate::rsi::SELF_PRINCIPAL);
    filed.origin.session = "self:backlog".into();
    let run = |id: &str, project: &str| TaskRecord {
        session: Some(format!("ses_{id}")),
        parent: Some(project.into()),
        ..at(id, TaskState::Accepted, "operator")
    };
    let all = [
        at("tsk_failed", TaskState::Failed, "operator"),
        at("tsk_asks", TaskState::WaitingHuman, "operator"),
        at("tsk_offered", TaskState::Proposed, "operator"),
        filed,
        // Written in a conversation that carries the loop's principal: the loop's own, or a fork the owner made of one.
        at("tsk_fork", TaskState::Accepted, crate::rsi::SELF_PRINCIPAL),
        at(
            "tsk_fork_failed",
            TaskState::Failed,
            crate::rsi::SELF_PRINCIPAL,
        ),
        offered,
        taken,
        held,
        left,
        coast,
        quay,
        run("tsk_run", "tsk_coast"),
    ];
    let stages = all
        .iter()
        .filter(|t| t.id != "tsk_loops" && t.kind == TaskKind::Item);
    let stages = stages.map(|t| (t.id.clone(), stands(t))).collect();
    let shelves = |agents: bool, of_run: Option<Shelf>| {
        let r = crate::shelves::Records {
            all: &crate::shelves::by_id(&all),
            agents: &|_| agents,
            stages: &stages,
            run: &|s| (s == "ses_tsk_run").then_some(of_run).flatten(),
        };
        r.every()
    };
    for agents in [false, true] {
        let on = shelves(agents, None);
        for id in ["tsk_failed", "tsk_asks", "tsk_offered"] {
            assert_eq!(on.get(id), Some(&Shelf::NeedsYou), "{id}, agents {agents}");
        }
        for id in ["tsk_quay", "tsk_offered_project"] {
            assert_eq!(on.get(id), Some(&Shelf::Quiet), "{id}, agents {agents}");
        }
        assert_eq!(on.get("tsk_loops"), Some(&Shelf::Agents));
        let his = |s| if agents { Shelf::Agents } else { s };
        assert_eq!(on.get("tsk_fork"), Some(&his(Shelf::Open)));
        assert_eq!(on.get("tsk_fork_failed"), Some(&his(Shelf::NeedsYou)));
        assert_eq!(on.get("tsk_taken"), Some(&Shelf::Open), "agents {agents}");
        assert_eq!(on.get("tsk_run"), None, "its run is listed");
    }
    let on = shelves(false, None);
    assert_eq!(on.get("tsk_held"), Some(&Shelf::InFlight));
    assert_eq!(on.get("tsk_left"), Some(&Shelf::Open));
    for (of_run, want) in [
        (Some(Shelf::InFlight), Shelf::InFlight),
        (Some(Shelf::NeedsYou), Shelf::NeedsYou),
        (Some(Shelf::Done), Shelf::Quiet),
        (None, Shelf::Quiet),
    ] {
        assert_eq!(shelves(false, of_run).get("tsk_coast"), Some(&want));
    }
}

/// KEY (issue 169): what stands in a list of his and what a change of is told him are one set, over every kind of record there
/// is: who wrote it, where it hangs, who took it over, how it stands, and whether its conversation is with Agents. A run's
/// own step and an agent's own are in neither.
#[test]
fn what_his_lists_show_and_what_is_told_him_are_one_set() {
    use crate::project::planned::{whose, Whose};
    let run = TaskRecord {
        session: Some("ses_run".into()),
        ..planned("tsk_run", "run", None, TaskOrigin::default())
    };
    let mut coast = planned("tsk_coast", "coast", None, TaskOrigin::default());
    coast.kind = TaskKind::Project;
    let filed = TaskOrigin {
        session: "self:backlog".into(),
        principal: crate::rsi::SELF_PRINCIPAL.into(),
        by_model: true,
        ..Default::default()
    };
    let loops = planned("tsk_loop", "loop", None, filed.clone());
    let talk = |id: &str| TaskOrigin {
        session: id.into(),
        principal: "operator".into(),
        by_model: true,
        ..Default::default()
    };
    let loose = planned("tsk_loose", "loose", None, talk("ses_talk"));
    let mut seen = std::collections::BTreeMap::new();
    for origin in [talk("ses_talk"), talk("ses_claude"), talk("ses_run"), filed] {
        for by_model in [true, false] {
            for owner in ["agent", "operator"] {
                for state in [TaskState::Accepted, TaskState::Done, TaskState::Failed] {
                    for parent in [
                        None,
                        Some(theseus_protocol::plan::INBOX),
                        Some("tsk_run"),
                        Some("tsk_coast"),
                        Some("tsk_loop"),
                        Some("tsk_loose"),
                    ] {
                        let origin = TaskOrigin {
                            by_model,
                            ..origin.clone()
                        };
                        let mut t = planned("tsk_it", "it", parent, origin);
                        t.owner = owner.into();
                        t.state = state;
                        let all = [&run, &coast, &loops, &loose, &t];
                        let by = all.iter().map(|t| (t.id.as_str(), *t)).collect();
                        let agents = |s: &str| s == "ses_claude";
                        let shelf = crate::shelves::Records {
                            all: &by,
                            agents: &agents,
                            stages: &Default::default(),
                            run: &|_| None,
                        }
                        .of(&t);
                        let whose = whose(&t, &|id| by.get(id).copied(), &agents);
                        assert!(
                            whose == Whose::His || shelf != Some(Shelf::NeedsYou),
                            "{t:?}"
                        );
                        let listed = shelf.is_some_and(|s| s != Shelf::Agents);
                        assert_eq!(listed, whose == Whose::His, "{shelf:?} {whose:?}: {t:?}");
                        *seen.entry(format!("{whose:?}")).or_insert(0) += 1;
                    }
                }
            }
        }
    }
    assert!(seen.len() == 3 && seen.values().all(|n| *n > 5), "{seen:?}");
}

/// A search or a date keeps the planned records that match, each with where it is listed.
#[tokio::test]
async fn a_narrowed_read_keeps_the_planned_records_that_match() {
    let r = quiet_rig();
    let talk = parent_session(&r.core);
    let by = TaskOrigin {
        session: talk,
        principal: "operator".into(),
        ..Default::default()
    };
    let mut chart = planned("tsk_chart", "Buy a chart", None, by.clone());
    (chart.state, chart.updated_at_ms) = (TaskState::Done, 5_000);
    for t in [chart, planned("tsk_buoy", "Paint the buoy", None, by)] {
        r.core.store.append(&[g::record(&t).unwrap()]).unwrap();
    }
    let read = |p: Value| {
        let l = r
            .core
            .task_list(serde_json::from_value(p).unwrap())
            .unwrap();
        l.shelves.into_iter().collect::<Vec<_>>()
    };
    let chart = vec![("tsk_chart".to_string(), Shelf::Done)];
    assert_eq!(read(json!({"query": "CHART"})), chart);
    assert_eq!(read(json!({"since_ms": 4_000})), chart);
    assert_eq!(read(json!({"query": "chart", "ended": false})), []);
}

/// The model finds a run's step by a word of it, or by the run's id, with the whole id it closes it by (issue 164).
#[tokio::test]
async fn a_search_finds_a_step_by_its_words_and_by_its_run() {
    let r = rig(lists_and_forgets, |_| {});
    let run = a_run_that_forgot(&r).await;
    let north = |t: &TaskRecord| t.title.contains("north side");
    let step = records(&r.core).into_iter().find(north).unwrap();
    let talk = parent_session(&r.core);
    for words in ["sound NORTH", &run.task_id[run.task_id.len() - 6..]] {
        let ask = json!({"what": ["tasks"], "words": words});
        let said = crate::look::work::found(&r.core, &talk, &ask).await;
        assert!(
            said.contains(&format!("- {} · abandoned", step.id)),
            "{words}: {said}"
        );
    }
}
