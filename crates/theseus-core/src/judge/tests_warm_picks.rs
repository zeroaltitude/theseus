//! Jev's tool pick warmed after serving (issue 144): one `tools.v1` call, sent once Jev's key has resolved and never
//! before. On a machine whose keys come from a vault the daemon serves first, and a call without the key gets no
//! answer, so it warms nothing.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;
use theseus_judge::fake::FakeJev;

use super::tool_picks::PACK;
use crate::secrets::{Secret, SecretBoard};
use crate::tests_route::{rig_on, Rig};

const KEY: &str = "jev_api_key";

/// A daemon that serves while its keys resolve: the rig, and the board to publish them on.
fn serving(jev: &FakeJev) -> (Rig, Arc<SecretBoard>) {
    let board = SecretBoard::new([KEY.to_string()], Instant::now());
    let dir = Arc::new(crate::scratch::tempdir());
    let r = rig_on(dir, Some(jev), 0, |_| {}, board.clone());
    (r, board)
}

fn round(board: &SecretBoard, key: Result<Secret, String>) {
    board.publish(BTreeMap::from([(KEY.to_string(), key)]), "test");
}

fn key() -> Secret {
    Secret::new("jev-test-key-0123456789".into())
}

/// The `tools.v1` requests Jev was sent.
fn picks_asked(jev: &FakeJev) -> Vec<Value> {
    let prefix = format!("{PACK}/");
    jev.seen()
        .into_iter()
        .map(|s| s.body)
        .filter(|b| {
            b["questions"]
                .as_object()
                .is_some_and(|q| q.keys().any(|k| k.starts_with(&prefix)))
        })
        .collect()
}

/// The key resolves after serving, its first round failing: the warm-up waits through both, then asks once and is
/// answered.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_warm_up_waits_for_a_key_that_resolves_late() {
    let jev = FakeJev::start().unwrap();
    let (r, board) = serving(&jev);
    let warm = r
        .core
        .runner
        .judge
        .warm_picks(Duration::from_secs(60))
        .expect("the judge is on");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!warm.is_finished(), "it did not wait for the key");
    round(&board, Err("the vault did not answer".into()));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!warm.is_finished(), "a failed round is tried again");
    assert!(picks_asked(&jev).is_empty(), "asked without a key");
    round(&board, Ok(key()));
    assert!(warm.await.unwrap(), "Jev did not answer the warm-up");
    assert_eq!(picks_asked(&jev).len(), 1);
}

/// A key that never resolves: the wait ends at its bound, and nothing is asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_warm_up_gives_up_on_a_key_that_never_resolves() {
    let jev = FakeJev::start().unwrap();
    let (r, _board) = serving(&jev);
    let warm = r
        .core
        .runner
        .judge
        .warm_picks(Duration::from_millis(200))
        .expect("the judge is on");
    assert!(!warm.await.unwrap());
    assert!(picks_asked(&jev).is_empty());
}
