//! The self backlog (theseus-pw1q.7), through the core: a seeded day's
//! ledger files the right items, deduplicated, with their evidence; the same
//! cause tomorrow adds evidence and files nothing new; the rank is
//! deterministic; a keel-marked item never starts; `backlog_starts` caps the
//! starts; a dropped item never comes back; a non-owner's drop is refused
//! with an `approval.refused` row; and with the mode off or the switch
//! halted a night reads nothing and writes nothing.
//!
//! And `self.file` (theseus-cux0o): a person's own finding goes on the
//! backlog, marked as theirs for good, waits for the owner when its words
//! name a keel class, is never retired for its one sighting, is refused for a
//! stranger and in a job, and an agent's filing is marked as the agent's.

use std::sync::Arc;

use serde_json::{json, Value};
use theseus_protocol::rsi::{
    SelfBacklogParams, SelfDropParams, SelfFileParams, SelfMode, SelfMoveParams, SelfResumeParams,
};
use theseus_protocol::tasks::TaskState;

use super::tests::test_core;
use super::{Core, Parts};
use crate::approval::{Answerer, Refusal, Surface};
use crate::fact::rsi_pr::SelfBranchBuilt;
use crate::ledger::LedgerRow;
use crate::provider::FakeProvider;
use crate::test_support::rows;

const OWNER: u64 = 271_828_182_845_904_523;
const SOMEONE: u64 = 314_159_265_358_979_323;
const DAY: u64 = 86_400_000;
const HOUR: u64 = 3_600_000;

fn core_with(mode: SelfMode, starts: u32, max_open: u32) -> Arc<Core> {
    core_starting(mode, Some(starts), 1, max_open)
}

/// [`core_with`] with `backlog_starts` as the config has it (unset: the
/// pipeline's free slots) and `pipeline_builds` slots.
fn core_starting(mode: SelfMode, starts: Option<u32>, slots: u32, max_open: u32) -> Arc<Core> {
    let base = test_core("the tide is out");
    let mut cfg = (*base.cfg).clone();
    cfg.self_improve.mode = mode;
    // The host's disk is no test's business: 0 never warns.
    cfg.server.disk_warn_mb = 0;
    cfg.self_improve.backlog_starts = starts;
    cfg.self_improve.pipeline_builds = slots;
    cfg.self_improve.backlog_max_open = max_open;
    cfg.places.owner = Some(vec![format!("discord:{OWNER}")]);
    // A started item opens a tree (theseus-qh2tt): the repo is a throwaway
    // one, kept for the process (a few kilobytes in the temp dir).
    let repo = crate::rsi::tests_tree::fixture();
    cfg.self_improve.repo = Some(repo.place.repo.display().to_string());
    std::mem::forget(repo);
    let core = Core::build(Parts::for_tests(
        cfg,
        Arc::new(FakeProvider::default()),
        base.store.clone(),
    ))
    .unwrap();
    core.tools
        .self_pr
        .set_env(crate::rsi::tests_tree::hermetic());
    core
}

/// A second core over the same store: a restart of the daemon.
pub(super) fn acting_over(c: &Core) -> Arc<Core> {
    Core::build(Parts::for_tests(
        (*c.cfg).clone(),
        Arc::new(FakeProvider::default()),
        c.store.clone(),
    ))
    .unwrap()
}

/// A core that acts, with the switch released.
pub(super) fn acting(starts: u32, max_open: u32) -> Arc<Core> {
    let c = core_with(SelfMode::Act, starts, max_open);
    c.self_resume(&SelfResumeParams::default(), &Answerer::from("the CLI"))
        .unwrap();
    c
}

pub(super) fn cli() -> Answerer {
    Answerer::from("the CLI")
}

pub(super) fn stranger() -> Answerer {
    Answerer {
        label: format!("discord:{SOMEONE}"),
        surface: Surface::Discord,
        discord: Some(theseus_protocol::DiscordOrigin {
            user_id: SOMEONE.to_string(),
            channel_id: "900000000000000007".into(),
            guild_id: Some("900000000000000001".into()),
        }),
        agent: None,
    }
}

/// A ledger row at `at` ms.
fn seed(c: &Core, kind: &str, data: Value, at: u64) -> u64 {
    let mut row = LedgerRow::named(kind, None, None, data);
    row.at_unix_ms = at;
    c.store.append_ledger(&row).unwrap()
}

fn failed_turn(c: &Core, reason: &str, at: u64) -> u64 {
    seed(
        c,
        "turn.failed",
        json!({"loops": 2, "reason": reason, "cost_usd": 0.4, "tool_calls": 1}),
        at,
    )
}

fn invalid_input(c: &Core, tool: &str, at: u64) {
    seed(
        c,
        "tool.invalid_input",
        json!({"tool": tool, "reason": "not json"}),
        at,
    );
}

/// Now, read after the seeding: the index dates a row by the frame's write
/// time, so a night reads the rows written before it.
pub(super) fn tick() -> u64 {
    theseus_protocol::now_unix_ms()
}

fn listed(c: &Core) -> Vec<theseus_protocol::rsi::SelfBacklogItem> {
    c.self_backlog(&SelfBacklogParams { all: true })
        .unwrap()
        .items
}

/// `listed` with every score read at `now_ms`: a score decays with the clock,
/// so two reads at the wall clock's two instants can differ by one
/// milli-point (theseus-w68w5); at one instant they agree exactly.
fn listed_at(c: &Core, now_ms: u64) -> Vec<theseus_protocol::rsi::SelfBacklogItem> {
    c.self_backlog_at(&SelfBacklogParams { all: true }, now_ms)
        .unwrap()
        .items
}

/// One day of the ledger: three failed turns (one cause), two invalid inputs
/// (a noisy cause that needs two), one refused act twice (a keel cause).
pub(super) fn seed_day(c: &Core, t0: u64) {
    for i in 0..3 {
        failed_turn(
            c,
            "timeout: the provider did not answer",
            t0 - (i + 1) * HOUR,
        );
    }
    invalid_input(c, "fs.read", t0 - 5 * HOUR);
    invalid_input(c, "fs.read", t0 - 6 * HOUR);
    invalid_input(c, "text.diff", t0 - 7 * HOUR);
    for i in 0..2 {
        seed(
            c,
            "approval.refused",
            json!({"act": "self.resume", "who": "discord:1", "why": "not the owner"}),
            t0 - (8 + i) * HOUR,
        );
    }
}

/// One failed model call writes two rows, the kernel's `action.failed` and
/// `provider.error`; they are one cause, filed once. A call with no twin (a
/// compaction's summary) still files as an action failure.
#[test]
fn a_failed_model_call_is_filed_once_not_once_per_row() {
    let c = acting(0, 20);
    let t0 = theseus_protocol::now_unix_ms();
    for i in 0..3u64 {
        let id = format!("act_{i}");
        seed(
            &c,
            "provider.error",
            json!({"class": "overloaded", "provider": "anthropic", "correlation_id": id}),
            t0 - (i + 1) * HOUR,
        );
        seed(
            &c,
            "action.failed",
            json!({"producer": "provider:anthropic", "duration_ms": 5, "correlation_id": id,
                   "failure": null}),
            t0 - (i + 1) * HOUR + 3,
        );
    }
    c.backlog_night(tick()).unwrap();
    let causes: Vec<String> = listed(&c).into_iter().map(|i| i.cause).collect();
    assert!(
        causes.contains(&"provider.error:overloaded:anthropic".to_string()),
        "{causes:?}"
    );
    assert!(
        !causes.contains(&"action.failed:provider:anthropic".to_string()),
        "the twin is filed once: {causes:?}"
    );
    // The positive half, on a ledger of its own (a night reads only new rows).
    let c = acting(0, 20);
    for i in 0..3u64 {
        seed(
            &c,
            "action.failed",
            json!({"producer": "provider:anthropic", "duration_ms": 5,
                   "correlation_id": format!("act_c{i}"), "purpose": "compaction"}),
            t0 - (i + 1) * HOUR,
        );
    }
    c.backlog_night(tick()).unwrap();
    let causes: Vec<String> = listed(&c).into_iter().map(|i| i.cause).collect();
    assert!(
        causes.contains(&"action.failed:provider:anthropic".to_string()),
        "a call with no twin still files: {causes:?}"
    );
}

#[test]
fn a_seeded_days_ledger_files_the_right_items_with_their_evidence() {
    let c = acting(0, 20);
    let t0 = theseus_protocol::now_unix_ms();
    seed_day(&c, t0);
    let n1 = tick();
    let night = c.backlog_night(n1).unwrap();
    assert_eq!(night.gate, "allowed");
    let items = listed(&c);
    let causes: Vec<&str> = items.iter().map(|i| i.cause.as_str()).collect();
    assert!(causes.contains(&"turn.failed:timeout"), "{causes:?}");
    assert!(causes.contains(&"tool.invalid_input:fs.read"), "{causes:?}");
    assert!(
        !causes.contains(&"tool.invalid_input:text.diff"),
        "one sighting of a noisy cause files nothing: {causes:?}"
    );
    assert_eq!(items.len(), 3, "{causes:?}");
    let turn = items
        .iter()
        .find(|i| i.cause == "turn.failed:timeout")
        .unwrap();
    assert_eq!(turn.count, 3);
    assert_eq!(turn.evidence.len(), 3, "{:?}", turn.evidence);
    assert!(
        turn.evidence.iter().all(|e| e.starts_with("ledger:")),
        "{:?}",
        turn.evidence
    );
    assert_eq!(turn.state, "proposed");
    assert_eq!(turn.keel, None);
    let refused = items
        .iter()
        .find(|i| i.cause == "approval.refused:self.resume")
        .unwrap();
    // A keel mark holds nothing (issue 111): the item is `proposed` like any other and keeps its class, which
    // the night's note names as what its publish card will name.
    assert_eq!(refused.state, "proposed");
    assert_eq!(refused.keel.as_deref(), Some("security"));
    assert!(
        night.waiting.contains(&refused.id) && !night.waiting.contains(&turn.id),
        "the night reports the keel-marked item, and only it: {:?}",
        night.waiting
    );
    // Every item is a task under one parent, filed by "self", not started.
    let tasks = crate::task_graph::all(&c.store).unwrap();
    let parents: Vec<_> = tasks
        .iter()
        .filter(|t| t.title == super::super::rsi::backlog::PARENT_TITLE)
        .collect();
    assert_eq!(parents.len(), 1);
    for t in tasks.iter().filter(|t| t.parent.is_some()) {
        assert_eq!(t.parent.as_deref(), Some(parents[0].id.as_str()));
        assert_eq!(t.origin.principal, "self");
        assert!(t.origin.by_model && t.session.is_none());
    }
    assert_eq!(rows(&c, "self.backlog.filed").len(), 3);
    assert_eq!(rows(&c, "self.backlog.ranked").len(), 3);
    assert!(
        night.started.is_empty(),
        "backlog_starts = 0 starts nothing"
    );
}

#[test]
fn the_same_cause_tomorrow_adds_evidence_and_files_nothing_new() {
    let c = acting(0, 20);
    let t0 = theseus_protocol::now_unix_ms();
    seed_day(&c, t0);
    let n1 = tick();
    let first = c.backlog_night(n1).unwrap();
    assert_eq!(first.filed.len(), 3);
    let before = listed(&c);
    let tasks_before = crate::task_graph::all(&c.store).unwrap().len();
    failed_turn(&c, "timeout: again", n1 + 3 * HOUR);
    failed_turn(&c, "timeout: and again", n1 + 4 * HOUR);
    let second = c.backlog_night(n1 + DAY).unwrap();
    assert!(second.filed.is_empty(), "{second:?}");
    assert_eq!(second.updated.len(), 1);
    assert_eq!(
        crate::task_graph::all(&c.store).unwrap().len(),
        tasks_before
    );
    let after = listed(&c);
    let was = before
        .iter()
        .find(|i| i.cause == "turn.failed:timeout")
        .unwrap();
    let now = after
        .iter()
        .find(|i| i.cause == "turn.failed:timeout")
        .unwrap();
    assert_eq!(now.id, was.id);
    assert_eq!(now.count, 5);
    assert_eq!(now.evidence.len(), was.evidence.len() + 2);
    // A night run twice over the same window adds nothing.
    let again = c.backlog_night(n1 + DAY).unwrap();
    assert!(
        again.filed.is_empty() && again.updated.is_empty(),
        "{again:?}"
    );
}

#[test]
fn the_rank_is_a_function_of_the_rows_alone() {
    let order = |c: &Core| -> Vec<String> {
        c.self_backlog(&SelfBacklogParams::default())
            .unwrap()
            .items
            .into_iter()
            .map(|i| format!("{}:{}", i.rank, i.cause))
            .collect()
    };
    let (a, b) = (acting(0, 20), acting(0, 20));
    let t0 = theseus_protocol::now_unix_ms();
    seed_day(&a, t0);
    // The same rows written in the other order.
    for i in (0..3).rev() {
        failed_turn(
            &b,
            "timeout: the provider did not answer",
            t0 - (i + 1) * HOUR,
        );
    }
    for i in (0..2).rev() {
        seed(
            &b,
            "approval.refused",
            json!({"act": "self.resume", "who": "x", "why": "y"}),
            t0 - (8 + i) * HOUR,
        );
    }
    invalid_input(&b, "text.diff", t0 - 7 * HOUR);
    invalid_input(&b, "fs.read", t0 - 6 * HOUR);
    invalid_input(&b, "fs.read", t0 - 5 * HOUR);
    let n1 = tick();
    a.backlog_night(n1).unwrap();
    b.backlog_night(n1).unwrap();
    assert_eq!(order(&a), order(&b));
    assert_eq!(
        order(&a)[0],
        "1:turn.failed:timeout",
        "a person waited, thrice: first"
    );
}

/// A keel mark holds nothing (issue 111): the marked item starts like any other, in its turn under the cap,
/// and the night's note says its publish card will name what it touches (the owner's one gate).
#[test]
fn a_keel_marked_item_starts_like_any_other_and_the_starts_are_capped() {
    let c = acting(1, 20);
    let t0 = theseus_protocol::now_unix_ms();
    seed_day(&c, t0);
    // A third unmarked cause, to show the cap: only one of the four starts a night.
    seed(
        &c,
        "action.failed",
        json!({"producer": "proc", "duration_ms": 10}),
        t0 - HOUR,
    );
    let n1 = tick();
    let night = c.backlog_night(n1).unwrap();
    assert_eq!(night.started.len(), 1, "backlog_starts = 1: {night:?}");
    let started = &night.started[0];
    let items = listed(&c);
    let marked = items
        .iter()
        .find(|i| i.cause == "approval.refused:self.resume")
        .unwrap();
    assert_ne!(
        marked.state, "waiting_human",
        "a keel item no longer waits for the owner"
    );
    assert_eq!(marked.keel.as_deref(), Some("security"), "its mark stays");
    // The night's note names the mark as what the publish card will name, never as a wait.
    let said =
        crate::rsi::backlog::start::night_text(&night, |id| crate::rsi::backlog::start::Item {
            title: items
                .iter()
                .find(|i| i.id == id)
                .map(|i| i.title.clone())
                .unwrap_or_default(),
            count: 0,
            since_ms: 0,
        });
    assert!(
        said.contains("- new (you are asked before it goes in): "),
        "{said}"
    );
    assert!(!said.contains("waits for your word"), "{said}");
    let running: Vec<_> = items.iter().filter(|i| i.state == "in_progress").collect();
    assert_eq!(running.len(), 1);
    assert_eq!(running[0].id, started.item);
    assert_eq!(rows(&c, "self.backlog.started").len(), 1);
    // The session runs under the reserved principal, with no owner handle.
    let task = crate::task_graph::get(&c.store, &started.item)
        .unwrap()
        .unwrap();
    assert_eq!(task.state, TaskState::InProgress);
    let session = task.session.unwrap();
    let exec = c
        .kernel
        .open_executions()
        .unwrap()
        .into_iter()
        .find(|e| e.session_id == session)
        .expect("the item's session has an execution");
    assert_eq!(exec.authority.principal, "self");
    assert!(
        started.objective.contains("self.propose_change"),
        "{}",
        started.objective
    );
    // Each later night starts the next one, the marked one in its turn, one a night.
    let second = c.backlog_night(n1 + DAY).unwrap();
    assert_eq!(second.started.len(), 1);
    let third = c.backlog_night(n1 + 2 * DAY).unwrap();
    assert_eq!(third.started.len(), 1, "the third of four: {third:?}");
    let fourth = c.backlog_night(n1 + 3 * DAY).unwrap();
    assert_eq!(
        fourth.started.len(),
        1,
        "the keel item starts too: {fourth:?}"
    );
    let fifth = c.backlog_night(n1 + 4 * DAY).unwrap();
    assert!(fifth.started.is_empty(), "nothing is left: {fifth:?}");
    assert_eq!(rows(&c, "self.backlog.started").len(), 4);
    let after = listed(&c);
    assert!(after
        .iter()
        .any(|i| i.cause == "approval.refused:self.resume"
            && i.state == "in_progress"
            && i.keel.as_deref() == Some("security")
            && i.session.is_some()));
    assert!(after.iter().all(|i| i.state != "waiting_human"));
}

#[test]
fn a_dropped_item_never_comes_back() {
    let c = acting(0, 20);
    let t0 = theseus_protocol::now_unix_ms();
    seed_day(&c, t0);
    let n1 = tick();
    c.backlog_night(n1).unwrap();
    let item = listed(&c)
        .into_iter()
        .find(|i| i.cause == "turn.failed:timeout")
        .unwrap();
    let r = c
        .self_drop(
            &SelfDropParams {
                item: item.id.clone(),
                ..Default::default()
            },
            &cli(),
        )
        .unwrap();
    assert!(r.changed && r.cause == "turn.failed:timeout");
    assert!(
        !c.self_drop(
            &SelfDropParams {
                item: item.id.clone(),
                ..Default::default()
            },
            &cli()
        )
        .unwrap()
        .changed
    );
    let dropped = rows(&c, "self.backlog.dropped");
    assert_eq!(dropped.len(), 1);
    assert_eq!(dropped[0]["cause"], "turn.failed:timeout");
    failed_turn(&c, "timeout: once more", n1 + 2 * HOUR);
    failed_turn(&c, "timeout: once more", n1 + 3 * HOUR);
    let night = c.backlog_night(n1 + DAY).unwrap();
    assert!(
        night.filed.is_empty() && night.updated.is_empty(),
        "{night:?}"
    );
    assert_eq!(night.kept_out, 1);
    let back = c.self_backlog(&SelfBacklogParams { all: true }).unwrap();
    assert!(back.dropped.contains(&"turn.failed:timeout".to_string()));
    assert_eq!(
        back.items.iter().find(|i| i.id == item.id).unwrap().state,
        "abandoned"
    );
    assert!(
        back.items
            .iter()
            .filter(|i| i.cause == "turn.failed:timeout")
            .count()
            == 1
    );
}

#[test]
fn a_non_owners_drop_or_move_is_refused_and_ledgered() {
    let c = acting(0, 20);
    let t0 = theseus_protocol::now_unix_ms();
    seed_day(&c, t0);
    c.backlog_night(tick()).unwrap();
    let item = listed(&c)[0].id.clone();
    let now = tick();
    let before = listed_at(&c, now);
    let e = c
        .self_drop(
            &SelfDropParams {
                item: item.clone(),
                ..Default::default()
            },
            &stranger(),
        )
        .unwrap_err();
    assert!(e.downcast_ref::<Refusal>().is_some(), "{e:#}");
    let e = c
        .self_move(
            &SelfMoveParams {
                item: item.clone(),
                rank: 2,
                ..Default::default()
            },
            &stranger(),
        )
        .unwrap_err();
    assert!(e.downcast_ref::<Refusal>().is_some(), "{e:#}");
    // A job's shell is refused even for the owner's own surface.
    let e = c
        .self_drop(
            &SelfDropParams {
                item,
                from_job: Some("ses_0000aa".into()),
                ..Default::default()
            },
            &cli(),
        )
        .unwrap_err();
    assert!(e.downcast_ref::<Refusal>().is_some(), "{e:#}");
    let refused: Vec<Value> = rows(&c, "approval.refused")
        .into_iter()
        .filter(|r| r["act"] == "self.drop" || r["act"] == "self.move")
        .collect();
    assert_eq!(refused.len(), 3, "{refused:?}");
    assert_eq!(
        listed_at(&c, now),
        before,
        "nothing changed, scores included"
    );
    assert!(rows(&c, "self.backlog.dropped").is_empty());
}

#[test]
fn a_move_pins_the_item_and_the_size_cap_drops_the_lowest() {
    let c = acting(0, 2);
    let t0 = theseus_protocol::now_unix_ms();
    seed_day(&c, t0);
    let n1 = tick();
    let night = c.backlog_night(n1).unwrap();
    assert_eq!((night.filed.len(), night.too_low), (2, 1), "{night:?}");
    assert!(
        night.trimmed.is_empty(),
        "nothing was filed to drop: {night:?}"
    );
    let open: Vec<_> = listed(&c).into_iter().filter(|i| i.rank > 0).collect();
    assert_eq!(open.len(), 2, "backlog_max_open = 2: {open:?}");
    let (top, second) = (&open[0], &open[1]);
    assert_eq!((top.rank, second.rank), (1, 2));
    let r = c
        .self_move(
            &SelfMoveParams {
                item: second.id.clone(),
                rank: 1,
                ..Default::default()
            },
            &cli(),
        )
        .unwrap();
    assert_eq!((r.was, r.rank), (2, 1));
    let after: Vec<_> = listed(&c).into_iter().filter(|i| i.rank > 0).collect();
    assert_eq!(after[0].id, second.id);
    assert!(after[0].pinned);
    // The pin survives a night.
    failed_turn(&c, "timeout: yet again", n1 + HOUR);
    c.backlog_night(n1 + DAY).unwrap();
    let again: Vec<_> = listed(&c).into_iter().filter(|i| i.rank > 0).collect();
    assert_eq!(again[0].id, second.id, "the owner's order stays");
    assert!(rows(&c, "self.backlog.ranked")
        .iter()
        .any(|r| r["by"] == "owner"));
}

#[test]
fn with_the_mode_off_or_the_switch_halted_a_night_reads_and_files_nothing() {
    let t0 = theseus_protocol::now_unix_ms();
    for c in [
        core_with(SelfMode::Off, 1, 20),
        core_with(SelfMode::Act, 1, 20),
    ] {
        seed_day(&c, t0);
        let pos = c.store.last_position();
        let night = c.backlog_night(tick()).unwrap();
        assert!(matches!(night.gate.as_str(), "off" | "halted"), "{night:?}");
        assert_eq!(night.candidates, 0);
        assert!(night.filed.is_empty() && night.started.is_empty());
        assert_eq!(c.store.last_position(), pos, "not one frame was written");
        assert!(c.store.get_meta::<Value>("self.backlog").unwrap().is_none());
    }
    // Resumed, then halted again between nights: nothing more happens.
    let c = acting(1, 20);
    seed_day(&c, t0);
    c.self_halt(&Default::default(), &cli()).unwrap();
    let pos = c.store.last_position();
    assert_eq!(c.backlog_night(tick()).unwrap().gate, "halted");
    assert_eq!(c.store.last_position(), pos);
}

/// A started item's session is a self step's (seams S1-S3): its turn's model
/// call is held and settled on the self budget, under the item's id, though
/// the session has no task of its own (a join fix: the budget counted task
/// sessions only, so a started item spent outside both lines).
#[tokio::test]
async fn a_started_items_turn_spends_on_the_self_budget_under_the_item() {
    let c = acting(1, 20);
    let t0 = theseus_protocol::now_unix_ms();
    seed_day(&c, t0);
    let night = c.backlog_night(tick()).unwrap();
    let item = night.started[0].item.clone();
    let session = crate::task_graph::get(&c.store, &item)
        .unwrap()
        .unwrap()
        .session
        .unwrap();
    let rec: crate::session::SessionRecord = c.store.get_session(&session).unwrap().unwrap();
    assert!(rec.task.is_none(), "the session has no task of its own");
    let (live, _) = c.live_profile();
    let target = c.runner.resolve_target(&live, None, None, None).unwrap();
    let sink = crate::bus::EventSink::new(c.bus.clone(), &session, None);
    c.runner
        .run(crate::turn::TurnRequest {
            prompt: None,
            surface: None,
            session: rec,
            input: Some("begin".into()),
            target,
            sink,
            author: "test".into(),
            attachments: vec![],
            arrived: None,
            reply_to: None,
            answer_at: None,
        })
        .await
        .unwrap();
    let reserved = rows(&c, "self.budget.reserved");
    let settled = rows(&c, "self.budget.settled");
    assert_eq!((reserved.len(), settled.len()), (1, 1), "{settled:?}");
    assert_eq!(reserved[0]["branch"], item.as_str());
    assert_eq!(settled[0]["branch"], item.as_str());
    // An ordinary conversation's turn on the same core is not counted.
    let plain =
        crate::session::SessionRecord::new(theseus_protocol::SessionKind::Conversation, None);
    c.store.put_session(&plain.session_id, &plain).unwrap();
    let target = c.runner.resolve_target(&live, None, None, None).unwrap();
    let sink = crate::bus::EventSink::new(c.bus.clone(), &plain.session_id, None);
    c.runner
        .run(crate::turn::TurnRequest {
            prompt: None,
            surface: None,
            session: plain,
            input: Some("hello".into()),
            target,
            sink,
            author: "test".into(),
            attachments: vec![],
            arrived: None,
            reply_to: None,
            answer_at: None,
        })
        .await
        .unwrap();
    assert_eq!(rows(&c, "self.budget.settled").len(), 1);
}

/// `self.evidence`'s cause read (theseus-cudar): the rows of one cause key
/// in a time range, from the same read the night makes, so a self session
/// never greps the store for them. Planted reverts: a wrong key, or a range
/// that ends before the rows, finds none.
#[test]
fn the_evidence_tool_reads_a_causes_rows_in_a_range() {
    let c = acting(0, 20);
    let t0 = theseus_protocol::now_unix_ms();
    failed_turn(&c, "kernel: the call panicked", t0);
    failed_turn(&c, "kernel: the call panicked", t0);
    failed_turn(&c, "timeout: the provider did not answer", t0);
    let state = c.tools.self_pr.state_dir().to_path_buf();
    let call =
        |input: Value| crate::rsi::evidence::run(&state, &c.store, tick(), &input).map(|(t, _)| t);
    let said =
        call(json!({"kind": "cause", "cause": "turn.failed:kernel", "since_hours": 1})).unwrap();
    assert!(said.starts_with("2 rows of `turn.failed:kernel`"), "{said}");
    assert!(
        said.contains("turn failed (kernel)") && said.contains("ledger:"),
        "{said}"
    );
    let other =
        call(json!({"kind": "cause", "cause": "turn.failed:timeout", "since_hours": 1})).unwrap();
    assert!(other.starts_with("1 rows of"), "{other}");
    let none =
        call(json!({"kind": "cause", "cause": "turn.failed:nothing", "since_hours": 1})).unwrap();
    assert!(none.starts_with("0 rows"), "{none}");
    let past = call(json!({"kind": "cause", "cause": "turn.failed:kernel", "since_hours": 48, "until_hours": 2})).unwrap();
    assert!(
        past.starts_with("0 rows"),
        "a range that ended before the rows: {past}"
    );
}

/// An item filed under the old words lists in plain ones, in every read of
/// the backlog: a stored "Turns fail with timeout" reads as a new item's
/// "Turns failing with timeout" (the owner, 2026-10-22; theseus-jsdj5).
#[test]
fn an_item_filed_under_the_old_words_lists_in_plain_ones() {
    let c = acting(0, 20);
    seed_day(&c, theseus_protocol::now_unix_ms());
    c.backlog_night(tick()).unwrap();
    let item = listed(&c)
        .into_iter()
        .find(|i| i.cause == "turn.failed:timeout")
        .unwrap();
    assert_eq!(item.title, "Turns failing with timeout");
    let mut t = crate::task_graph::get(&c.store, &item.id).unwrap().unwrap();
    t.title = "Turns fail with timeout".into();
    c.store
        .append(&[crate::task_graph::record(&t).unwrap()])
        .unwrap();
    let old = listed(&c).into_iter().find(|i| i.id == item.id).unwrap();
    assert_eq!(old.title, "Turns failing with timeout");
}

/// The night starts as many items as the pipeline has free build slots
/// (theseus-o1h3f.6), and a `backlog_starts` the config sets still wins.
#[test]
fn the_night_starts_as_many_as_the_pipeline_has_free_slots() {
    let night_of = |starts: Option<u32>, slots: u32| {
        let c = core_starting(SelfMode::Act, starts, slots, 20);
        c.self_resume(&SelfResumeParams::default(), &cli()).unwrap();
        let t0 = theseus_protocol::now_unix_ms();
        seed_day(&c, t0);
        for _ in 0..3 {
            seed(
                &c,
                "action.failed",
                json!({"producer": "proc", "duration_ms": 10}),
                t0 - HOUR,
            );
        }
        c.backlog_night(tick()).unwrap().started.len()
    };
    assert_eq!(night_of(None, 1), 1, "one free slot: one start");
    assert_eq!(night_of(None, 2), 2, "two free slots: two starts");
    assert_eq!(night_of(Some(1), 2), 1, "a set value wins over the slots");
    assert_eq!(night_of(Some(0), 2), 0, "0 files and ranks only");
}

/// A build in flight takes one of the free slots: with four slots and three
/// items running, a night with two more ready causes starts one, not two
/// (theseus-awycv).
#[test]
fn a_build_in_flight_takes_a_slot_from_the_night() {
    let c = core_starting(SelfMode::Act, None, 4, 20);
    c.self_resume(&SelfResumeParams::default(), &cli()).unwrap();
    let t0 = theseus_protocol::now_unix_ms();
    seed_day(&c, t0);
    let n1 = tick();
    // The day holds three causes (two unmarked, one keel-marked, which starts like any other since
    // issue 111), and four slots are free.
    let first = c.backlog_night(n1).unwrap();
    assert_eq!(first.started.len(), 3, "no build in flight: {first:?}");
    let running = |c: &Core| {
        listed(c)
            .iter()
            .filter(|i| i.state == "in_progress")
            .count()
    };
    assert_eq!(running(&c), 3);
    // Two more causes the next day: the one free slot starts one of them.
    for producer in ["proc", "fs"] {
        for k in 0..3 {
            seed(
                &c,
                "action.failed",
                json!({"producer": producer, "duration_ms": 10}),
                n1 + (3 + k) * HOUR,
            );
        }
    }
    let second = c.backlog_night(n1 + DAY).unwrap();
    assert_eq!(second.started.len(), 1, "one slot free of four: {second:?}");
    assert_eq!(running(&c), 4);
}

/// The night's free slots are the pipeline's own: an item `in_progress`
/// whose build has gone green since it started is reviewing, not building,
/// and does not hold a slot (theseus-awycv). With four slots and three items
/// started (the day's keel-marked cause among them since issue 111), one
/// going green leaves two free, so the next night starts both of its two
/// ready, not one.
#[test]
fn a_green_build_frees_its_slot_for_the_night() {
    let c = core_starting(SelfMode::Act, None, 4, 20);
    c.self_resume(&SelfResumeParams::default(), &cli()).unwrap();
    let t0 = theseus_protocol::now_unix_ms();
    seed_day(&c, t0);
    let n1 = tick();
    let first = c.backlog_night(n1).unwrap();
    assert_eq!(first.started.len(), 3, "no build in flight: {first:?}");
    let building: Vec<_> = listed(&c)
        .into_iter()
        .filter(|i| i.state == "in_progress")
        .map(|i| i.id)
        .collect();
    assert_eq!(building.len(), 3);
    // One of them builds green: its branch waits on a review.
    c.rec(None).record(&SelfBranchBuilt {
        lines: None,
        item: &building[0],
        issue: "theseus-sail1",
        branch: "self/20261026-sail-1",
        head: Some(&format!("{:0>40}", 1)),
        gate: "green",
        report: None,
        cost_usd: 1.25,
        stopped_at: None,
        why: "Trim the sails.",
        numbers: Value::Null,
    });
    for producer in ["proc", "fs"] {
        for k in 0..3 {
            seed(
                &c,
                "action.failed",
                json!({"producer": producer, "duration_ms": 10}),
                n1 + (3 + k) * HOUR,
            );
        }
    }
    let second = c.backlog_night(n1 + DAY).unwrap();
    assert_eq!(
        second.started.len(),
        2,
        "two builds in flight of four slots, the other in review: {second:?}"
    );
}

mod base_reds_clear;
mod infra;
mod issues;
mod refusals;
mod tree_gone;

/// A `judge.report` row for `pack`: `failed` of `calls` in the last day.
fn failing_pack(c: &Core, pack: &str, failed: u64, calls: u64, at: u64) {
    seed(
        c,
        "judge.report",
        json!({"report": {"pack": pack, "calls": calls, "failed": failed,
            "failed_recent": failed, "calls_recent": calls}}),
        at,
    );
}

/// A Drop of the folded `judge.failed` item means the packs it listed (their
/// own keys), not "any night with two failing packs": a night where a third
/// pack fails files that pack alone, and two new packs fold again.
#[test]
fn a_drop_of_the_folded_failed_item_means_its_packs() {
    let _clock = crate::test_support::pin_mid_period();
    let c = acting(0, 20);
    let base = tick();
    for pack in ["alpha.v1", "beta.v1"] {
        failing_pack(&c, pack, 5, 100, base + HOUR);
    }
    let night = c.backlog_night(base + 2 * HOUR).unwrap();
    assert_eq!(night.filed.len(), 1, "{night:?}");
    let item = listed(&c)
        .into_iter()
        .find(|i| i.cause == "judge.failed")
        .expect("the two packs fold into one item");
    let r = c
        .self_drop(
            &SelfDropParams {
                item: item.id,
                ..Default::default()
            },
            &cli(),
        )
        .unwrap();
    assert!(r.changed);
    let mut dropped = c
        .self_backlog(&SelfBacklogParams { all: true })
        .unwrap()
        .dropped;
    dropped.sort();
    assert_eq!(
        dropped,
        ["judge.failed:alpha.v1", "judge.failed:beta.v1"],
        "the members' keys, and not the folded one"
    );
    // Night two: all three packs fail. Two are dropped, one is not. The index
    // dates a row by its write time, so the clock steps a day first.
    theseus_protocol::time::move_clock_to(base + DAY);
    for pack in ["alpha.v1", "beta.v1", "delta.v1"] {
        failing_pack(&c, pack, 5, 100, base + DAY + HOUR);
    }
    let night = c.backlog_night(base + DAY + 2 * HOUR).unwrap();
    assert_eq!(night.kept_out, 2, "{night:?}");
    assert_eq!(night.filed.len(), 1, "{night:?}");
    assert!(
        listed(&c)
            .iter()
            .any(|i| i.cause == "judge.failed:delta.v1"),
        "the pack not dropped is filed under its own key"
    );
    // Night three: two new packs fold again.
    theseus_protocol::time::move_clock_to(base + 2 * DAY);
    for pack in ["gamma.v1", "kappa.v1"] {
        failing_pack(&c, pack, 5, 100, base + 2 * DAY + HOUR);
    }
    let night = c.backlog_night(base + 2 * DAY + 2 * HOUR).unwrap();
    assert_eq!(night.filed.len(), 1, "{night:?}");
    let folded: Vec<_> = listed(&c)
        .into_iter()
        .filter(|i| i.cause == "judge.failed" && i.state != "abandoned")
        .collect();
    assert_eq!(
        folded.len(),
        1,
        "two new failing packs file judge.failed again"
    );
}

/// An open item whose only evidence is one sighting, last seen over 14 days
/// before the night, retires: abandoned and unranked, but not remembered as
/// dropped, so the cause files afresh when it comes back. An item seen twice
/// is as old and stays: the rule is a conjunction, not an age sweep. Every
/// clock here is the night's own argument (`n1 + 15 * DAY`), never the wall's.
#[test]
fn a_one_sighting_item_over_14_days_old_retires_without_being_remembered() {
    let c = acting(0, 20);
    let by = |cause: &str| {
        listed(&c)
            .into_iter()
            .filter(|i| i.cause == cause)
            .collect::<Vec<_>>()
    };
    failed_turn(&c, "overloaded: once", tick());
    failed_turn(&c, "timeout: first", tick());
    failed_turn(&c, "timeout: second", tick());
    let n1 = tick();
    let first = c.backlog_night(n1).unwrap();
    assert_eq!(first.filed.len(), 2, "{first:?}");
    assert!(first.retired.is_empty(), "{first:?}");
    let once = by("turn.failed:overloaded");
    let twice = by("turn.failed:timeout");
    assert_eq!(
        (once.len(), once[0].count, once[0].state.as_str()),
        (1, 1, "proposed")
    );
    assert_eq!((twice.len(), twice[0].count), (1, 2));
    // Fourteen days on is not yet "over 14 days old": both stay.
    let early = c.backlog_night(n1 + 13 * DAY).unwrap();
    assert!(early.retired.is_empty(), "{early:?}");

    let second = c.backlog_night(n1 + 15 * DAY).unwrap();
    assert_eq!(second.retired, vec![once[0].id.clone()], "{second:?}");
    let once_now = by("turn.failed:overloaded");
    assert_eq!(
        (once_now[0].state.as_str(), once_now[0].rank),
        ("abandoned", 0)
    );
    let twice_now = by("turn.failed:timeout");
    assert_eq!(twice_now[0].state, "proposed", "two sightings are kept");
    assert!(twice_now[0].rank > 0);

    // A retire, not a suppress: nothing remembers the cause (an owner's drop
    // does, and keeps it from ever being filed again), so a later sighting
    // files it afresh. The ledger's windows follow the write clock, so a row
    // cannot be written for a night 15 days ahead of it: the proof is the
    // record, not a third night.
    let ledger = rows(&c, "self.backlog.dropped");
    assert_eq!(ledger.len(), 1, "{ledger:?}");
    assert_eq!(ledger[0]["cause"], "turn.failed:overloaded");
    assert_eq!(ledger[0]["remembered"], false, "{ledger:?}");
    let back = c.self_backlog(&SelfBacklogParams { all: true }).unwrap();
    assert!(back.dropped.is_empty(), "{:?}", back.dropped);
}

/// A self build's session is bound to no place, deliberately (theseus-1eemp).
/// The item's own surface is told by `rsi::pr::told_where_it_reports`, which
/// falls back to the operator's lane - the one the rest of the self loop
/// already speaks on - rather than by giving the session a place of its own.
///
/// This is a negative guard, and it is the one the first cut of this row
/// needed: binding the session with `Outbox::task_record` would make
/// `outbox.target(session)` resolve for about twenty-five readers at once, and
/// three of them re-define what a self build is - every turn reply would post
/// to the owner's DM, `PlaceKind::of` would read the `:dm:` target and
/// re-classify the build from `Cli` to `Dm`, which moves its first request's
/// tool budget from `CLI_TASK_TOKENS` to `DM_TOKENS` and files its tool use in
/// the bucket that decides what loads in the owner's real direct messages.
/// A row about telling a thread must not move a budget.
mod bound {
    use super::*;
    use crate::outbox::TASK_META_PREFIX;
    use crate::places::BoundPlace;

    /// The owner's DM, as the outbox names the place `[[dm]]` binds.
    fn dm() -> String {
        format!("discord:dm:{OWNER}")
    }

    /// The session of the one item a night started.
    fn started_session(c: &Core) -> String {
        let t0 = theseus_protocol::now_unix_ms();
        seed_day(c, t0);
        let night = c.backlog_night(tick()).unwrap();
        assert_eq!(night.started.len(), 1, "one start: {night:?}");
        let item = &night.started[0].item;
        crate::task_graph::get(&c.store, item)
            .unwrap()
            .expect("the item's task")
            .session
            .expect("the item's session")
    }

    /// The owner's DM, as the binding's start binds it.
    fn bind_dm(c: &Core) {
        c.runner.place_rule.bind_one(BoundPlace {
            target: dm(),
            name: "DM".into(),
            private: true,
            ..Default::default()
        });
    }

    /// With the owner's DM bound - the live daemon's own shape - a night's
    /// start writes no `task.place` record and its session resolves to no
    /// target. A build whose session resolved to the DM would be a `Dm`-kind
    /// turn with a `Dm`-kind budget; it stays the `Cli` one it is.
    #[test]
    fn a_started_items_session_is_bound_to_no_place() {
        let c = acting(1, 20);
        bind_dm(&c);
        let session = started_session(&c);
        assert!(
            c.store
                .get_meta::<String>(&format!("{TASK_META_PREFIX}{session}"))
                .unwrap()
                .is_none(),
            "a self item's session was given a place: every reader of \
             `outbox.target` now sees one, and the build re-classifies"
        );
        assert_eq!(
            c.outbox.target(&session),
            None,
            "a self build's session resolves to a target"
        );
    }
}

// ---- `self.file`: a person hands the loop a finding (theseus-cux0o) ----

fn filing(finding: &str) -> SelfFileParams {
    SelfFileParams {
        finding: finding.into(),
        ..Default::default()
    }
}

/// The task record of a backlog item, as the store holds it.
fn task_of(c: &Core, id: &str) -> theseus_protocol::tasks::TaskRecord {
    crate::task_graph::all(&c.store)
        .unwrap()
        .into_iter()
        .find(|t| t.id == id)
        .unwrap_or_else(|| panic!("no task {id}"))
}

/// The whole of the mark: a person's item is distinguishable from a mined one
/// for good, in fields a task already has, and it names who filed it.
#[test]
fn a_person_files_a_finding_and_the_item_is_marked_as_theirs_for_good() {
    let c = acting(1, 10);
    let r = c
        .self_file(
            &filing("The gate runs clippy twice. It costs a minute a commit."),
            &cli(),
        )
        .unwrap();
    assert_eq!(r.title, "The gate runs clippy twice.");
    assert_eq!(r.cause, format!("person:{}", r.item));
    assert_eq!(r.filed_by, "the CLI");
    assert_eq!(r.rank, 1, "the only open item is first");

    // It is a real item of the backlog, open and ready.
    let items = listed(&c);
    assert_eq!(items.len(), 1, "{items:?}");
    let it = &items[0];
    assert_eq!(it.id, r.item);
    assert_eq!(it.state, TaskState::Proposed.as_str());
    assert_eq!(it.cause, r.cause);
    assert_eq!(it.count, 1);
    assert!(it.keel.is_none(), "{:?}", it.keel);
    assert!(it.score > 0, "a filed item must rank: {}", it.score);
    assert!(
        it.objective.contains("The gate runs clippy twice"),
        "the finding rides verbatim: {}",
        it.objective
    );
    assert!(
        it.objective.contains("self.propose_change"),
        "it must end with the call the loop makes: {}",
        it.objective
    );

    // The mark itself, read from the stored record.
    let t = task_of(&c, &r.item);
    assert!(
        !t.origin.self_started,
        "a person's item is not self-started"
    );
    assert!(!t.origin.by_model, "a person's item is not the model's");
    assert_eq!(t.origin.because, None, "only a self-started task has one");
    assert_eq!(t.origin.session, "self:filed");
    assert_eq!(t.origin.principal, "self");
    assert!(
        t.evidence.iter().any(|e| e.by == "the CLI"
            && e.identity == "filed:the CLI"
            && e.note.as_deref().is_some_and(|n| n.contains("filed by"))),
        "the evidence must name who filed it: {:?}",
        t.evidence
    );

    // And a mined item of the same night is still marked the miner's, so the
    // mark discriminates rather than being true of everything.
    seed_day(&c, tick());
    c.backlog_night(tick()).unwrap();
    let mined = listed(&c)
        .into_iter()
        .find(|i| i.cause.starts_with("turn.failed"))
        .expect("the night still files its own");
    let m = task_of(&c, &mined.id);
    assert!(m.origin.self_started && m.origin.by_model);
    assert_eq!(m.origin.session, "self:backlog");
}

/// The card's own bar: the loop picks it up on its next pass.
#[test]
fn a_filed_item_is_started_by_the_next_pass() {
    let c = acting(1, 10);
    let r = c
        .self_file(&filing("fs.read's cap cuts mid-line"), &cli())
        .unwrap();
    assert_eq!(listed(&c)[0].state, TaskState::Proposed.as_str());
    let night = c.backlog_night(tick()).unwrap();
    assert_eq!(night.gate, "allowed");
    assert!(
        night.started.iter().any(|s| s.item == r.item),
        "the night must start the person's item: {:?}",
        night.started
    );
    let after = task_of(&c, &r.item);
    assert_eq!(after.state, TaskState::InProgress);
}

/// The words are read by the keel table exactly as a mined cause is, so a
/// finding carries the same keel mark; since issue 111 the mark holds
/// nothing, and the item starts like any other (the owner's yes is the
/// publish card, which names what the change touches).
#[test]
fn a_findings_keel_words_mark_the_item_and_it_still_starts() {
    let c = acting(1, 10);
    let r = c
        .self_file(
            &filing("the sealed holdout set is leaking into the exam"),
            &cli(),
        )
        .unwrap();
    let it = &listed(&c)[0];
    assert_eq!(it.keel.as_deref(), Some("sealed sets"));
    assert_eq!(it.state, TaskState::Proposed.as_str());
    let night = c.backlog_night(tick()).unwrap();
    assert!(
        night.started.iter().any(|s| s.item == r.item),
        "a keel-marked item starts like any other: {:?}",
        night.started
    );
    let after = task_of(&c, &r.item);
    assert_eq!(after.state, TaskState::InProgress);
    assert_eq!(
        listed(&c)[0].keel.as_deref(),
        Some("sealed sets"),
        "the mark stays for the card to name"
    );
}

/// A person meant it once; the one-sighting retirement is for a mined cause
/// that appeared once and never came back.
#[test]
fn a_persons_item_is_never_retired_for_its_one_sighting() {
    let c = acting(0, 10);
    let mine = c
        .self_file(&filing("the digest folds two kinds into one line"), &cli())
        .unwrap();
    // A mined one-sighting item beside it, as the control.
    let t0 = tick();
    failed_turn(&c, "timeout: the provider did not answer", t0 - HOUR);
    c.backlog_night(tick()).unwrap();
    let mined = listed(&c)
        .into_iter()
        .find(|i| i.cause.starts_with("turn.failed"))
        .expect("the control must be there, or this test proves nothing");
    assert_eq!(mined.count, 1);

    let night = c.backlog_night(tick() + 15 * DAY).unwrap();
    assert!(
        night.retired.contains(&mined.id),
        "the mined one-sighting item must retire: {:?}",
        night.retired
    );
    assert!(
        !night.retired.contains(&mine.item),
        "a person's item must not retire: {:?}",
        night.retired
    );
    assert!(listed(&c)
        .iter()
        .any(|i| i.id == mine.item && i.state == TaskState::Proposed.as_str()));
}

/// Invalid input, refused before anything is written.
#[test]
fn an_empty_or_over_long_finding_writes_nothing() {
    let c = acting(0, 10);
    for bad in ["", "   \n  ", &"x".repeat(4_001)] {
        let e = c.self_file(&filing(bad), &cli()).unwrap_err();
        assert!(
            e.downcast_ref::<crate::rsi::backlog::BadItem>().is_some(),
            "{e:#}"
        );
    }
    assert!(listed(&c).is_empty(), "nothing was filed");
    // And a good one does file, so the emptiness above is not vacuous.
    c.self_file(&filing("the beat's notice repeats its last line"), &cli())
        .unwrap();
    assert_eq!(listed(&c).len(), 1);
}

/// The place rule is `self.drop`'s exactly: a stranger is refused and
/// ledgered, and the owner's own surface is refused inside a job.
#[test]
fn a_strangers_filing_is_refused_and_ledgered_and_a_jobs_is_too() {
    let c = acting(0, 10);
    let e = c
        .self_file(
            &filing("the spool sweep misses a retired session"),
            &stranger(),
        )
        .unwrap_err();
    assert!(e.downcast_ref::<Refusal>().is_some(), "{e:#}");
    let e = c
        .self_file(
            &SelfFileParams {
                finding: "the spool sweep misses a retired session".into(),
                from_job: Some("ses_0000aa".into()),
                ..Default::default()
            },
            &cli(),
        )
        .unwrap_err();
    assert!(e.downcast_ref::<Refusal>().is_some(), "{e:#}");
    assert!(listed(&c).is_empty(), "neither refusal wrote an item");
    let refused: Vec<Value> = rows(&c, "approval.refused")
        .into_iter()
        .filter(|r| r["act"] == "self.file")
        .collect();
    assert_eq!(refused.len(), 2, "{refused:?}");
}

/// An agent's filing is the agent's, never passed off as the owner's. The
/// label is what `rpc/server.rs`'s `answerer` already resolves for a process
/// running under an agent, so this holds the mark to that one spelling.
#[test]
fn an_agents_filing_is_marked_as_the_agents() {
    let c = acting(0, 10);
    let agent = Answerer::from(theseus_protocol::agent_by("claude").as_str());
    let r = c
        .self_file(
            &filing("the wait's beat counts a restarted job twice"),
            &agent,
        )
        .unwrap();
    assert_eq!(r.filed_by, "agent:claude");
    let t = task_of(&c, &r.item);
    assert!(
        t.evidence.iter().any(|e| e.by == "agent:claude"),
        "{:?}",
        t.evidence
    );
    assert!(
        !t.evidence
            .iter()
            .any(|e| e.by == "the CLI" || e.by == "owner"),
        "an agent's filing must never read as the owner's: {:?}",
        t.evidence
    );
}
