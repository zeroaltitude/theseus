//! `self.propose_change`'s deadline (issue 108). A self build waits for its gate for minutes, and the call's action
//! had the in-process default of 120 s, so the heartbeat marked a build that was still working
//! `overdue_no_evidence`. Through the whole core: the call waits on a stand-in gate that holds until the test lets it
//! go; meanwhile the heartbeat runs with the clock moved ten minutes on (not unknown) and then past the call's new
//! deadline (unknown: a call that never returns is still found).

use std::time::{Duration, Instant};

use theseus_kernel::ActionState;
use theseus_protocol::rsi::SelfMode;

use super::*;
use crate::rsi::pr::DEADLINE;
use crate::rsi::tests_tree::fixture_with;

/// A green stand-in gate that says it started, then holds until `go` exists.
fn held_gate(started: &Path, go: &Path) -> String {
    format!(
        "#!/bin/bash\ntouch '{}'\necho 'gate: phase suite'\nwhile [ ! -e '{}' ]; do sleep 0.05; done\necho 'gate: ok'\n",
        started.display(),
        go.display()
    )
}

/// The newest `self.propose_change` action that is still dispatched, by its `action.dispatched` row.
fn open_build(core: &Core) -> Option<theseus_kernel::Action> {
    let rows = core
        .store
        .ledger_tail::<crate::ledger::LedgerRow>(100_000)
        .ok()?;
    rows.into_iter()
        .rev()
        .filter(|(_, r)| r.kind == "action.dispatched" && r.data["tool"] == PROPOSE)
        .filter_map(|(_, r)| {
            core.kernel
                .action(r.data["correlation_id"].as_str()?)
                .ok()?
        })
        .find(|a| a.state == ActionState::Dispatched)
}

/// KEY: a build still in its gate ten minutes after it was dispatched is not marked unknown; past its deadline it is.
#[tokio::test]
async fn a_build_in_its_gate_is_not_unknown_at_ten_minutes_and_is_past_its_deadline() {
    let marks = tempfile::tempdir().unwrap();
    let (started, go) = (marks.path().join("started"), marks.path().join("go"));
    let r = rig_on(
        fixture_with(&held_gate(&started, &go)),
        SelfMode::Act,
        None,
        |_| {},
    );
    let sid = r.session("self");
    r.open_and_edit(&sid, "sails.txt").await;
    let core = r.core.clone();
    let probe = std::thread::spawn(move || {
        let t0 = Instant::now();
        let seen = loop {
            if let (true, Some(a)) = (started.exists(), open_build(&core)) {
                break Some(a);
            }
            if t0.elapsed() > Duration::from_secs(60) {
                break None;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let states = seen.map(|a| {
            let state = || {
                core.kernel
                    .action(&a.correlation_id)
                    .unwrap()
                    .unwrap()
                    .state
            };
            theseus_protocol::time::move_clock_to(a.planned_at_ms + 10 * 60_000);
            core.heartbeat("test");
            let at_ten_minutes = state();
            theseus_protocol::time::move_clock_to(a.deadline_at_ms + 60_000);
            core.heartbeat("test");
            let past_deadline = state();
            theseus_protocol::time::reset_clock();
            (a, at_ten_minutes, past_deadline)
        });
        std::fs::write(&go, "").unwrap();
        states
    });
    let said = r.turn(&sid, WIRE, propose()).await;
    let (a, at_ten_minutes, past_deadline) = probe
        .join()
        .unwrap()
        .expect("the build never reached its gate");
    assert_eq!(
        a.deadline_at_ms - a.planned_at_ms,
        DEADLINE.as_millis() as u64,
        "the action is stamped with the tool's own deadline, not the in-process 120 s"
    );
    assert_eq!(
        at_ten_minutes,
        ActionState::Dispatched,
        "a build still in its gate at ten minutes is not overdue"
    );
    assert_eq!(
        past_deadline,
        ActionState::OutcomeUnknown,
        "past its deadline with no evidence, the call is still marked unknown"
    );
    assert!(said.contains("gate"), "the call ran to its end: {said}");
}

/// The deadline is the gate's silence limit, the margin and the longest wait for a turn to compile (issue 171), and well past
/// the in-process default.
#[test]
fn the_deadline_is_the_gates_silence_the_margin_and_a_wait() {
    assert_eq!(
        DEADLINE,
        crate::rsi::tree::GATE_SILENCE
            + crate::rsi::pr::DEADLINE_MARGIN
            + crate::rsi::turns::LONGEST
    );
    assert_eq!(
        theseus_tools::Tool::deadline(&crate::rsi::pr::ProposeChange),
        Some(DEADLINE)
    );
}

/// Review round 1: a self build cut by the daemon's death is an earlier process's in-process call. The first heartbeat
/// after the restart marks it unknown (`in_process_before_restart`), long before its deadline.
#[tokio::test]
async fn a_build_cut_by_a_restart_is_unknown_at_the_first_heartbeat_not_at_its_deadline() {
    let r = rig(SelfMode::Act, None);
    let sid = r.session("self");
    let exec = r
        .core
        .store
        .get_session::<SessionRecord>(&sid)
        .unwrap()
        .unwrap()
        .execution_id
        .unwrap();
    let k = &r.core.kernel;
    k.wake_input(&exec).unwrap();
    let turn = k.admit(&exec).unwrap();
    let p = theseus_kernel::Proposal {
        tool: PROPOSE.into(),
        args: propose(),
        resource: None,
        policy_context: json!({}),
    };
    let deadline = DEADLINE.as_millis() as u64;
    let a = k
        .plan_action(
            &turn,
            &p,
            theseus_kernel::RetryClass::NonRepeatable,
            Some(deadline),
            0,
        )
        .unwrap();
    k.authorize(&a.correlation_id, &p, None).unwrap();
    let a = k.dispatch(&a.correlation_id, None).unwrap();
    std::mem::forget(turn); // the daemon dies holding the turn, its build in flight
    let Rig { core, f, _work, .. } = r;
    drop(core);
    let core = rig_on(f, SelfMode::Act, None, |_| {}).core;
    core.heartbeat("test");
    let now = theseus_protocol::now_unix_ms();
    assert!(now < a.deadline_at_ms, "well before its deadline");
    let marked = core.kernel.action(&a.correlation_id).unwrap().unwrap();
    assert_eq!(marked.state, ActionState::OutcomeUnknown);
    let rows = crate::test_support::rows(&core, "action.outcome_unknown");
    assert!(
        rows.iter()
            .any(|r| r["correlation_id"] == a.correlation_id.as_str()
                && r["producer"] == format!("reconciler:{}", theseus_kernel::EARLIER_PROCESS)),
        "{rows:?}"
    );
}
