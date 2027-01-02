//! What a task and a project cost, kept on their records (366): every dollar of the Money river's Work is on one record, each
//! once, and every kind of row that carries dollars is in a sum or says here why not. Every name is invented.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use serde_json::json;
use theseus_kernel::Execution;
use theseus_protocol::tasks::{TaskKind, TaskRecord, TaskState};
use theseus_protocol::{LedgerSpendParams, SessionKind};

use super::tests_spend_part::Rig;
use crate::session::SessionRecord;
use crate::task_graph::{get, of_session, record, written, NewTask};

/// A record: `session` is its run, if it is one.
fn task(id: &str, parent: Option<&str>, run: Option<&Execution>, state: TaskState) -> TaskRecord {
    let task = NewTask {
        id: id.into(),
        title: id,
        objective: "chart it".into(),
        acceptance: vec![],
        parent: parent.map(Into::into),
        deps: vec![],
        session: run.map(|e| e.session_id.clone()),
        origin: Default::default(),
        state,
    };
    task.build(1)
}

struct World {
    r: Rig,
    by: HashMap<&'static str, Execution>,
}

impl World {
    /// A run of this name, whose record has this `parent` and state.
    fn run(&mut self, name: &'static str, parent: Option<&str>, up: Option<&str>, s: TaskState) {
        let up = up.map(|u| self.by[u].clone());
        let e = (self.r).open(SessionKind::Task, "operator", name, up.as_ref());
        let t = task(&of_session(&e.session_id), parent, Some(&e), s);
        self.r.core.store.append(&[record(&t).unwrap()]).unwrap();
        self.by.insert(name, e);
    }

    /// A turn of `name`'s that booked `usd`.
    fn turn(&mut self, name: &str, usd: f64) {
        let e = self.by[name].clone();
        self.r.turn(&e, "discord:dm:7", None, usd);
        let store = &self.r.core.store;
        let mut s: SessionRecord = store.get_session(&e.session_id).unwrap().unwrap();
        s.cost_usd += usd;
        store.put_session(&e.session_id, &s).unwrap();
    }

    /// A row of `name`'s own.
    fn row(&self, name: &str, kind: &str, turn: Option<&str>, data: serde_json::Value) {
        let session = self.by.get(name).map(|e| e.session_id.as_str());
        self.r.row(self.r.now, kind, session, turn, data);
    }

    fn keep(&self) -> Option<usize> {
        let core = &self.r.core;
        while core.beside.read_on(&core.store).unwrap() == Some(false) {}
        core.keep_task_costs().unwrap()
    }

    /// What the record of `name` (a run, or a record's id) says: its own, and with its parts.
    fn says(&self, name: &str) -> (Option<f64>, Option<f64>) {
        let id = (self.by.get(name)).map_or(name.to_string(), |e| of_session(&e.session_id));
        let t = get(&self.r.core.store, &id).unwrap().unwrap();
        (t.cost_usd.map(|c| c.0), t.cost_with_parts_usd.map(|c| c.0))
    }
}

/// A project with a weekly review. Planned under it: a task that was run twice, whose second run has a step of its own and
/// launched a helper. Started for it from a conversation: one more task. One stands alone, and one is still open.
fn world() -> World {
    use TaskState::{Abandoned, Done, Failed, InProgress};
    let r = Rig::new();
    let by = HashMap::new();
    let mut w = World { r, by };
    let routine = (w.r).open(SessionKind::Conversation, "operator", "routine", None);
    let store = w.r.core.store.clone();
    let spec = theseus_protocol::routines::RoutineSpec {
        session_id: routine.session_id.clone(),
        title: "Weekly review".into(),
        ..Default::default()
    };
    let spec = crate::routine::spec_record(&spec).unwrap();
    store.append(&[spec]).unwrap();
    let project = TaskRecord {
        kind: TaskKind::Project,
        review: Some(routine.session_id.clone()),
        ..task("tsk_harbour", None, None, InProgress)
    };
    w.by.insert("routine", routine);
    let plan = task("tsk_plan", Some("tsk_harbour"), None, Done);
    let never = task("tsk_never", Some("tsk_harbour"), None, Abandoned);
    for t in [&project, &plan, &never] {
        store.append(&[record(t).unwrap()]).unwrap();
    }
    w.run("first", Some("tsk_plan"), None, Failed);
    w.run("second", Some("tsk_plan"), None, Done);
    w.run("helper", None, Some("second"), Done);
    w.run("open", Some("tsk_harbour"), None, InProgress);
    w.run("review", None, Some("routine"), Done);
    w.run("alone", None, None, Done);
    w.run("for-it", None, None, Done);
    let id = of_session(&w.by["for-it"].session_id);
    let mut t = get(&store, &id).unwrap().unwrap();
    t.origin.project = Some("tsk_harbour".into());
    let step = of_session(&w.by["second"].session_id);
    let step = task("tsk_step", Some(&step), None, Done);
    store
        .append(&[record(&t).unwrap(), record(&step).unwrap()])
        .unwrap();
    for (name, usd) in [
        ("first", 1.0),
        ("second", 2.0),
        ("second", 0.5),
        ("helper", 4.0),
        ("open", 8.0),
        ("review", 16.0),
        ("alone", 32.0),
        ("for-it", 64.0),
        ("routine", 0.25),
    ] {
        w.turn(name, usd);
    }
    w
}

#[test]
fn a_record_says_its_own_cost_and_with_its_parts_and_a_project_the_whole() {
    let mut w = world();
    assert_eq!(
        w.r.core.keep_task_costs().unwrap(),
        None,
        "nothing is guessed"
    );
    assert_eq!(w.keep(), Some(8), "the past, once");
    let own = |usd: f64| (Some(usd), Some(usd));
    assert_eq!(w.says("first"), own(1.0));
    assert_eq!(w.says("second"), (Some(2.5), Some(6.5)), "and its helper");
    assert_eq!(w.says("tsk_plan"), (Some(3.5), Some(7.5)), "both its runs");
    assert_eq!(w.says("helper"), own(4.0));
    assert_eq!(w.says("alone"), own(32.0));
    assert_eq!(w.says("open"), (None, None), "it has not ended");
    for none in ["tsk_step", "tsk_never"] {
        assert_eq!(w.says(none), (None, None), "{none}: nobody can say");
    }
    let whole = 7.5 + 8.0 + 16.0 + 64.0 + 0.25;
    assert_eq!(w.says("tsk_harbour"), (Some(whole), None));
    assert_eq!(w.keep(), Some(0), "and nothing is written again");

    // What no turn booked: another model asked, an end nobody saw, an answer beside a turn, and a turn a restart cut off.
    w.row("second", "profile.asked", None, json!({"cost_usd": 0.01}));
    let unknown = json!({"cost_usd": 0.02, "cost_basis": "reservation"});
    w.row("second", "action.outcome_unknown", None, unknown);
    let its_turns = json!({"cost_usd": 9.0});
    w.row("second", "action.outcome_unknown", None, its_turns);
    w.row(
        "helper",
        "turn.answered_beside",
        None,
        json!({"cost_usd": 0.04}),
    );
    for (turn, usd) in [("trn_cut", 0.08), ("trn_cut", 0.16), ("trn_booked", 1.0)] {
        w.row(
            "first",
            "provider.call",
            Some(turn),
            json!({"cost_usd": usd}),
        );
    }
    w.row(
        "first",
        "turn.ended",
        Some("trn_booked"),
        json!({"cost_usd": 0.0}),
    );
    w.keep();
    assert_eq!(w.says("first"), own(1.0), "its turn may book it yet");
    w.row("", "server.started", None, json!({}));
    w.keep();
    assert_eq!(w.says("first"), own(1.24));
    assert_eq!(w.says("second"), (Some(2.53), Some(6.57)));
    assert_eq!(w.says("tsk_plan"), (Some(3.77), Some(7.81)));
    assert_eq!(w.says("tsk_harbour"), (Some(whole + 0.31), None));

    // What is on the records, each once, is what the river says of the same work.
    let micros = |usd: f64| (usd * 1e6).round() as i64;
    let spend = w.r.spend(LedgerSpendParams::default());
    let river: BTreeMap<&str, i64> = (spend.groups.iter())
        .filter_map(|g| Some((g.key.strip_prefix("work:")?, micros(g.usd))))
        .collect();
    assert_eq!(
        spend.at_most_usd,
        Some(0.02),
        "nobody knows that call's bill"
    );
    // The river keeps a helper with the run that launched it, and a review's turns with its routine.
    for (name, has) in [
        ("first", 1.24),
        ("second", 6.57),
        ("alone", 32.0),
        ("for-it", 64.0),
        ("open", 8.0),
        ("routine", 16.25),
    ] {
        let session = w.by[name].session_id.as_str();
        assert_eq!(river.get(session), Some(&micros(has)), "{name}: {river:?}");
    }
    let kept = w.says("tsk_harbour").0.unwrap() + w.says("alone").1.unwrap();
    assert_eq!(river.values().sum::<i64>(), micros(kept), "{river:?}");
    assert_eq!(river.len(), 6);

    // It is taken up again and ends again: then it holds the whole.
    w.turn("alone", 1.0);
    w.keep();
    assert_eq!(w.says("alone"), own(33.0));
}

/// A turn is for the project its conversation was attached to as it began, and for no other after that; what it paid beside its
/// books goes with it. A task it started is a task. A turn from before its start said so goes by the attachment's own row.
#[test]
fn what_is_said_for_a_project_is_its_discussions_and_stays_with_it() {
    let mut w = world();
    let talk = (w.r).open(SessionKind::Conversation, "operator", "talk", None);
    w.by.insert("talk", talk);
    let harbour = json!({"project": "tsk_harbour"});
    let began = |w: &World, name: &str, turn: &str, data: serde_json::Value| {
        w.row(name, "turn.started", Some(turn), data);
    };
    let ended = |w: &World, name: &str, turn: &str, usd: f64| {
        w.row(name, "turn.ended", Some(turn), json!({"cost_usd": usd}));
    };
    began(&w, "talk", "trn_early", json!({}));
    ended(&w, "talk", "trn_early", 128.0);
    w.row("talk", "session.project", None, harbour.clone());
    // A task of his that he put there by hand: its turns are a task's.
    w.row("open", "session.project", None, harbour.clone());
    began(&w, "open", "trn_task", json!({}));
    ended(&w, "open", "trn_task", 256.0);
    began(&w, "talk", "trn_old", json!({}));
    ended(&w, "talk", "trn_old", 0.5);
    began(&w, "talk", "trn_new", harbour.clone());
    let moved = json!({"project": "tsk_elsewhere", "was": "tsk_harbour"});
    w.row("talk", "session.project", None, moved);
    w.row(
        "talk",
        "profile.asked",
        Some("trn_new"),
        json!({"cost_usd": 0.01}),
    );
    w.row(
        "talk",
        "turn.answered_beside",
        None,
        json!({"cost_usd": 0.02}),
    );
    // What Jev judged of it is Upkeep's.
    let judged = json!({"cost_micros": 5_000_000, "budget": "judge", "model": "jev"});
    w.row("talk", "judge.call", Some("trn_new"), judged);
    let late = json!({"cost_usd": 0.04});
    w.row("talk", "turn.answered_beside", Some("trn_early"), late);
    ended(&w, "talk", "trn_new", 1.0);
    // The next one is cut off by a restart, and the one after it is for no project.
    began(&w, "talk", "trn_cut", harbour);
    w.row(
        "talk",
        "provider.call",
        Some("trn_cut"),
        json!({"cost_usd": 2.0}),
    );
    w.row("", "server.started", None, json!({}));
    // It is attached to one that has ended: nothing more is that one's.
    w.row(
        "talk",
        "session.project",
        None,
        json!({"project": "tsk_harbour"}),
    );
    began(&w, "talk", "trn_over", json!({"project": null}));
    ended(&w, "talk", "trn_over", 2_048.0);
    w.row("talk", "session.project", None, json!({"project": null}));
    began(&w, "talk", "trn_none", json!({}));
    ended(&w, "talk", "trn_none", 512.0);
    w.row("talk", "profile.asked", None, json!({"cost_usd": 1_024.0}));
    w.keep();
    let t = get(&w.r.core.store, "tsk_harbour").unwrap().unwrap();
    let [whole, tasks, said] =
        [t.cost_usd, t.cost_tasks_usd, t.cost_discussions_usd].map(|c| c.unwrap().0);
    assert_eq!((tasks, said), (95.75, 3.53));
    assert_eq!(whole, 99.28);
    let p = theseus_protocol::log::LogReadParams {
        project: Some("tsk_harbour".into()),
        ..Default::default()
    };
    let read = w.r.core.log_read(&p).unwrap();
    let turns: BTreeMap<_, _> = (read.turns.iter())
        .map(|t| (t.turn.turn_id.as_str(), t.turn.usd))
        .collect();
    let said = [("trn_old", 0.5), ("trn_new", 1.03), ("trn_cut", 2.0)];
    assert_eq!(turns, BTreeMap::from(said));
}

/// A task of his project that another task started the run for: the run's money is the planned task's and the project's, and no
/// part of the one that launched it. The first number and the minute's are made by one rule.
#[test]
fn a_planned_task_whose_run_another_task_launched_is_paid_by_that_run() {
    use TaskState::Done;
    let mut w = world();
    w.keep();
    let whole = w.says("tsk_harbour").0.unwrap();
    w.run("built", Some("tsk_plan"), Some("alone"), Done);
    w.turn("built", 128.0);
    let store = w.r.core.store.clone();
    let plan = get(&store, "tsk_plan").unwrap().unwrap();
    store.append(&[written(&store, &plan).unwrap()]).unwrap();
    assert_eq!(w.says("tsk_plan").0, Some(131.5), "as it ends");
    w.turn("built", 0.5);
    w.keep();
    assert_eq!(w.says("tsk_plan"), (Some(132.0), Some(136.0)));
    assert_eq!(w.says("built"), (Some(128.5), Some(128.5)));
    assert_eq!(
        w.says("alone"),
        (Some(32.0), Some(32.0)),
        "it paid none of it"
    );
    assert_eq!(w.says("tsk_harbour").0, Some(whole + 128.5));
}

/// The end itself writes the number: no reader sees an ended task without it, where its turns have booked any.
#[test]
fn the_frame_that_ends_a_task_says_what_it_cost() {
    let w = world();
    let store = &w.r.core.store;
    let ended = |t: &TaskRecord| {
        store.append(&[written(store, t).unwrap()]).unwrap();
        let t = get(store, &t.id).unwrap().unwrap();
        (t.cost_usd.map(|c| c.0), t)
    };
    let id = of_session(&w.by["open"].session_id);
    let open = get(store, &id).unwrap().unwrap();
    assert_eq!(ended(&open).0, None);
    for state in [TaskState::Done, TaskState::Failed, TaskState::Abandoned] {
        let t = TaskRecord {
            state,
            ..open.clone()
        };
        let (usd, t) = ended(&t);
        assert_eq!(usd, Some(8.0), "{state:?}");
        // Taken up again, it says what it had cost until it ends again.
        let again = TaskRecord {
            state: TaskState::InProgress,
            ..t
        };
        assert_eq!(ended(&again).0, Some(8.0));
    }
    let at = |id: &str| ended(&get(store, id).unwrap().unwrap()).0;
    assert_eq!(at("tsk_plan"), Some(3.5), "its runs");
    assert_eq!(
        (at("tsk_step"), at("tsk_never"), at("tsk_harbour")),
        (None, None, None)
    );
}

/// The rows that carry dollars and are in no sum of a task's, each with its reason.
const NOT_SUMMED: &str = "
    ContentJudged      | the judge.call rows of the same judgments say it
    ProviderCut        | its turn books it
    RouteDecided       | what a switch of model would cost, not what was paid
    TurnReplayed       | a replay of a past turn is nobody's work (day_unbooked.rs)
    TurnTrace          | the times of a turn that turn.ended prices
    ContextCompiled    | no cost: written whole
    ContextTurn        | no cost: written whole
    RecallRan          | no cost: written whole
    ToolConfirmRequested | no cost: written whole
    ToolNotified       | no cost: written whole
";

/// The places outside the facts that write a cost into a row, and how many there are in each.
const KERNELS: [(&str, usize); 5] = [
    // A call's own end: its turn books it, or `beside.rs` reads the row.
    ("kernel/completion.rs", 2),
    // One whose end nobody knows, at its reservation: `beside.rs`.
    ("earlier.rs", 1),
    // A hand's, which aws.hands.settled says.
    ("cancels.rs", 1),
    // `book_spend`: one of the day's counted kinds.
    ("spend.rs", 1),
    // What the owner settled by hand: action.resolved.
    ("owner_money.rs", 2),
];

fn sources(dir: &Path, out: &mut Vec<(String, String)>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        let name = p.to_string_lossy().into_owned();
        if p.is_dir() {
            sources(&p, out);
        } else if name.ends_with(".rs") && !name.contains("test") {
            out.push((name, std::fs::read_to_string(&p).unwrap()));
        }
    }
}

#[test]
fn every_row_that_carries_dollars_is_in_a_sum_or_says_why_not() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let (mut core, mut kernel) = (vec![], vec![]);
    sources(&here.join("src"), &mut core);
    sources(&here.join("../theseus-kernel/src"), &mut kernel);
    let summed: Vec<&str> = crate::beside::every_kind().collect();
    let mut found = BTreeMap::new();
    for (name, text) in &core {
        for part in text.split("Some(LedgerKind::").skip(1) {
            let Some((kind, body)) = part.split_once(");\n") else {
                continue;
            };
            let body = body.split("\n}\n").next().unwrap();
            let costs = [
                "cost_usd\"",
                "cost_micros\"",
                "writer_usd\"",
                "cache_usd\"",
                "to_value(",
            ];
            if costs.iter().any(|c| body.contains(c)) {
                found.insert(kind.to_string(), name);
            }
        }
    }
    assert!(found.len() > 20, "the scan reads the facts: {found:?}");
    let why: BTreeMap<&str, &str> = (NOT_SUMMED.lines())
        .filter_map(|l| l.split_once('|'))
        .map(|(k, why)| (k.trim(), why.trim()))
        .collect();
    for (kind, file) in &found {
        let named = (theseus_protocol::LedgerKind::ALL.iter())
            .find(|k| format!("{k:?}") == *kind)
            .unwrap_or_else(|| panic!("{kind} of {file}"));
        assert!(
            summed.contains(&named.as_str()) != why.contains_key(kind.as_str()),
            "{} ({file}) carries dollars: count it in beside.rs, or say in NOT_SUMMED why no task pays it",
            named.as_str()
        );
    }
    for kind in why.keys() {
        assert!(found.contains_key(*kind), "{kind} carries no dollars now");
    }
    let mut writes = BTreeMap::new();
    for (name, text) in &kernel {
        let text = text.split("#[cfg(test)]").next().unwrap();
        let n = text.matches("\"cost_usd\"").count() + text.matches("\"cost_micros\"").count();
        if n > 0 {
            writes.insert(name.split("theseus-kernel/src/").last().unwrap(), n);
        }
    }
    assert_eq!(writes, BTreeMap::from(KERNELS), "a new row with a cost");
}
