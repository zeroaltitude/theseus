//! `ledger.spend` (issue 86): the sessions' own turns, summed in a window and grouped, as ONE read for the agent,
//! the CLI and the cockpit. Its total is what `budget.list` shows as the sessions' lifetime cost, an imported
//! session has no cost recorded (not zero), a turn is counted once, and a window's rows are the window's.
//! Every name is invented.

use std::sync::Arc;

use serde_json::{json, Value};
use theseus_ontology::{CategoryId, MemberList, Membership, Origin, Record};
use theseus_protocol::import::{ImportEpisodesParams, ImportLine};
use theseus_protocol::{
    error_code, BudgetListResult, BudgetRow, LedgerSpendParams, LedgerSpendResult,
    OntologyCategoryAddParams, SessionKind, SessionOpenParams, Usage,
};

use super::{Core, Parts};
use crate::exchange::{self, Exchange, Opener};
use crate::import::{episode, session_id_of, write};
use crate::provider::{FakeProvider, Scripted};
use crate::session::SessionRecord;
use crate::store::Store;
use crate::test_support::turn_in;
use crate::Config;

fn billed(input: u64, output: u64) -> Scripted {
    Scripted::Billed {
        usage: Usage {
            input_tokens: input,
            output_tokens: output,
            ..Usage::default()
        },
        then: Box::new(Scripted::text("ok")),
    }
}

fn core_with(script: Vec<Scripted>) -> (Arc<Core>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = Config::example();
    cfg.server.state_dir = dir.path().to_string_lossy().into_owned();
    let store = Store::open(&dir.path().join("store")).unwrap();
    let fake = Arc::new(FakeProvider::scripted(script));
    (
        Core::build(Parts::for_tests(cfg, fake, store)).unwrap(),
        dir,
    )
}

fn session(core: &Core) -> String {
    let rec = SessionRecord::new(SessionKind::Conversation, None);
    core.store.put_session(&rec.session_id, &rec).unwrap();
    rec.session_id
}

/// A ledger row, planted. Rows go in in time order, so each counts at its own time in the index.
fn put(core: &Core, at: u64, kind: &str, session: &str, turn: &str, data: Value) {
    core.store
        .append_ledger(&json!({"at_unix_ms": at, "kind": kind, "session_id": session, "turn_id": turn, "data": data}))
        .unwrap();
}

fn spend(core: &Core, p: LedgerSpendParams) -> LedgerSpendResult {
    let r = core.ledger_spend(p).unwrap();
    assert!(!r.building, "the index is built");
    r
}

fn by(core: &Core, axis: &str) -> LedgerSpendResult {
    spend(
        core,
        LedgerSpendParams {
            by: Some(axis.into()),
            ..Default::default()
        },
    )
}

fn every(r: &BudgetListResult) -> Vec<&BudgetRow> {
    let mut rows = Vec::new();
    let mut pending: Vec<_> = r.executions.iter().collect();
    while let Some(row) = pending.pop() {
        rows.push(row);
        pending.extend(&row.tasks);
    }
    rows
}

const DAY: u64 = 86_400_000;

/// THE agreement: turns really run and priced, and the whole ledger's total is what `budgets` adds up as the
/// sessions' lifetime, to the cent; each session's figure is its own row's. Every window of one session is its
/// own figure, and the groups of any axis that does not overlap add to the total.
#[tokio::test]
async fn the_total_is_what_budgets_lists_as_lifetime_to_the_cent() {
    let (core, _dir) = core_with(vec![
        billed(1_000, 200),
        billed(5_000, 900),
        billed(20_000, 3_000),
        billed(700, 70),
        billed(123_456, 7_890),
    ]);
    let a = turn_in(&core, None, "one").await.session_id;
    turn_in(&core, Some(&a), "two").await;
    turn_in(&core, Some(&a), "three").await;
    let b = turn_in(&core, None, "four").await.session_id;
    turn_in(&core, Some(&b), "five").await;

    let budgets = core.budget_list().unwrap();
    let lifetime = budgets.totals.lifetime_usd;
    assert!(lifetime > 0.0, "the turns were priced: {lifetime}");
    let all = by(&core, "session");
    assert_eq!((all.turns, all.sessions), (5, 2), "{all:?}");
    assert_eq!(all.turns_without_cost, 0);
    assert!(
        (all.total_usd - lifetime).abs() < 1e-12,
        "{} against {lifetime}",
        all.total_usd
    );
    assert_eq!(format!("{:.2}", all.total_usd), format!("{lifetime:.2}"));
    for row in every(&budgets) {
        let g = all.groups.iter().find(|g| g.key == row.session_id).unwrap();
        assert!(
            (g.usd - row.lifetime_usd).abs() < 1e-6,
            "{} {} {}",
            row.session_id,
            g.usd,
            row.lifetime_usd
        );
    }
    for axis in ["day", "model", "place"] {
        let r = by(&core, axis);
        let added: f64 = r.groups.iter().map(|g| g.usd).sum();
        assert!(
            (added - r.total_usd).abs() < 1e-5,
            "{axis}: {added}: groups are rounded to the micro"
        );
        assert!((r.total_usd - lifetime).abs() < 1e-12, "{axis}");
    }
    let one = spend(
        &core,
        LedgerSpendParams {
            session_id: Some(a.clone()),
            ..Default::default()
        },
    );
    let row = every(&budgets)
        .into_iter()
        .find(|r| r.session_id == a)
        .unwrap();
    assert_eq!(one.turns, 3);
    assert!((one.total_usd - row.lifetime_usd).abs() < 1e-6);
}

/// Seven booked turns over three days in two sessions, one twice, one with no cost, one failed, one ahead of the
/// windows: returns the core, the first session, now, and the second day.
fn windows_rig() -> (Arc<Core>, tempfile::TempDir, String, u64, u64) {
    let (core, dir) = core_with(vec![]);
    let (s1, s2) = (session(&core), session(&core));
    let now = theseus_protocol::now_unix_ms();
    let (a, b, c) = (now - 3 * DAY, now - 2 * DAY, now - DAY);
    put(
        &core,
        a,
        "turn.ended",
        &s1,
        "trn_a",
        json!({"cost_usd": 1.25, "model": "m-big"}),
    );
    put(
        &core,
        a + 1,
        "turn.ended",
        &s1,
        "trn_a",
        json!({"cost_usd": 1.25, "model": "m-big"}),
    );
    put(
        &core,
        b,
        "turn.ended",
        &s1,
        "trn_b",
        json!({"cost_usd": 0.5, "model": "m-small"}),
    );
    put(
        &core,
        c,
        "turn.failed",
        &s2,
        "trn_c",
        json!({"cost_usd": 0.25, "class": "internal"}),
    );
    put(
        &core,
        c + 1,
        "turn.ended",
        &s2,
        "trn_d",
        json!({"cost_usd": null, "model": "m-big"}),
    );
    put(
        &core,
        c + 2,
        "turn.started",
        &s2,
        "trn_e",
        json!({"cost_usd": 99.0}),
    );
    put(
        &core,
        now + DAY,
        "turn.ended",
        &s2,
        "trn_f",
        json!({"cost_usd": 5.0, "model": "m-big"}),
    );
    (core, dir, s1, now, b)
}

/// Windows are by the turn's own time (the index counts a row at the time it was written, so a window's end is
/// ahead of now here and the row's own time decides); a day is the daemon's local day; a turn counted once even if
/// a second accounting row names it; a failed turn has no model; a turn with no known cost is counted and not
/// priced; the costliest groups come first, and what a limit leaves out is counted and summed.
#[test]
fn windows_days_models_and_duplicates() {
    let (core, _dir, s1, now, b) = windows_rig();
    let end = Some(now + DAY / 2);
    let by = |axis: &str, since: Option<u64>| {
        spend(
            &core,
            LedgerSpendParams {
                since_ms: since,
                until_ms: end,
                by: Some(axis.into()),
                ..Default::default()
            },
        )
    };

    let all = by("model", None);
    assert_eq!(
        all.turns, 4,
        "trn_a once, only the two booking kinds, and not trn_f, ahead of the window: {all:?}"
    );
    assert_eq!(all.turns_without_cost, 1);
    assert!((all.total_usd - 2.0).abs() < 1e-12, "{}", all.total_usd);
    let keys: Vec<(&str, f64, u64)> = all
        .groups
        .iter()
        .map(|g| (g.key.as_str(), g.usd, g.turns))
        .collect();
    assert_eq!(
        keys,
        [
            ("m-big", 1.25, 2),
            ("m-small", 0.5, 1),
            ("(a failed turn)", 0.25, 1)
        ]
    );
    assert!(!all.overlaps && !all.no_cost_recorded);
    // With no end, the turn dated ahead is in.
    let open = spend(&core, LedgerSpendParams::default());
    assert!(
        (open.total_usd - 7.0).abs() < 1e-12 && open.turns == 5,
        "{open:?}"
    );

    let days = by("day", None);
    let usd: Vec<f64> = days.groups.iter().map(|g| g.usd).collect();
    assert_eq!(usd, [1.25, 0.5, 0.25], "oldest day first: {days:?}");
    let dates: Vec<&str> = days.groups.iter().map(|g| g.key.as_str()).collect();
    assert!(dates.windows(2).all(|w| w[0] < w[1]), "{dates:?}");

    let window = by("session", Some(b));
    assert_eq!((window.turns, window.since_ms), (3, Some(b)), "{window:?}");
    assert!((window.total_usd - 0.75).abs() < 1e-12 && window.groups[0].key == s1);
}

/// The costliest groups come first, what a limit leaves out is counted and summed, days keep the newest, and a
/// total alone has no groups.
#[test]
fn limits_keep_the_costliest_groups_and_the_newest_days() {
    let (core, _dir, s1, now, _) = windows_rig();
    let end = Some(now + DAY / 2);
    let limited = spend(
        &core,
        LedgerSpendParams {
            until_ms: end,
            by: Some("session".into()),
            limit: Some(1),
            ..Default::default()
        },
    );
    assert_eq!((limited.groups.len(), limited.more), (1, 1), "{limited:?}");
    assert_eq!(limited.groups[0].key, s1, "the costliest session first");
    assert!((limited.more_usd - 0.25).abs() < 1e-12);
    // The groups and what the limit left out are the total.
    assert!((limited.groups[0].usd + limited.more_usd - limited.total_usd).abs() < 1e-12);
    // Days keep the newest when a limit cuts them.
    let newest = spend(
        &core,
        LedgerSpendParams {
            until_ms: end,
            by: Some("day".into()),
            limit: Some(2),
            ..Default::default()
        },
    );
    let usd: Vec<f64> = newest.groups.iter().map(|g| g.usd).collect();
    assert_eq!((usd, newest.more), (vec![0.5, 0.25], 1));

    let total_only = spend(
        &core,
        LedgerSpendParams {
            until_ms: end,
            ..Default::default()
        },
    );
    assert!(total_only.groups.is_empty() && (total_only.total_usd - 2.0).abs() < 1e-12);
    let bad = core
        .ledger_spend(LedgerSpendParams {
            by: Some("colour".into()),
            ..Default::default()
        })
        .unwrap_err();
    assert_eq!(bad.code, error_code::INVALID_PARAMS);
}

/// An imported session has no cost recorded: asking for it says so and counts nothing, and the live totals
/// never hold it (as zero or as anything).
#[test]
fn an_imported_session_has_no_cost_recorded_and_is_never_zero() {
    let (core, _dir) = core_with(vec![]);
    let live = session(&core);
    put(
        &core,
        theseus_protocol::now_unix_ms(),
        "turn.ended",
        &live,
        "trn_a",
        json!({"cost_usd": 0.75, "model": "m"}),
    );
    let mut v = json!({
        "format": 1, "import_tag": "tern-2026-04", "episode_id": format!("ep_{:064x}", 0x7e44_0001u64),
        "source": episode::SOURCES[0], "agent": null,
        "place": {"kind": "dm", "name": "tern-1"},
        "as_of": {"start": "2026-04-03T09:00:00Z", "end": "2026-04-03T09:20:00Z"},
        "labels": {"sensitivity": "personal", "topic": ["tern/count"]},
        "summary": null,
        "messages": [{"idx": 0, "time": "2026-04-03T09:00:00Z", "author": "wren",
            "integrity": "operator", "text": "Tern count: forty on the north spit.",
            "unit": "unit-1", "sha256": "ab".repeat(32)}],
    });
    v["hash"] = json!(episode::hash_of(&v));
    write::import_batch(
        &core.store,
        &ImportEpisodesParams {
            file: "terns.jsonl".into(),
            lines: vec![ImportLine {
                line: 1,
                text: serde_json::to_string(&v).unwrap(),
            }],
            ..Default::default()
        },
        "test",
    )
    .unwrap();
    let imported = session_id_of(v["episode_id"].as_str().unwrap());
    let r = spend(
        &core,
        LedgerSpendParams {
            session_id: Some(imported),
            ..Default::default()
        },
    );
    assert!(
        r.no_cost_recorded && r.turns == 0 && r.groups.is_empty(),
        "{r:?}"
    );
    let live_only = by(&core, "session");
    assert_eq!((live_only.turns, live_only.sessions), (1, 1));
    assert!((live_only.total_usd - 0.75).abs() < 1e-12);
    let nobody = core
        .ledger_spend(LedgerSpendParams {
            session_id: Some("ses_nobody".into()),
            ..Default::default()
        })
        .unwrap_err();
    assert_eq!(nobody.code, error_code::NOT_FOUND);
}

/// A core with a person (one handle), a topic, two sessions (the first in the topic), and five booked turns whose
/// exchanges say a handle and a place (one has no exchange, one no person): returns the core, the person's id and
/// the topic's.
fn people_rig() -> (Arc<Core>, tempfile::TempDir, String, String) {
    let (core, dir) = core_with(vec![]);
    let ada = core
        .ontology_category_add(
            &OntologyCategoryAddParams {
                kind: Some("person".into()),
                name: "Ada Quill".into(),
                handles: vec!["discord:271828".into()],
                ..Default::default()
            },
            "the CLI",
        )
        .unwrap()
        .id;
    let harbor = core
        .ontology_category_add(
            &OntologyCategoryAddParams {
                kind: Some("topic".into()),
                name: "Harbor".into(),
                ..Default::default()
            },
            "the CLI",
        )
        .unwrap()
        .id;
    let (s1, s2) = (session(&core), session(&core));
    core.runner
        .ontology
        .write(
            &core.store,
            vec![Record::Members(MemberList {
                session: s1.clone(),
                kind: "topic".into(),
                members: vec![Membership::operator(CategoryId::parse(&harbor).unwrap(), 5)],
            })],
            Origin::Operator,
            |_| Ok(vec![]),
        )
        .unwrap();
    let t0 = theseus_protocol::now_unix_ms();
    for (i, (sid, turn, person, place)) in [
        (&s1, "trn_a", Some("discord:271828"), "discord:dock"),
        (&s1, "trn_b", Some("discord:271828"), "discord:dock"),
        (&s2, "trn_c", Some("discord:999"), "discord:pier"),
        (&s2, "trn_d", None, "discord:pier"),
    ]
    .into_iter()
    .enumerate()
    {
        put(
            &core,
            t0 + i as u64,
            "turn.ended",
            sid,
            turn,
            json!({"cost_usd": 1.0, "model": "m"}),
        );
        let e = Exchange {
            turn_id: turn.into(),
            session_id: sid.clone(),
            place: place.into(),
            private: true,
            opened_by: Opener::Message,
            person: person.map(String::from),
            start_ms: 1_000,
            end_ms: Some(2_000),
            ask: None,
            reply: None,
            messages: Vec::new(),
            stop: None,
            rebuilt: false,
        };
        core.store
            .append(&[exchange::exchange_record(&e).unwrap()])
            .unwrap();
    }
    // A turn with no exchange at all.
    put(
        &core,
        t0 + 9,
        "turn.ended",
        &s2,
        "trn_e",
        json!({"cost_usd": 1.0, "model": "m"}),
    );
    (core, dir, ada, harbor)
}

/// A person is the turn's exchange's, resolved to the category that holds their handle (a turn with no exchange
/// is `unknown`); a topic is each topic the session holds, counted in each (so the groups may add to more than
/// the total, which says so); a place is the exchange's, else where the session speaks.
#[test]
fn person_topic_and_place_come_from_the_exchange_and_the_memberships() {
    let (core, _dir, ada, harbor) = people_rig();
    let people = by(&core, "person");
    let seen: Vec<(&str, &str, f64)> = people
        .groups
        .iter()
        .map(|g| (g.key.as_str(), g.label.as_str(), g.usd))
        .collect();
    assert_eq!(
        seen,
        [
            (ada.as_str(), "Ada Quill", 2.0),
            ("unknown", "no person recorded", 2.0),
            ("discord:999", "discord:999", 1.0),
        ]
    );
    assert!(!people.overlaps);
    assert_eq!(
        people.groups[0].held,
        Some(0),
        "a person's category holds no session of its own here"
    );

    let topics = by(&core, "topic");
    let seen: Vec<(&str, f64)> = topics
        .groups
        .iter()
        .map(|g| (g.key.as_str(), g.usd))
        .collect();
    assert_eq!(
        seen,
        [("(none)", 3.0), (harbor.as_str(), 2.0)],
        "{topics:?}"
    );
    assert!(topics.overlaps);

    let places = by(&core, "place");
    let seen: Vec<(&str, f64)> = places
        .groups
        .iter()
        .map(|g| (g.key.as_str(), g.usd))
        .collect();
    assert_eq!(seen[0].0, "discord:dock");
    assert!(
        seen.iter()
            .any(|(k, u)| *k == "discord:pier" && (*u - 2.0).abs() < 1e-12),
        "{seen:?}"
    );
}

/// Two readers of a lifetime add the same dollars in a different order (a ledger's turns in the order they were
/// booked, a session's subtotals one session at a time), and a binary sum's last bits depend on the order: 0.01 then
/// 0.02 and 0.005 is 0.034999999999999996 one way and 0.035 the other, which print as two different cents. Both
/// round to the micro-dollar, the unit money is kept in, so they print the same.
#[test]
fn an_order_of_adding_never_prints_a_different_cent() {
    let (core, _dir) = core_with(vec![]);
    let open = |core: &Core| {
        core.open_session(SessionOpenParams::default())
            .unwrap()
            .session_id
    };
    let (a, b) = (open(&core), open(&core));
    let at = theseus_protocol::now_unix_ms();
    for (sid, cost) in [(&a, 0.01), (&b, 0.02), (&b, 0.005)] {
        core.store
            .update_session(sid, |rec| {
                rec.cost_usd += cost;
                Ok(vec![])
            })
            .unwrap();
    }
    put(
        &core,
        at,
        "turn.ended",
        &a,
        "trn_a",
        json!({"cost_usd": 0.01, "model": "m"}),
    );
    put(
        &core,
        at + 1,
        "turn.ended",
        &b,
        "trn_b",
        json!({"cost_usd": 0.02, "model": "m"}),
    );
    put(
        &core,
        at + 2,
        "turn.ended",
        &b,
        "trn_c",
        json!({"cost_usd": 0.005, "model": "m"}),
    );
    let spent = spend(&core, LedgerSpendParams::default());
    let lifetime = core.budget_list().unwrap().totals.lifetime_usd;
    assert_eq!(spent.total_usd, lifetime, "{} {lifetime}", spent.total_usd);
    assert_eq!(format!("{:.2}", spent.total_usd), format!("{lifetime:.2}"));
    assert_eq!(spent.total_usd, 0.035);
}

/// The window is each booking row's own time, not the time index's (when the row was written): a turn booked at T
/// and written a little after, a window that ends at T, and a clock that stepped back before the row was written.
#[test]
fn a_turn_is_in_its_own_window_whatever_time_the_index_wrote_it_at() {
    let (core, _dir) = core_with(vec![]);
    let s = session(&core);
    let now = theseus_protocol::now_unix_ms();
    // Booked at an hour ago, written now: the index counts it at now.
    let booked = now - 3_600_000;
    put(
        &core,
        booked,
        "turn.ended",
        &s,
        "trn_a",
        json!({"cost_usd": 0.5, "model": "m"}),
    );
    put(
        &core,
        booked + 1_000,
        "turn.ended",
        &s,
        "trn_b",
        json!({"cost_usd": 0.25, "model": "m"}),
    );
    let end = spend(
        &core,
        LedgerSpendParams {
            until_ms: Some(booked + 500),
            ..Default::default()
        },
    );
    assert_eq!(
        (end.turns, end.total_usd),
        (1, 0.5),
        "a window ending in the past: {end:?}"
    );
    let span = spend(
        &core,
        LedgerSpendParams {
            since_ms: Some(booked + 500),
            until_ms: Some(booked + 2_000),
            ..Default::default()
        },
    );
    assert_eq!((span.turns, span.total_usd), (1, 0.25), "{span:?}");
}

/// The same, with fractions of a micro-dollar (a catalog's price per token is not a whole micro): two sessions
/// whose turns are `0.0001`; `0.0001`, `0.0347995` add to a different last bit in the ledger's order and in a
/// session-first order, and the total is made of each session's figure at the micro in both readers.
#[test]
fn fractions_of_a_micro_never_print_a_different_cent() {
    let (core, _dir) = core_with(vec![]);
    let open = |core: &Core| {
        core.open_session(SessionOpenParams::default())
            .unwrap()
            .session_id
    };
    let (a, b) = (open(&core), open(&core));
    let at = theseus_protocol::now_unix_ms();
    let booked = [(&a, 0.0001), (&b, 0.0001), (&b, 0.0347995)];
    for (i, (sid, cost)) in booked.into_iter().enumerate() {
        core.store
            .update_session(sid, |rec| {
                rec.cost_usd += cost;
                Ok(vec![])
            })
            .unwrap();
        put(
            &core,
            at + i as u64,
            "turn.ended",
            sid,
            &format!("trn_{i}"),
            json!({"cost_usd": cost, "model": "m"}),
        );
    }
    let spent = spend(&core, LedgerSpendParams::default());
    let lifetime = core.budget_list().unwrap().totals.lifetime_usd;
    assert_eq!(spent.total_usd, lifetime, "{} {lifetime}", spent.total_usd);
    assert_eq!(format!("{:.2}", spent.total_usd), format!("{lifetime:.2}"));
}
