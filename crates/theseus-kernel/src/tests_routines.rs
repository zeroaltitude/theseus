//! A routine's firing (theseus-pvm5c): a series that comes due opens a task
//! under the routine's execution in one frame and puts the next occurrence back;
//! a skip writes `wake.skipped` and re-arms; a paused routine is never due, and
//! run now runs once and leaves the series alone, paused or not; the month's
//! reset is a `budget.reset { why: "month" }` row in the fire's frame; and a
//! restart across occurrences passes the missed ones over, counted, for one
//! catch-up run to say.

use jiff::tz::TimeZone;

use crate::kernel::*;
use crate::repeat::{Every, Repeat};
use crate::routines::{Reschedule, RoutineDue, RoutinePlan, RunPlan};
use crate::tests::*;
use crate::types::*;
use crate::wake_kinds::{NewWake, Purpose, TaskRun, WakeRun};

const MIN: u64 = 60_000;
/// A month's limit, and a run's carve.
const MONTH: u64 = 1_000_000;
const RUN: u64 = 100_000;

fn cfg() -> KernelConfig {
    KernelConfig {
        min_repeat_ms: MIN,
        zone: TimeZone::UTC,
        ..KernelConfig::default()
    }
}

fn exec(w: &World, id: &str) -> Execution {
    w.kernel.execution(id).unwrap().unwrap()
}

/// A routine: a conversation whose limit is the month, with a minute series
/// whose first run is due a minute from now. Its execution and wake id.
fn routine(w: &World) -> (Execution, String) {
    let e = w
        .kernel
        .open_execution(
            &new_id("ses"),
            SessionKind::Conversation,
            auth(),
            Some(MONTH),
            None,
        )
        .unwrap();
    let first = w.kernel.now_ms() + MIN;
    let set = w
        .kernel
        .create_wake(
            &e.id,
            None,
            NewWake {
                due_at_ms: first,
                note: "Morning digest".into(),
                repeat: Some(Repeat {
                    every: Every::parse("1m").unwrap(),
                    first_ms: first,
                    days: vec![],
                    until_ms: None,
                    cron: None,
                }),
                purpose: Purpose::Routine,
                run: WakeRun::Task(TaskRun {
                    brief: "summarize".into(),
                    limit_micros: RUN,
                    tools: vec![],
                }),
                ..Default::default()
            },
            "the CLI",
        )
        .unwrap();
    (exec(w, &e.id), set.wake.id)
}

fn run(reset_month: bool) -> RoutinePlan {
    RoutinePlan::Run(RunPlan {
        want_micros: RUN,
        reset_month,
        reports_to: None,
        records: vec![],
        extra: vec![],
    })
}

fn fire(
    w: &World,
    id: &str,
    plan: impl Fn(&RoutineDue) -> RoutinePlan,
) -> Vec<crate::RoutineFired> {
    w.kernel.fire_routines(id, |_, due| Ok(plan(due))).unwrap()
}

#[test]
fn a_minute_series_opens_three_tasks_one_frame_each_and_keeps_its_place() {
    let w = world_with(cfg());
    let (e, _) = routine(&w);
    assert!(Kernel::routine_due(&e, w.kernel.now_ms() + MIN));
    for n in 1..=3u64 {
        w.clock.advance(MIN);
        let before = theseus_store::frames_written_here();
        let out = fire(&w, &e.id, |_| run(false));
        assert_eq!(
            theseus_store::frames_written_here() - before,
            1,
            "run {n} is one frame"
        );
        assert_eq!(out.len(), 1);
        let task = out[0].task.as_ref().unwrap();
        assert_eq!(task.parent.as_deref(), Some(e.id.as_str()));
        assert_eq!(
            (task.budget.limit_micros, task.state),
            (RUN, ExecState::Queued)
        );
        let now = exec(&w, &e.id);
        assert_eq!(now.wakes.len(), 1, "the series is back on the list");
        assert_eq!(now.wakes[0].occurrence, 1 + n as u32);
        assert_eq!(
            now.budget.reserved_micros,
            n * RUN,
            "each run is carved from the month"
        );
        assert_eq!(now.budget.available(), MONTH - n * RUN);
    }
    assert_eq!(w.kernel.tasks(Some(&e.id)).unwrap().len(), 3);
    assert_eq!(rows(&w, &e.session_id, "wake.fired").len(), 3);
    // Nothing is due until the next minute: the scan finds nothing to fire.
    assert!(fire(&w, &e.id, |_| run(false)).is_empty());
}

#[test]
fn a_skip_writes_wake_skipped_and_puts_the_series_back() {
    let w = world_with(cfg());
    let (e, wake) = routine(&w);
    w.clock.advance(MIN);
    let out = fire(&w, &e.id, |_| RoutinePlan::Skip {
        why: "overlap",
        post: None,
        extra: vec![],
    });
    assert_eq!(out[0].skipped, Some("overlap"));
    assert!(out[0].task.is_none());
    assert!(w.kernel.tasks(Some(&e.id)).unwrap().is_empty());
    let now = exec(&w, &e.id);
    assert_eq!(now.wakes[0].id, wake);
    assert_eq!(now.wakes[0].due_at_ms, w.kernel.now_ms() + MIN);
    assert_eq!(now.budget.reserved_micros, 0, "nothing was carved");
    let skipped = rows(&w, &e.session_id, "wake.skipped");
    assert_eq!(skipped.len(), 1);
    assert_eq!(skipped[0]["why"], "overlap");
    assert!(rows(&w, &e.session_id, "wake.fired").is_empty());
}

#[test]
fn a_paused_routine_is_never_due_and_run_now_runs_once_leaving_the_series() {
    let w = world_with(cfg());
    let (e, wake) = routine(&w);
    w.kernel
        .pause_wake(&e.id, &wake, None, "the CLI")
        .unwrap()
        .unwrap();
    w.clock.advance(5 * MIN);
    let held = exec(&w, &e.id);
    assert!(
        !Kernel::routine_due(&held, w.kernel.now_ms()),
        "paused is never due"
    );
    assert!(
        w.kernel.notice_executions().unwrap().is_empty(),
        "the scan's term leaves a paused one out"
    );
    assert!(fire(&w, &e.id, |_| run(false)).is_empty());
    // Run now, while paused: one task; the wake is as it was.
    let one = w
        .kernel
        .run_routine_now(&e.id, &wake, |_, due| {
            assert!(due.manual);
            Ok(run(false))
        })
        .unwrap();
    assert!(one.manual && one.task.is_some());
    let after = exec(&w, &e.id);
    assert_eq!(after.wakes[0].paused_at_ms, held.wakes[0].paused_at_ms);
    assert_eq!(after.wakes[0].due_at_ms, held.wakes[0].due_at_ms);
    assert_eq!(after.wakes[0].occurrence, held.wakes[0].occurrence);
    assert_eq!(w.kernel.tasks(Some(&e.id)).unwrap().len(), 1);
    let fired = rows(&w, &e.session_id, "wake.fired");
    assert_eq!((fired.len(), fired[0]["manual"].as_bool()), (1, Some(true)));
}

#[test]
fn a_months_reset_is_a_budget_reset_row_in_the_fires_frame() {
    let w = world_with(cfg());
    let (mut e, _) = routine(&w);
    // The month is spent: only a run's room is reserved against nothing.
    e.budget.spent_micros = MONTH;
    w.kernel
        .store()
        .append(&[
            theseus_store::NewRecord::json(theseus_store::kinds::EXECUTION, Some(&e.id), &e)
                .unwrap(),
        ])
        .unwrap();
    w.clock.advance(MIN);
    let seen = std::cell::RefCell::new(None);
    let out = w
        .kernel
        .fire_routines(&e.id, |_, due| {
            *seen.borrow_mut() = Some((due.available_micros, due.available_after_reset_micros));
            Ok(run(true))
        })
        .unwrap();
    assert_eq!(
        *seen.borrow(),
        Some((0, MONTH)),
        "the kernel says what a reset would leave"
    );
    assert!(out[0].reset_month && out[0].task.is_some());
    let now = exec(&w, &e.id);
    assert_eq!(now.budget.spent_micros, 0);
    assert_eq!(now.budget.resets, 1);
    assert_eq!(now.budget.reserved_micros, RUN);
    let resets = rows(&w, &e.session_id, "budget.reset");
    assert_eq!(resets.len(), 1);
    assert_eq!(resets[0]["why"], "month");
    assert_eq!(
        resets[0]["spent_before_usd"].as_f64(),
        Some(micros_to_usd(MONTH))
    );
}

#[test]
fn a_restart_across_occurrences_passes_two_over_for_one_catch_up_to_say() {
    let w = world_with(cfg());
    let (e, wake) = routine(&w);
    // The daemon is down for three minutes, across three occurrences.
    w.clock.advance(3 * MIN);
    let (w, _) = crash(w, cfg());
    let seen = std::cell::RefCell::new(None);
    let out = w
        .kernel
        .fire_routines(&e.id, |_, due| {
            *seen.borrow_mut() = Some((due.fired.missed, due.fired.while_down));
            Ok(run(false))
        })
        .unwrap();
    assert_eq!(
        *seen.borrow(),
        Some((2, true)),
        "two missed while the daemon was down"
    );
    assert_eq!(out.len(), 1, "one catch-up, never a burst");
    assert_eq!(w.kernel.tasks(Some(&e.id)).unwrap().len(), 1);
    let now = exec(&w, &e.id);
    assert_eq!(now.wakes[0].id, wake);
    assert_eq!(
        now.wakes[0].occurrence, 4,
        "numbered past the two it passed over"
    );
    assert_eq!(now.wakes[0].due_at_ms, w.kernel.now_ms() + MIN);
    let row = &rows(&w, &e.session_id, "wake.fired")[0];
    assert_eq!(
        (row["missed"].as_u64(), row["while_down"].as_bool()),
        (Some(2), Some(true))
    );
}

/// A routine's series on `exec_id`, due in a minute and then every minute.
fn set_routine(w: &World, exec_id: &str) {
    let first = w.kernel.now_ms() + MIN;
    w.kernel
        .create_wake(
            exec_id,
            None,
            NewWake {
                due_at_ms: first,
                note: "a routine where no routine belongs".into(),
                repeat: Some(Repeat {
                    every: Every::parse("1m").unwrap(),
                    first_ms: first,
                    days: vec![],
                    until_ms: None,
                    cron: None,
                }),
                purpose: Purpose::Routine,
                run: WakeRun::Task(TaskRun {
                    brief: "summarize".into(),
                    limit_micros: RUN,
                    tools: vec![],
                }),
                ..Default::default()
            },
            "the CLI",
        )
        .unwrap();
}

/// theseus-rrqmr: a routine's fire goes through the task depth bound. A
/// routine's series can be set on any execution that has not ended
/// (`create_wake` asks nothing about its kind), a task included; firing it
/// at the limit opens nothing and refuses with `TaskDepth`, and the fire
/// writes nothing at all. Before the fix `routines.rs` called `carve_task`
/// with no depth argument, so the fire carved a task past the bound, which
/// the bound could say nothing about. The limit is one here, so the task
/// the parent opened is already at it (theseus-tecj5 made the bound a limit,
/// not "a task").
#[test]
fn a_routine_fired_in_a_task_at_the_limit_refuses_at_the_depth_bound() {
    let w = world_with(KernelConfig {
        task_depth_limit: 1,
        ..cfg()
    });
    let (_, _parent, g) = running(&w);
    let task = w
        .kernel
        .open_task(&g, &new_id("act"), 10 * RUN, None, false, |_| Ok(vec![]))
        .unwrap()
        .task;
    set_routine(&w, &task.id);
    w.clock.advance(MIN);
    let at = w.kernel.store().last_position();
    let err = w
        .kernel
        .fire_routines(&task.id, |_, _| Ok(run(false)))
        .unwrap_err();
    assert!(
        matches!(
            err.downcast_ref::<KernelError>(),
            Some(KernelError::TaskDepth {
                depth: 1,
                limit: 1,
                ..
            })
        ),
        "{err:#}"
    );
    assert_eq!(
        w.kernel.store().last_position(),
        at,
        "a refused fire writes nothing"
    );
    assert!(
        w.kernel.tasks(Some(&task.id)).unwrap().is_empty(),
        "and opens nothing"
    );
    // `run_routine_now` is the same bound: a person asking changes nothing.
    let wake = exec(&w, &task.id).wakes[0].id.clone();
    let err = w
        .kernel
        .run_routine_now(&task.id, &wake, |_, _| Ok(run(false)))
        .unwrap_err();
    assert!(
        matches!(
            err.downcast_ref::<KernelError>(),
            Some(KernelError::TaskDepth { .. })
        ),
        "{err:#}"
    );
    assert_eq!(w.kernel.store().last_position(), at);
    drop(g);
}

/// The bound a routine's fire meets is the limit, not "a task": with the
/// limit at two, a routine fired in a depth-one task opens a task under it,
/// and the same fire in that task, at depth two, is refused and writes
/// nothing (theseus-tecj5 on theseus-rrqmr).
#[test]
fn a_routine_fired_below_the_limit_opens_and_at_it_refuses() {
    let w = world_with(KernelConfig {
        task_depth_limit: 2,
        ..cfg()
    });
    let (_, _parent, g) = running(&w);
    let one = w
        .kernel
        .open_task(&g, &new_id("act"), 10 * RUN, None, false, |_| Ok(vec![]))
        .unwrap()
        .task;
    set_routine(&w, &one.id);
    w.clock.advance(MIN);
    w.kernel
        .fire_routines(&one.id, |_, _| Ok(run(false)))
        .unwrap();
    let two = w.kernel.tasks(Some(&one.id)).unwrap();
    assert_eq!(two.len(), 1, "depth one is under a limit of two");
    assert_eq!(w.kernel.task_depth(&two[0].id).unwrap(), 2);
    set_routine(&w, &two[0].id);
    w.clock.advance(MIN);
    let at = w.kernel.store().last_position();
    let err = w
        .kernel
        .fire_routines(&two[0].id, |_, _| Ok(run(false)))
        .unwrap_err();
    assert!(
        matches!(
            err.downcast_ref::<KernelError>(),
            Some(KernelError::TaskDepth {
                depth: 2,
                limit: 2,
                ..
            })
        ),
        "{err:#}"
    );
    assert_eq!(w.kernel.store().last_position(), at);
    assert!(w.kernel.tasks(Some(&two[0].id)).unwrap().is_empty());
    drop(g);
}

/// A skip drops exactly the next occurrence (theseus-0oldh): that one does not
/// run, the one after it does, and the series stays on the list, running.
#[test]
fn a_skip_drops_the_next_occurrence_and_the_one_after_it_runs() {
    let w = world_with(cfg());
    let (e, wake) = routine(&w);
    let first = e.wakes[0].due_at_ms;
    let moved = w
        .kernel
        .skip_wake(&e.id, &wake, "the CLI")
        .unwrap()
        .unwrap();
    assert_eq!(moved.from.due_at_ms, first);
    assert_eq!(moved.wake.due_at_ms, first + MIN, "the next one is dropped");
    assert_eq!(
        moved.wake.occurrence, 2,
        "and the one after it is numbered by its place"
    );
    // The dropped occurrence's minute passes: nothing runs.
    w.clock.advance(MIN);
    assert!(fire(&w, &e.id, |_| run(false)).is_empty());
    assert!(
        w.kernel.tasks(Some(&e.id)).unwrap().is_empty(),
        "it did not run"
    );
    // The one after it does.
    w.clock.advance(MIN);
    let out = fire(&w, &e.id, |_| run(false));
    assert_eq!(out.len(), 1, "the one after it runs");
    assert_eq!(out[0].wake.wake.occurrence, 2);
    assert_eq!(w.kernel.tasks(Some(&e.id)).unwrap().len(), 1);
    // The series is still running: pending, not held, with its next time.
    let now = exec(&w, &e.id);
    assert_eq!(now.wakes.len(), 1);
    assert_eq!(now.wakes[0].paused_at_ms, None);
    assert!(now.wakes[0].repeat.is_some());
    assert_eq!(now.wakes[0].due_at_ms, first + 2 * MIN);
    let rows = rows(&w, &e.session_id, "wake.skipped");
    assert_eq!(rows.len(), 1, "one row says what was dropped");
    assert_eq!(rows[0]["why"], "owner");
    assert_eq!(rows[0]["due_at_ms"], first);
}

/// A skip is one frame, and it drops the occurrence due next, not one that
/// came due while nothing scanned: a series overdue by two minutes skips the
/// first still ahead, so the catch-up does not run what was just dropped.
#[test]
fn a_skip_of_an_overdue_series_drops_the_next_ahead_and_counts_the_passed() {
    let w = world_with(cfg());
    let (e, wake) = routine(&w);
    let first = e.wakes[0].due_at_ms;
    w.clock.advance(3 * MIN + MIN / 2);
    let before = theseus_store::frames_written_here();
    let moved = w
        .kernel
        .skip_wake(&e.id, &wake, "the CLI")
        .unwrap()
        .unwrap();
    assert_eq!(theseus_store::frames_written_here() - before, 1);
    assert_eq!(moved.wake.due_at_ms, first + 3 * MIN);
    assert_eq!(moved.wake.occurrence, 4);
    assert!(fire(&w, &e.id, |_| run(false)).is_empty());
}

/// What has no next occurrence to drop is refused in words, and nothing is
/// written: a held series, a one-shot, and a series whose last one is next.
#[test]
fn a_skip_is_refused_for_a_held_series_a_one_shot_and_the_last_occurrence() {
    let w = world_with(cfg());
    let (e, wake) = routine(&w);
    w.kernel.pause_wake(&e.id, &wake, None, "the CLI").unwrap();
    let at = w.kernel.store().last_position();
    let err = w.kernel.skip_wake(&e.id, &wake, "the CLI").unwrap_err();
    assert!(format!("{err:#}").contains("paused"), "{err:#}");
    assert_eq!(w.kernel.store().last_position(), at);

    let ending = {
        let e = w
            .kernel
            .open_execution(
                &new_id("ses"),
                SessionKind::Conversation,
                auth(),
                Some(MONTH),
                None,
            )
            .unwrap();
        let first = w.kernel.now_ms() + MIN;
        let set = w
            .kernel
            .create_wake(
                &e.id,
                None,
                NewWake {
                    due_at_ms: first,
                    note: "ends".into(),
                    repeat: Some(Repeat {
                        every: Every::parse("1m").unwrap(),
                        first_ms: first,
                        days: vec![],
                        until_ms: Some(first + MIN),
                        cron: None,
                    }),
                    purpose: Purpose::Routine,
                    run: WakeRun::Task(TaskRun {
                        brief: "b".into(),
                        limit_micros: RUN,
                        tools: vec![],
                    }),
                    ..Default::default()
                },
                "the CLI",
            )
            .unwrap();
        (e, set.wake.id)
    };
    // Two occurrences, the second is the last: skipping the first is fine.
    assert!(w
        .kernel
        .skip_wake(&ending.0.id, &ending.1, "the CLI")
        .is_ok());
    let at = w.kernel.store().last_position();
    // Now the last one is next: dropping it would end the series.
    let err = w
        .kernel
        .skip_wake(&ending.0.id, &ending.1, "the CLI")
        .unwrap_err();
    assert!(format!("{err:#}").contains("last"), "{err:#}");
    assert_eq!(w.kernel.store().last_position(), at);
}

/// A routine's month stops its runs at the hard multiple of it where a limit notifies, and at the month where it asks.
#[test]
fn a_months_runs_are_carved_to_the_stop_and_not_to_the_month() {
    for (notify, times, most) in [(true, 3, 30), (true, 0, 40), (false, 3, 10)] {
        let w = world_with(KernelConfig {
            spend_limit_notify: notify,
            spend_hard_multiple: times,
            ..cfg()
        });
        let (e, wake) = routine(&w);
        let mut ran = 0;
        while ran < 40 {
            let carved = w.kernel.run_routine_now(&e.id, &wake, |_, due| {
                assert!(due.available_micros <= due.available_after_reset_micros);
                Ok(run(false))
            });
            if carved.is_err() {
                break;
            }
            ran += 1;
        }
        assert_eq!(ran, most, "notify {notify}, {times} times");
    }
}

/// Runs spend all they may, past their carve, until the month stops them: the month ends at its stop and never past it,
/// whichever run it was, a task of its own and a call cut short included.
#[test]
fn a_months_spend_never_passes_its_stop_through_its_last_run() {
    let stop = 3 * MONTH;
    for (cut_short, helped) in [(false, false), (true, false), (false, true)] {
        let w = world_with(KernelConfig {
            spend_limit_notify: true,
            spend_hard_multiple: 3,
            task_depth_limit: 3,
            ..cfg()
        });
        let (e, wake) = routine(&w);
        let call = |g: &TurnGuard, need: Micros| {
            let p = proposal(PROVIDER_TOOL);
            let keep = RetryClass::SafeToRepeat;
            (w.kernel).plan_and_dispatch(g, &p, keep, None, need, |_| Ok(vec![]))
        };
        let settle = |a: Action, outcome: Outcome, cost: Option<Micros>| {
            let c = completion(&a.correlation_id, outcome, cost);
            w.kernel.accept_completion(&c).unwrap();
        };
        let done = |g: TurnGuard| {
            let reason = "done".into();
            w.kernel.end_turn(g, TurnEnd::Complete { reason }).unwrap();
        };
        let mut unknown = 0;
        for n in 0.. {
            assert!(n < 40, "the month never stopped");
            // As the core opens one: whole, or not at all.
            let fired = w.kernel.run_routine_now(&e.id, &wake, |_, due| {
                anyhow::ensure!(due.available_micros >= RUN, "the month is spent");
                Ok(run(false))
            });
            let Ok(fired) = fired else { break };
            let run = w.kernel.admit(&fired.task.unwrap().id).unwrap();
            if cut_short && n == 1 {
                let a = call(&run, 40_000).unwrap();
                w.kernel.mark_unknown(&a.correlation_id, "lost").unwrap();
                unknown = 40_000;
            }
            let helper = helped.then(|| {
                let id = new_id("act");
                let t = w
                    .kernel
                    .open_task(&run, &id, RUN, None, false, |_| Ok(vec![]));
                w.kernel.admit(&t.unwrap().task.id).unwrap()
            });
            let by = helper.as_ref().unwrap_or(&run);
            // Off a run's round figure, so that the last one opens with just its carve left.
            if n == 0 {
                let a = call(by, 200_000).unwrap();
                settle(a, Outcome::Succeeded, Some(200_000));
                helper.into_iter().for_each(&done);
                done(run);
                continue;
            }
            while let Ok(a) = call(by, 70_000) {
                settle(a, Outcome::Succeeded, Some(70_000));
            }
            // The smallest call is held to it too, and one that is out counts.
            while let Ok(a) = call(by, 20_000) {
                let other = call(by, 20_000);
                settle(a, Outcome::Succeeded, Some(20_000));
                if let Ok(b) = other {
                    settle(b, Outcome::Succeeded, Some(20_000));
                }
            }
            let spent = exec(&w, &e.id).budget.spent_micros;
            assert!(spent + unknown <= stop, "run {n} took the month to {spent}");
            if let Some(h) = helper {
                done(h);
            }
            done(run);
        }
        let spent = exec(&w, &e.id).budget.spent_micros;
        assert!(spent + unknown > stop - RUN, "stopped early, at {spent}");
    }
}

/// The last run of a series that a time ends spends as every run before it: it goes past its own figure where a limit
/// notifies, to its stop, and is asked about only where a limit asks.
#[test]
fn the_last_run_of_a_series_goes_past_its_line_too() {
    for (notify, times, past) in [(true, 5, true), (true, 0, true), (false, 5, false)] {
        let w = world_with(KernelConfig {
            spend_limit_notify: notify,
            spend_hard_multiple: times,
            ..cfg()
        });
        let (e, wake) = routine(&w);
        // The core's record of it, which stays when the series ends.
        let key = format!("{}{}", theseus_protocol::routines::KEY_PREFIX, e.session_id);
        let spec = serde_json::json!({"session_id": e.session_id});
        let kept =
            theseus_store::NewRecord::json(theseus_store::kinds::META, Some(&key), &spec).unwrap();
        w.kernel.store().append(&[kept]).unwrap();
        let until_ms = Some(e.wakes[0].due_at_ms);
        let mut repeat = e.wakes[0].repeat.clone().unwrap();
        repeat.until_ms = until_ms;
        let last = Reschedule {
            schedule: Some((e.wakes[0].due_at_ms, repeat)),
            ..Default::default()
        };
        (w.kernel
            .reschedule_routine(&e.id, &wake, last, "the CLI", vec![]))
        .unwrap();
        w.clock.advance(MIN);
        let fired = fire(&w, &e.id, |_| run(false));
        assert!(exec(&w, &e.id).wakes.is_empty(), "the series has ended");
        let task = w.kernel.admit(&fired[0].task.as_ref().unwrap().id).unwrap();
        let call = |need| {
            let p = proposal(PROVIDER_TOOL);
            let keep = RetryClass::SafeToRepeat;
            (w.kernel).plan_and_dispatch(&task, &p, keep, None, need, |_| Ok(vec![]))
        };
        assert_eq!(
            call(RUN * 2).is_ok(),
            past,
            "notify {notify}, {times} times"
        );
        assert_eq!(call(RUN * 9).is_ok(), notify && times == 0, "{times} times");
    }
}
