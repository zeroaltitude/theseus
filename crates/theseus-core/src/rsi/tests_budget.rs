//! The self budget's account (theseus-pw1q.3): a branch stops at its line
//! with its work kept, the day stops across branches, a restart keeps the day
//! and settles an open hold at its worst case, a hold over a line is refused
//! before any spend, and the mode off spends nothing and writes no row.

use theseus_protocol::rsi::SelfMode;

use crate::config::self_improve::SelfBudgetConfig;
use crate::ledger::LedgerRow;
use crate::rsi::budget::{Budget, Line, Reservation, Reserved};
use crate::store::Store;

fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("store")).unwrap();
    (dir, store)
}

fn lines(branch_usd: f64, day_usd: f64) -> SelfBudgetConfig {
    SelfBudgetConfig {
        branch_usd,
        day_usd,
    }
}

/// A budget that stops at its line, for the stop's own mechanics.
fn budget(store: &Store, mode: SelfMode, cfg: &SelfBudgetConfig) -> Budget {
    Budget::new(mode, cfg, store.clone()).stops_at(1)
}

fn ten_times(store: &Store, cfg: &SelfBudgetConfig) -> Budget {
    Budget::new(SelfMode::Act, cfg, store.clone())
}

fn granted(r: Reserved) -> Reservation {
    match r {
        Reserved::Granted(r) => r,
        Reserved::Stopped(s) => panic!("stopped: {s}"),
    }
}

fn stopped(r: Reserved) -> crate::rsi::budget::Stopped {
    match r {
        Reserved::Stopped(s) => s,
        Reserved::Granted(r) => panic!("granted ${}", r.usd()),
    }
}

fn rows(store: &Store, kind: &str) -> Vec<serde_json::Value> {
    store
        .ledger_tail::<LedgerRow>(10_000)
        .unwrap()
        .into_iter()
        .map(|(_, r)| r)
        .filter(|r| r.kind == kind)
        .map(|r| r.data)
        .collect()
}

fn spend(b: &Budget, branch: &str, worst: f64, actual: f64) {
    let r = granted(b.reserve("turn", Some(branch), worst).unwrap());
    b.settle(r, actual).unwrap();
}

/// A branch stops at $10, its spend and its work kept: the refusal says the
/// line, where it stands and what is left, and the row is written once.
#[test]
fn a_branch_stops_at_its_line_with_its_work_kept() {
    let (_dir, st) = store();
    let b = budget(&st, SelfMode::Act, &SelfBudgetConfig::default());
    spend(&b, "tsk_a", 4.0, 3.5);
    spend(&b, "tsk_a", 4.0, 4.0);
    // $7.50 is settled; $4 more would pass $10.
    let s = stopped(b.reserve("turn", Some("tsk_a"), 4.0).unwrap());
    assert_eq!(s.line, Line::Branch);
    assert_eq!((s.line_usd, s.spent_usd, s.left_usd), (10.0, 7.5, 2.5));
    assert!(s.to_string().contains("branch line, $10.00"), "{s}");
    // Asked again: still refused, and no second row.
    stopped(b.reserve("turn", Some("tsk_a"), 4.0).unwrap());
    let row = rows(&st, "self.budget.stopped");
    assert_eq!(row.len(), 1, "{row:?}");
    assert_eq!(row[0]["line"], "branch");
    assert_eq!(row[0]["branch"], "tsk_a");
    // What fits still goes, and another branch is untouched.
    spend(&b, "tsk_a", 2.0, 2.0);
    spend(&b, "tsk_b", 4.0, 1.0);
    let v = b.view().unwrap();
    let a = v.branches.iter().find(|x| x.branch == "tsk_a").unwrap();
    assert_eq!(a.spent_usd, 9.5);
    assert!(a.stopped);
    assert_eq!(v.day_spent_usd, 10.5);
}

/// The day stops at $30 across two branches, each under its own $10.
#[test]
fn the_day_stops_across_two_branches() {
    let (_dir, st) = store();
    let b = budget(&st, SelfMode::Act, &lines(20.0, 30.0));
    spend(&b, "tsk_a", 15.0, 15.0);
    spend(&b, "tsk_b", 10.0, 10.0);
    // $25 spent: tsk_c is far under its branch line and over the day's.
    let s = stopped(b.reserve("turn", Some("tsk_c"), 6.0).unwrap());
    assert_eq!(s.line, Line::Day);
    assert_eq!((s.line_usd, s.spent_usd, s.left_usd), (30.0, 25.0, 5.0));
    let row = rows(&st, "self.budget.stopped");
    assert_eq!(row.len(), 1);
    assert_eq!(row[0]["line"], "day");
    // A reservation with no branch counts to the day too.
    let r = granted(b.reserve("backlog", None, 5.0).unwrap());
    stopped(b.reserve("turn", Some("tsk_c"), 0.5).unwrap());
    b.settle(r, 5.0).unwrap();
    assert_eq!(b.view().unwrap().day_spent_usd, 30.0);
}

/// An open hold counts against the line before it settles, so two calls in
/// flight cannot pass it together.
#[test]
fn a_hold_counts_against_the_line_until_it_settles() {
    let (_dir, st) = store();
    let b = budget(&st, SelfMode::Act, &SelfBudgetConfig::default());
    let one = granted(b.reserve("turn", Some("tsk_a"), 6.0).unwrap());
    let s = stopped(b.reserve("turn", Some("tsk_a"), 6.0).unwrap());
    assert_eq!((s.spent_usd, s.left_usd), (6.0, 4.0));
    // The first came in cheap: the rest of its hold is released.
    b.settle(one, 1.0).unwrap();
    let _ = granted(b.reserve("turn", Some("tsk_a"), 6.0).unwrap());
    let settled = rows(&st, "self.budget.settled");
    assert_eq!(settled[0]["spent_usd"], 1.0);
    assert_eq!(settled[0]["released_usd"], 5.0);
}

/// A reservation over a line is refused before any spend, and no hold is
/// left behind.
#[test]
fn a_reservation_over_the_line_is_refused_before_any_spend() {
    let (_dir, st) = store();
    let b = budget(&st, SelfMode::Act, &SelfBudgetConfig::default());
    let s = stopped(b.reserve("turn", Some("tsk_a"), 10.5).unwrap());
    assert_eq!((s.line, s.left_usd), (Line::Branch, 10.0));
    let v = b.view().unwrap();
    assert_eq!(v.day_spent_usd, 0.0);
    assert!(rows(&st, "self.budget.reserved").is_empty());
    assert_eq!(rows(&st, "self.budget.stopped").len(), 1);
    // The same worst case with no branch is the day's to judge.
    let _ = granted(b.reserve("backlog", None, 10.5).unwrap());
}

/// A restart keeps the day's spend and settles a hold the old process left
/// open at its worst case.
#[test]
fn a_restart_keeps_the_day_and_settles_an_open_hold_at_its_worst_case() {
    let (_dir, st) = store();
    {
        let b = budget(&st, SelfMode::Act, &SelfBudgetConfig::default());
        spend(&b, "tsk_a", 3.0, 1.0);
        let _in_flight = granted(b.reserve("turn", Some("tsk_a"), 4.0).unwrap());
        assert_eq!(b.view().unwrap().day_spent_usd, 5.0);
    }
    // The next process: reading counts the open hold as spent, writes nothing.
    let b = budget(&st, SelfMode::Act, &SelfBudgetConfig::default());
    let before = rows(&st, "self.budget.settled").len();
    assert_eq!(b.view().unwrap().day_spent_usd, 5.0);
    assert_eq!(rows(&st, "self.budget.settled").len(), before);
    // Its first reservation settles the old hold, then holds its own.
    let r = granted(b.reserve("turn", Some("tsk_a"), 1.0).unwrap());
    let settled = rows(&st, "self.budget.settled");
    let recovered: Vec<_> = settled.iter().filter(|r| r["recovered"] == true).collect();
    assert_eq!(recovered.len(), 1, "{settled:?}");
    assert_eq!(recovered[0]["spent_usd"], 4.0);
    assert_eq!(recovered[0]["released_usd"], 0.0);
    let v = b.view().unwrap();
    assert_eq!(v.day_spent_usd, 6.0, "$1 settled, $4 recovered, $1 held");
    let a = &v.branches[0];
    assert_eq!((a.spent_usd, a.open_usd), (6.0, 1.0));
    b.settle(r, 0.5).unwrap();
    // A third process sees the settled day, and recovers nothing.
    let c = budget(&st, SelfMode::Act, &SelfBudgetConfig::default());
    assert_eq!(c.view().unwrap().day_spent_usd, 5.5);
    let _ = granted(c.reserve("turn", Some("tsk_a"), 0.1).unwrap());
    assert_eq!(
        rows(&st, "self.budget.settled")
            .iter()
            .filter(|r| r["recovered"] == true)
            .count(),
        1
    );
}

/// A new local day starts the day's account at zero; a branch's spend is its
/// own and stays.
#[test]
fn a_new_day_starts_the_days_account_and_a_branch_keeps_its_own() {
    let (_dir, st) = store();
    {
        let b = budget(&st, SelfMode::Act, &SelfBudgetConfig::default());
        spend(&b, "tsk_a", 8.0, 8.0);
    }
    // Yesterday's account, as the store holds it.
    let mut rec: crate::rsi::budget::State = st
        .get_meta(crate::rsi::budget::BUDGET_KEY)
        .unwrap()
        .unwrap();
    rec.day = "2000-01-01".into();
    st.put_meta(crate::rsi::budget::BUDGET_KEY, &rec).unwrap();
    let b = budget(&st, SelfMode::Act, &SelfBudgetConfig::default());
    let v = b.view().unwrap();
    assert_eq!(v.day_spent_usd, 0.0);
    assert_eq!(v.branches[0].spent_usd, 8.0);
    stopped(b.reserve("turn", Some("tsk_a"), 3.0).unwrap());
    let _ = granted(b.reserve("turn", Some("tsk_b"), 3.0).unwrap());
}

/// With the mode off the budget spends nothing, reads nothing and writes no
/// row.
#[test]
fn the_mode_off_spends_nothing_and_writes_no_row() {
    let (_dir, st) = store();
    let b = budget(&st, SelfMode::Off, &SelfBudgetConfig::default());
    let before = st.ledger_tail::<LedgerRow>(10_000).unwrap().len();
    let s = stopped(b.reserve("turn", Some("tsk_a"), 0.01).unwrap());
    assert_eq!(s.line, Line::Off);
    assert!(s.to_string().contains("is off"), "{s}");
    assert!(b.view().is_none());
    assert_eq!(st.ledger_tail::<LedgerRow>(10_000).unwrap().len(), before);
    assert!(st
        .get_meta::<crate::rsi::budget::State>(crate::rsi::budget::BUDGET_KEY)
        .unwrap()
        .is_none());
}

/// A line only tells (the owner: nothing stops on a budget before the 10x
/// rule): past it the step still goes, one row and notice at the line and one
/// at each further multiple, and it is refused only past ten times.
#[test]
fn a_line_tells_at_each_multiple_and_stops_only_at_ten_times() {
    let (_dir, st) = store();
    let b = ten_times(&st, &lines(10.0, 1000.0));
    spend(&b, "tsk_a", 9.0, 9.0);
    assert!(rows(&st, "self.budget.over").is_empty());
    spend(&b, "tsk_a", 2.0, 2.0);
    spend(&b, "tsk_a", 2.0, 2.0);
    let over = rows(&st, "self.budget.over");
    assert_eq!(over.len(), 1, "{over:?}");
    assert_eq!(
        (over[0]["line"].as_str(), over[0]["multiple"].as_u64()),
        (Some("branch"), Some(1))
    );
    // $13 spent: $8 more passes twice the line.
    spend(&b, "tsk_a", 8.0, 8.0);
    assert_eq!(rows(&st, "self.budget.over").len(), 2);
    // $21 spent: $79 more is exactly ten times, and a cent past it is not.
    spend(&b, "tsk_a", 79.0, 79.0);
    let s = stopped(b.reserve("turn", Some("tsk_a"), 0.01).unwrap());
    assert_eq!(
        (s.line, s.line_usd, s.spent_usd),
        (Line::Branch, 100.0, 100.0)
    );
}

/// The day's line tells and stops the same way, across branches.
#[test]
fn the_days_line_tells_and_stops_only_at_ten_times() {
    let (_dir, st) = store();
    let b = ten_times(&st, &lines(1000.0, 30.0));
    spend(&b, "tsk_a", 25.0, 25.0);
    spend(&b, "tsk_b", 10.0, 10.0);
    let over = rows(&st, "self.budget.over");
    assert_eq!(over.len(), 1, "{over:?}");
    assert_eq!(over[0]["line"], "day");
    spend(&b, "tsk_c", 265.0, 265.0);
    let s = stopped(b.reserve("backlog", None, 0.01).unwrap());
    assert_eq!((s.line, s.line_usd), (Line::Day, 300.0));
}

/// A core whose outbox the budget tells through, and the self budget's posts in it.
fn told() -> (crate::tests_day_ceiling::Rig, impl Fn() -> Vec<String>) {
    let r = crate::tests_day_ceiling::rig(vec![], |_| {});
    let o = r.core.outbox.clone();
    let posts = move || {
        let mut open = o.open_for(crate::outbox::OPERATOR_TARGET);
        open.sort_by_key(|a| (a.planned_at_ms, a.correlation_id.clone()));
        open.iter()
            .map(|a| {
                crate::outbox::body_of(a)["text"]
                    .as_str()
                    .unwrap()
                    .to_string()
            })
            .filter(|t| t.contains("[self.budget]"))
            .collect()
    };
    (r, posts)
}

/// Whether a frame holds a post of the self budget's.
fn posts_in(f: &[theseus_store::NewRecord]) -> bool {
    f.iter()
        .any(|x| String::from_utf8_lossy(&x.payload).contains("`[self.budget] branch_usd`"))
}

/// Every multiple is posted from the line to the stop, whatever the multiple is set to; past it the stop is, once; and at 0
/// nothing stops it, which the notice says.
#[test]
fn each_multiple_of_a_line_is_delivered_and_then_the_stop() {
    for times in [10, 5, 1] {
        let (r, posts) = told();
        let b = Budget::new(SelfMode::Act, &lines(10.0, 10_000.0), r.core.store.clone())
            .stops_at(times)
            .told_to(r.core.outbox.clone());
        for n in 1..=times {
            spend(&b, "tsk_a", 10.0, 10.0);
            let told = posts();
            assert_eq!(told.len() as u64, n, "{told:#?}");
            let last = told.last().unwrap();
            assert_eq!(
                last.contains(&format!("{n} times its $10.00 line")),
                n > 1,
                "{last}"
            );
            assert!(last.contains("its $10.00 line"), "{last}");
        }
        for _ in 0..2 {
            let s = stopped(b.reserve("turn", Some("tsk_a"), 0.01).unwrap());
            assert_eq!(s.line_usd, 10.0 * times as f64);
        }
        assert_eq!(posts().len() as u64, times + 1);
    }
    let (r, posts) = told();
    let b = Budget::new(SelfMode::Act, &lines(10.0, 0.0), r.core.store.clone())
        .stops_at(0)
        .told_to(r.core.outbox.clone());
    stopped(b.reserve("turn", Some("tsk_a"), 0.01).unwrap());
    let b = Budget::new(SelfMode::Act, &lines(10.0, 10.0), r.core.store.clone())
        .stops_at(0)
        .told_to(r.core.outbox.clone());
    spend(&b, "tsk_a", 5_000.0, 5_000.0);
    assert!(
        posts().iter().any(|t| t.contains("Nothing stops it")),
        "{:#?}",
        posts()
    );
}

/// One step that passes several multiples is one notice, which says how far it went.
#[test]
fn one_step_past_several_multiples_is_one_notice_of_them_all() {
    let (r, posts) = told();
    let b = Budget::new(SelfMode::Act, &lines(10.0, 10_000.0), r.core.store.clone())
        .told_to(r.core.outbox.clone());
    spend(&b, "tsk_a", 21.0, 21.0);
    spend(&b, "tsk_a", 54.0, 54.0);
    let told = posts();
    assert_eq!(told.len(), 2, "{told:#?}");
    assert!(told[0].contains("1 to 2 times"), "{}", told[0]);
    assert!(told[1].contains("7 times its $10.00 line"), "{}", told[1]);
    assert!(told[1].contains("3 to 7 times"), "{}", told[1]);
}

/// A notice whose write failed is not marked as told: the next step tells it, and after a restart too.
#[test]
fn a_notice_that_was_not_written_is_told_by_the_next_step() {
    let (r, posts) = told();
    let new = || {
        Budget::new(SelfMode::Act, &lines(10.0, 10_000.0), r.core.store.clone())
            .told_to(r.core.outbox.clone())
    };
    let b = new();
    r.core.store.fail_plain_frame(posts_in);
    let went = match b.reserve("turn", Some("tsk_a"), 11.0) {
        Ok(Reserved::Granted(x)) => {
            b.settle(x, 11.0).unwrap();
            11.0
        }
        _ => 0.0,
    };
    assert!(posts().is_empty());
    let b = new();
    spend(&b, "tsk_a", 12.0 - went, 12.0 - went);
    assert_eq!(posts().len(), 1, "{:#?}", posts());
}

/// A stop whose notice was not written is told by the next refusal.
#[test]
fn a_stop_that_was_not_written_is_told_by_the_next_refusal() {
    let (r, posts) = told();
    let b = Budget::new(SelfMode::Act, &lines(10.0, 10_000.0), r.core.store.clone())
        .stops_at(1)
        .told_to(r.core.outbox.clone());
    r.core.store.fail_plain_frame(posts_in);
    let _ = b.reserve("turn", Some("tsk_a"), 11.0);
    assert!(posts().is_empty());
    stopped(b.reserve("turn", Some("tsk_a"), 11.0).unwrap());
    assert_eq!(posts().len(), 1, "{:#?}", posts());
}

/// A step that cost more than it held passes the line as it settles, and is told then.
#[test]
fn a_line_passed_at_the_settlement_is_told() {
    let (r, posts) = told();
    let b = Budget::new(SelfMode::Act, &lines(10.0, 10_000.0), r.core.store.clone())
        .told_to(r.core.outbox.clone());
    spend(&b, "tsk_a", 9.0, 12.0);
    assert_eq!(posts().len(), 1, "{:#?}", posts());
    assert_eq!(rows(&r.core.store, "self.budget.over").len(), 1);
}

/// What a process of another day left open is not today's, before the first use as after it.
#[test]
fn a_view_before_the_first_use_leaves_another_days_holds_out() {
    let (_dir, st) = store();
    let cfg = SelfBudgetConfig::default();
    let _open = granted(
        ten_times(&st, &cfg)
            .reserve("turn", Some("tsk_a"), 90.0)
            .unwrap(),
    );
    let mut old: serde_json::Value = st
        .get_meta(crate::rsi::budget::BUDGET_KEY)
        .unwrap()
        .unwrap();
    old["day"] = "2000-01-01".into();
    for o in old["open"].as_object_mut().unwrap().values_mut() {
        o["at_ms"] = 946_728_000_000_u64.into();
    }
    st.put_meta(crate::rsi::budget::BUDGET_KEY, &old).unwrap();
    let b = ten_times(&st, &cfg);
    let v = b.view().unwrap();
    assert_eq!((v.day_spent_usd, v.branches[0].spent_usd), (0.0, 90.0));
}

/// The tests' clock at noon of a day, and then of the day after it.
fn next_day() {
    theseus_protocol::time::move_clock_to(theseus_protocol::now_unix_ms() + 24 * 3_600_000);
}

/// A settlement that was not written takes nothing from the days after it: the next use writes it, on the branch and on
/// the day it ended.
#[test]
fn a_settlement_that_was_not_written_holds_no_money_of_a_later_day() {
    let _clock = crate::test_support::pin_mid_period();
    let (_d, s) = store();
    let b = budget(&s, SelfMode::Act, &lines(100.0, 30.0));
    let r = granted(b.reserve("turn", Some("tsk_a"), 20.0).unwrap());
    s.fail_plain_frame(|_| true);
    b.settle(r, 2.0).unwrap_err();
    // The same day it is written by the next step, at what it cost.
    let r = granted(b.reserve("turn", Some("tsk_a"), 25.0).unwrap());
    s.fail_plain_frame(|_| true);
    b.settle(r, 25.0).unwrap_err();
    next_day();
    let r = granted(b.reserve("turn", Some("tsk_b"), 30.0).unwrap());
    b.settle(r, 30.0).unwrap();
    let v = b.view().unwrap();
    assert_eq!(v.day_spent_usd, 30.0, "{v:?}");
    let a = v.branches.iter().find(|x| x.branch == "tsk_a").unwrap();
    assert_eq!((a.spent_usd, a.open_usd), (27.0, 0.0), "{v:?}");
    assert_eq!(rows(&s, "self.budget.settled").len(), 3);
}

/// The day has one stop: the owner is told once, whichever branches run into it, and after a restart too.
#[test]
fn branches_that_run_into_the_days_stop_tell_it_once() {
    let (r, posts) = told();
    let new = || {
        Budget::new(SelfMode::Act, &lines(100.0, 10.0), r.core.store.clone())
            .stops_at(1)
            .told_to(r.core.outbox.clone())
    };
    let b = new();
    spend(&b, "tsk_a", 9.0, 9.0);
    let stops = || posts().iter().filter(|t| t.contains("rule D3")).count();
    for branch in [Some("tsk_a"), Some("tsk_b"), None] {
        stopped(b.reserve("turn", branch, 2.0).unwrap());
        assert_eq!(stops(), 1, "{branch:?}: {:#?}", posts());
    }
    stopped(new().reserve("turn", Some("tsk_c"), 2.0).unwrap());
    assert_eq!(stops(), 1);
    assert_eq!(
        rows(&r.core.store, "self.budget.stopped").len(),
        3,
        "a row a branch"
    );
}
