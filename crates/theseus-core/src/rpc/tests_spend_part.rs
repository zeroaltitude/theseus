//! `ledger.spend --by part` (342): each hard case of the rule has one place to go, every turn goes there once, and the
//! parts add up to everything spent, over every window and with every limit. Every name is invented.

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::{json, Value};
use theseus_kernel::{Authority, Execution};
use theseus_protocol::routines::RoutineSpec;
use theseus_protocol::{LedgerSpendParams, LedgerSpendResult, SessionKind};
use theseus_store::{kinds, NewRecord};

use super::{Core, Parts};
use crate::beside::STEP;
use crate::exchange::{exchange_record, Exchange, Opener, OwnerMark, Peer};
use crate::provider::FakeProvider;
use crate::session::SessionRecord;
use crate::store::Store;
use crate::Config;

pub(super) struct Rig {
    pub(super) core: Arc<Core>,
    _dir: tempfile::TempDir,
    pub(super) now: u64,
    pub(super) n: u64,
    /// What stands before the next turn's exchange (`tests_log`).
    pub(super) first: Vec<NewRecord>,
}

impl Rig {
    pub(super) fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = Config::example();
        cfg.server.state_dir = dir.path().to_string_lossy().into_owned();
        let store = Store::open(&dir.path().join("store")).unwrap();
        let fake = Arc::new(FakeProvider::scripted(vec![]));
        let parts = Parts {
            secrets: crate::tests_judge::board(),
            ..Parts::for_tests(cfg, fake, store)
        };
        let core = Core::build(parts).unwrap();
        core.runner.place_rule.bind_one(crate::places::BoundPlace {
            target: "discord:dm:7".into(),
            name: "DM @ada".into(),
            ..Default::default()
        });
        let now = theseus_protocol::now_unix_ms();
        Self {
            core,
            _dir: dir,
            now,
            n: 0,
            first: Vec::new(),
        }
    }

    pub(super) fn put(&self, key: &str, kind: u16, v: &impl serde::Serialize) {
        let r = NewRecord::json(kind, Some(key), v).unwrap();
        self.core.store.append(&[r]).unwrap();
    }

    /// A session of `who`'s with its execution, under `parent`.
    pub(super) fn open(
        &self,
        kind: SessionKind,
        who: &str,
        title: &str,
        parent: Option<&Execution>,
    ) -> Execution {
        let mut rec = SessionRecord::new(kind, None);
        let who = Authority {
            principal: who.into(),
            ..Default::default()
        };
        let k = &self.core.kernel;
        let mut e = k
            .open_execution(&rec.session_id, kind, who, None, None)
            .unwrap();
        e.parent = parent.map(|p| p.id.clone());
        self.put(&e.id, kinds::EXECUTION, &e);
        rec.execution_id = Some(e.id.clone());
        rec.title = Some(title.into());
        self.core.store.put_session(&rec.session_id, &rec).unwrap();
        e
    }

    pub(super) fn row(
        &self,
        at: u64,
        kind: &str,
        session: Option<&str>,
        turn: Option<&str>,
        data: Value,
    ) {
        let row = json!({"at_unix_ms": at, "kind": kind, "session_id": session, "turn_id": turn, "data": data});
        self.core.store.append_ledger(&row).unwrap();
    }

    /// A turn of `e`'s at `place`, opened by a message on `surface`, that cost `usd`.
    pub(super) fn turn(&mut self, e: &Execution, place: &str, surface: Option<&str>, usd: f64) {
        self.n += 1;
        let (turn, ask) = (format!("trn_{}", self.n), format!("nod_{}", self.n));
        if let Some(s) = surface {
            let mark = OwnerMark {
                node: ask.clone(),
                in_person: true,
                owner_handle: None,
                peer: Peer::Person,
                agent: None,
                surface: s.into(),
                place: place.into(),
                arrived_session: e.session_id.clone(),
                ran_session: e.session_id.clone(),
                author: None,
                at_ms: self.now,
            };
            self.put(&format!("said.{ask}"), kinds::META, &mark);
        }
        let x = Exchange {
            turn_id: turn.clone(),
            session_id: e.session_id.clone(),
            place: place.into(),
            private: true,
            opened_by: Opener::Message,
            person: None,
            start_ms: self.now,
            end_ms: None,
            ask: surface.map(|_| ask),
            reply: None,
            messages: vec![],
            stop: None,
            rebuilt: false,
        };
        self.core
            .store
            .append(&[exchange_record(&x).unwrap()])
            .unwrap();
        let data = json!({"cost_usd": usd, "model": "m-big", "usage": {"input_tokens": 10, "output_tokens": 1}});
        self.row(
            self.now,
            "turn.ended",
            Some(&e.session_id),
            Some(&turn),
            data,
        );
    }

    /// Where a step of yesterday's began, before today's turns.
    fn day(&self) -> u64 {
        (self.now / STEP - 5) * STEP
    }

    pub(super) fn spend(&self, p: LedgerSpendParams) -> LedgerSpendResult {
        let by = Some("part".into());
        self.core
            .ledger_spend(LedgerSpendParams { by, ..p })
            .unwrap()
    }
}

/// The groups, and every flow in them, are the turns' total and what stands beside them, to the micro-dollar.
fn adds_up(r: &LedgerSpendResult) {
    let micros = |usd: f64| (usd * 1e6).round() as i64;
    let groups: i64 = r.groups.iter().map(|g| micros(g.usd)).sum();
    assert_eq!(
        groups,
        micros(r.total_usd) + micros(r.beside_usd.unwrap()),
        "{r:#?}"
    );
    for g in &r.groups {
        assert_eq!(
            g.flows.iter().map(|f| micros(f.usd)).sum::<i64>(),
            micros(g.usd),
            "{g:#?}"
        );
    }
    let turns: u64 = r
        .groups
        .iter()
        .filter(|g| g.part.as_deref() != Some("upkeep"))
        .map(|g| g.turns)
        .sum();
    assert_eq!(turns, r.turns, "each turn once: {r:#?}");
}

/// Each session: its name here, its kind, whose it is, its title, and what it hangs under.
const SESSIONS: &str = "
    talk     | talk | operator | How is it going?         |
    task     | task | operator | Chart the harbour        | talk
    check    | task | operator | Check the chart          | task
    old      | talk | self     | Improve: a shorter line  |
    old-task | task | self     | Try the shorter line     | old
    routine  | talk | operator | routine                  |
    run      | task | operator | Monday's review          | routine
    asked    | talk | operator | Reply with ok            |
    again    | talk | operator | Reply with yes           |
    program  | talk | an-agent | A program asks           |
    page     | talk | operator | On the page              |
    fork     | talk | operator | A fork                   |
    early    | talk | operator | From before              |
    thread   | talk | operator | An old thread            |
";

/// Each turn: what it was, its session, where it was, the surface of its message if it had one, and where it belongs.
const CASES: &str = "
    a message in the DM             | talk     | discord:dm:7      | discord | place:discord:dm:7 | DM @ada
    a reminder in the DM            | talk     | discord:dm:7      |         | place:discord:dm:7 | DM @ada
    a fork, by its own exchange     | fork     | discord:dm:7      | discord | place:discord:dm:7 | DM @ada
    a question at the terminal      | asked    | local:/a          | cli     | place:cli          | The terminal
    another, in another folder      | again    | local:/c          | cli     | place:cli          | The terminal
    a program at the terminal       | program  | local:/a          | cli     | place:cli          | The terminal
    the same one through MCP        | program  | local:/a          | mcp     | place:mcp          | Other programs
    the web page                    | page     | local:/b          | web     | place:web          | The web
    no place on record              | early    | unknown           |         | place:before       | Before places were kept
    a retired thread                | thread   | thread:kelp       |         | place:before       | Before places were kept
    a task asked for in the DM      | task     | discord:dm:7      |         | work:task          | Chart the harbour
    his words in the task's channel | task     | discord:channel:9 | discord | work:task          | Chart the harbour
    a check under the task          | check    | discord:dm:7      |         | work:task          | Chart the harbour
    a routine's run                 | run      | discord:dm:7      |         | work:routine       | Weekly review
    the routine's own turn          | routine  | discord:dm:7      |         | work:routine       | Weekly review
    the old loop                    | old      | local:/a          |         | work:self-before   | Improving himself, before 1 January
    a task of the old loop's        | old-task | local:/a          |         | work:self-before   | Improving himself, before 1 January
";

fn rows(table: &str) -> impl Iterator<Item = Vec<&str>> {
    let lines = table.lines().filter(|l| l.contains('|'));
    lines.map(|l| l.split('|').map(str::trim).collect())
}

/// The world above, each of its turns where it belongs, and what was paid beside them.
pub(super) fn world() -> (Rig, HashMap<String, Execution>) {
    let mut r = Rig::new();
    let mut by: HashMap<String, Execution> = HashMap::new();
    for s in rows(SESSIONS) {
        let kind = match s[1] {
            "task" => SessionKind::Task,
            _ => SessionKind::Conversation,
        };
        let e = r.open(kind, s[2], s[3], by.get(s[4]));
        by.insert(s[0].into(), e);
    }
    let spec = RoutineSpec {
        session_id: by["routine"].session_id.clone(),
        title: "Weekly review".into(),
        ..Default::default()
    };
    let spec = crate::routine::spec_record(&spec).unwrap();
    r.core.store.append(&[spec]).unwrap();
    for (i, c) in rows(CASES).enumerate() {
        let e = &by[c[1]];
        // Thirds of a cent, so that a sum of rounded turns would drift.
        let surface = Some(c[3]).filter(|s| !s.is_empty());
        r.turn(e, c[2], surface, 0.01 / 3.0 + i as f64);
        let turn = format!("trn_{}", r.n);
        let (key, name) = crate::part::Sorter::new(&r.core).of(&e.session_id, Some(&turn));
        let work = c[4].strip_prefix("work:").and_then(|s| by.get(s));
        let want = work.map_or(c[4].to_string(), |e| format!("work:{}", e.session_id));
        assert_eq!((key, name.as_str()), (want, c[5]), "{}", c[0]);
    }
    // What no turn booked. A learning run's calls are in the run's own row.
    let day = r.day();
    let paid = [
        (
            day,
            "judge.call",
            "talk",
            json!({"cost_micros": 1_000, "budget": "judge", "model": "jev", "usage": {"input_tokens": 900, "output_tokens": 3}}),
        ),
        (
            day + 1,
            "judge.call",
            "",
            json!({"cost_micros": 7_000, "budget": "replay", "model": "jev"}),
        ),
        (day + 2, "judge.replay", "", json!({"cost_usd": 0.007})),
        (
            day + 3,
            "judge.proposal",
            "",
            json!({"writer_usd": 0.02, "cost_usd": null}),
        ),
        (
            r.now - 10,
            "people.extracted",
            "",
            json!({"cost_usd": 0.3, "model": "m-small"}),
        ),
        (
            r.now,
            "keep_warm",
            "talk",
            json!({"cost_usd": 0.5, "model": "m-big"}),
        ),
        (
            r.now,
            "speech.transcribed",
            "check",
            json!({"cost_usd": 0.04, "model": "ears"}),
        ),
    ];
    for (at, kind, session, data) in paid {
        let session = by.get(session).map(|e| e.session_id.as_str());
        r.row(at, kind, session, None, data);
    }
    (r, by)
}

#[test]
fn every_hard_case_has_one_place_to_go_and_the_parts_add_up() {
    let (r, by) = world();
    let day = r.day();
    let all = r.spend(LedgerSpendParams::default());
    adds_up(&all);
    let turns = rows(CASES).count() as u64;
    assert_eq!((all.turns, all.beside_usd), (turns, Some(0.868)));
    let usd = |k: &str| all.groups.iter().find(|g| g.key == k).map(|g| g.usd);
    let upkeep = ["judging", "memory", "other"].map(|k| usd(&format!("upkeep:{k}")));
    assert_eq!(upkeep, [Some(0.028), Some(0.3), Some(0.5)]);
    let parts: Vec<&str> = all
        .groups
        .iter()
        .filter_map(|g| g.part.as_deref())
        .collect();
    assert!(
        parts.is_sorted_by_key(|p| ["place", "work", "upkeep"].iter().position(|x| x == p)),
        "{parts:?}"
    );
    let task = format!("work:{}", by["task"].session_id);
    let t = all.groups.iter().find(|g| g.key == task).unwrap();
    assert_eq!(
        (t.sessions, t.turns, t.open.as_ref()),
        (2, 3, Some(&by["task"].session_id)),
        "a press opens the task, not its check, which spoke last"
    );
    assert!(
        t.flows.iter().any(|f| f.model == "ears" && f.usd == 0.04),
        "speech goes with its task: {t:?}"
    );

    // The total is every other axis's, whatever the limit; what is past it folds inside its part.
    let by_session = LedgerSpendParams {
        by: Some("session".into()),
        ..Default::default()
    };
    assert_eq!(
        r.core.ledger_spend(by_session).unwrap().total_usd,
        all.total_usd
    );
    for limit in [1, 3, 200] {
        let few = r.spend(LedgerSpendParams {
            limit: Some(limit),
            ..Default::default()
        });
        adds_up(&few);
        let upkeep = |r: &LedgerSpendResult| {
            r.groups
                .iter()
                .filter(|g| g.part.as_deref() == Some("upkeep"))
                .map(|g| g.label.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(upkeep(&few), upkeep(&all), "upkeep never folds");
        let names: u64 = few.groups.iter().map(|g| g.folded.unwrap_or(1)).sum();
        assert_eq!(
            names,
            all.groups.len() as u64,
            "every name is shown or counted"
        );
    }
    // Every window: whole steps, its ends inside one, and with nothing in it.
    for (since, until, beside) in [
        (Some(day), None, 0.868),
        (Some(day), Some(day + STEP - 1), 0.028),
        (Some(day + STEP), None, 0.84),
        (Some(r.now - 10), Some(r.now - 5), 0.3),
        (Some(r.now - 5), None, 0.54),
        (None, Some(r.now - 5), 0.328),
        (None, Some(day - 1), 0.0),
    ] {
        let w = r.spend(LedgerSpendParams {
            since_ms: since,
            until_ms: until,
            ..Default::default()
        });
        adds_up(&w);
        assert_eq!(w.beside_usd, Some(beside), "{since:?} {until:?}");
    }
}

/// The past of what no turn booked is read a page at a time, and until it is through, upkeep is left out and nothing says it is
/// zero. What was read is kept: the next start goes on from there, and counts nothing twice.
#[test]
fn upkeep_is_absent_until_its_past_is_read_and_a_start_goes_on_from_there() {
    let r = Rig::new();
    for i in 0..1_200u64 {
        let data = json!({"cost_micros": 10, "model": "jev"});
        r.row(r.now - 2_000 + i, "judge.call", None, None, data);
    }
    let first = r.spend(LedgerSpendParams::default());
    assert_eq!((first.beside_usd, first.groups.len()), (None, 0));
    assert_eq!(r.core.health().beside_turns_usd_total, None);
    while r.core.beside.read_on(&r.core.store).unwrap() == Some(false) {}
    assert_eq!(
        r.spend(LedgerSpendParams::default()).beside_usd,
        Some(0.012)
    );
    assert_eq!(r.core.health().beside_turns_usd_total, Some(0.012));

    let again = crate::beside::Beside::default();
    assert_eq!(
        again.read_on(&r.core.store).unwrap(),
        Some(true),
        "only the rows past what was kept"
    );
    assert_eq!(again.total_usd(), Some(0.012));
}
