//! A spend limit that notifies (theseus-usei; `overdraw.rs`): a provider
//! call past the limit is planned and reserved, never refused; every other
//! reservation, a pinned limit's, and a task of a pinned parent still refuse;
//! a task's carve is what it asked for; with notify off, today's refusal.

use crate::kernel::*;
use crate::tests::*;
use crate::types::*;

fn notifying(spend_limit_micros: Micros) -> KernelConfig {
    KernelConfig {
        spend_limit_notify: true,
        ..limited(spend_limit_micros)
    }
}

fn plan(w: &World, g: &TurnGuard, tool: &str, reserve: Micros) -> anyhow::Result<Action> {
    w.kernel
        .plan_action(g, &proposal(tool), RetryClass::SafeToRepeat, None, reserve)
}

fn over_budget(r: anyhow::Result<Action>) -> bool {
    matches!(
        r.err()
            .as_ref()
            .and_then(|e| e.downcast_ref::<KernelError>()),
        Some(KernelError::OverBudget { .. })
    )
}

/// The config's limit notifies: a provider call that reserves twice the limit
/// goes on, reserved and recorded in full (its `action.planned` row), and the
/// spend may pass the limit; an AWS hand's reservation over it still refuses.
#[test]
fn a_provider_call_past_a_notifying_limit_is_reserved_and_goes_on() {
    let w = world_with(notifying(1_000_000));
    let (s, e, g) = following(&w);
    assert!(w.kernel.overdraws(&e));
    let a = plan(&w, &g, PROVIDER_TOOL, 2_000_000).unwrap();
    assert_eq!(a.reserved_micros, 2_000_000);
    let b = w.kernel.execution(&e.id).unwrap().unwrap().budget;
    assert_eq!((b.reserved_micros, b.available()), (2_000_000, 0));
    w.kernel
        .authorize(&a.correlation_id, &proposal(PROVIDER_TOOL), None)
        .unwrap();
    w.kernel.dispatch(&a.correlation_id, None).unwrap();
    w.kernel
        .accept_completion(&completion(
            &a.correlation_id,
            Outcome::Succeeded,
            Some(1_500_000),
        ))
        .unwrap();
    let b = w.kernel.execution(&e.id).unwrap().unwrap().budget;
    assert_eq!((b.spent_micros, b.reserved_micros), (1_500_000, 0));
    // Past the limit, the next call goes on too.
    plan(&w, &g, PROVIDER_TOOL, 2_000_000).unwrap();
    // AWS spend still restricts (`[aws]` is managed apart).
    assert!(over_budget(plan(&w, &g, "aws.hand", 10)));
    let planned = rows(&w, &s, "action.planned");
    assert_eq!(
        planned[0]["reserved_usd"], 2.0,
        "the reservation is recorded"
    );
}

/// With notify off (`spend_limit_mode = "ask"`), the same call is refused, as
/// before, and so is a provider call under a pinned limit (an MCP client's,
/// a place's ceiling) even when the config's notifies.
#[test]
fn ask_mode_and_a_pinned_limit_still_refuse() {
    let w = world_with(limited(1_000_000));
    let (_, e, g) = following(&w);
    assert!(!w.kernel.overdraws(&e));
    assert!(over_budget(plan(&w, &g, PROVIDER_TOOL, 2_000_000)));

    let w = world_with(notifying(1_000_000));
    let (_, e, g) = running(&w);
    assert!(e.budget.pinned, "opened with its own limit");
    assert!(!w.kernel.overdraws(&e));
    assert!(over_budget(plan(&w, &g, PROVIDER_TOOL, 2_000_000)));
}

/// Under a notifying limit a task's carve is what it asked for, even past
/// what the parent has left and past the parent's whole limit (issue 90), and
/// the task notifies as its parent does; a parent whose limit is pinned
/// carves as before.
#[test]
fn a_tasks_carve_under_a_notifying_limit_is_what_it_asked_for() {
    let w = world_with(notifying(100_000));
    let (_, parent, g) = following(&w);
    let carve = |want: Micros| {
        w.kernel
            .open_task(&g, &new_id("act"), want, None, false, |_| Ok(vec![]))
            .unwrap()
    };
    let first = carve(80_000);
    assert_eq!(first.task.budget.limit_micros, 80_000);
    assert!(w.kernel.overdraws(&first.task));
    let second = carve(50_000);
    assert_eq!(
        (second.available_before, second.task.budget.limit_micros),
        (20_000, 50_000),
        "past what the parent had left"
    );
    let third = carve(500_000);
    assert_eq!(
        (third.available_before, third.task.budget.limit_micros),
        (0, 500_000),
        "past the parent's whole limit too: the figure asked for"
    );
    let b = w.kernel.execution(&parent.id).unwrap().unwrap().budget;
    assert_eq!((b.reserved_micros, b.available()), (630_000, 0));

    let w = world_with(notifying(100_000));
    let (_, _, g) = running(&w);
    let t = w
        .kernel
        .open_task(&g, &new_id("act"), 500_000, None, false, |_| Ok(vec![]))
        .unwrap();
    assert_eq!(t.task.budget.limit_micros, 100_000, "capped, as before");
    assert!(!w.kernel.overdraws(&t.task));

    // A limit that asks keeps the cap at what the parent has left.
    let w = world_with(limited(100_000));
    let (_, _, g) = following(&w);
    let t = w
        .kernel
        .open_task(&g, &new_id("act"), 500_000, None, false, |_| Ok(vec![]))
        .unwrap();
    assert_eq!(t.task.budget.limit_micros, 100_000, "capped, as before");
}

/// A carve past the parent's limit is no hold on the parent's own calls: it is
/// spend as the task spends it, so the parent still makes its own calls, and
/// stops at its hard multiple on what it and its tasks have spent.
#[test]
fn a_big_carve_does_not_stop_the_parents_own_calls_and_the_hard_multiple_reads_the_chain() {
    let w = world_with(notifying(100_000));
    let (_, parent, g) = following(&w);
    let t = w
        .kernel
        .open_task(&g, &new_id("act"), 5_000_000, None, false, |_| Ok(vec![]))
        .unwrap()
        .task;
    // Its own calls go on with 5,000,000 carved: the carve is no call in flight.
    plan(&w, &g, PROVIDER_TOOL, 50_000).unwrap();

    // The task is under a limit of 5,000,000, so ten times its own is 50,000,000, but its
    // parent's hard multiple (10 x 100,000 = 1,000,000) ends it.
    let tg = w.kernel.admit(&t.id).unwrap();
    plan(&w, &tg, PROVIDER_TOOL, 900_000).expect("fits under the parent's stop");
    let stop = hard_stopped(plan(&w, &tg, PROVIDER_TOOL, 150_000)).expect("the parent's stop");
    assert_eq!(
        (stop.limit, stop.cap(), stop.needed),
        (parent.budget.limit_micros, 1_000_000, 150_000),
        "the figures of the session above it: {stop}"
    );
    assert_eq!(stop.of, parent.id, "and whose limit it was, by its id");
}

fn hard_stopped(r: anyhow::Result<Action>) -> Option<crate::overdraw::HardStop> {
    match r.err()?.downcast_ref::<KernelError>()? {
        KernelError::HardStop(h) => Some((**h).clone()),
        _ => None,
    }
}

/// The hard multiple (theseus-jse4): a limit that notifies still refuses a
/// provider call whose reservation would take the spend, with what is held,
/// past ten times it; one that fits it exactly goes; nothing is written for
/// the refusal; at multiple 0 nothing stops; a limit that asks asks first.
#[test]
fn a_notifying_limit_stops_at_its_hard_multiple() {
    let w = world_with(notifying(1_000_000));
    let (s, e, g) = following(&w);
    let a = plan(&w, &g, PROVIDER_TOOL, 9_000_000).unwrap();
    w.kernel
        .authorize(&a.correlation_id, &proposal(PROVIDER_TOOL), None)
        .unwrap();
    w.kernel.dispatch(&a.correlation_id, None).unwrap();
    w.kernel
        .accept_completion(&completion(
            &a.correlation_id,
            Outcome::Succeeded,
            Some(8_500_000),
        ))
        .unwrap();
    // A second call in flight holds 1,000,000: $8.50 spent and $1.00 held.
    let held = plan(&w, &g, PROVIDER_TOOL, 1_000_000).unwrap();
    let planned = rows(&w, &s, "action.planned").len();
    let stop = hard_stopped(plan(&w, &g, PROVIDER_TOOL, 600_000)).expect("the hard stop");
    assert_eq!(
        stop,
        crate::overdraw::HardStop {
            of: e.id.clone(),
            multiple: 10,
            limit: 1_000_000,
            spent: 8_500_000,
            held: 1_000_000,
            needed: 600_000,
            window_ms: 0,
        }
    );
    assert_eq!(stop.cap(), 10_000_000);
    let words = stop.to_string();
    assert!(words.contains("10 times its $1 limit ($10)"), "{words}");
    assert!(words.contains("spend_limit_hard_multiple"), "{words}");
    assert_eq!(
        rows(&w, &s, "action.planned").len(),
        planned,
        "nothing written"
    );
    let b = w.kernel.execution(&e.id).unwrap().unwrap().budget;
    assert_eq!(b.reserved_micros, held.reserved_micros);
    // Exactly to the stop fits.
    plan(&w, &g, PROVIDER_TOOL, 500_000).unwrap();
    // Another tool asks as before, never the hard stop.
    assert!(over_budget(plan(&w, &g, "aws.hand", 10)));

    // Multiple 0: nothing stops a limit that notifies.
    let w = world_with(KernelConfig {
        spend_hard_multiple: 0,
        ..notifying(1_000_000)
    });
    let (_, _, g) = following(&w);
    plan(&w, &g, PROVIDER_TOOL, 50_000_000).unwrap();

    // A limit that asks refuses at the limit, never at the multiple.
    let w = world_with(limited(1_000_000));
    let (_, _, g) = following(&w);
    let r = plan(&w, &g, PROVIDER_TOOL, 20_000_000);
    assert!(hard_stopped(plan(&w, &g, PROVIDER_TOOL, 20_000_000)).is_none());
    assert!(over_budget(r));
}

/// A task of a task notifies at its own limit, and the conversation's hard multiple still reads the chain
/// above it, and what is in flight below the conversation counts: its own calls and its tasks'.
#[test]
fn a_task_of_a_task_and_the_calls_in_flight_below_count_against_the_conversations_stop() {
    let w = world_with(notifying(100_000));
    let (_, root, g) = following(&w);
    // A task asked for 50x the conversation's limit, and a task of that task under it.
    let a = w
        .kernel
        .open_task(&g, &new_id("act"), 5_000_000, None, false, |_| Ok(vec![]))
        .unwrap()
        .task;
    let ag = w.kernel.admit(&a.id).unwrap();
    let b = w
        .kernel
        .open_task(&ag, &new_id("act"), 4_000_000, None, false, |_| Ok(vec![]))
        .unwrap()
        .task;
    assert!(
        w.kernel.overdraws(&b),
        "a task of a task notifies at its own limit, as its conversation does"
    );
    let bg = w.kernel.admit(&b.id).unwrap();
    // The conversation's cap is 1,000,000. Its own call in flight (300,000), a sibling-side call in
    // its first task (400,000) and this one's 300,000 reach it exactly; one more unit stops it.
    plan(&w, &g, PROVIDER_TOOL, 300_000).unwrap();
    plan(&w, &ag, PROVIDER_TOOL, 400_000).unwrap();
    plan(&w, &bg, PROVIDER_TOOL, 300_000).expect("exactly to the stop fits");
    let stop = hard_stopped(plan(&w, &bg, PROVIDER_TOOL, 1)).expect("the conversation's stop");
    assert_eq!(
        (stop.limit, stop.cap()),
        (root.budget.limit_micros, 1_000_000),
        "{stop}"
    );
}

/// Build 306: a carve nobody named stops nothing, at every depth. A first call that alone reserves more than the small
/// carve of a task of a task of a task goes on, its own hard multiple still stops it, and with a limit that asks at the
/// top (an MCP client's, a place's) every one of them asks as before.
#[test]
fn a_small_carve_far_down_notifies_and_its_own_multiple_still_stops_it() {
    let down = |w: &World, g: TurnGuard| {
        let mut g = g;
        let mut last = None;
        for want in [9_000_000, 3_000_000, 1_000_000] {
            let t = w
                .kernel
                .open_task(&g, &new_id("act"), want, None, false, |_| Ok(vec![]))
                .unwrap()
                .task;
            g = w.kernel.admit(&t.id).unwrap();
            last = Some(t);
        }
        (last.unwrap(), g)
    };
    let w = world_with(notifying(100_000_000));
    let (_, _, g) = following(&w);
    let (t, tg) = down(&w, g);
    assert_eq!(t.budget.limit_micros, 1_000_000);
    assert!(w.kernel.overdraws(&t));
    plan(&w, &tg, PROVIDER_TOOL, 5_610_340).expect("the first call goes on");
    let stop = hard_stopped(plan(&w, &tg, PROVIDER_TOOL, 5_000_000)).expect("its own multiple");
    assert_eq!((stop.of, stop.limit, stop.multiple), (t.id, 1_000_000, 10));

    let w = world_with(notifying(100_000_000));
    let (_, root, g) = running(&w);
    assert!(root.budget.pinned);
    let t = w
        .kernel
        .open_task(&g, &new_id("act"), 50_000, None, false, |_| Ok(vec![]))
        .unwrap()
        .task;
    let tg = w.kernel.admit(&t.id).unwrap();
    let t2 = w
        .kernel
        .open_task(&tg, &new_id("act"), 10_000, None, false, |_| Ok(vec![]))
        .unwrap()
        .task;
    assert!(!w.kernel.overdraws(&t) && !w.kernel.overdraws(&t2));
    let g2 = w.kernel.admit(&t2.id).unwrap();
    assert!(over_budget(plan(&w, &g2, PROVIDER_TOOL, 20_000)));
}

/// A carve is no spend: what is in flight under an execution is its calls and its tasks' calls.
#[test]
fn what_is_in_flight_counts_calls_and_no_carve() {
    let w = world_with(notifying(100_000));
    let (_, root, g) = following(&w);
    let t = w
        .kernel
        .open_task(&g, &new_id("act"), 90_000, None, false, |_| Ok(vec![]))
        .unwrap()
        .task;
    let now = |id: &str| w.kernel.execution(id).unwrap().unwrap();
    assert_eq!(now(&root.id).budget.reserved_micros, 90_000);
    assert_eq!(w.kernel.owed(&now(&root.id)).total(), 0, "a carve alone");
    let tg = w.kernel.admit(&t.id).unwrap();
    plan(&w, &tg, PROVIDER_TOOL, 7_000).unwrap();
    plan(&w, &g, PROVIDER_TOOL, 2_000).unwrap();
    assert_eq!(w.kernel.owed(&now(&root.id)).total(), 9_000);
    assert_eq!(w.kernel.owed(&now(&t.id)).total(), 7_000);
    // A call whose cost nobody knows is still owed, by the task that made it and by all above it, also once it has ended.
    let a = plan(&w, &tg, PROVIDER_TOOL, 4_000).unwrap();
    w.kernel
        .authorize(&a.correlation_id, &proposal(PROVIDER_TOOL), None)
        .unwrap();
    w.kernel.dispatch(&a.correlation_id, None).unwrap();
    w.kernel
        .accept_completion(&completion(&a.correlation_id, Outcome::Unknown, None))
        .unwrap();
    let owed = w.kernel.owed(&now(&root.id));
    assert_eq!((owed.in_flight, owed.unknown), (9_000, 4_000));
}

/// His yes to more than a reset could give: the task's limit goes up to the sum he saw, its spend stays, its parent's
/// carve grows by as much, and the call it waited on goes on. His yes to a task above it raises that one alone.
#[test]
fn a_raise_lets_the_waiting_call_go_on_and_keeps_the_spend() {
    let w = world_with(limited(100_000));
    let (_, root, g) = following(&w);
    let t = w
        .kernel
        .open_task(&g, &new_id("act"), 30_000, None, false, |_| Ok(vec![]))
        .unwrap()
        .task;
    let tg = w.kernel.admit(&t.id).unwrap();
    assert!(over_budget(plan(&w, &tg, PROVIDER_TOOL, 56_000)));
    let ask = |g: &TurnGuard| {
        w.kernel
            .ask_budget_for(g, 56_000, serde_json::json!({"raise": {}}))
            .unwrap()
    };
    let q = ask(&tg);
    let wake = Wake::Budget {
        correlation_id: q.correlation_id.clone(),
    };
    w.kernel.end_turn(tg, TurnEnd::Wait { wake }).unwrap();
    let up = w
        .kernel
        .raise_for(&q.correlation_id, (&t.id, 130_000), "the owner", vec![])
        .unwrap();
    assert_eq!(
        (up.budget.limit_micros, up.state, up.budget.resets),
        (130_000, ExecState::Queued, 0)
    );
    let now = |id: &str| w.kernel.execution(id).unwrap().unwrap();
    assert_eq!(now(&root.id).budget.reserved_micros, 130_000);
    let tg = w.kernel.admit(&t.id).unwrap();
    let a = plan(&w, &tg, PROVIDER_TOOL, 56_000).expect("it goes on");
    let again = w
        .kernel
        .raise_for(&q.correlation_id, (&t.id, 200_000), "the owner", vec![]);
    assert!(again.is_err(), "one yes, once");
    w.kernel
        .authorize(&a.correlation_id, &proposal(PROVIDER_TOOL), None)
        .unwrap();
    w.kernel.dispatch(&a.correlation_id, None).unwrap();
    w.kernel
        .accept_completion(&completion(
            &a.correlation_id,
            Outcome::Succeeded,
            Some(9_000),
        ))
        .unwrap();
    // The conversation above it is raised by the same kind of yes, and the task's own limit stays.
    let q = ask(&tg);
    let up = w
        .kernel
        .raise_for(&q.correlation_id, (&root.id, 150_000), "the owner", vec![])
        .unwrap();
    assert_eq!((up.id, up.budget.limit_micros), (root.id, 150_000));
    let t = now(&t.id);
    assert_eq!(
        (t.budget.limit_micros, t.budget.spent_micros),
        (130_000, 9_000)
    );
    let elsewhere = w
        .kernel
        .raise_for(&q.correlation_id, ("exe_other", 1), "x", vec![]);
    assert!(elsewhere.is_err());
}

/// A yes that comes while the turn that asked still runs: the turn takes what else settled, and leaves the answer in the
/// queue, so its end queues the task and the next turn reads it. Taken by the asking turn, it was gone, and the end parked the
/// task on a question already answered. A no is in no queue: the task waits on, as it does when the no comes later.
#[test]
fn an_answer_that_comes_before_the_asking_turn_has_ended_is_the_next_turns() {
    for yes in [true, false] {
        let w = world_with(limited(100_000));
        let (_, _, g) = following(&w);
        let t = (w.kernel)
            .open_task(&g, &new_id("act"), 30_000, None, false, |_| Ok(vec![]))
            .unwrap()
            .task;
        let tg = w.kernel.admit(&t.id).unwrap();
        // A job of its own settles while the turn runs: the turn's to take, whatever becomes of the question.
        let job = plan(&w, &tg, "proc.run", 0).unwrap().correlation_id;
        let run = proposal("proc.run");
        w.kernel.authorize(&job, &run, None).unwrap();
        w.kernel.dispatch(&job, None).unwrap();
        let call = serde_json::json!({"raise": {}});
        let q = w.kernel.ask_budget_for(&tg, 56_000, call).unwrap();
        let id = q.correlation_id.clone();
        w.kernel
            .accept_completion(&completion(&job, Outcome::Succeeded, Some(0)))
            .unwrap();
        if yes {
            (w.kernel
                .raise_for(&id, (&t.id, 90_000), "the owner", vec![]))
            .unwrap();
        } else {
            w.kernel
                .decline_action(&id, "the owner", "not now")
                .unwrap();
        }
        let taken = (w.kernel)
            .take_results_but(&tg, Some(&id), |_| Ok(vec![]))
            .unwrap();
        let ids: Vec<&str> = taken.iter().map(|a| a.correlation_id.as_str()).collect();
        assert_eq!(ids, [job.as_str()], "yes {yes}");
        let wake = Wake::Budget {
            correlation_id: id.clone(),
        };
        let e = w.kernel.end_turn(tg, TurnEnd::Wait { wake }).unwrap();
        if !yes {
            assert_eq!((e.state, e.queued_results.len()), (ExecState::Waiting, 0));
            continue;
        }
        assert_eq!((e.state, e.wake), (ExecState::Queued, None));
        let tg = w.kernel.admit(&t.id).unwrap();
        let read = w.kernel.take_results(&tg).unwrap();
        assert_eq!(read.len(), 1);
        assert_eq!(read[0].correlation_id, id);
        assert!(w.kernel.take_results(&tg).unwrap().is_empty(), "once");
    }
}

/// A start lets go of what nothing stops any more: a task of a task that a build before 306 parked on its own small budget. A
/// question about a sum the owner named stays until that sum is higher.
#[test]
fn a_question_that_nothing_needs_is_withdrawn_and_its_task_goes_on() {
    let w = world_with(notifying(100_000_000));
    let (_, _, g) = following(&w);
    let open = |g: &TurnGuard, want| {
        w.kernel
            .open_task(g, &new_id("act"), want, None, false, |_| Ok(vec![]))
            .unwrap()
            .task
    };
    let up = open(&g, 9_000_000);
    let ug = w.kernel.admit(&up.id).unwrap();
    let parked = |call: serde_json::Value| {
        let t = open(&ug, 3_000_000);
        let tg = w.kernel.admit(&t.id).unwrap();
        let q = w.kernel.ask_budget_for(&tg, 5_610_340, call).unwrap();
        let wake = Wake::Budget {
            correlation_id: q.correlation_id.clone(),
        };
        w.kernel.end_turn(tg, TurnEnd::Wait { wake }).unwrap();
        (t.id, q.correlation_id)
    };
    let (old, q) = parked(serde_json::json!({"model": "m"}));
    let his = serde_json::json!({"raise": {"of": up.id, "to_micros": 19_000_000, "at_micros": 9_000_000, "his": true}});
    let (under, _) = parked(his);
    let went: Vec<String> = (w.kernel.questions_let_go(true).unwrap().into_iter())
        .map(|e| e.id)
        .collect();
    assert_eq!(went, std::slice::from_ref(&old));
    let now = |id: &str| w.kernel.execution(id).unwrap().unwrap();
    assert_eq!(now(&old).state, ExecState::Queued);
    let q = w.kernel.action(&q).unwrap().unwrap();
    assert_eq!(q.state, ActionState::Cancelled);
    assert!(q.resolution.unwrap().starts_with("withdrawn"));
    assert_eq!(
        now(&under).state,
        ExecState::Waiting,
        "his sum still stops it"
    );
    // He raises the sum elsewhere: what asked about it goes on.
    w.kernel
        .change_task_limit(&up.id, 19_000_000, "the owner")
        .unwrap();
    assert_eq!(now(&under).state, ExecState::Queued);
    assert!(w.kernel.questions_let_go(true).unwrap().is_empty());
}

/// One yes to a sum that two tasks asked about lets both go on.
#[test]
fn a_raise_lets_every_task_that_asked_about_that_sum_go_on() {
    let w = world_with(notifying(100_000_000));
    let (_, _, g) = following(&w);
    let open = |g: &TurnGuard, want| {
        w.kernel
            .open_task(g, &new_id("act"), want, None, false, |_| Ok(vec![]))
            .unwrap()
            .task
    };
    let up = open(&g, 9_000_000);
    let ug = w.kernel.admit(&up.id).unwrap();
    let asked: Vec<(String, String)> = (0..2)
        .map(|_| {
            let t = open(&ug, 3_000_000);
            let tg = w.kernel.admit(&t.id).unwrap();
            let call = serde_json::json!({"raise": {"of": up.id, "to_micros": 19_000_000, "at_micros": 9_000_000, "his": true}});
            let q = w.kernel.ask_budget_for(&tg, 5_610_340, call).unwrap();
            let wake = Wake::Budget {
                correlation_id: q.correlation_id.clone(),
            };
            w.kernel.end_turn(tg, TurnEnd::Wait { wake }).unwrap();
            (t.id, q.correlation_id)
        })
        .collect();
    w.kernel
        .raise_for(&asked[0].1, (&up.id, 19_000_000), "the owner", vec![])
        .unwrap();
    for (t, _) in &asked {
        let t = w.kernel.execution(t).unwrap().unwrap();
        assert_eq!(t.state, ExecState::Queued);
    }
    let other = w.kernel.action(&asked[1].1).unwrap().unwrap();
    assert_eq!(
        other.state,
        ActionState::Cancelled,
        "withdrawn, not answered"
    );
}

/// A conversation has no limit by default (`spend_limit_micros` 0). One of an
/// older build that waits at its old limit goes on at the next start; then no
/// call is refused, in either mode, and a job under it is bounded by its own
/// budget alone, whose default is a share of `job_pool_micros`.
#[test]
fn a_conversation_with_no_limit_is_never_stopped_and_an_old_one_goes_on() {
    for notify in [true, false] {
        let none = || KernelConfig {
            spend_limit_notify: notify,
            job_pool_micros: 400_000,
            ..limited(0)
        };
        let w = world_with(limited(100_000));
        let (_, e, g) = following(&w);
        let q = parked_at_limit(&w, g, 60_000, 60_000);

        let (w, rep) = crash(w, none());
        assert!(rep.limits_followed[0].proceeds);
        let e = w.kernel.execution(&e.id).unwrap().unwrap();
        assert!(e.budget.unlimited() && e.budget.question.is_none());
        assert_eq!(e.state, ExecState::Queued);
        let q = w.kernel.action(&q.correlation_id).unwrap().unwrap();
        assert_eq!(
            q.resolution.as_deref(),
            Some("withdrawn: a conversation has no spend limit")
        );

        let g = w.kernel.admit(&e.id).unwrap();
        for tool in [PROVIDER_TOOL, "aws.hand"] {
            plan(&w, &g, tool, 50_000_000).unwrap();
        }
        assert_eq!(w.kernel.carve_pool(&e), 400_000);
        let task = w
            .kernel
            .open_task(&g, &new_id("act"), 700_000, None, false, |_| Ok(vec![]))
            .unwrap()
            .task;
        assert_eq!(task.budget.limit_micros, 700_000);
        assert_eq!(w.kernel.overdraws(&task), notify, "a job's limit holds");
    }
}

/// A place's cap holds under no limit at all, and with its end there is none.
#[test]
fn a_places_cap_holds_where_a_conversation_has_no_limit() {
    let w = world_with(limited(0));
    let (_, e, _) = following(&w);
    w.kernel.place_limit(&e.id, Some(50_000)).unwrap();
    let b = w.kernel.execution(&e.id).unwrap().unwrap().budget;
    assert_eq!((b.limit_micros, b.pinned), (50_000, true));
    w.kernel.place_limit(&e.id, None).unwrap();
    let b = w.kernel.execution(&e.id).unwrap().unwrap().budget;
    assert!(b.unlimited() && b.available() == Micros::MAX);
}
