//! A restart in place, told only once its stop has begun (`Core::stop_to_restart`). Everything the
//! runtime's end cuts asks whether a stop has begun (a landing's lock: `landing::lock`), and that end
//! follows the telling at once.

use std::sync::Arc;
use std::time::{Duration, Instant};

use theseus_protocol::{ConfigRestart, LedgerKind};

use super::Parts;
use crate::provider::FakeProvider;
use crate::store::Store;
use crate::{Config, Core};

fn core(dir: &std::path::Path) -> Arc<Core> {
    let mut cfg = Config::example();
    cfg.server.state_dir = dir.to_string_lossy().into_owned();
    cfg.tools.projects_dir = Some(dir.to_string_lossy().into_owned());
    cfg.tools.roots = vec![];
    let store = Store::open(&dir.join("store")).unwrap();
    Core::build(Parts::for_tests(
        cfg,
        Arc::new(FakeProvider::scripted(vec![])),
        store,
    ))
    .unwrap()
}

/// The telling is held here (a reader's borrow of what it sends on): the stop begins and writes its
/// row all the same, so whoever hears of the restart finds the stop begun. Told first, the stop
/// waited behind the telling, and whatever that woke ran ahead of it.
#[tokio::test]
async fn a_restart_is_told_only_once_its_stop_has_begun_and_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let core = core(dir.path());
    let stopping = |core: &Core| {
        core.store
            .ledger_tail::<crate::ledger::LedgerRow>(100)
            .unwrap()
            .iter()
            .any(|(_, r)| r.kind == LedgerKind::ServerStopping.as_str())
    };
    let restart = ConfigRestart {
        reference: "op://Test/note".into(),
        at_unix_ms: 1,
        tables: vec!["kernel".into()],
        copy_sha256: "a".into(),
        vault_sha256: "b".into(),
    };
    assert!(!crate::startup::stop_has_begun());
    std::thread::scope(|s| {
        let held = core.restart.borrow();
        let told = s.spawn(|| core.restart_onto(restart.clone()));
        let t0 = Instant::now();
        while !(crate::startup::stop_has_begun() && stopping(&core)) {
            if t0.elapsed() > Duration::from_secs(20) {
                drop(held);
                panic!("the restart was to be told before its stop had begun");
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(held.is_none(), "not told yet");
        drop(held);
        told.join().unwrap();
    });
    assert_eq!(core.restart_requested(), Some(restart));
}
