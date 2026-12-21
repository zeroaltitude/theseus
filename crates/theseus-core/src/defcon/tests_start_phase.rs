//! DEFCON's start as a phase of the daemon's start (`startup.rs`): begun at its first attempt, open while its read
//! fails, and ended once a start has run, after the frame it writes, with what it found. A client that counts frames
//! from outside waits for it (`theseusd`'s `cancel_frames`): the start writes its cache two seconds after serving, in
//! a frame of its own, and that frame was counted once as a cancel's.

use std::path::Path;
use std::sync::Arc;

use theseus_protocol::StartupPhase;

use crate::provider::FakeProvider;
use crate::store::Store;
use crate::{Config, Core};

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

/// The startup log's phases named `defcon`.
fn phases(core: &Core) -> Vec<StartupPhase> {
    let all = core.startup_log.snapshot();
    all.into_iter().filter(|p| p.name == "defcon").collect()
}

/// On a store with no cache the start writes one, and its phase ends after that frame: once the phase has ended,
/// the cache is in the store, health lists the phase, and its detail says what the start found.
#[tokio::test]
async fn the_start_is_a_phase_of_the_daemons_start_that_ends_after_the_cache_it_writes() {
    let dir = crate::scratch::tempdir();
    let core = rig(dir.path());
    assert!(phases(&core).is_empty(), "no phase before the start runs");
    core.defcon_start(now());
    let p = phases(&core);
    assert_eq!(p.len(), 1, "the start is one phase: {p:?}");
    assert!(p[0].background, "after serving: {p:?}");
    assert!(p[0].end_us.is_some(), "ended once the start has run: {p:?}");
    assert_eq!(p[0].detail["cache"], "missing", "{p:?}");
    assert_eq!(p[0].detail["level"], 4, "{p:?}");
    assert_eq!(p[0].detail["open"], 0, "{p:?}");
    let cache: Option<super::Cache> = core.store.get_meta(super::CACHE_KEY).unwrap();
    assert_eq!(
        cache.map(|c| c.level),
        Some(4),
        "the cache the start wrote is in the store when its phase has ended"
    );
    let h = core.health();
    assert!(
        h.startup
            .iter()
            .any(|p| p.name == "defcon" && p.background && p.end_us.is_some()),
        "health lists it: {:?}",
        h.startup
    );
}

/// A start whose read fails has not run: its phase stays open (the display serves 2, and health says why), a second
/// attempt adds no phase, and the start that runs ends the same one.
#[tokio::test]
async fn a_start_whose_read_fails_leaves_its_phase_open_until_a_start_runs() {
    let dir = crate::scratch::tempdir();
    let core = rig(dir.path());
    core.store.fail_ledger_pages();
    core.defcon_start(now());
    let p = phases(&core);
    assert_eq!(p.len(), 1, "the first attempt begins the phase: {p:?}");
    assert!(p[0].end_us.is_none(), "open while the read fails: {p:?}");
    core.defcon_start(now());
    assert_eq!(phases(&core).len(), 1, "an attempt again adds no phase");
    assert!(
        core.store
            .get_meta::<super::Cache>(super::CACHE_KEY)
            .unwrap()
            .is_none(),
        "a failed start writes nothing"
    );
    core.store.heal_ledger_pages();
    core.defcon_start(now());
    let p = phases(&core);
    assert_eq!(p.len(), 1, "{p:?}");
    assert!(p[0].end_us.is_some(), "ended by the start that ran: {p:?}");
    assert_eq!(p[0].detail["cache"], "missing", "{p:?}");
}

/// A start over a cache it reads has nothing to write, and still ends its phase, saying it read the cache.
#[tokio::test]
async fn a_start_over_its_cache_ends_its_phase_too() {
    let dir = crate::scratch::tempdir();
    {
        let core = rig(dir.path());
        core.defcon_start(now());
    }
    let core = rig(dir.path());
    core.defcon_start(now());
    let p = phases(&core);
    assert_eq!(p.len(), 1, "{p:?}");
    assert!(p[0].end_us.is_some(), "{p:?}");
    assert_eq!(p[0].detail["cache"], "read", "{p:?}");
}
