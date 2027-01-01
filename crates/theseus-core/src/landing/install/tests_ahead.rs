//! The release build beside the gate: of the very merge, used once that is on main, and gone with a gate that is not green.

use std::time::Duration;

use super::tests::{rooted, FakeHelper, FakeUnits, Rooted, OLD};
use crate::test_support::until_within;

/// The commits a build was begun of.
fn asked(t: &Rooted) -> Vec<String> {
    let all = std::fs::read_to_string(t.y.place.target().join("asked")).unwrap_or_default();
    all.lines().map(str::to_string).collect()
}

/// KEY: the programs are built while the gate still runs, of the commit that main then takes, and only once. Nothing is installed
/// before the gate is green.
#[tokio::test]
async fn the_programs_are_built_beside_the_gate_and_installed_after_it() {
    let t = rooted(FakeHelper::default(), FakeUnits::new(OLD, false));
    let go = t.y.place.state.join("go");
    t.y.builds("sails", &[("slow.txt", &go.to_string_lossy())]);
    t.y.lands().await.unwrap();
    let core = t.y.core.clone();
    let pass = tokio::spawn(async move { core.landing_pass().await.unwrap() });
    let built = t.y.place.target().join("release/theseus-index");
    until_within("the build beside the gate", 60, || built.exists()).await;
    assert!(!pass.is_finished() && t.helper.installed.lock().unwrap().is_empty());
    std::fs::write(&go, "").unwrap();
    assert_eq!(pass.await.unwrap(), 1, "{:?}", t.y.told());
    let main = t.y.main();
    assert_eq!(asked(&t), [main.clone()]);
    assert_eq!(std::fs::read_to_string(&built).unwrap().trim(), main);
    assert_eq!(*t.helper.installed.lock().unwrap(), [main]);
}

/// KEY: a red gate ends the build beside it, all of it, and nothing is installed.
#[tokio::test]
async fn a_red_gate_ends_the_build_beside_it() {
    let t = rooted(FakeHelper::default(), FakeUnits::new(OLD, false));
    let (go, beat) = (t.y.place.state.join("go"), t.y.place.state.join("beat"));
    let (slow, long) = (go.to_string_lossy(), beat.to_string_lossy());
    let files = [
        ("slow.txt", &*slow),
        ("long.txt", &*long),
        ("broken.txt", "x\n"),
    ];
    t.y.builds("red", &files);
    t.y.lands().await.unwrap();
    let core = t.y.core.clone();
    let pass = tokio::spawn(async move { core.landing_pass().await.unwrap() });
    until_within("the build beside the gate", 60, || beat.exists()).await;
    std::fs::write(&go, "").unwrap();
    assert_eq!(pass.await.unwrap(), 0);
    std::fs::remove_file(&beat).unwrap();
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(!beat.exists(), "it still runs");
    assert!(!t.y.place.releases().tree().exists(), "its tree is gone");
    assert!(t.helper.installed.lock().unwrap().is_empty());
    // And the next one is built and installed as ever.
    t.installed().await;
}

/// One that fails beside the gate is tried once more after it, since a neighbour may have been why.
#[tokio::test]
async fn a_build_that_failed_beside_the_gate_is_tried_once_more() {
    let t = rooted(FakeHelper::default(), FakeUnits::new(OLD, false));
    let once = t.y.place.state.join("once");
    t.y.builds("sails", &[("once.txt", &once.to_string_lossy())]);
    t.y.lands().await.unwrap();
    assert_eq!(t.y.pass().await, 1, "{:?}", t.y.told());
    let main = t.y.main();
    assert_eq!(asked(&t), [main.clone(), main]);
}
