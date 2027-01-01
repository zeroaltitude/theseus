//! Health's pack lines are all of one moment. Built one pack at a time, each
//! with its own look at the ladder, they could mix the ladder before a change
//! with the ladder after it: some of the adoptions written together shown, and
//! the others not.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use theseus_protocol::packs::PackModeRow;

use super::ladder::Rung;
use crate::provider::FakeProvider;
use crate::rpc::{Core, Parts};
use crate::store::Store;
use crate::tests_judge::{board, judge_config};

/// Two packs wired live, with others between them in health's list.
const PACKS: [&str; 2] = ["loop.v3", "help.v1"];

const NOW: u64 = 1_790_000_000_000;

/// When both packs' rollbacks lapse, together.
const LAPSE: u64 = NOW + 10_000;

/// Two packs are rolled back until one same instant, on a clock that moves on
/// by a millisecond each time it is read. Wherever that instant falls among
/// the readings one list makes, the list shows both rolled back or both live.
/// The change is time's, not a second thread's, so the order is the same on
/// every run: a list that looks at the ladder afresh for each pack is torn at
/// some start below, however busy the machine is.
#[tokio::test]
async fn healths_pack_lines_are_all_of_one_moment() {
    let dir = tempfile::tempdir().unwrap();
    // The judge on with its service nowhere: nothing here is judged.
    let mut cfg = judge_config(dir.path(), None);
    cfg.judge.enabled = true;
    cfg.judge.api_base = "http://127.0.0.1:9".into();
    cfg.validate().unwrap();
    let store = Store::open(&dir.path().join("store")).unwrap();
    let mut p = Parts::for_tests(cfg, Arc::new(FakeProvider::scripted(vec![])), store);
    p.secrets = board();
    let core = Core::build(p).unwrap();
    let judge = &core.runner.judge;

    let clock = Arc::new(AtomicU64::new(NOW));
    let ticking = clock.clone();
    judge
        .ladder()
        .set_clock(Arc::new(move || ticking.fetch_add(1, Ordering::SeqCst)));
    judge.read_ladder();
    for pack in PACKS {
        judge
            .ladder()
            .write(PackModeRow {
                pack: pack.into(),
                mode: Rung::RolledBack.as_str().into(),
                from: Rung::Live.as_str().into(),
                who: "rule".into(),
                by: "rule".into(),
                via: "rule".into(),
                why: "an example".into(),
                until_ms: Some(LAPSE),
                ..PackModeRow::default()
            })
            .unwrap();
    }

    // Whether each of the two is shown rolled back, in a list begun at `start`.
    let rolled_back = |start: u64| {
        clock.store(start, Ordering::SeqCst);
        let lines = judge.pack_lines();
        PACKS.map(|pack| {
            let line = lines
                .iter()
                .find(|l| l.starts_with(&format!("{pack}: ")))
                .unwrap_or_else(|| panic!("no line for {pack}: {lines:?}"));
            line.contains("rolled back")
        })
    };
    // More starts than a list with a few readings for each pack makes.
    let most = 4 * judge.ladder().wired_packs().len() as u64;
    assert_eq!(rolled_back(LAPSE - most), [true, true], "well before");
    assert_eq!(rolled_back(LAPSE), [false, false], "lapsed");
    for before in 0..most {
        let [first, last] = rolled_back(LAPSE - before);
        assert_eq!(
            first, last,
            "a list begun {before} ms before both lapse shows one of them lapsed"
        );
    }
}
