//! The owner's two words on money (issue 6; theseus-x3m9, theseus-cv3v): reopening an execution that
//! ended at its dollar limit, and settling or forgiving a call whose spend is held as unknown.

use crate::kernel::*;
use crate::owner_money::SeenBudget;
use crate::tests::{dispatched, rows, running, world, World};
use crate::types::*;

/// An execution ended at its dollar limit: `spent` against `limit`, as the kernel leaves one.
fn exhausted(w: &World, limit: Micros, spent: Micros) -> Execution {
    let (_, mut e, g) = running(w);
    w.kernel
        .end_turn(
            g,
            TurnEnd::Complete {
                reason: "done".into(),
            },
        )
        .unwrap();
    e = w.kernel.execution(&e.id).unwrap().unwrap();
    e.state = ExecState::BudgetExhausted;
    e.wake = None;
    e.ended_reason = Some("the budget is exhausted".into());
    e.budget.limit_micros = limit;
    e.budget.spent_micros = spent;
    w.kernel
        .store()
        .append(&[exec_record(&e).unwrap()])
        .unwrap();
    w.kernel.execution(&e.id).unwrap().unwrap()
}

/// KEY (x3m9): an execution at or over its limit reopens with a new limit above its spend: it waits on
/// input, its limit is its own (pinned), one row names who and both limits; and the refusals say why.
#[test]
fn an_execution_at_its_limit_reopens_with_a_new_limit() {
    let w = world();
    let e = exhausted(&w, 1_000, 1_000);
    assert_eq!(e.state, ExecState::BudgetExhausted);
    // Not above what it spent: refused, and nothing changed.
    let err = w
        .kernel
        .reopen_exhausted(&e.id, 1_000, "the owner")
        .unwrap_err();
    assert!(err.to_string().contains("must be above what"), "{err:#}");
    assert_eq!(
        w.kernel.execution(&e.id).unwrap().unwrap().state,
        ExecState::BudgetExhausted
    );
    let r = w
        .kernel
        .reopen_exhausted(&e.id, 5_000, "the owner")
        .unwrap();
    assert_eq!(
        (r.state, r.wake.clone()),
        (ExecState::Waiting, Some(Wake::Input))
    );
    assert_eq!(
        (r.budget.limit_micros, r.budget.spent_micros),
        (5_000, 1_000)
    );
    assert!(r.budget.pinned, "the config's limit does not take it back");
    assert!(r.ended_reason.is_none());
    let row = rows(&w, &r.session_id, "budget.reopened");
    assert_eq!(row.len(), 1, "{row:?}");
    assert_eq!(row[0]["by"], "the owner");
    assert_eq!(row[0]["was_limit_usd"], micros_to_usd(1_000));
    assert_eq!(row[0]["limit_usd"], micros_to_usd(5_000));
    // Only an ended one: a second reopen finds it waiting.
    let err = w
        .kernel
        .reopen_exhausted(&e.id, 9_000, "the owner")
        .unwrap_err();
    assert!(
        err.to_string()
            .contains("only an execution that ended at its dollar limit"),
        "{err:#}"
    );
}

/// A reopen on figures the owner read is held to them under the lock: a bill booked since, or another limit, refuses it
/// though the new limit is still above the spend, and nothing is written.
#[test]
fn a_reopen_on_a_cards_figures_is_refused_once_they_moved() {
    let w = world();
    let e = exhausted(&w, 1_000, 1_200);
    let k = &w.kernel;
    let on = |spent, limit| {
        k.reopen_exhausted_seen(&e.id, 5_000, "the owner", Some(SeenBudget { spent, limit }))
    };
    for (spent, limit) in [(1_000, 1_000), (1_200, 900)] {
        let err = on(spent, limit).unwrap_err().to_string();
        assert!(err.contains("changed since the card was made"), "{err}");
    }
    let still = k.execution(&e.id).unwrap().unwrap();
    assert_eq!(still.state, ExecState::BudgetExhausted);
    assert_eq!(still.budget.limit_micros, 1_000);
    assert!(rows(&w, &e.session_id, "budget.reopened").is_empty());
    assert_eq!(on(1_200, 1_000).unwrap().budget.limit_micros, 5_000);
}

/// A call held as unknown spend is settled at its cost: the held amount is released into it, the row says
/// it was the owner's word, the outcome stays unknown, and a second settle finds it counted.
#[test]
fn a_call_held_as_unknown_spend_is_settled_at_its_cost() {
    let w = world();
    let (_, e, g) = running(&w);
    let a = dispatched(&w, &g, "proc.run", 200);
    w.kernel
        .end_turn(
            g,
            TurnEnd::Wait {
                wake: Wake::Actions {
                    correlation_ids: vec![a.correlation_id.clone()],
                },
            },
        )
        .unwrap();
    w.clock.advance(61_000);
    w.kernel.reconcile(&NoEvidence).unwrap();
    let held = w.kernel.execution(&e.id).unwrap().unwrap();
    assert_eq!(
        (held.budget.held_unknown_micros, held.budget.spent_micros),
        (200, 0),
        "held as unknown"
    );
    let (done, was) = w
        .kernel
        .settle_held_spend(&a.correlation_id, 120, "the owner")
        .unwrap();
    assert_eq!(was, 200);
    assert_eq!(
        done.state,
        ActionState::OutcomeUnknown,
        "its outcome is still unknown"
    );
    let after = w.kernel.execution(&e.id).unwrap().unwrap();
    assert_eq!(
        (after.budget.held_unknown_micros, after.budget.spent_micros),
        (0, 120),
        "released into what it cost"
    );
    let row = rows(&w, &e.session_id, "action.resolved");
    assert_eq!(row.len(), 1, "{row:?}");
    assert_eq!(
        (&row[0]["owner"], &row[0]["by"], &row[0]["forgiven"]),
        (&true.into(), &"the owner".into(), &false.into())
    );
    let err = w
        .kernel
        .settle_held_spend(&a.correlation_id, 1, "the owner")
        .unwrap_err();
    assert!(err.to_string().contains("nothing to settle"), "{err:#}");
    // A result that arrives later adds only what it costs above the settled figure.
    w.kernel
        .accept_completion(&crate::tests::completion(
            &a.correlation_id,
            Outcome::Succeeded,
            Some(150),
        ))
        .unwrap();
    let late = w.kernel.execution(&e.id).unwrap().unwrap();
    assert_eq!(late.budget.spent_micros, 150, "{:?}", late.budget);
}

/// Forgiving counts the call as nothing, and says so in its row, so the books are never silent; a call
/// that is not unknown, or whose spend is not held, is refused with words.
#[test]
fn forgiving_counts_it_as_nothing_and_says_so() {
    let w = world();
    let (_, e, g) = running(&w);
    let a = dispatched(&w, &g, "proc.run", 300);
    let err = w
        .kernel
        .settle_held_spend(&a.correlation_id, 0, "the owner")
        .unwrap_err();
    assert!(
        err.to_string().contains("expected outcome_unknown"),
        "{err:#}"
    );
    w.kernel
        .end_turn(
            g,
            TurnEnd::Wait {
                wake: Wake::Actions {
                    correlation_ids: vec![a.correlation_id.clone()],
                },
            },
        )
        .unwrap();
    w.clock.advance(61_000);
    w.kernel.reconcile(&NoEvidence).unwrap();
    w.kernel
        .settle_held_spend(&a.correlation_id, 0, "the owner")
        .unwrap();
    let after = w.kernel.execution(&e.id).unwrap().unwrap();
    assert_eq!(
        (after.budget.held_unknown_micros, after.budget.spent_micros),
        (0, 0)
    );
    let row = rows(&w, &e.session_id, "action.resolved");
    assert_eq!(row[0]["forgiven"], true);
    assert_eq!(row[0]["held_usd"], micros_to_usd(300));
}

/// A task's settled spend is the spend of every execution above it. Where one of them could not hold it, however far up,
/// nothing at all is written; a cost they all hold is settled into each.
#[test]
fn a_settle_no_execution_above_could_hold_changes_nothing() {
    let w = world();
    let (_, mut top, g) = running(&w);
    drop(g);
    let (_, mut middle, g) = running(&w);
    drop(g);
    let (_, e, g) = running(&w);
    let a = dispatched(&w, &g, "proc.run", 200);
    w.kernel
        .mark_unknown(&a.correlation_id, "connection lost")
        .unwrap();
    drop(g);
    let get = |id: &str| w.kernel.execution(id).unwrap().unwrap();
    top = get(&top.id);
    middle = get(&middle.id);
    let mut task = get(&e.id);
    (top.budget.spent_micros, middle.budget.spent_micros) = (Micros::MAX - 100, 7);
    middle.parent = Some(top.id.clone());
    task.parent = Some(middle.id.clone());
    let put = [&top, &middle, &task].map(|e| exec_record(e).unwrap());
    w.kernel.store().append(&put).unwrap();

    let frames = || w.kernel.store().stats().unwrap().frames_appended;
    let was = frames();
    let err = w
        .kernel
        .settle_held_spend(&a.correlation_id, 101, "the owner")
        .unwrap_err();
    assert!(err.to_string().contains("more than the books"), "{err:#}");
    assert_eq!(frames(), was, "nothing was written");
    for e in [&top, &middle, &task] {
        assert_eq!(&get(&e.id), e);
    }

    w.kernel
        .settle_held_spend(&a.correlation_id, 100, "the owner")
        .unwrap();
    let spent = [&top, &middle, &task].map(|e| get(&e.id).budget.spent_micros);
    assert_eq!(spent, [Micros::MAX, 107, 100]);
}
