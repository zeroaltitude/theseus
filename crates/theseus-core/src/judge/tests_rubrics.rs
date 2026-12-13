//! Rubrics as stored data (issue 118): the seed records every version once, ids go up per classification and are
//! never given twice, a store already seeded writes nothing, the wiring is recorded only when it changes, and a
//! judgment's rubric is found by its name and digest, a retired one's too.

use std::sync::Arc;

use serde_json::json;
use theseus_judge::pack::{self, Pack};
use theseus_protocol::LedgerKind;
use theseus_store::{kinds, NewRecord};

use super::*;
use crate::judge::lineage::Learned;
use crate::store::Store;

fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("store")).unwrap();
    (dir, store)
}

/// Every version this build carries, shipped and retired.
fn carried() -> usize {
    pack::EMBEDDED.len() + pack::RETIRED_TEXTS.len()
}

#[test]
fn the_seed_records_every_version_once_with_ids_that_only_go_up() {
    let (_d, store) = store();
    let first = seed(&store, &[]).unwrap();
    let all = read_all(&store).unwrap();
    let rubrics: usize = all.values().map(|s| s.rubrics.len()).sum();
    assert_eq!(
        rubrics,
        carried(),
        "one record per shipped or retired version"
    );
    assert!(first > rubrics, "the seed also records the wiring");
    // Ids: 1, 2, 3 ... per classification, oldest version first, retired before shipped.
    let route = &all["route"];
    for (i, r) in route.rubrics.iter().enumerate() {
        assert_eq!(r.n, i as u64 + 1);
        assert_eq!(r.id, format!("rb_route_{}", i + 1));
        assert_eq!(r.stage, "after_user_message");
        assert_eq!(
            Pack::parse(&r.text).unwrap().sha256,
            r.sha256,
            "{} holds its text",
            r.id
        );
    }
    let versions: Vec<u32> = route.rubrics.iter().map(|r| r.version).collect();
    let mut sorted = versions.clone();
    sorted.sort_unstable();
    assert_eq!(versions, sorted, "oldest version first");
    assert!(route
        .rubrics
        .iter()
        .any(|r| r.name == "route.v14" && r.source == RETIRED));
    // The wiring: the acting route pack, live.
    let live = route.newest_live().expect("the route's wiring is recorded");
    assert_eq!(
        live.name.as_deref(),
        Some(crate::judge::inbound::ROUTE_PACK)
    );
    assert_eq!(live.mode, "live");
    assert_eq!(live.id, "lv_route_1");
    // A family no recorded build ever wired, and none wires now, has records of its versions and no wiring.
    assert!(!all["role"].rubrics.is_empty() && all["role"].live.is_empty());
    // Seeded again: nothing.
    assert_eq!(
        seed(&store, &[]).unwrap(),
        0,
        "a store already seeded writes nothing"
    );
    assert_eq!(missing(&store, &[]).unwrap().len(), 0);
}

#[test]
fn a_new_version_takes_the_next_id_and_its_wiring_a_new_live_record() {
    let (_d, store) = store();
    seed(&store, &[]).unwrap();
    let before = read(&store, "classify").unwrap();
    let last_n = before.rubrics.last().unwrap().n;
    // A learned version of the classifier, as the learning loop writes one.
    let root = pack::by_name("classify.v6").unwrap();
    let text = pack::EMBEDDED
        .iter()
        .find(|(n, _)| *n == "classify.v6")
        .unwrap()
        .1
        .replacen("version = 6", "version = 7", 1);
    let p = Pack::parse(&text).unwrap();
    let learned = Learned {
        pack: Arc::new(p),
        text,
        parent: root.name(),
        root: root.name(),
        proposal: "prop_test".into(),
        at_ms: 5,
    };
    assert_eq!(
        seed(&store, std::slice::from_ref(&learned)).unwrap(),
        1,
        "only the new version"
    );
    let after = read(&store, "classify").unwrap();
    let new = after.rubrics.last().unwrap();
    assert_eq!(
        (new.n, new.name.as_str(), new.source.as_str()),
        (last_n + 1, "classify.v7", LEARNED)
    );
    assert_eq!(
        after.live, before.live,
        "a learned version changes no wiring by being written"
    );
    // Never given twice: every id distinct, every n distinct.
    let mut ids: Vec<&str> = after.rubrics.iter().map(|r| r.id.as_str()).collect();
    ids.dedup();
    assert_eq!(ids.len(), after.rubrics.len());
}

#[test]
fn the_wiring_is_recorded_again_only_when_it_changes() {
    let (_d, store) = store();
    seed(&store, &[]).unwrap();
    // A record from a build that wired another route version: the next seed records this build's again.
    let older = read(&store, "route").unwrap();
    let other = older
        .rubrics
        .iter()
        .find(|r| r.name == "route.v14")
        .unwrap()
        .clone();
    let n = older.newest_live().unwrap().n + 1;
    let row = crate::ledger::LedgerRow::new(
        LedgerKind::RubricLive,
        None,
        None,
        json!({"id": live_id_of("route", n), "classification": "route", "n": n,
               "rubric": other.id, "name": other.name, "mode": "live"}),
    );
    store
        .append(&[
            NewRecord::json(kinds::LEDGER, Some(&live_id_of("route", n)), &row)
                .unwrap()
                .scoped(&scope("route")),
        ])
        .unwrap();
    // And a family a build once wired that this build wires no more: recorded as retired, once.
    let role = read(&store, "role").unwrap().rubrics[0].clone();
    let row = crate::ledger::LedgerRow::new(
        LedgerKind::RubricLive,
        None,
        None,
        json!({"id": live_id_of("role", 1), "classification": "role", "n": 1,
               "rubric": role.id, "name": role.name, "mode": "shadow"}),
    );
    store
        .append(&[
            NewRecord::json(kinds::LEDGER, Some(&live_id_of("role", 1)), &row)
                .unwrap()
                .scoped(&scope("role")),
        ])
        .unwrap();
    assert_eq!(
        seed(&store, &[]).unwrap(),
        2,
        "this build's route wiring, and role retired"
    );
    let retired = read(&store, "role").unwrap();
    let last = retired.newest_live().unwrap();
    assert_eq!(
        (last.id.as_str(), last.mode.as_str(), last.rubric.as_deref()),
        ("lv_role_2", "retired", None)
    );
    let route = read(&store, "route").unwrap();
    assert_eq!(route.live.len(), 3);
    assert_eq!(
        route.newest_live().unwrap().name.as_deref(),
        Some(crate::judge::inbound::ROUTE_PACK)
    );
    assert_eq!(seed(&store, &[]).unwrap(), 0);
}

#[test]
fn a_judgment_finds_its_rubric_by_name_and_digest_a_retired_one_too() {
    let (_d, store) = store();
    let (_, text) = pack::RETIRED_TEXTS
        .iter()
        .find(|(n, _)| *n == "route.v14")
        .unwrap();
    let v14 = Pack::parse(text).unwrap();
    // Before the seed: the retired text the build carries, under its own digest.
    assert!(find(&store, "route.v14", &v14.sha256).unwrap().is_none());
    assert_eq!(
        pack_of(&store, "route.v14", &v14.sha256).unwrap().name(),
        "route.v14"
    );
    assert!(
        pack_of(&store, "route.v14", &"0".repeat(64)).is_none(),
        "another text reads nothing"
    );
    seed(&store, &[]).unwrap();
    let r = find(&store, "route.v14", &v14.sha256)
        .unwrap()
        .expect("recorded");
    assert_eq!(r.source, RETIRED);
    assert_eq!(r.text, *text);
    // security.v1's archived pair is one text.
    let (name, archived, original) = pack::SAME_TEXT[0];
    assert!(find(&store, name, archived).unwrap().is_some());
    assert!(find(&store, name, original).unwrap().is_some());
}
