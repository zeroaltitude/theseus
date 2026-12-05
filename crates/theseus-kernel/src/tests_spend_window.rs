//! A conversation's limit over a trailing window (issue 75;
//! `spend_window.rs`): spend older than the window does not count, the hard
//! multiple and a limit that asks are judged on the window's spend and lift
//! as it ages out, a task's budget is its own while its carve reads what the
//! conversation has left in the window, a pinned limit reads the whole spend,
//! a reset empties the window, and a restart rebuilds it from the WAL. With
//! no window, the limit reads the whole spend, as before.

use serde_json::json;
use theseus_protocol::LedgerKind;

use crate::kernel::*;
use crate::overdraw::HardStop;
use crate::tests::*;
use crate::types::*;

const HOUR: u64 = 3_600_000;
const WEEK: u64 = 168 * HOUR;

/// A limit that notifies, judged over a week.
fn windowed(limit: Micros) -> KernelConfig {
    KernelConfig {
        spend_limit_notify: true,
        spend_window_ms: WEEK,
        ..limited(limit)
    }
}

/// The same, asking at the limit (`spend_limit_mode = "ask"`).
fn asking(limit: Micros) -> KernelConfig {
    KernelConfig {
        spend_limit_notify: false,
        ..windowed(limit)
    }
}

fn now(w: &World, id: &str) -> Execution {
    w.kernel.execution(id).unwrap().unwrap()
}

fn spent(w: &World, id: &str) -> Micros {
    w.kernel.limit_spent(&now(w, id))
}

/// Speech's cost, booked to `id` with its row.
fn book(w: &World, id: &str, cost: Micros) {
    w.kernel
        .book_spend(id, cost, LedgerKind::SpeechTranscribed, json!({}))
        .unwrap();
}

fn plan(w: &World, g: &TurnGuard, reserve: Micros) -> anyhow::Result<Action> {
    w.kernel.plan_action(
        g,
        &proposal(PROVIDER_TOOL),
        RetryClass::SafeToRepeat,
        None,
        reserve,
    )
}

/// One provider call that reserved and cost `cost`.
fn settled(w: &World, g: &TurnGuard, cost: Micros) {
    let a = plan(w, g, cost).unwrap();
    w.kernel
        .authorize(&a.correlation_id, &proposal(PROVIDER_TOOL), None)
        .unwrap();
    w.kernel.dispatch(&a.correlation_id, None).unwrap();
    w.kernel
        .accept_completion(&completion(
            &a.correlation_id,
            Outcome::Succeeded,
            Some(cost),
        ))
        .unwrap();
}

fn refused(r: anyhow::Result<Action>) -> Option<KernelError> {
    r.err()?.downcast::<KernelError>().ok()
}

/// What a conversation spent counts for a week and a minute at most, while
/// its whole spend is kept; the footer's last 24 hours read the same count.
#[test]
fn spend_older_than_the_window_does_not_count() {
    let w = world_with(windowed(1_000_000));
    let (_, e, g) = following(&w);
    settled(&w, &g, 300_000);
    w.clock.advance(100 * HOUR);
    book(&w, &e.id, 150_000);
    w.kernel.charge_execution(&e.id, 50_000).unwrap();
    let x = now(&w, &e.id);
    assert!(w.kernel.windowed(&x));
    assert_eq!(
        (x.budget.spent_micros, spent(&w, &e.id)),
        (500_000, 500_000)
    );
    assert_eq!(w.kernel.room(&x), 500_000);
    // At 168 hours the call is still in the window; a minute later it is not.
    w.clock.advance(68 * HOUR);
    assert_eq!(spent(&w, &e.id), 500_000);
    w.clock.advance(60_000);
    let x = now(&w, &e.id);
    assert_eq!(w.kernel.limit_spent(&x), 200_000);
    assert_eq!(w.kernel.room(&x), 800_000);
    assert_eq!(x.budget.spent_micros, 500_000, "the whole spend is kept");
    let r = w.kernel.recent_spend(&x).unwrap();
    assert_eq!((r.day, r.window, r.window_ms), (0, 200_000, WEEK));
    w.clock.advance(100 * HOUR);
    assert_eq!(spent(&w, &e.id), 0);
}

/// The hard multiple is judged on the window's spend: the call that would
/// pass it is refused and nothing is written, and once that spend is more
/// than a week old the same call goes.
#[test]
fn the_hard_stop_is_judged_within_the_window_and_lifts_as_spend_ages_out() {
    let w = world_with(windowed(1_000_000));
    let (s, e, g) = following(&w);
    settled(&w, &g, 9_500_000);
    let planned = rows(&w, &s, "action.planned").len();
    let last = w.kernel.store().last_position();
    let Some(KernelError::HardStop(stop)) = refused(plan(&w, &g, 600_000)) else {
        panic!("the hard stop");
    };
    assert_eq!(
        *stop,
        HardStop {
            multiple: 10,
            limit: 1_000_000,
            spent: 9_500_000,
            held: 0,
            needed: 600_000,
            window_ms: WEEK,
        }
    );
    let words = stop.to_string();
    assert!(
        words.starts_with("its spend in the last 7 days reached its hard stop"),
        "{words}"
    );
    assert!(words.contains("10 times its $1 limit ($10)"), "{words}");
    assert!(words.contains("more than 7 days old"), "{words}");
    assert_eq!(w.kernel.store().last_position(), last, "nothing written");
    assert_eq!(rows(&w, &s, "action.planned").len(), planned);
    w.clock.advance(WEEK + 60_000);
    plan(&w, &g, 600_000).unwrap();
    assert_eq!(now(&w, &e.id).budget.spent_micros, 9_500_000);
}

/// With no window (`spend_window_hours = 0`), the limit reads the whole
/// spend, as before: a week later the hard stop still refuses, and nothing
/// is kept or read for a footer.
#[test]
fn with_no_window_the_limit_reads_the_whole_spend_as_before() {
    let w = world_with(KernelConfig {
        spend_window_ms: 0,
        ..windowed(1_000_000)
    });
    let (_, e, g) = following(&w);
    settled(&w, &g, 9_500_000);
    w.clock.advance(WEEK + 60_000);
    let x = now(&w, &e.id);
    assert!(!w.kernel.windowed(&x));
    assert_eq!(w.kernel.limit_spent(&x), 9_500_000);
    assert_eq!(w.kernel.room(&x), x.budget.available());
    assert!(w.kernel.recent_spend(&x).is_none());
    assert!(matches!(
        refused(plan(&w, &g, 600_000)),
        Some(KernelError::HardStop(h)) if h.window_ms == 0 && h.spent == 9_500_000
    ));
    assert!(w.kernel.spend_window_rebuilt().is_none(), "nothing read");
}

/// A limit that asks asks on the window's spend, and a call it refused fits
/// once that spend has aged out.
#[test]
fn a_limit_that_asks_asks_on_the_windows_spend() {
    let w = world_with(asking(1_000_000));
    let (_, _, g) = following(&w);
    settled(&w, &g, 900_000);
    match refused(plan(&w, &g, 200_000)) {
        Some(KernelError::OverBudget {
            spent, available, ..
        }) => assert_eq!((spent, available), (900_000, 100_000)),
        other => panic!("{other:?}"),
    }
    w.clock.advance(WEEK + 60_000);
    plan(&w, &g, 200_000).unwrap();
}

/// A task's budget is its own, judged on its whole spend; its spend reaches
/// its conversation's window; and a carve reads what the conversation has
/// left in its window.
#[test]
fn a_tasks_budget_is_its_own_and_its_carve_reads_what_is_left_in_the_window() {
    let w = world_with(asking(1_000_000));
    let (_, parent, g) = following(&w);
    settled(&w, &g, 900_000);
    let open = |want: Micros| {
        w.kernel
            .open_task(&g, &new_id("act"), want, None, false, |_| Ok(vec![]))
            .unwrap()
    };
    let t = open(500_000);
    assert_eq!(
        (t.available_before, t.task.budget.limit_micros),
        (100_000, 100_000)
    );
    book(&w, &t.task.id, 100_000);
    let task = now(&w, &t.task.id);
    assert!(!w.kernel.windowed(&task));
    assert_eq!(w.kernel.limit_spent(&task), 100_000);
    assert!(
        w.kernel.recent_spend(&task).is_none(),
        "a task has no footer windows"
    );
    assert_eq!(
        spent(&w, &parent.id),
        1_000_000,
        "the task's spend is its parent's"
    );
    w.clock.advance(WEEK + 60_000);
    assert_eq!(spent(&w, &parent.id), 0);
    let t2 = open(500_000);
    assert_eq!(
        (t2.available_before, t2.task.budget.limit_micros),
        (1_000_000, 500_000)
    );
    assert_eq!(
        spent(&w, &t.task.id),
        100_000,
        "a task's spend never leaves its own budget"
    );
}

/// A conversation whose limit is pinned (opened with its own, a place's
/// ceiling) is judged on its whole spend, and its footer keeps its total.
#[test]
fn a_pinned_limit_reads_the_whole_spend() {
    let w = world_with(windowed(1_000_000));
    let (_, e, _) = running(&w);
    book(&w, &e.id, 50_000);
    w.clock.advance(WEEK + 60_000);
    let x = now(&w, &e.id);
    assert!(x.budget.pinned && !w.kernel.windowed(&x));
    assert_eq!(w.kernel.limit_spent(&x), 50_000);
    assert!(w.kernel.recent_spend(&x).is_none());
}

/// An approved reset empties the window with the spend, and a restart reads
/// the reset back.
#[test]
fn a_reset_empties_the_window_and_a_restart_keeps_it_empty() {
    let cfg = asking(1_000_000);
    let w = world_with(cfg.clone());
    let (_, e, g) = following(&w);
    let q = parked_at_limit(&w, g, 900_000, 200_000);
    assert_eq!(spent(&w, &e.id), 900_000);
    w.kernel.reset_budget(&q.correlation_id, "owner").unwrap();
    assert_eq!(spent(&w, &e.id), 0);
    book(&w, &e.id, 30_000);
    assert_eq!(spent(&w, &e.id), 30_000);
    let (w, _) = crash(w, cfg);
    assert_eq!(spent(&w, &e.id), 30_000, "the reset is read back");
}

/// A restart rebuilds the window from the WAL: the same spend, aging out at
/// the same times, with what is spent after the start added to it.
#[test]
fn a_restart_rebuilds_the_window_from_the_wal() {
    let cfg = windowed(1_000_000);
    let w = world_with(cfg.clone());
    let (_, e, g) = following(&w);
    settled(&w, &g, 300_000);
    w.clock.advance(150 * HOUR);
    book(&w, &e.id, 200_000);
    w.clock.advance(10 * HOUR);
    let x = now(&w, &e.id);
    let before = (w.kernel.limit_spent(&x), w.kernel.recent_spend(&x));
    assert_eq!(before.0, 500_000);
    let (w, _) = crash(w, cfg);
    let x = now(&w, &e.id);
    assert_eq!(
        (w.kernel.limit_spent(&x), w.kernel.recent_spend(&x)),
        before,
        "rebuilt"
    );
    let r = w.kernel.spend_window_rebuilt().unwrap();
    assert_eq!((r.conversations, r.error.clone()), (1, None), "{r:?}");
    assert!(r.records > 0, "{r:?}");
    book(&w, &e.id, 50_000);
    assert_eq!(spent(&w, &e.id), 550_000);
    w.clock.advance(8 * HOUR + 60_000);
    assert_eq!(
        spent(&w, &e.id),
        250_000,
        "the call left the window on time"
    );
    w.clock.advance(150 * HOUR);
    assert_eq!(
        spent(&w, &e.id),
        50_000,
        "and the booking before the restart"
    );
}

/// A conversation idle for longer than the rebuild reads counts only what it
/// spends after the start: its record before is read when it is next written.
#[test]
fn a_conversation_idle_past_the_window_counts_only_its_new_spend() {
    let cfg = windowed(1_000_000);
    let w = world_with(cfg.clone());
    let (_, e, g) = following(&w);
    settled(&w, &g, 300_000);
    w.clock.advance(WEEK + 30 * HOUR);
    let (w, _) = crash(w, cfg);
    book(&w, &e.id, 10_000);
    assert_eq!(spent(&w, &e.id), 10_000);
    assert_eq!(now(&w, &e.id).budget.spent_micros, 310_000);
    let r = w.kernel.spend_window_rebuilt().unwrap();
    assert_eq!(r.conversations, 0, "{r:?}");
}
