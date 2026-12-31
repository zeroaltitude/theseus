//! **The machine Theseus runs on**, for health (build 318): its name, its load by its cores, its whole memory, and its disks,
//! the ones Theseus works on first. The owner reads his page through a tunnel, so nothing but the name says whose figures
//! these are; and the disk his builds fill is not the one his records are on.
//!
//! `DiskStatus` stays what refuses a job: the disk of the state dir, by the settings. This only tells.

use std::path::{Path, PathBuf};
use std::time::Duration;

use theseus_protocol::{DiskStatus, MachineDisk, MachineStatus};
use theseus_tools::sys;

use crate::rpc::Core;

const MB: u64 = 1024 * 1024;
/// The most disks told, and how long they have to answer together: health is asked every few seconds.
const DISKS_MAX: usize = 12;
const DISK_WAIT: Duration = Duration::from_millis(300);
/// The gate starts no build with less free than this (`scripts/gate.sh`, its disk floor).
const BUILD_FLOOR: u64 = 10 * 1024 * MB;

impl Core {
    pub(crate) fn machine_status(&self) -> MachineStatus {
        let read = |p: &str| std::fs::read_to_string(p).ok();
        let mounts = sys::parse_mounts(&read("/proc/self/mounts").unwrap_or_default());
        // What the system itself boots from is no disk that anybody works on.
        let mounts: Vec<sys::Mount> = (mounts.into_iter())
            .filter(|m| !m.point.starts_with("/boot"))
            .collect();
        let mem = read("/proc/meminfo").and_then(|t| sys::parse_meminfo(&t));
        let records = self.tools.disk.status();
        // The build folders may lie on a disk of their own under the state dir.
        let builds = Path::new(&records.path).join("self").join("target");
        let disks = sys::disks(&mounts, DISKS_MAX, DISK_WAIT).shown;
        MachineStatus {
            host: read("/proc/sys/kernel/hostname")
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty()),
            cores: std::thread::available_parallelism()
                .ok()
                .and_then(|n| u32::try_from(n.get()).ok()),
            load: read("/proc/loadavg").and_then(|t| sys::parse_loadavg(&t)),
            memory_total_bytes: mem.map(|m| m.total),
            memory_available_bytes: mem.map(|m| m.available),
            disks: told(&disks, &mounts, &records, &builds),
        }
    }
}

/// The device a path is on, by the longest mount point over it, as the path resolves.
fn device_of<'a>(path: &Path, mounts: &'a [sys::Mount]) -> Option<&'a str> {
    let real = (path.ancestors())
        .find_map(|p| std::fs::canonicalize(p).ok())
        .unwrap_or_else(|| PathBuf::from("/"));
    (mounts.iter())
        .filter(|m| real.starts_with(&m.point))
        .max_by_key(|m| m.point.len())
        .map(|m| m.device.as_str())
}

/// Each disk with what Theseus does on it and how it stands, his own first and then by where they are.
fn told(
    disks: &[sys::Disk],
    mounts: &[sys::Mount],
    records: &DiskStatus,
    builds: &Path,
) -> Vec<MachineDisk> {
    let of_records = device_of(Path::new(&records.path), mounts);
    let of_builds = device_of(builds, mounts);
    let mut out: Vec<MachineDisk> = (disks.iter())
        .map(|d| {
            let on = |device: Option<&str>| device == Some(d.mount.device.as_str());
            let mut m = MachineDisk {
                point: d.mount.point.clone(),
                records: on(of_records),
                builds: on(of_builds),
                state: "unknown".into(),
                ..MachineDisk::default()
            };
            if let Ok(s) = &d.space {
                (m.free_bytes, m.total_bytes) = (s.free, s.total);
                m.state = state_of(&m, records).into();
            }
            m
        })
        .collect();
    out.sort_by_key(|d| (!d.records, !d.builds, d.point.clone()));
    out
}

/// The records' disk by the settings that refuse a job, the builds' by what the gate wants free, and any by a tenth of it.
fn state_of(d: &MachineDisk, records: &DiskStatus) -> &'static str {
    let short = (d.records && d.free_bytes < records.floor_mb * MB)
        || (d.builds && d.free_bytes < BUILD_FLOOR);
    let low = (d.records && d.free_bytes < records.warn_mb * MB)
        || (d.builds || d.records) && d.free_bytes < d.total_bytes / 10;
    match (short, low) {
        (true, _) => "short",
        (_, true) => "low",
        _ => "ok",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1024 * MB;

    fn mount(device: &str, point: &str) -> sys::Mount {
        sys::Mount {
            device: device.into(),
            point: point.into(),
            fstype: "ext4".into(),
        }
    }

    /// The disk that filled up and stopped the builds is told, though the state dir is on another: by the mount the build
    /// folder is under, once, with its own warning.
    #[test]
    fn the_build_disk_is_told_beside_the_one_of_the_records() {
        let dir = tempfile::tempdir().unwrap();
        let state = std::fs::canonicalize(dir.path()).unwrap();
        let builds = state.join("self/target");
        std::fs::create_dir_all(&builds).unwrap();
        let mounts = [
            mount("/dev/a", "/"),
            mount("/dev/b", state.to_str().unwrap()),
            mount("/dev/c", "/scratch"),
            mount("/dev/c", builds.to_str().unwrap()),
        ];
        let disk = |device: &str, point: &str, free: u64, total: u64| sys::Disk {
            mount: mount(device, point),
            space: Ok(sys::Space { total, free }),
        };
        let disks = [
            disk("/dev/a", "/", 2 * GB, 100 * GB),
            disk("/dev/b", state.to_str().unwrap(), 200 * GB, 300 * GB),
            disk("/dev/c", "/scratch", 4 * GB, 3_500 * GB),
        ];
        let records = DiskStatus {
            path: state.to_str().unwrap().into(),
            warn_mb: 5 * 1024,
            floor_mb: 1024,
            ..DiskStatus::default()
        };
        let said = |disks: &[sys::Disk]| -> Vec<(String, bool, bool, String)> {
            told(disks, &mounts, &records, &builds)
                .into_iter()
                .map(|d| (d.point, d.records, d.builds, d.state))
                .collect()
        };
        assert_eq!(
            said(&disks),
            vec![
                (state.to_str().unwrap().into(), true, false, "ok".into()),
                ("/scratch".into(), false, true, "short".into()),
                // Nobody works on it: it is told, and warns of nothing.
                ("/".into(), false, false, "ok".into()),
            ]
        );
        let low = [disk("/dev/c", "/scratch", 100 * GB, 3_500 * GB)];
        assert_eq!(said(&low)[0].3, "low", "under a tenth of it");
        let gone = [sys::Disk {
            mount: mount("/dev/c", "/scratch"),
            space: Err("it did not answer in time".into()),
        }];
        assert_eq!(said(&gone)[0].3, "unknown");
    }

    #[test]
    fn the_machine_says_its_name_and_its_memory() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::Config::example();
        cfg.server.state_dir = dir.path().join("state").to_string_lossy().into_owned();
        let store = crate::store::Store::open(&dir.path().join("store")).unwrap();
        let provider = std::sync::Arc::new(crate::provider::FakeProvider::default());
        let core = Core::build(crate::rpc::Parts::for_tests(cfg, provider, store)).unwrap();
        let m = core.machine_status();
        assert!(m.host.is_some_and(|h| !h.is_empty() && !h.contains('\n')));
        assert!(m.memory_total_bytes >= m.memory_available_bytes);
        assert!(m.cores >= Some(1) && m.load.is_some());
    }
}
