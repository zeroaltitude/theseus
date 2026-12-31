//! The observations and the proposals spend one card day account: neither
//! passes the stop beside the other, neither writes over the other's charge,
//! and a call that failed is booked. Every name is invented.

use std::sync::Arc;

use serde_json::json;
use theseus_judge::price::micros_to_usd;
use theseus_store::{kinds, NewRecord};

use super::extract::{self, OwnerLine};
use super::Seen;
use crate::card::state::{State, STATE_KEY};
use crate::card::tests_job::{archive, propose, rig_with, two, Rig};
use crate::provider::{FakeProvider, ProviderError, RequestGate, Scripted};

fn lines() -> Vec<OwnerLine> {
    vec![OwnerLine {
        node: "n1".into(),
        text: "Fix the build. I'm on the M1 now, by the way.".into(),
    }]
}

fn seen_one() -> Scripted {
    Scripted::tools(
        "",
        &[(
            "tu_1",
            extract::TOOL,
            json!({"observations": [{"kind": "fact", "text": "Is on the M1", "evidence": ["L1"],
                "restates": "", "contradicts": "", "lasting": true}]}),
        )],
    )
}

/// A rig whose first request waits at the gate.
fn gated(script: Vec<Scripted>) -> (Rig, Arc<RequestGate>) {
    let gate = RequestGate::at(0);
    let mut fake = FakeProvider::scripted(script);
    fake.gate = Some(gate.clone());
    (rig_with(fake, |_| {}), gate)
}

async fn observe(r: &Rig) -> Seen {
    let now = theseus_protocol::now_unix_ms();
    let mark = NewRecord::json(kinds::META, Some("card.observe.s1"), &json!(null)).unwrap();
    r.core
        .observe_call("s1", "live", &lines(), mark, now)
        .await
        .unwrap()
}

/// An observation's worst case.
async fn worst(r: &Rig) -> f64 {
    let (target, ..) = r.core.observe_model(1).await.unwrap();
    let how = r.core.runner.catalog.forcing(&target.model);
    let q = extract::request(&target.model, how, &lines(), &[], &|t| t.to_string());
    micros_to_usd(r.core.audit_reserve(&q).unwrap())
}

/// The day has spent all but `left` of its stop.
fn leave(r: &Rig, left: f64) {
    let st = State {
        day: crate::judge::spend::local_day(theseus_protocol::now_unix_ms()),
        day_usd: r.core.runner.day_stop_usd(r.core.cfg.card.day_usd) - left,
        ..State::default()
    };
    r.core.store.put_meta(STATE_KEY, &st).unwrap();
}

fn costs(r: &Rig) -> f64 {
    ["card.observed", "card.proposed"]
        .iter()
        .flat_map(|k| crate::test_support::ledger_rows_2k(&r.core, k))
        .filter_map(|x| x.data["cost_usd"].as_f64())
        .sum()
}

/// While a proposals' call is out, what it may cost is not an observation's to
/// spend; and two observations of two conversations share the day the same way.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_call_that_is_out_holds_its_money_from_every_other() {
    let _clock = crate::test_support::pin_mid_period();
    // The proposals' call first, then an observation.
    let (r, gate) = gated(vec![two(), seen_one()]);
    archive(&r).await;
    let dry = theseus_protocol::CardProposeParams {
        dry_run: true,
        ..Default::default()
    };
    let cli = crate::card::tests_job::cli();
    let need = r.core.card_propose(&dry, cli).await.unwrap().at_most_usd;
    leave(&r, need + worst(&r).await / 2.0);
    let (run, seen) = tokio::join!(propose(&r), async {
        gate.reached().await;
        let seen = observe(&r).await;
        gate.open();
        seen
    });
    assert_eq!(run.calls, 1, "{run:?}");
    assert!(
        matches!(&seen, Seen::Stopped(why) if why.starts_with("budget")),
        "{seen:?}"
    );

    // Two observations.
    let (r, gate) = gated(vec![seen_one(), seen_one()]);
    leave(&r, worst(&r).await * 1.5);
    let (first, second) = tokio::join!(observe(&r), async {
        gate.reached().await;
        let seen = observe(&r).await;
        gate.open();
        seen
    });
    assert!(matches!(first, Seen::Done(_)), "{first:?}");
    assert!(matches!(second, Seen::Stopped(_)), "{second:?}");
}

/// An observation booked while a proposals' call is out stays booked after it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_does_not_write_over_an_observations_charge() {
    let _clock = crate::test_support::pin_mid_period();
    let (r, gate) = gated(vec![two(), seen_one()]);
    archive(&r).await;
    let (run, seen) = tokio::join!(propose(&r), async {
        gate.reached().await;
        let seen = observe(&r).await;
        gate.open();
        seen
    });
    assert_eq!(run.calls, 1, "{run:?}");
    assert!(matches!(seen, Seen::Done(_)), "{seen:?}");
    let (booked, paid) = (State::read(&r.core.store).unwrap().day_usd, costs(&r));
    assert!(paid > 0.0);
    assert!((booked - paid).abs() < 1e-9, "${booked} booked of ${paid}");
}

/// A call the provider failed may have been billed: its worst case is booked.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_observation_is_booked_at_its_worst_case() {
    let _clock = crate::test_support::pin_mid_period();
    let lost = ProviderError::Network {
        message: "the line dropped".into(),
    };
    let r = rig_with(FakeProvider::scripted(vec![Scripted::Fail(lost)]), |_| {});
    let seen = observe(&r).await;
    assert!(matches!(seen, Seen::Failed(_)), "{seen:?}");
    let booked = State::read(&r.core.store).unwrap().day_usd;
    assert!((booked - worst(&r).await).abs() < 1e-9, "${booked}");
}

/// Past the line and under the stop a call is made, whatever the multiple is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn between_the_line_and_the_stop_a_call_is_made() {
    let _clock = crate::test_support::pin_mid_period();
    for (times, left) in [(10, 5.0), (5, 0.5)] {
        let r = rig_with(FakeProvider::scripted(vec![seen_one()]), |c| {
            c.kernel.spend_limit_hard_multiple = times
        });
        leave(&r, r.core.cfg.card.day_usd * left);
        let seen = observe(&r).await;
        assert!(matches!(seen, Seen::Done(_)), "{times}: {seen:?}");
    }
}

/// A call that is out over midnight is the day's it began: the new day neither
/// loses sight of money it will be charged nor is charged it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_call_over_midnight_is_the_day_it_began() {
    let _clock = crate::test_support::pin_mid_period();
    let (r, gate) = gated(vec![seen_one(), seen_one()]);
    let (first, second) = tokio::join!(observe(&r), async {
        gate.reached().await;
        let tomorrow = theseus_protocol::now_unix_ms() + 24 * 3_600_000;
        theseus_protocol::time::move_clock_to(tomorrow);
        let seen = observe(&r).await;
        gate.open();
        seen
    });
    assert!(matches!(first, Seen::Done(_)), "{first:?}");
    assert!(matches!(second, Seen::Done(_)), "{second:?}");
    let (st, paid) = (State::read(&r.core.store).unwrap(), costs(&r));
    assert!(st.holds.is_empty(), "{st:?}");
    assert!((st.total_usd - paid).abs() < 1e-9, "{st:?} of ${paid}");
    // Two equal calls, one a day.
    assert!((st.day_usd - paid / 2.0).abs() < 1e-9, "{st:?} of ${paid}");
}

/// What an observation cost is in the day's total once a restart reads it back, a failed one's too, which has no row.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restart_counts_an_observation_that_failed() {
    let _clock = crate::test_support::pin_mid_period();
    let lost = ProviderError::Network {
        message: "the line dropped".into(),
    };
    let script = vec![seen_one(), Scripted::Fail(lost)];
    let r = rig_with(FakeProvider::scripted(script), |_| {});
    let mut last = 0;
    for fails in [false, true] {
        assert_eq!(matches!(observe(&r).await, Seen::Failed(_)), fails);
        let (live, restarted) = crate::tests_day_ceiling::live_and_restarted(&r.core);
        assert!(live > last);
        assert_eq!(restarted, live, "fails: {fails}");
        last = live;
    }
}
