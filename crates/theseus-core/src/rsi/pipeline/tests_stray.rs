//! The pipeline's side of a directory the loop did not open (issue 89, `set_aside`): the incident through the
//! rig (a stray in the only slot's way, the loop starts anyway and sets it aside), the morning notice's words, a
//! fresh one left and told, one that cannot be moved named with its command, and an item's end taking the
//! directory that carries its id with its own tree.

use theseus_protocol::rsi::SelfMode;

use super::tests::{rig_with, Rig};
use super::Seams;
use crate::rsi::tree;

const HOUR: u64 = 3_600_000;

/// What the incident left, in the trees folder: three loose files and nothing else.
fn loose(r: &Rig, name: &str) -> std::path::PathBuf {
    let dir = r.f.place.trees().join(name);
    std::fs::create_dir_all(&dir).unwrap();
    for (f, text) in [
        ("a.rs", "fn a() {}\n"),
        ("b.rs", "fn b() {}\n"),
        ("c.rs", "fn c() {}\n"),
    ] {
        std::fs::write(dir.join(f), text).unwrap();
    }
    dir
}

fn seams_at(r: &Rig, at: u64) -> Seams {
    Seams {
        aside_now: Some(at),
        ..r.seams()
    }
}

fn asides(r: &Rig) -> Vec<std::path::PathBuf> {
    let mut v: Vec<_> = std::fs::read_dir(r.f.place.root())
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("trees-aside-"))
        })
        .collect();
    v.sort();
    v
}

/// KEY, the incident end to end: `pipeline_builds = 1`, an `orig-<item>` directory of three loose files in the
/// trees folder, three items ready. The slot is not held by it: the very tick that finds it starts an item. Six
/// hours later the tick sets it aside, with a row (name, age, size, and the command that puts it back) and the
/// morning notice says it was done.
#[tokio::test]
async fn a_stray_beside_the_only_slot_holds_nothing_and_is_set_aside_by_the_loop() {
    let r = rig_with(1, 30.0);
    let stray = loose(&r, "orig-tsk_incident");
    let t = r.tick().await;
    assert_eq!(t.started.len(), 1, "the slot was free: {t:?}");
    assert!(stray.exists(), "too young to move");
    assert!(r.rows("self.pipeline.cleared").is_empty());

    let later = theseus_protocol::now_unix_ms() + 7 * HOUR;
    r.core.pipeline_tick(&seams_at(&r, later)).await.unwrap();
    assert!(!stray.exists(), "moved out of the trees folder");
    let folders = asides(&r);
    assert_eq!(folders.len(), 1, "{folders:?}");
    assert!(folders[0].join("orig-tsk_incident/c.rs").exists(), "whole");
    let rows = r.rows("self.pipeline.cleared");
    assert_eq!(rows.len(), 1, "{rows:?}");
    let row = &rows[0];
    assert_eq!(row["reason"], "set_aside");
    assert_eq!(row["tree"], "orig-tsk_incident");
    assert_eq!(row["files"], 3);
    assert!(row["bytes"].as_u64().unwrap() > 0);
    assert!(
        row["age_ms"].as_u64().unwrap() >= 7 * HOUR - 120_000,
        "{row}"
    );
    assert!(row["undo"].as_str().unwrap().starts_with("mv '"), "{row}");
    assert!(
        row["to"].as_str().unwrap().contains("trees-aside-"),
        "{row}"
    );

    let notice = r
        .core
        .self_notice(later - 24 * HOUR, later)
        .unwrap()
        .expect("a notice");
    for want in [
        "Set aside",
        "trees/orig-tsk_incident",
        "moved aside, never deleted",
        "7 h 0 min old · 3 files",
        "undo: mv '",
    ] {
        assert!(notice.contains(want), "{want:?} not in {notice}");
    }
    // Said once: the next tick finds nothing.
    r.core
        .pipeline_tick(&seams_at(&r, later + 1))
        .await
        .unwrap();
    assert_eq!(r.rows("self.pipeline.cleared").len(), 1);
}

/// A fresh unknown directory is left where it is and told: the notice names it as left alone, with its age,
/// when it goes and the command that moves it now; it holds no slot.
#[tokio::test]
async fn a_fresh_unknown_directory_is_left_and_told_in_the_notice() {
    let r = rig_with(1, 30.0);
    let dir = loose(&r, "scratch-copy");
    let now = theseus_protocol::now_unix_ms();
    r.core.pipeline_tick(&seams_at(&r, now)).await.unwrap();
    assert!(dir.exists());
    assert!(r.rows("self.pipeline.cleared").is_empty());
    let notice = r.core.self_notice(now - HOUR, now).unwrap().expect("told");
    for want in [
        "Left alone",
        "trees/scratch-copy: not the loop's",
        "it holds no build slot",
        "the loop sets it aside when it is 6 h 0 min old",
        "To move it aside now: `mkdir -p '",
        "&& mv '",
    ] {
        assert!(notice.contains(want), "{want:?} not in {notice}");
    }
    assert!(!notice.contains("Waits for you"), "{notice}");
}

/// A directory the loop cannot move is named under "Waits for you" with the command that moves it, `sudo` for a
/// permission one; nothing about it holds a slot, so the loop keeps building.
#[tokio::test]
async fn a_directory_the_loop_cannot_move_is_named_with_its_command() {
    use std::os::unix::fs::PermissionsExt;
    let r = rig_with(1, 30.0);
    let dir = loose(&r, "orig-tsk_locked");
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    if std::fs::write(dir.join("probe"), "x").is_ok() {
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        return;
    }
    let later = theseus_protocol::now_unix_ms() + 8 * HOUR;
    let t = r.core.pipeline_tick(&seams_at(&r, later)).await.unwrap();
    let notice = r.core.self_notice(later - HOUR, later).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(t.started.len(), 1, "it holds no slot: {t:?}");
    assert!(dir.join("a.rs").exists(), "nothing lost");
    assert!(r.rows("self.pipeline.cleared").is_empty());
    let notice = notice.expect("told");
    for want in [
        "Waits for you",
        "trees/orig-tsk_locked: not the loop's",
        "the loop could not move it",
        "To move it aside now: `sudo mkdir -p '",
        "&& sudo mv '",
    ] {
        assert!(notice.contains(want), "{want:?} not in {notice}");
    }
}

/// The loop's own trees are slots and are never set aside, however old: an item's tree and one the loop marked.
#[tokio::test]
async fn an_items_tree_is_a_slot_and_is_never_set_aside() {
    let r = rig_with(1, 30.0);
    let t = r.tick().await;
    let item = t.started[0].clone();
    let own = tree::find(&r.f.place, &item).expect("its tree");
    let held = r.tick().await;
    assert_eq!(held.hold.as_deref(), Some("slots"), "{held:?}");
    let later = theseus_protocol::now_unix_ms() + 30 * HOUR;
    r.core.pipeline_tick(&seams_at(&r, later)).await.unwrap();
    assert!(own.dir.exists());
    assert!(asides(&r).is_empty());
    assert!(r.rows("self.pipeline.cleared").is_empty());
}

/// An item's end takes what its build made beside its tree (`orig-<slug>`) with the tree, set aside at once and
/// whatever its age; a directory of another item's, and one a process uses, stay.
#[tokio::test]
async fn an_items_end_sets_aside_the_directory_that_carries_its_id() {
    let r = rig_with(2, 30.0);
    let t = r.tick().await;
    let (gone, other) = (t.started[0].clone(), t.started[1].clone());
    let own = tree::find(&r.f.place, &gone).unwrap();
    let mine = loose(&r, &format!("orig-{}", gone.to_lowercase()));
    let theirs = loose(&r, &format!("orig-{}", other.to_lowercase()));
    let unrelated = loose(&r, "orig-somebody-elses");
    // Its build ends with no green branch; the backlog's night fails it; a tick closes its trees.
    let rec = {
        let task = crate::task_graph::get(&r.core.store, &gone)
            .unwrap()
            .unwrap();
        let sid = task.session.unwrap();
        let rec: crate::session::SessionRecord = r.core.store.get_session(&sid).unwrap().unwrap();
        rec
    };
    r.core
        .kernel
        .cancel_execution(&rec.execution_id.unwrap(), "test")
        .unwrap();
    r.core
        .backlog_night(theseus_protocol::now_unix_ms())
        .unwrap();
    r.tick().await;
    assert!(!own.dir.exists(), "its tree is closed");
    assert!(!mine.exists(), "what carries its id went with it");
    assert!(theirs.exists(), "another item's, whose build runs");
    assert!(unrelated.exists());
    let folders = asides(&r);
    assert_eq!(folders.len(), 1);
    assert!(folders[0]
        .join(format!("orig-{}", gone.to_lowercase()))
        .join("a.rs")
        .exists());
    let rows: Vec<_> = r
        .rows("self.pipeline.cleared")
        .into_iter()
        .filter(|row| row["reason"] == "set_aside")
        .collect();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["item"], gone.as_str());
    assert!(
        rows[0]["why"].as_str().unwrap().contains("carries its id"),
        "{rows:?}"
    );
    // A second tick says nothing more.
    r.tick().await;
    assert_eq!(
        r.rows("self.pipeline.cleared")
            .iter()
            .filter(|row| row["reason"] == "set_aside")
            .count(),
        1
    );
}

/// A halted loop moves nothing.
#[tokio::test]
async fn a_halted_loop_moves_nothing() {
    let r = rig_with(1, 30.0);
    let dir = loose(&r, "orig-tsk_off");
    assert_eq!(r.core.cfg.self_improve.mode, SelfMode::Act);
    r.core
        .self_halt(
            &theseus_protocol::rsi::SelfHaltParams::default(),
            &crate::approval::Answerer::from("the CLI"),
        )
        .unwrap();
    let later = theseus_protocol::now_unix_ms() + 9 * HOUR;
    r.core.pipeline_tick(&seams_at(&r, later)).await.unwrap();
    assert!(dir.exists(), "a halted loop does not move anything");
}

/// A stray with a four-hour hold row on the slots behind it is no long hold to tell: it takes no slot, so the line of
/// issue 41 (`self_held`) has nothing to name.
#[tokio::test]
async fn a_stray_is_no_long_hold_on_the_slots() {
    let r = rig_with(1, 30.0);
    loose(&r, "install-72af5c3fd1ff");
    let now = theseus_protocol::now_unix_ms();
    let mut row = crate::ledger::LedgerRow::named(
        "self.pipeline.held",
        None,
        None,
        serde_json::json!({"hold": "slots"}),
    );
    row.at_unix_ms = now - 4 * HOUR;
    r.core.store.append_ledger(&row).unwrap();
    assert_eq!(r.core.self_held_at(now), None);
    assert_eq!(r.core.health().self_held, None);
}

/// BLOCKING 2 of round 1: the green-branch path closes the builder's tree outside a tick (`propose_change`), and
/// takes what carries the item's id with it, with its row; an item in review or join is not a running build, so a
/// directory carrying its id is not held back by that.
#[tokio::test]
async fn a_green_builds_close_sets_aside_what_carries_its_id() {
    let r = rig_with(1, 30.0);
    let t = r.tick().await;
    let item = t.started[0].clone();
    let mine = loose(&r, &format!("orig-{}", item.to_lowercase()));
    let other = loose(&r, "orig-unrelated-copy");
    r.core
        .set_aside_carried_now(&r.f.place, &item, "built a green branch");
    assert!(!mine.exists(), "moved aside with the tree");
    assert!(other.exists());
    let rows: Vec<_> = r
        .rows("self.pipeline.cleared")
        .into_iter()
        .filter(|row| row["reason"] == "set_aside")
        .collect();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["item"], item.as_str());
    assert_eq!(
        rows[0]["trees"][0].as_str().unwrap(),
        mine.to_str().unwrap()
    );
    assert!(rows[0]["why"]
        .as_str()
        .unwrap()
        .contains("built a green branch"));
    let q = super::queues::Queues {
        reviewing: vec![super::queues::Entry {
            item: "tsk_rev1ew".into(),
            ..Default::default()
        }],
        building: vec![super::queues::Entry {
            item: "tsk_bu1ld".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let items = super::set_aside::items_of(&q);
    let building: Vec<_> = items.iter().map(|i| (i.id.as_str(), i.building)).collect();
    assert_eq!(building, [("tsk_bu1ld", true), ("tsk_rev1ew", false)]);
}

/// A move the filesystem refused is told in the notice as one the loop could not make, with the command.
#[tokio::test]
async fn a_refused_move_is_told_as_one_the_loop_could_not_make() {
    let r = rig_with(1, 30.0);
    let dir = loose(&r, "orig-tsk_exdev");
    let later = theseus_protocol::now_unix_ms() + 8 * HOUR;
    *crate::rsi::stray::FAIL_RENAME.lock().unwrap() =
        Some((std::fs::canonicalize(&dir).unwrap(), 18));
    r.core.pipeline_tick(&seams_at(&r, later)).await.unwrap();
    let notice = r
        .core
        .self_notice(later - HOUR, later)
        .unwrap()
        .expect("told");
    *crate::rsi::stray::FAIL_RENAME.lock().unwrap() = None;
    assert!(dir.exists());
    for want in [
        "Waits for you",
        "trees/orig-tsk_exdev",
        "the loop could not move it: it could not be moved",
        "To move it aside now: `mkdir -p '",
    ] {
        assert!(notice.contains(want), "{want:?} not in {notice}");
    }
    assert!(!notice.contains("at its next tick"), "{notice}");
}
