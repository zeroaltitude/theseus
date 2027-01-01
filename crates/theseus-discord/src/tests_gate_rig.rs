//! A rig's gated job ends with the rig, whether or not the rig's directory
//! goes. Removing a `TempDir` is best-effort and says nothing when it fails:
//! a core still writing into it leaves it in place.

use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

use crate::tests_gateway::{ANA, LAB};
use crate::tests_task_threads::{answers, gate, rig, start, ASK, REEF};

/// Whether process `pid` has ended: gone, or a zombie nobody has reaped yet.
fn ended(pid: &str) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/status")).map_or(true, |s| {
        s.lines()
            .any(|l| l.starts_with("State:") && l.contains('Z'))
    })
}

#[tokio::test]
async fn a_gate_ends_with_its_rig_when_the_directory_cannot_be_removed() {
    let r = rig(
        vec![start(&[REEF]), answers("Started.").remove(0)],
        |dir| vec![(REEF, [vec![gate(dir)], answers("Reef charted.")].concat())],
        true,
    )
    .await;
    r.say((ANA, "ana"), Some(LAB), ASK);
    let pid_file = r.dir.path().join("gate.pid");
    r.until("the gated task is working", || {
        std::fs::read_to_string(&pid_file).is_ok_and(|s| s.ends_with('\n'))
    })
    .await;
    let pid = std::fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .to_string();
    assert!(!ended(&pid), "the gate runs while its rig lives");
    // A file in a directory that takes no unlink: the removal fails, every time.
    let dir = r.dir.path().to_path_buf();
    let held = dir.join("held");
    std::fs::create_dir(&held).unwrap();
    std::fs::write(held.join("file"), "").unwrap();
    std::fs::set_permissions(&held, std::fs::Permissions::from_mode(0o500)).unwrap();
    drop(r);
    let survived = dir.exists();
    let t0 = Instant::now();
    while !ended(&pid) && t0.elapsed() < Duration::from_secs(5) {
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let gate_ended = ended(&pid);
    // Cleared before the asserts, so a failure leaves no directory and no job.
    // The clearing is no verdict of this test: as the gate ends, its job's
    // wrapper thread (`InlineLauncher`) writes the completion into `spool`
    // here, and a file that lands mid-removal fails that removal, as it does
    // the rig's own. So it is tried again, a second at most, on a blocking
    // sleep that leaves the runtime's tasks parked, and its result is not read.
    std::fs::set_permissions(&held, std::fs::Permissions::from_mode(0o700)).unwrap();
    for _ in 0..40 {
        let _ = std::fs::remove_dir_all(&dir);
        if !dir.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(survived, "the premise: the rig's directory was not removed");
    assert!(gate_ended, "the gate (pid {pid}) outlived its rig");
}
