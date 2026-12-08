//! A running task's budget, changed (issue 90; `task_limit.rs`): up and down,
//! the parent's carve following, one ledger row with the old and the new
//! limit, the refusals, and the stop that still reads the chain.

use crate::kernel::*;
use crate::tasks::carve_key;
use crate::tests::*;
use crate::types::*;

fn notifying(spend_limit_micros: Micros) -> KernelConfig {
    KernelConfig {
        spend_limit_notify: true,
        ..limited(spend_limit_micros)
    }
}

fn exec(w: &World, id: &str) -> Execution {
    w.kernel.execution(id).unwrap().unwrap()
}

fn carve(w: &World, parent: &str, task: &str) -> Option<Micros> {
    exec(w, parent)
        .budget
        .reservations
        .get(&carve_key(task))
        .copied()
}

fn open(w: &World, g: &TurnGuard, want: Micros) -> Execution {
    w.kernel
        .open_task(g, &new_id("act"), want, None, false, |_| Ok(vec![]))
        .unwrap()
        .task
}

/// A raise past the parent's limit, a cut, and a cut below the spend: each one
/// frame with one row naming the old and the new figure, the parent's carve
/// following what the task can still spend.
#[test]
fn a_running_tasks_budget_goes_up_and_down_and_the_carve_follows() {
    let w = world_with(notifying(100_000));
    let (sid, parent, g) = following(&w);
    let t = open(&w, &g, 80_000);
    assert_eq!(carve(&w, &parent.id, &t.id), Some(80_000));

    let up = w
        .kernel
        .change_task_limit(&t.id, 150_000, "act_up")
        .unwrap();
    assert_eq!((up.from, up.to, up.past_parent), (80_000, 150_000, true));
    assert_eq!(exec(&w, &t.id).budget.limit_micros, 150_000);
    assert!(exec(&w, &t.id).budget.pinned);
    assert_eq!(carve(&w, &parent.id, &t.id), Some(150_000));
    assert_eq!(exec(&w, &parent.id).budget.reserved_micros, 150_000);
    let rows = rows(&w, &t.session_id, "budget.limit_changed");
    assert_eq!(rows.len(), 1, "one row");
    let r = &rows[0];
    assert_eq!(
        (r["from_usd"].as_f64(), r["to_usd"].as_f64()),
        (Some(0.08), Some(0.15))
    );
    assert_eq!(r["by"], "act_up");
    assert_eq!(r["why"], "task_update");
    assert_eq!(r["past_parent_limit"], true);
    assert_eq!(r["carve_before_usd"].as_f64(), Some(0.08));
    assert_eq!(r["carve_after_usd"].as_f64(), Some(0.15));
    let _ = sid;

    // The task spends 20,000: the parent's spend and carve move as a carry does.
    let tg = w.kernel.admit(&t.id).unwrap();
    let a = dispatched(&w, &tg, PROVIDER_TOOL, 25_000);
    w.kernel
        .accept_completion(&completion(
            &a.correlation_id,
            Outcome::Succeeded,
            Some(20_000),
        ))
        .unwrap();
    assert_eq!(exec(&w, &parent.id).budget.spent_micros, 20_000);
    assert_eq!(carve(&w, &parent.id, &t.id), Some(130_000));

    // A cut keeps the carve to what the task can still spend.
    let down = w
        .kernel
        .change_task_limit(&t.id, 60_000, "act_down")
        .unwrap();
    assert_eq!(
        (down.from, down.to, down.past_parent),
        (150_000, 60_000, false)
    );
    assert_eq!(carve(&w, &parent.id, &t.id), Some(40_000));
    assert_eq!(exec(&w, &parent.id).budget.reserved_micros, 40_000);

    // Below what it has spent: allowed, and the carve is gone, the spend kept.
    let low = w
        .kernel
        .change_task_limit(&t.id, 10_000, "act_low")
        .unwrap();
    assert_eq!((low.spent, low.to), (20_000, 10_000));
    assert_eq!(carve(&w, &parent.id, &t.id), None);
    assert_eq!(exec(&w, &parent.id).budget.reserved_micros, 0);
    assert_eq!(exec(&w, &parent.id).budget.spent_micros, 20_000);
    assert_eq!(
        exec(&w, &t.id).state,
        ExecState::Running,
        "it only notifies"
    );
    drop(tg);
}

/// What it refuses writes nothing: no figure, the same figure, a task that
/// ended, and what is not a task.
#[test]
fn a_budget_change_that_is_refused_writes_nothing() {
    let w = world_with(notifying(100_000));
    let (_, parent, g) = following(&w);
    let t = open(&w, &g, 80_000);
    let before = w.kernel.store().last_position();
    let said = |r: anyhow::Result<crate::task_limit::LimitChanged>| format!("{:#}", r.unwrap_err());
    assert!(said(w.kernel.change_task_limit(&t.id, 0, "x")).contains("more than $0"));
    let same = w.kernel.change_task_limit(&t.id, 80_000, "x").unwrap();
    assert!(same.unchanged, "the figure it has is no change");
    assert_eq!(
        w.kernel.store().last_position(),
        before,
        "and writes nothing"
    );
    assert!(said(w.kernel.change_task_limit(&parent.id, 10, "x")).contains("not a task"));
    assert!(said(w.kernel.change_task_limit("exe_nope", 10, "x")).contains("exe_nope"));
    w.kernel.cancel_execution(&t.id, "operator").unwrap();
    let ended = w.kernel.store().last_position();
    assert!(said(w.kernel.change_task_limit(&t.id, 90_000, "x")).contains("ended"));
    assert_eq!(w.kernel.store().last_position(), ended, "nothing written");
    assert!(ended >= before);
}

/// Under a limit that asks, a raise is carved from what the parent has left,
/// and refused with the figures when it has less; a cut gives it back.
#[test]
fn under_a_limit_that_asks_a_raise_needs_what_the_parent_has_left() {
    let w = world_with(limited(100_000));
    let (_, parent, g) = following(&w);
    let t = open(&w, &g, 60_000);
    let before = w.kernel.store().last_position();
    let why = format!(
        "{:#}",
        w.kernel.change_task_limit(&t.id, 120_000, "x").unwrap_err()
    );
    assert!(
        why.contains("$0.06") && why.contains("$0.12") && why.contains("$0.04"),
        "{why}"
    );
    assert_eq!(w.kernel.store().last_position(), before, "nothing written");
    w.kernel.change_task_limit(&t.id, 100_000, "x").unwrap();
    assert_eq!(exec(&w, &parent.id).budget.available(), 0);
    w.kernel.change_task_limit(&t.id, 30_000, "x").unwrap();
    assert_eq!(exec(&w, &parent.id).budget.available(), 70_000);
}

/// A cut does not give back what the task has in flight: a call dispatched at $70 may still settle
/// at $70, so the carve keeps it until it settles, and then `carry` trims it.
#[test]
fn a_cut_keeps_what_the_task_has_in_flight() {
    let w = world_with(limited(100_000));
    let (_, parent, g) = following(&w);
    let t = open(&w, &g, 80_000);
    let tg = w.kernel.admit(&t.id).unwrap();
    let call = dispatched(&w, &tg, PROVIDER_TOOL, 70_000);
    w.kernel.change_task_limit(&t.id, 10_000, "x").unwrap();
    assert_eq!(
        carve(&w, &parent.id, &t.id),
        Some(70_000),
        "the call may settle at 70,000"
    );
    assert_eq!(exec(&w, &parent.id).budget.available(), 30_000);
    w.kernel
        .accept_completion(&completion(
            &call.correlation_id,
            Outcome::Succeeded,
            Some(65_000),
        ))
        .unwrap();
    assert_eq!(exec(&w, &parent.id).budget.spent_micros, 65_000);
    assert_eq!(
        carve(&w, &parent.id, &t.id),
        None,
        "settled: nothing is left to carve"
    );
    drop(tg);
}

/// Two calls in flight and a cut under both: one settling does not release the carve of the other.
#[test]
fn a_cut_keeps_the_other_call_in_flight_when_one_settles() {
    let w = world_with(limited(200_000));
    let (_, parent, g) = following(&w);
    let t = open(&w, &g, 80_000);
    let tg = w.kernel.admit(&t.id).unwrap();
    let a = dispatched(&w, &tg, PROVIDER_TOOL, 30_000);
    let _b = dispatched(&w, &tg, PROVIDER_TOOL, 40_000);
    w.kernel.change_task_limit(&t.id, 10_000, "x").unwrap();
    w.kernel
        .accept_completion(&completion(
            &a.correlation_id,
            Outcome::Succeeded,
            Some(25_000),
        ))
        .unwrap();
    assert_eq!(
        carve(&w, &parent.id, &t.id),
        Some(40_000),
        "the call still out may settle at 40,000"
    );
    drop(tg);
}
