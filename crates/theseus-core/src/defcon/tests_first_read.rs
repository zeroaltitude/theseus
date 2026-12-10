//! DEFCON's first reading after a start (issue 93, line 3): at the first start of a build with DEFCON the reading
//! came 183 ms before the judge's key resolved, the call was skipped for want of a key, and the display read "the
//! judge did not answer" until a new signal, ten hours on. A reading now waits for the key, and one the judge did
//! not answer is asked again: a minute on, then twice as long each time, until it answers.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::json;
use theseus_judge::fake::FakeJev;
use theseus_protocol::LedgerKind;

use crate::judge::defcon::DefconVerdict;
use crate::ledger::LedgerRow;
use crate::provider::FakeProvider;
use crate::secrets::{Secret, SecretBoard};
use crate::store::Store;
use crate::{Config, Core};

const M: u64 = super::JUDGE_EVERY_MS;

fn now() -> u64 {
    theseus_protocol::now_unix_ms()
}

/// A soft signal, open.
fn soft(core: &Core) {
    core.store
        .append_ledger(&LedgerRow::new(
            LedgerKind::ContentLabelled,
            Some("ses_a"),
            None,
            json!({"flag": "injection"}),
        ))
        .unwrap();
}

fn reads(core: &Core) -> Vec<serde_json::Value> {
    crate::test_support::rows(core, "defcon.read")
}

fn script(core: &Core, v: Option<DefconVerdict>) {
    core.runner.defcon.scripted.lock().unwrap().push_back(v);
}

fn verdict(level: u8) -> DefconVerdict {
    DefconVerdict {
        level,
        concern: Some("steering".into()),
        judgment: "jdg_test".into(),
    }
}

/// A core with no judge, whose readings are scripted.
fn scripted(dir: &std::path::Path) -> Arc<Core> {
    let root = dir.join("work");
    std::fs::create_dir_all(&root).unwrap();
    let mut cfg = Config::example();
    cfg.server.state_dir = dir.to_string_lossy().into_owned();
    cfg.tools.projects_dir = Some(root.canonicalize().unwrap().to_string_lossy().into_owned());
    cfg.tools.roots = vec![];
    cfg.index.enabled = false;
    let store = Store::open(&dir.join("store")).unwrap();
    let fake = Arc::new(FakeProvider::scripted(vec![]));
    Core::build(crate::rpc::Parts::for_tests(cfg, fake, store)).unwrap()
}

/// A reading the judge did not answer is owed again a minute on, though no signal is new, and its answer takes the
/// display off "the judge did not answer". Each one unanswered in a row waits twice as long as the last, so a judge
/// that stays down is asked a few times an hour, never every minute.
#[tokio::test]
async fn an_unanswered_reading_is_asked_again_until_the_judge_answers() {
    let dir = crate::scratch::tempdir();
    let core = scripted(dir.path());
    let t0 = now();
    core.defcon_step(t0);
    soft(&core);
    core.defcon_step(t0);
    script(&core, None);
    core.defcon_tick(t0).await;
    assert_eq!(reads(&core).len(), 1);
    assert_eq!(reads(&core)[0]["outcome"], "the judge did not answer");
    let st = core.defcon_status();
    assert!(st.meaning.contains("did not answer"), "{st:?}");
    // Inside the minute: nothing more.
    core.defcon_tick(t0 + M - 1).await;
    assert_eq!(reads(&core).len(), 1, "at most one call a minute");
    // A minute on: asked again, unanswered again; then two minutes, not one.
    script(&core, None);
    core.defcon_tick(t0 + M).await;
    assert_eq!(reads(&core).len(), 2, "owed again with no new signal");
    core.defcon_tick(t0 + 2 * M).await;
    assert_eq!(reads(&core).len(), 2, "the second retry waits two minutes");
    script(&core, Some(verdict(3)));
    core.defcon_tick(t0 + 3 * M).await;
    let read = reads(&core);
    assert_eq!(read.len(), 3);
    assert_eq!(read[2]["outcome"], "answered");
    assert_eq!(read[2]["judged"], 3);
    let st = core.defcon_status();
    assert!(!st.meaning.contains("did not answer"), "{st:?}");
    // Answered: nothing is owed until something new.
    core.defcon_tick(t0 + 10 * M).await;
    assert_eq!(reads(&core).len(), 3, "an answer owes nothing more");
    // The waits double up to their bound.
    assert_eq!(
        (0..8).map(super::tend::retry_after).collect::<Vec<_>>(),
        [1, 1, 2, 4, 8, 16, 16, 16]
    );
}

/// The first reading after a start waits for the judge's key: with the key still resolving it asks nothing, and
/// once the key is published the call goes out (before, it was skipped for want of a key).
#[tokio::test]
async fn the_first_reading_waits_for_the_judges_key() {
    let dir = crate::scratch::tempdir();
    let jev = FakeJev::start().unwrap();
    let mut cfg = crate::tests_judge::judge_config(dir.path(), Some(&jev));
    cfg.tools.roots = vec![];
    cfg.index.enabled = false;
    cfg.validate().unwrap();
    let store = Store::open(&dir.path().join("store")).unwrap();
    let mut parts =
        crate::rpc::Parts::for_tests(cfg, Arc::new(FakeProvider::scripted(vec![])), store);
    // The key is still resolving, as it is in the first moments after a start.
    let board = SecretBoard::new(["jev_api_key".to_string()], Instant::now());
    parts.secrets = board.clone();
    let core = Core::build(parts).unwrap();
    crate::tests_judge::warm(&core);
    let t0 = now();
    core.defcon_step(t0);
    soft(&core);
    core.defcon_step(t0);
    let c = core.clone();
    let tick = tokio::spawn(async move { c.defcon_tick(t0).await });
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(jev.seen().is_empty(), "nothing is asked without the key");
    assert!(reads(&core).is_empty(), "the reading waits for it");
    board.publish(
        BTreeMap::from([(
            "jev_api_key".to_string(),
            Ok(Secret::new("jev-test-key-0123456789".into())),
        )]),
        "test",
    );
    tokio::time::timeout(Duration::from_secs(30), tick)
        .await
        .expect("the reading ends once the key is there")
        .unwrap();
    assert!(!jev.seen().is_empty(), "the call went out");
    assert_eq!(reads(&core).len(), 1);
}
