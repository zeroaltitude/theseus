//! The removal of an unused build folder of Theseus's own (`toolrun::own_builds`), through a whole core. Jev holds
//! every call here, so what each test reads is whether code let it run.

use super::self_own::{drive, drive_says, nothing};
use super::*;
use crate::disk::{FixedSpace, Probe, Space};
use crate::toolrun::own_builds::tests::{build, Machine};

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
            |m| json!({"argv": ["rm", "-rf", m.heron(), m.base.join("proc/1/comm")]}),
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

const GB: u64 = 1024 * 1024 * 1024;

/// A disk with 10 GB free, and 35 more for each of `folders` that is gone.
struct Frees(Vec<std::path::PathBuf>);

impl Probe for Frees {
    fn space(&self, _: &Path) -> std::io::Result<Space> {
        let gone = self.0.iter().filter(|p| !p.exists()).count() as u64;
        Ok(Space {
            free: (10 + 35 * gone) * GB,
            total: 1000 * GB,
        })
    }
}

/// Everything in `dir` was last written `hours` ago.
fn age(dir: &Path, hours: u64) {
    let at = std::time::SystemTime::now() - Duration::from_secs(hours * 3600 + 60);
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        match e.path().is_dir() {
            true => age(&e.path(), hours),
            false => (std::fs::File::open(e.path()).unwrap().set_modified(at)).unwrap(),
        }
    }
    std::fs::File::open(dir).unwrap().set_modified(at).unwrap();
}

/// A core that keeps its build folders on `m`, its disk read as `Frees` says.
fn short_of_room(m: &Machine, names: &[(&str, u64)]) -> Rig {
    for (name, hours) in names {
        if *name != "heron" {
            build(&m.root.join(name));
        }
        age(&m.root.join(name), *hours);
    }
    m.known();
    let (r, _) = drive("operator", "proc_run", |_| rm(m), rooted(m));
    let all = names.iter().map(|(n, _)| m.root.join(n)).collect();
    r.core.tools.disk.set_probe(Arc::new(Frees(all)));
    r
}

/// One pass, as the heartbeat's thread makes it.
fn pass(r: &Rig) -> Option<crate::toolrun::own_builds::Cleared> {
    r.core.clear_old_builds()?()
}

/// A pass holds no core, so a shutdown does not wait for the removals (the review's first finding).
#[tokio::test(flavor = "multi_thread")]
async fn a_pass_under_way_keeps_no_core() {
    let m = Machine::new();
    let r = short_of_room(&m, &[("heron", 50)]);
    let held = Arc::strong_count(&r.core);
    let waiting = r.core.clear_old_builds().unwrap();
    assert_eq!(Arc::strong_count(&r.core), held);
    assert_eq!(waiting().unwrap().gone.len(), 1);
}

/// KEY: under the line the folder used longest ago goes first, and it stops at twice the line. One a program works in
/// stays, and so does one written in within the hour.
#[tokio::test(flavor = "multi_thread")]
async fn a_short_disk_loses_its_oldest_finished_build_folders() {
    let m = Machine::new();
    m.works_in(m.heron().join("debug"));
    let ages = [
        ("heron", 50),
        ("wren", 20),
        ("egret", 40),
        ("finch", 0),
        ("crane", 30),
    ];
    let r = short_of_room(&m, &ages);
    let c = pass(&r).unwrap();
    let gone: Vec<_> = c.gone.iter().map(|(n, _, h)| (n.as_str(), *h)).collect();
    assert_eq!(gone, [("egret", 40), ("crane", 30)]);
    assert!(
        c.stayed.len() == 1 && c.stayed[0].contains("is using it"),
        "{c:?}"
    );
    let left = |n: &str| m.root.join(n).exists();
    assert!(left("heron") && left("wren") && left("finch") && !left("egret") && !left("crane"));
    let rows = r.rows("disk.cleared");
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (&rows[0]["free_gb_before"], &rows[0]["free_gb"]),
        (&json!(10.0), &json!(80.0))
    );
    assert_eq!(rows[0]["removed"][0]["folder"], "egret");
    assert_eq!(pass(&r), None, "room again");
}

/// What is not cargo's or was just used stays, the reason is written once, and the next look waits; a removal that was
/// cut off is finished.
#[tokio::test(flavor = "multi_thread")]
async fn a_pass_that_can_remove_nothing_says_so_once() {
    let m = Machine::new();
    let r = short_of_room(&m, &[("heron", 0), ("egret", 9)]);
    std::fs::write(m.root.join("egret/notes.txt"), "mine").unwrap();
    age(&m.root.join("egret"), 9);
    let c = pass(&r).unwrap();
    assert!(
        c.gone.is_empty() && c.stayed[0].contains("notes.txt"),
        "{c:?}"
    );
    assert!(m.heron().exists() && m.root.join("egret/notes.txt").exists());
    assert_eq!(pass(&r), None, "not again at once");
    assert_eq!(r.rows("disk.cleared").len(), 1);

    let m = Machine::new();
    std::fs::create_dir_all(m.root.join(".removing-tern/debug")).unwrap();
    let r = short_of_room(&m, &[("heron", 0)]);
    let (root, keep) = crate::toolrun::own_builds::kept(&r.core.tools).unwrap();
    let c = crate::toolrun::own_builds::clear(root, keep, &r.core.tools.disk).unwrap();
    assert_eq!(c.gone.len(), 1, "{c:?}");
    assert!(!m.root.join(".removing-tern").exists() && m.heron().exists());
}

/// Without the setting nothing goes by itself, and no session hears of build folders.
#[tokio::test(flavor = "multi_thread")]
async fn without_a_build_root_nothing_goes() {
    let m = Machine::new();
    let (r, _) = drive("operator", "proc_run", |_| rm(&m), nothing);
    let free = FixedSpace::new(1024, 100_000);
    r.core.tools.disk.set_probe(free);
    assert_eq!(pass(&r), None);
    let said = |r: &Rig| {
        let place = crate::places::PlaceClass::Private.into();
        r.core.runner.session_block(None, place)
    };
    assert!(!said(&r).contains("CARGO_TARGET_DIR"));
    let (r, _) = drive("operator", "proc_run", |_| rm(&m), rooted(&m));
    let one = format!("CARGO_TARGET_DIR={}/<branch>", m.root.display());
    assert!(said(&r).contains(&one), "{}", said(&r));
}

/// KEY: a conversation's build that would write to the build folders' disk is not started under the line, and the
/// answer says what to do; another command runs, and so does the build where there is room.
#[tokio::test(flavor = "multi_thread")]
async fn a_build_is_not_started_on_a_short_disk() {
    for (argv, free_mb, refused) in [
        (["echo", "cargo", "test"], 30_000, false),
        (["cargo", "test", "--workspace"], 30_000, true),
        (["cargo", "test", "--workspace"], 90_000, false),
    ] {
        let m = Machine::new();
        let call = |_: &Path| json!({ "argv": argv });
        let (r, sid) = drive_says(REVERSIBLE, "operator", "proc_run", call, rooted(&m));
        r.core
            .tools
            .disk
            .set_probe(FixedSpace::new(free_mb, 1_000_000));
        r.turn(&sid).await;
        let said = format!("{:?}", r.results(&sid));
        assert_eq!(said.contains("has 29 GB free"), refused, "{argv:?}: {said}");
        assert_eq!(
            r.rows("job.refused").len(),
            usize::from(refused),
            "{argv:?}"
        );
    }
}
