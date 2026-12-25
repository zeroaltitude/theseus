//! The judge's frames that a turn's end used to bring at once, kept off the
//! turns beside them (theseus-xkbs): a judgment no turn waits on
//! writes the shadow budget's block between turns, before its call. A
//! running turn sees neither frame land; each lands after it, the block
//! before Jev sees the call.

use std::time::{Duration, Instant};

use theseus_judge::fake::{FakeJev, Scripted as Jev};

use crate::judge::spend;
use crate::store::Store;
use crate::tests_judge::{rig_with, texts, turn, until_judged};

fn frames(store: &Store) -> u64 {
    store.stats().unwrap().frames_appended
}

fn budget(store: &Store) -> Option<spend::Stored> {
    store.get_meta(spend::META_KEY).unwrap()
}

/// Wait (on the runtime's timer) until `f` holds.
async fn until(what: &str, mut f: impl FnMut() -> bool) {
    let t0 = Instant::now();
    while !f() {
        assert!(t0.elapsed() < Duration::from_secs(20), "{what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// A turn that loop.v3 judges ends, and another begins at once: the day's
/// first block, which the judgment needs, is not written while the second
/// runs, and Jev is not called; once it ends, the block lands, then the
/// call, then the row.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_loop_judgments_first_block_waits_for_the_running_turn() {
    let jev = FakeJev::start().unwrap();
    jev.script(
        "work_state",
        Jev::Choice {
            option: "complete".into(),
            confidence: 0.95,
        },
    );
    let r = rig_with(texts(1), Some(&jev), |_| {});
    let store = &r.core.store;
    let res = turn(&r.core, None, "Say done.").await;
    assert_eq!(res.stop_reason, "no_tool_calls");
    let running = r.core.runner.pass.turns().begin().await;
    let at = frames(store);
    tokio::time::sleep(crate::judge::FLUSH_EVERY + Duration::from_secs(1)).await;
    assert_eq!(frames(store), at, "no frame while the turn runs");
    assert!(jev.seen().is_empty(), "the call waits for its block");
    assert!(budget(store).is_none());
    drop(running);
    until("Jev is called", || !jev.seen().is_empty()).await;
    assert!(
        budget(store).is_some(),
        "the block is written before the call"
    );
    let rows = until_judged(store, 1).await;
    assert_eq!(rows[0].1.turn_id.as_deref(), Some(res.turn_id.as_str()));
}
