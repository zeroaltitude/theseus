//! `fleet.list` (343) over the made-up world of `tests_spend_part.rs`: every row once, on its deck, and the sums the Money
//! river's own. Every name is invented.

use theseus_kernel::{ExecState, Execution, Proposal, RetryClass};
use theseus_protocol::fleet::*;
use theseus_protocol::ship::ShipDeckParams;
use theseus_protocol::tasks::{TaskKind, TaskRecord};
use theseus_protocol::work::card::{Started, StartedBy};
use theseus_protocol::{LedgerSpendParams, SessionKind};
use theseus_store::kinds;

use super::tests_spend_part::{world, Rig};
use crate::session::SessionRecord;

fn fleet(r: &Rig, p: FleetListParams) -> FleetListResult {
    r.core.fleet_list(p).unwrap()
}

/// `e` ended so, `days` ago.
fn end(r: &Rig, e: &Execution, state: ExecState, days: u64) {
    let e = Execution {
        state,
        ended_reason: Some("the chart has no scale".into()),
        updated_at_ms: r.now - days * 24 * 3_600_000,
        ..e.clone()
    };
    r.put(&e.id, kinds::EXECUTION, &e);
}

fn of<'a>(l: &'a FleetListResult, name: &str) -> &'a FleetRow {
    let found = l.rows.iter().find(|r| r.name == name);
    found.unwrap_or_else(|| panic!("no {name}: {l:#?}"))
}

fn micros(usd: f64) -> i64 {
    (usd * 1e6).round() as i64
}

#[test]
fn every_place_and_task_has_one_row_and_the_sums_are_the_rivers() {
    let (r, by) = world();
    while r.core.beside.read_on(&r.core.store).unwrap() == Some(false) {}
    let new = r.open(
        SessionKind::Task,
        "operator",
        "Not begun",
        Some(&by["talk"]),
    );
    end(&r, &by["check"], ExecState::Complete, 0);
    // The DM's model started it, for a project.
    let its = &by["task"].session_id;
    let record = |id: String, title: &str, kind, parent| TaskRecord {
        id,
        title: title.into(),
        kind,
        parent,
        ..Default::default()
    };
    let own = crate::task_graph::of_session(its);
    let project = record("tsk_p".into(), "The harbour", TaskKind::Project, None);
    let under = Some(project.id.clone());
    for t in [&project, &record(own, "Chart", TaskKind::Item, under)] {
        r.put(&t.id, kinds::TASK, t);
    }
    let started = Started::new(StartedBy::Conversation, None);
    let started = crate::started::record(its, &started).unwrap();
    r.core.store.append(&[started]).unwrap();
    // Where its conversation speaks is not known, so nothing is said of it.
    let l = fleet(&r, FleetListParams::default());
    assert_eq!(of(&l, "Chart the harbour").line, "The harbour · 1 helper");
    let bound = r.core.outbox.bind_place("dm:7", &by["talk"].session_id);
    bound.unwrap();
    let l = fleet(&r, FleetListParams::default());

    let names = |deck| -> Vec<&str> {
        let on = l.rows.iter().filter(|r| r.deck == deck);
        let mut names: Vec<&str> = on.map(|r| r.name.as_str()).collect();
        names.sort_unstable();
        names
    };
    assert_eq!(names(FleetDeck::Ship), ["Theseus"]);
    assert_eq!(
        names(FleetDeck::Out),
        ["Chart the harbour", "Not begun", "Weekly review"]
    );
    assert_eq!(
        names(FleetDeck::Port),
        ["DM @ada", "Other programs", "The terminal", "The web"]
    );
    assert_eq!(
        names(FleetDeck::Before),
        [
            "Before places were kept",
            "Improving himself, before 1 January"
        ]
    );
    assert!(l.rows.is_sorted_by_key(|r| r.deck));

    // To the micro-dollar, each row is its name in the river, and the ship is the places together.
    let river = r.spend(LedgerSpendParams::default());
    for g in river
        .groups
        .iter()
        .filter(|g| g.part.as_deref() != Some("upkeep"))
    {
        let row = l.rows.iter().find(|r| r.key == g.key).unwrap();
        assert_eq!(
            (micros(row.usd), row.turns),
            (micros(g.usd), g.turns),
            "{g:#?}"
        );
    }
    for part in ["place", "work", "upkeep"] {
        let its = river
            .groups
            .iter()
            .filter(|g| g.part.as_deref() == Some(part));
        let sum: i64 = its.map(|g| micros(g.usd)).sum();
        assert_eq!(micros(l.parts[part]), sum, "{part}");
    }
    assert_eq!(micros(of(&l, "Theseus").usd), micros(l.parts["place"]));

    let task = of(&l, "Chart the harbour");
    assert_eq!(task.line, "The harbour · asked in DM @ada · 1 helper");
    assert_eq!(task.open.as_deref(), Some(by["task"].session_id.as_str()));
    assert_eq!((task.tokens_in, task.tokens_out), (30, 3));
    let hand = &task.hands[0];
    assert_eq!(hand.session, by["check"].session_id);
    assert_eq!((&hand.under, hand.state), (its, FleetState::Reported));
    let none = of(&l, "Not begun");
    assert_eq!((none.turns, none.open.as_ref()), (0, Some(&new.session_id)));
    assert_eq!(of(&l, "Weekly review").line, "a routine · 1 run");
    for row in &l.rows {
        let said = format!("{} {}", row.name, row.line).to_lowercase();
        assert!(!said.contains("session"), "{said}");
    }
}

/// A question is on the place its turn was in, and the place opens there, though another talk was there since.
#[test]
fn a_question_stands_where_it_was_asked() {
    let (r, by) = world();
    let (k, talk) = (&r.core.kernel, &by["talk"]);
    let mut rec: SessionRecord = r.core.store.get_session(&talk.session_id).unwrap().unwrap();
    rec.last_turn_id = Some("trn_1".into());
    r.core.store.put_session(&talk.session_id, &rec).unwrap();
    let port = |l: &FleetListResult| (of(l, "DM @ada").asks.clone(), of(l, "DM @ada").open.clone());
    let before = port(&fleet(&r, FleetListParams::default()));
    assert_eq!(before, (vec![], Some(by["fork"].session_id.clone())));
    let p = Proposal {
        tool: "proc.run".into(),
        args: serde_json::json!({"argv": ["true"]}),
        resource: None,
        policy_context: serde_json::Value::Null,
    };
    k.wake_input(&talk.id).unwrap();
    let guard = k.admit(&talk.id).unwrap();
    let a = k.plan_confirm(&guard, &p, RetryClass::SafeToRepeat, None);
    let asked = a.unwrap().correlation_id;
    let l = fleet(&r, FleetListParams::default());
    assert_eq!(port(&l), (vec![asked], Some(talk.session_id.clone())));
    assert!(l
        .rows
        .iter()
        .all(|r| r.asks.is_empty() || r.name == "DM @ada"));
}

#[test]
fn a_boat_comes_back_grows_old_and_was_out_before() {
    let mut r = Rig::new();
    let talk = r.open(SessionKind::Conversation, "operator", "talk", None);
    let (back, lost) = (
        r.open(SessionKind::Task, "operator", "Back", Some(&talk)),
        r.open(SessionKind::Task, "operator", "Lost", Some(&talk)),
    );
    let old = r.open(SessionKind::Task, "operator", "Old", Some(&talk));
    r.turn(&back, "discord:dm:7", None, 1.0);
    end(&r, &back, ExecState::Complete, 0);
    end(&r, &lost, ExecState::Failed, 2);
    end(&r, &old, ExecState::Cancelled, 9);

    let l = fleet(&r, FleetListParams::default());
    let at = |l: &FleetListResult, name: &str| (of(l, name).deck, of(l, name).state);
    assert_eq!(at(&l, "Back"), (FleetDeck::Back, FleetState::Reported));
    assert_eq!(at(&l, "Lost"), (FleetDeck::Back, FleetState::Failed));
    assert!(of(&l, "Lost").line.ends_with("the chart has no scale"));
    assert_eq!(
        (l.older, l.rows.iter().any(|r| r.name == "Old")),
        (1, false)
    );
    // A review that did not pass has reported, and the work is not done.
    let sent = Execution {
        state: ExecState::Complete,
        ended_reason: Some(format!(
            "{}1: 2 things to mend",
            theseus_protocol::SENT_BACK
        )),
        ..lost
    };
    r.put(&sent.id, kinds::EXECUTION, &sent);
    let l = fleet(&r, FleetListParams::default());
    assert_eq!(at(&l, "Lost"), (FleetDeck::Back, FleetState::SentBack));
    assert!(of(&l, "Lost").line.ends_with("2 things to mend"));
    let older = FleetListParams {
        older: true,
        ..Default::default()
    };
    assert_eq!(
        at(&fleet(&r, older), "Old"),
        (FleetDeck::Older, FleetState::Stopped)
    );

    // Then it had not ended, and its turn was not booked.
    end(&r, &back, ExecState::Complete, 0);
    r.turn(&back, "discord:dm:7", None, 1.0);
    let then = FleetListParams {
        at_ms: Some(r.now - 1),
        ..Default::default()
    };
    let l = fleet(&r, then);
    assert!(l.rows.iter().all(|r| r.usd == 0.0), "{l:#?}");
}

/// A boat and its way back are decided once (`boats.rs`): by the end of its run, and not by the last word said in it.
#[test]
fn fleet_and_the_ship_say_the_same_of_a_task_that_waited_ten_days_and_was_cancelled_today() {
    let mut r = Rig::new();
    let now = r.now;
    let talk = r.open(SessionKind::Conversation, "operator", "talk", None);
    let open = |name: &str| r.open(SessionKind::Task, "operator", name, Some(&talk));
    let (waited, over) = (open("Waited"), open("Over"));
    // Its last turn was ten days ago; the other ended then, and a word was said in it today.
    r.now = now - 10 * 24 * 3_600_000;
    r.turn(&waited, "discord:dm:7", None, 1.0);
    r.now = now;
    r.turn(&over, "discord:dm:7", None, 1.0);
    end(&r, &waited, ExecState::Cancelled, 0);
    end(&r, &over, ExecState::Complete, 10);

    let deck = r.core.ship_deck(&Default::default()).unwrap();
    let boats: Vec<_> = (deck.boats.iter())
        .map(|b| (b.session_id.as_str(), b.out, b.at_ms))
        .collect();
    assert_eq!(boats, [(waited.session_id.as_str(), false, now)]);
    assert_eq!((deck.out, deck.back_day, deck.back_week), (0, 1, 1));
    let l = fleet(&r, FleetListParams::default());
    let row = of(&l, "Waited");
    let said = (row.deck, row.state, row.at_ms);
    assert_eq!(said, (FleetDeck::Back, FleetState::Stopped, now));
    assert_eq!(l.older, 1, "what ended ten days ago is an older one");
}

/// To dismiss an old failure is no way back, and it was not out all the time until then.
#[test]
fn a_failure_of_twenty_days_ago_that_he_dismisses_now_stays_as_old_as_it_is_on_both_pages() {
    let r = Rig::new();
    let then = r.now - 20 * 24 * 3_600_000;
    let talk = r.open(SessionKind::Conversation, "operator", "talk", None);
    let lost = r.open(SessionKind::Task, "operator", "Lost", Some(&talk));
    let run = Execution {
        created_at_ms: then - 1000,
        ..lost.clone()
    };
    end(&r, &run, ExecState::Failed, 20);
    let mut rec: SessionRecord = (r.core.store.get_session(&lost.session_id))
        .unwrap()
        .unwrap();
    rec.last_active_ms = then;
    r.core.store.put_session(&lost.session_id, &rec).unwrap();
    assert!(r.core.kernel.dismiss_execution(&lost.id).unwrap().written);
    let told = r.core.kernel.execution(&lost.id).unwrap().unwrap();
    assert!(
        told.updated_at_ms >= r.now,
        "the dismissal is written on the run"
    );

    for at_ms in [None, Some(then + 10 * 24 * 3_600_000)] {
        let d = r.core.ship_deck(&ShipDeckParams { at_ms }).unwrap();
        assert_eq!((d.out, d.back_day, d.back_week), (0, 0, 0), "{at_ms:?}");
        let all = FleetListParams { at_ms, older: true };
        let l = fleet(&r, all);
        let row = of(&l, "Lost");
        let said = (row.deck, row.state, row.at_ms);
        assert_eq!(
            said,
            (FleetDeck::Older, FleetState::Failed, then),
            "{at_ms:?}"
        );
    }
    let soon = Some(then + 24 * 3_600_000);
    let d = r.core.ship_deck(&ShipDeckParams { at_ms: soon }).unwrap();
    assert_eq!(
        (d.out, d.back_day),
        (0, 1),
        "the day after, it had just come back"
    );
}
