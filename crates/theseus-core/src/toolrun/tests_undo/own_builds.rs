//! The removal of an unused build folder of Theseus's own (`toolrun::own_builds`), through a whole core. Jev holds
//! every call here, so what each test reads is whether code let it run.

use super::self_own::{drive, drive_says, nothing};
use super::*;
use crate::toolrun::own_builds::tests::Machine;

type Call = fn(&Machine) -> Value;

fn rooted(m: &Machine) -> impl FnOnce(&mut Config) {
    let root = m.root.display().to_string();
    move |c| c.judge.build_root = Some(root)
}

fn rm(m: &Machine) -> Value {
    json!({"argv": ["rm", "-rf", m.heron()]})
}

/// KEY: the removal runs, its record says why, and the same call without the setting is held.
#[tokio::test(flavor = "multi_thread")]
async fn an_unused_build_folder_is_removed_without_a_hold() {
    let m = Machine::new();
    m.known();
    let (r, sid) = drive("operator", "proc_run", |_| rm(&m), nothing);
    r.turn(&sid).await;
    assert!(r.was_held(&sid) && m.heron().exists(), "no setting: held");

    let (r, sid) = drive("operator", "proc_run", |_| rm(&m), rooted(&m));
    r.turn(&sid).await;
    assert!(!r.was_held(&sid), "{:?}", r.results(&sid));
    assert!(!m.heron().exists() && m.root.exists());
}

/// Every other way to write it, and the root itself, is held; the hold says what runs.
#[tokio::test(flavor = "multi_thread")]
async fn any_other_removal_there_is_held() {
    let calls: [(&str, Call); 7] = [
        ("the root", |m| json!({"argv": ["rm", "-rf", m.root]})),
        (
            "a shell line",
            |m| json!({"command": format!("rm -rf {}", m.heron().display())}),
        ),
        (
            "steps",
            |m| json!({"steps": [{"argv": ["rm", "-rf", m.heron()]}]}),
        ),
        (
            "an environment",
            |m| json!({"argv": ["rm", "-rf", m.heron()], "env": {"PATH": "/x"}}),
        ),
        (
            "a slash at its end",
            |m| json!({"argv": ["rm", "-rf", format!("{}/", m.heron().display())]}),
        ),
        (
            "through `..`",
            |m| json!({"argv": ["rm", "-rf", format!("{}/../heron", m.root.join("heron").display())]}),
        ),
        (
            "with something else",
            |m| json!({"argv": ["rm", "-rf", m.heron(), m.base.join("passwd")]}),
        ),
    ];
    for (what, call) in calls {
        let m = Machine::new();
        m.known();
        let (r, sid) = drive("operator", "proc_run", |_| call(&m), rooted(&m));
        r.turn(&sid).await;
        assert!(r.was_held(&sid), "{what}: {:?}", r.results(&sid));
        assert!(m.heron().exists(), "{what}");
        let said = format!("{:?}", r.results(&sid));
        assert!(said.contains("build folder under"), "{what}: {said}");
    }
}

/// One direction: what waits for the owner still waits, and the self loop's own rule is not widened.
#[tokio::test(flavor = "multi_thread")]
async fn a_final_verdict_and_a_self_session_are_as_they_were() {
    let m = Machine::new();
    m.known();
    let (r, sid) = drive_says(FINAL, "operator", "proc_run", |_| rm(&m), rooted(&m));
    let turn = r.turn(&sid);
    let _ = tokio::time::timeout(Duration::from_secs(2), turn).await;
    assert_eq!(r.rows("tool.raised").len(), 1);
    assert!(m.heron().exists());

    let (r, sid) = drive("self", "proc_run", |_| rm(&m), rooted(&m));
    r.turn(&sid).await;
    assert!(r.was_held(&sid) && m.heron().exists());
}
