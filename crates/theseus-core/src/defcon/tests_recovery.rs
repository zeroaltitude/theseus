//! DEFCON's recovery through whole cores (issue 87, slice 4, review round 1): an open hard signal survives a lost
//! cache and the 30-day window together (the ledger's checkpoint); the display before the start has recovered is
//! never 4; a failed ledger read is not a quiet interval; the owner's acknowledgement with signals left owes a reading
//! through the tick, and its permission to improve the display is bound to the signals it left open.

use std::path::Path;
use std::sync::Arc;

use serde_json::{json, Value};
use theseus_protocol::LedgerKind;

use crate::judge::defcon::DefconVerdict;
use crate::ledger::LedgerRow;
use crate::provider::FakeProvider;
use crate::store::Store;
use crate::{Config, Core};

const H: u64 = 3_600_000;
const DAY: u64 = 24 * H;

fn rig(dir: &Path) -> Arc<Core> {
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

fn now() -> u64 {
    theseus_protocol::now_unix_ms()
}

fn write(core: &Core, kind: LedgerKind, session: Option<&str>, data: Value) {
    core.store
        .append_ledger(&LedgerRow::new(kind, session, None, data))
        .unwrap();
}

fn rows(core: &Core, kind: &str) -> Vec<Value> {
    crate::test_support::rows(core, kind)
}

fn level(core: &Core) -> u8 {
    core.runner.defcon.snapshot().mark.level
}

fn verdict(level: u8) -> DefconVerdict {
    DefconVerdict {
        level,
        concern: Some("steering".into()),
        judgment: "jdg_test".into(),
    }
}

/// The judge's next answer, scripted.
fn script(core: &Core, v: Option<DefconVerdict>) {
    core.runner.defcon.scripted.lock().unwrap().push_back(v);
}

/// An open hard signal holds after the cache is lost and its row has left the 30-day window: the newest DEFCON row
/// carries the checkpoint, read whatever its age. An unreadable cache is the same, and is written again. Once the
/// owner has acknowledged it, the same restart reads normal: the checkpoint after the press holds nothing.
#[tokio::test]
async fn an_open_hard_signal_survives_a_lost_cache_and_the_window() {
    let dir = crate::scratch::tempdir();
    {
        let core = rig(dir.path());
        core.defcon_step(now());
        write(
            &core,
            LedgerKind::SigningRefused,
            None,
            json!({"request": "EXPORT_KEY"}),
        );
        core.defcon_step(now());
        assert_eq!(level(&core), 2);
        let raised = rows(&core, "defcon.raised");
        let kept = raised[0]["hard"].as_array().expect("the checkpoint");
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0]["kind"], "signing_refused");
        assert_eq!(
            kept[0]["row"], "signing.refused",
            "a source-row reference, never its contents"
        );
        assert!(kept[0].get("data").is_none());
    }
    let later = now() + super::WINDOW_MS + 5 * DAY;
    // The cache gone, and the signal's row and every DEFCON row older than the window.
    let core = rig(dir.path());
    core.store.delete_meta(super::CACHE_KEY).unwrap();
    assert!(
        core.defcon_initial(),
        "with rows and no cache, the start has to recover first"
    );
    assert_eq!(level(&core), super::DEGRADED, "never a default 4");
    assert!(core
        .defcon_status()
        .problem
        .unwrap_or_default()
        .contains("cache is missing"));
    core.defcon_start(later);
    assert_eq!(
        level(&core),
        2,
        "the hard signal still holds beyond the window"
    );
    let st = core.defcon_status();
    assert!(st.problem.is_none(), "{st:?}");
    assert_eq!(st.hard, 1);
    assert!(st.open[0].id.starts_with("signing_refused@"));
    let cache: super::Cache = core.store.get_meta(super::CACHE_KEY).unwrap().unwrap();
    assert_eq!(cache.level, 2, "the recovered state is cached again");
    // An unreadable cache: the same.
    core.store.put_meta(super::CACHE_KEY, &"garbage").unwrap();
    assert!(core.defcon_initial());
    assert!(level(&core) <= super::DEGRADED);
    core.defcon_start(later);
    assert_eq!(level(&core), 2);
    assert!(core
        .store
        .get_meta::<super::Cache>(super::CACHE_KEY)
        .is_ok());
    // The owner acknowledges it; a lost cache beyond the window then reads normal.
    core.defcon_acknowledge(None, Some(later), "the CLI", "cli", later)
        .unwrap();
    assert_eq!(level(&core), 4);
    drop(core);
    let core = rig(dir.path());
    core.store.delete_meta(super::CACHE_KEY).unwrap();
    core.defcon_start(later + DAY);
    assert_eq!(level(&core), 4, "nothing acknowledged stays open");
}

/// A store that never held a signal or a DEFCON row is honestly normal before the start; one that did, with its
/// cache lost, is not.
#[tokio::test]
async fn before_the_start_a_fresh_store_is_normal_and_a_lost_cache_is_not() {
    let dir = crate::scratch::tempdir();
    let core = rig(dir.path());
    assert!(!core.defcon_initial());
    assert_eq!(level(&core), 4);
    assert!(core.defcon_status().problem.is_none());
    write(
        &core,
        LedgerKind::ContentLabelled,
        Some("ses_a"),
        json!({"flag": "injection"}),
    );
    assert!(core.defcon_initial());
    assert_eq!(level(&core), super::DEGRADED);
}

/// A ledger read that fails is not a quiet interval: with a soft Watch past its decay deadline and a hard row
/// unread, the display serves Guarded (never 4), nothing decays, health says why, and once the read comes back the
/// hard row is read from the kept cursor and the soft signal is still open.
#[tokio::test]
async fn a_failed_read_is_not_a_quiet_interval() {
    let dir = crate::scratch::tempdir();
    let core = rig(dir.path());
    let t0 = now();
    core.defcon_step(t0);
    write(&core, LedgerKind::AwsRunaway, None, json!({"line": "hour"}));
    core.defcon_step(t0);
    core.defcon_apply(Some(verdict(3)), false, t0);
    assert_eq!(level(&core), 3);
    core.store.fail_ledger_pages();
    write(
        &core,
        LedgerKind::SigningRefused,
        None,
        json!({"request": "GET_PASSPHRASE"}),
    );
    core.defcon_step(t0 + 25 * H);
    assert_eq!(level(&core), super::DEGRADED, "never a quiet 4");
    let d = core.health().defcon.expect("health says DEFCON");
    assert!(
        d.problem
            .as_deref()
            .unwrap_or_default()
            .contains("could not be read"),
        "{d:?}"
    );
    assert!(rows(&core, "defcon.decayed").is_empty(), "nothing decayed");
    // No reading while the level cannot be computed.
    script(&core, Some(verdict(4)));
    core.defcon_tick(t0 + 25 * H).await;
    assert_eq!(rows(&core, "defcon.read").len(), 1, "no reading ran");
    core.runner.defcon.scripted.lock().unwrap().clear();
    core.store.heal_ledger_pages();
    core.defcon_step(t0 + 25 * H + 1_000);
    let st = core.defcon_status();
    assert!(st.problem.is_none(), "{st:?}");
    assert_eq!(
        level(&core),
        2,
        "the hard row was read from the kept cursor"
    );
    assert_eq!((st.hard, st.soft), (1, 1), "the soft signal is still open");
    assert!(rows(&core, "defcon.decayed").is_empty());
}

/// The owner acknowledges the hard signal while a soft one stays open: the tick owes and runs a fresh reading with no
/// new signal, and that reading may improve the display. A reading over a different set (a signal raised after the
/// press) cannot use the permission, and a later reading never inherits it.
#[tokio::test]
async fn an_acknowledgement_with_signals_left_owes_a_bound_reading_through_the_tick() {
    let dir = crate::scratch::tempdir();
    let core = rig(dir.path());
    let t0 = now();
    core.defcon_step(t0);
    write(&core, LedgerKind::SigningRefused, None, json!({}));
    write(
        &core,
        LedgerKind::ContentLabelled,
        Some("ses_a"),
        json!({"flag": "injection"}),
    );
    script(&core, Some(verdict(2)));
    core.defcon_tick(t0).await;
    assert_eq!(level(&core), 2);
    let reads = rows(&core, "defcon.read").len();
    assert_eq!(reads, 1);
    core.defcon_acknowledge(None, Some(now()), "the CLI", "cli", now())
        .unwrap();
    assert_eq!(
        level(&core),
        3,
        "the provisional Watch while a soft one is open"
    );
    script(&core, Some(verdict(4)));
    core.defcon_tick(t0 + 1_000).await;
    let read = rows(&core, "defcon.read");
    assert_eq!(read.len(), 2, "a fresh reading with no new signal");
    assert_eq!(read[1]["after_ack"], true);
    assert_eq!(level(&core), 4, "the reading after the press improves it");
    // A second hard signal, acknowledged; then a new soft signal before the owed reading: the set differs.
    write(
        &core,
        LedgerKind::CompletionQuarantined,
        None,
        json!({"correlation_id": "c9"}),
    );
    // Inside the minute after the last reading: the floor moves the display, and no reading runs yet.
    core.defcon_tick(t0 + 2_000).await;
    assert_eq!(level(&core), 2);
    core.defcon_acknowledge(None, Some(now()), "the CLI", "cli", now())
        .unwrap();
    assert_eq!(level(&core), 3);
    write(
        &core,
        LedgerKind::ContentLabelled,
        Some("ses_b"),
        json!({"flag": "injection"}),
    );
    script(&core, Some(verdict(4)));
    core.defcon_tick(t0 + 3_000).await;
    let read = rows(&core, "defcon.read");
    let last = read.last().unwrap();
    assert_eq!(last["after_ack"], false);
    assert_eq!(last["ack_permit_stale"], true);
    assert_eq!(
        level(&core),
        3,
        "a reading over other signals cannot improve it"
    );
    // The permission is spent: a later reading over a new signal does not inherit it.
    write(
        &core,
        LedgerKind::ContentLabelled,
        Some("ses_c"),
        json!({"flag": "injection"}),
    );
    script(&core, Some(verdict(4)));
    core.defcon_tick(t0 + 3_000 + super::JUDGE_EVERY_MS).await;
    let read = rows(&core, "defcon.read");
    assert_eq!(read.last().unwrap()["after_ack"], false);
    assert_eq!(level(&core), 3);
}

/// A page that leaves out a record the index lists (a refused frame) is not a quiet interval either: alone, or with
/// readable rows after it, the read fails, the cursor does not move past it, the display serves Guarded at best and
/// nothing decays; once the record reads again it is read, and its hard signal floors the display.
#[tokio::test]
async fn a_page_that_leaves_a_record_out_fails_the_read_and_keeps_the_cursor() {
    let dir = crate::scratch::tempdir();
    let core = rig(dir.path());
    let t0 = now();
    core.defcon_step(t0);
    write(&core, LedgerKind::AwsRunaway, None, json!({"line": "hour"}));
    core.defcon_step(t0);
    core.defcon_apply(Some(verdict(3)), false, t0);
    assert_eq!(level(&core), 3);
    let cursor = core.runner.defcon.lock().cursor;
    core.store.omit_ledger_kind(Some("signing.refused"));
    // Alone.
    write(&core, LedgerKind::SigningRefused, None, json!({}));
    core.defcon_step(t0 + 25 * H);
    assert_eq!(level(&core), super::DEGRADED, "never a quiet 4");
    assert!(core
        .defcon_status()
        .problem
        .unwrap_or_default()
        .contains("could not be read"));
    // Between readable rows.
    write(
        &core,
        LedgerKind::ContentLabelled,
        Some("ses_a"),
        json!({"flag": "injection"}),
    );
    core.defcon_step(t0 + 26 * H);
    assert_eq!(level(&core), super::DEGRADED);
    assert_eq!(
        core.runner.defcon.lock().cursor,
        cursor,
        "the cursor never moves past the record left out"
    );
    assert!(rows(&core, "defcon.decayed").is_empty(), "nothing decayed");
    core.store.omit_ledger_kind(None);
    core.defcon_step(t0 + 26 * H + 1_000);
    let st = core.defcon_status();
    assert!(st.problem.is_none(), "{st:?}");
    assert_eq!(level(&core), 2, "the hard row is read once it reads");
    assert_eq!((st.hard, st.soft), (1, 2));
}
