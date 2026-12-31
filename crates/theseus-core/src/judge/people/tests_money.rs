//! The people sweep and the nightly sync spend one day's money (`money.rs`):
//! together they stay under the stop, a run that ends badly keeps what it
//! spent, and the owner hears of the line as it is passed. Every name is
//! invented.

use serde_json::json;
use theseus_kernel::{micros_to_usd, Micros};

use super::sweep::{SweepMark, LAST_RUN};
use super::tests::{answer, rows};
use super::tests_sweep::shut_gate;
use crate::import::session_id_of;
use crate::import::tests_append::{sync, TAG};
use crate::provider::Scripted;
use crate::tests_exchange_end::Rig;

/// One session's worst case, with room for its words.
async fn worst(r: &Rig) -> Micros {
    let (target, _) = r.core.people_extractor(3).await.unwrap();
    let price = r.core.runner.catalog.get(&target.model).unwrap();
    price.reserve_micros(super::extract::MAX_TOKENS, 3_000) + super::backfill::jev_projected()
}

/// The day has spent all but `left` of its stop.
fn leave(r: &Rig, left: f64) {
    let line = r.core.runner.cfg.people.sweep_usd_per_day;
    let mark = SweepMark {
        at_ms: 1,
        day: crate::judge::spend::local_day(theseus_protocol::now_unix_ms()),
        spent_usd: r.core.runner.day_stop_usd(line) - left,
    };
    r.core.store.put_meta(LAST_RUN, &mark).unwrap();
}

/// An answer billed at all the output a call may have, so near its worst case
/// and never past it.
fn wren() -> Scripted {
    Scripted::Billed {
        usage: theseus_protocol::Usage {
            input_tokens: 500,
            output_tokens: super::extract::MAX_TOKENS.into(),
            ..Default::default()
        },
        then: Box::new(answer(json!([
            {"name": "Wren Halloway", "handles": [], "role_line": "Keeps the tide tables.", "evidence": ["L1"]}
        ]))),
    }
}

/// An imported session with new words, for the sync's step.
fn imported(r: &Rig) -> String {
    let e = sync(21, TAG, &[0, 2, 4]);
    super::tests_sync::import(r, std::slice::from_ref(&e));
    session_id_of(e["episode_id"].as_str().unwrap())
}

/// The sweep and the sync at once (the sweep waits on Jev when the sync looks at
/// the day), with room for one session's worst case:
/// one session is read, whichever job came first, and the day never passes
/// its stop.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_sweep_and_the_sync_together_stay_under_one_stop() {
    let _clock = crate::test_support::pin_mid_period();
    let (_jev, r, _private, _shared) = shut_gate(2.0).await;
    let sid = imported(&r);
    let room = micros_to_usd(worst(&r).await) * 1.2;
    leave(&r, room);
    for _ in 0..4 {
        r.fake.when_tool(super::extract::TOOL, wren());
    }
    let (swept, synced) = tokio::join!(
        r.core.people_sweep("nightly"),
        r.core.people_sync(vec![sid])
    );
    let (swept, synced) = (swept.unwrap(), synced.unwrap());
    let spent = micros_to_usd(swept.spent + synced.spent);
    assert!(spent > 0.0, "one of them ran");
    assert!(spent <= room, "${spent} of ${room}: {swept:?} {synced:?}");
    assert_eq!(rows(&r.core.store, "people.extracted").len(), 1);
}

/// A sweep whose last write fails (a crash at its end does the same) has
/// spent what it spent: the next run counts it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_that_ends_badly_keeps_what_it_spent() {
    let _clock = crate::test_support::pin_mid_period();
    let (_jev, r, _private, _shared) = shut_gate(20.0).await;
    for _ in 0..2 {
        r.fake.when_tool(super::extract::TOOL, wren());
    }
    r.core
        .store
        .fail_plain_frame(|f| f.iter().any(|x| x.key.as_deref() == Some(LAST_RUN)));
    r.core.people_sweep("nightly").await.unwrap_err();
    let paid: f64 = rows(&r.core.store, "people.extracted")
        .iter()
        .map(|x| x.data["cost_usd"].as_f64().unwrap())
        .sum();
    assert!(paid > 0.0);
    r.core.people_sweep("nightly").await.unwrap();
    let row = crate::tests_judge::kinds(&r.core.store, "people.swept");
    let before = row[0].data["spent_before_usd"].as_f64().unwrap();
    assert!(before >= paid, "${before} counted of ${paid} paid");
}

/// A hold the store still has is a session whose process ended while it was
/// read: it may have been paid, so the day counts it. And the first use after
/// an upgrade counts what each job had written for itself.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hold_left_behind_and_an_older_builds_records_count() {
    use super::money::{MoneyDay, DAY};
    let _clock = crate::test_support::pin_mid_period();
    let (_jev, r, _private, _shared) = shut_gate(2.0).await;
    let today = crate::judge::spend::local_day(theseus_protocol::now_unix_ms());
    let old = json!({"day": today, "spent_usd": 0.5});
    r.core.store.put_meta("people.sync.day", &old).unwrap();
    let mark = SweepMark {
        at_ms: 1,
        day: today.clone(),
        spent_usd: 0.25,
    };
    r.core.store.put_meta(LAST_RUN, &mark).unwrap();
    assert_eq!(r.core.people_money().await.unwrap().spent(), 750_000);
    let cut = MoneyDay {
        day: today,
        spent: 1_000_000,
        held: 300_000,
    };
    r.core.store.put_meta(DAY, &cut).unwrap();
    assert_eq!(r.core.people_money().await.unwrap().spent(), 1_300_000);
}

/// A reading that was paid for and whose row was not written is still the day's once a restart reads it back.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_paid_reading_whose_row_is_lost_is_the_days_after_a_restart() {
    let _clock = crate::test_support::pin_mid_period();
    for lost in [false, true] {
        let (_jev, r, _private, _shared) = shut_gate(20.0).await;
        for _ in 0..2 {
            r.fake.when_tool(super::extract::TOOL, answer(json!([])));
        }
        if lost {
            r.core.store.fail_plain_frame(|f| {
                f.iter().any(|x| {
                    serde_json::from_slice::<serde_json::Value>(&x.payload)
                        .is_ok_and(|v| v["kind"] == "people.extracted")
                })
            });
        }
        let _ = r.core.people_sweep("nightly").await;
        let both = || crate::tests_day_ceiling::live_and_restarted(&r.core);
        // What Jev was asked meanwhile is written by its own queue, a moment later.
        for _ in 0..100 {
            if both().0 == both().1 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        let (live, restarted) = both();
        assert!(live > 0);
        assert_eq!(restarted, live, "row lost: {lost}");
    }
}
