//! **The machine Theseus runs on**, for health (build 318): its name, its load by its cores, its whole memory, and its disks,
//! the ones Theseus works on first. The owner reads his page through a tunnel, so nothing but the name says whose figures
//! these are; and the disk his builds fill is not the one his records are on.
//!
//! `DiskStatus` stays what refuses a job: the disk of the state dir, by the settings. This only tells.
//!
//! **Health never waits for it.** Many pages ask health every few seconds, and a disk that does not answer blocks whoever asks
//! it. So a thread of its own reads ([`READ_AGAIN`] apart, one at a time, every question to a disk bounded), and health gives
//! what it read last: nothing at the very first.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use theseus_protocol::{DiskStatus, MachineDisk, MachineStatus};
use theseus_tools::sys;

const MB: u64 = 1024 * 1024;
/// The most disks told; how many more there are is said.
const DISKS_MAX: usize = 12;
/// How long the disks have to answer, together.
const DISK_WAIT: Duration = Duration::from_secs(1);
/// How old a reading may be before the next one is begun.
const READ_AGAIN: Duration = Duration::from_secs(4);
/// How old one may be and still be told: a reading that does not end, or that cannot be begun, leaves no old figures standing as
/// today's.
const TOLD_FOR: Duration = Duration::from_secs(30);
/// The gate starts no build with less free than this (`scripts/gate.sh`, its disk floor).
const BUILD_FLOOR: u64 = 10 * 1024 * MB;

/// What was read last, and whether a reading is under way.
#[derive(Default)]
struct Last {
    read: Option<(Instant, MachineStatus)>,
    reading: bool,
}

static LAST: Mutex<Option<Last>> = Mutex::new(None);

/// The machine as it was read last; a newer reading is begun where that one is old. `records` is the state dir's disk, as
/// health has just read it.
pub(crate) fn seen(records: &DiskStatus) -> Option<MachineStatus> {
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    let l = last.get_or_insert_default();
    let old = (l.read.as_ref()).is_none_or(|(at, _)| at.elapsed() >= READ_AGAIN);
    if old && !l.reading {
        let records = records.clone();
        let begun = std::thread::Builder::new()
            .name("machine".into())
            .spawn(move || {
                let read = std::panic::catch_unwind(|| read(&records)).ok();
                let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
                let l = last.get_or_insert_default();
                l.reading = false;
                l.read = read.map(|m| (Instant::now(), m)).or(l.read.take());
            });
        l.reading = begun.is_ok();
    }
    told_of(l.read.as_ref(), Instant::now())
}

/// What was read, while it may still be told at `now`.
fn told_of(read: Option<&(Instant, MachineStatus)>, now: Instant) -> Option<MachineStatus> {
    read.filter(|(at, _)| now.saturating_duration_since(*at) <= TOLD_FOR)
        .map(|(_, m)| m.clone())
}

/// Read it now, on the caller's thread.
fn read(records: &DiskStatus) -> MachineStatus {
    let text = |p: &str| std::fs::read_to_string(p).ok();
    // What the system itself boots from is no disk that anybody works on.
    let mounts: Vec<sys::Mount> =
        (sys::parse_mounts(&text("/proc/self/mounts").unwrap_or_default()).into_iter())
            .filter(|m| !m.point.starts_with("/boot"))
            .collect();
    let mem = text("/proc/meminfo").and_then(|t| sys::parse_meminfo(&t));
    // The build folders may lie on a disk of their own under the state dir.
    let builds = Path::new(&records.path).join("self").join("target");
    let his = His {
        records: disk_of(Path::new(&records.path), resolved, &mounts),
        builds: disk_of(&builds, resolved, &mounts),
    };
    let disks = sys::disks(&his.first(&mounts), DISKS_MAX, DISK_WAIT);
    MachineStatus {
        host: text("/proc/sys/kernel/hostname")
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty()),
        cores: std::thread::available_parallelism()
            .ok()
            .and_then(|n| u32::try_from(n.get()).ok()),
        load: text("/proc/loadavg").and_then(|t| sys::parse_loadavg(&t)),
        memory_total_bytes: mem.map(|m| m.total),
        memory_available_bytes: mem.map(|m| m.available),
        more_disks: u32::try_from(disks.found - disks.shown.len()).unwrap_or(u32::MAX),
        disks: his.silent(&records.path, &builds, told(&disks.shown, &his, records)),
    }
}

/// Where a path really is; none where its disk does not say in time: what is not known is told so, and laid on no other disk.
fn resolved(path: &Path) -> Option<PathBuf> {
    let asked = path.to_path_buf();
    let nearest = move || {
        (asked.ancestors())
            .find_map(|p| std::fs::canonicalize(p).ok())
            .ok_or_else(|| std::io::ErrorKind::NotFound.into())
    };
    (sys::Probe::start(nearest))
        .and_then(|p| p.finish(DISK_WAIT))
        .ok()
}

/// The device a folder is on, by where it really is; where that is not said in time, by the mount whose point is this very folder.
/// None otherwise.
fn disk_of(
    folder: &Path,
    resolved: impl Fn(&Path) -> Option<PathBuf>,
    mounts: &[sys::Mount],
) -> Option<String> {
    let itself = || mounts.iter().any(|m| Path::new(&m.point) == folder);
    let real = resolved(folder).or_else(|| itself().then(|| folder.to_path_buf()))?;
    device_of(&real, mounts)
}

/// The device a path is on, by the longest mount point over it.
fn device_of(path: &Path, mounts: &[sys::Mount]) -> Option<String> {
    (mounts.iter())
        .filter(|m| path.starts_with(&m.point))
        .max_by_key(|m| m.point.len())
        .map(|m| m.device.clone())
}

/// The devices Theseus works on.
struct His {
    records: Option<String>,
    builds: Option<String>,
}

impl His {
    fn records(&self, m: &sys::Mount) -> bool {
        self.records.as_ref() == Some(&m.device)
    }

    fn builds(&self, m: &sys::Mount) -> bool {
        self.builds.as_ref() == Some(&m.device)
    }

    /// The disks, before them each of his two places whose disk did not answer, by the folder. None of these is a row already: a
    /// folder that is itself a mount point is known ([`disk_of`]).
    fn silent(&self, records: &str, builds: &Path, disks: Vec<MachineDisk>) -> Vec<MachineDisk> {
        let unknown = |point: String| MachineDisk {
            point,
            state: "unknown".into(),
            ..MachineDisk::default()
        };
        let of_records = (self.records.is_none()).then(|| MachineDisk {
            records: true,
            ..unknown(records.to_string())
        });
        let of_builds = (self.builds.is_none()).then(|| MachineDisk {
            builds: true,
            ..unknown(builds.display().to_string())
        });
        (of_records.into_iter())
            .chain(of_builds)
            .chain(disks)
            .collect()
    }

    /// The mounts, those of his disks first, so that no limit cuts them off.
    fn first(&self, mounts: &[sys::Mount]) -> Vec<sys::Mount> {
        let mut all = mounts.to_vec();
        all.sort_by_key(|m| !(self.records(m) || self.builds(m)));
        all
    }
}

/// Each disk with what Theseus does on it and how it stands, his own first and then by where they are.
fn told(disks: &[sys::Disk], his: &His, records: &DiskStatus) -> Vec<MachineDisk> {
    let mut out: Vec<MachineDisk> = (disks.iter())
        .map(|d| {
            let mut m = MachineDisk {
                point: d.mount.point.clone(),
                records: his.records(&d.mount),
                builds: his.builds(&d.mount),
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

/// The records' disk by the settings that refuse a job, the builds' by what the gate wants free, and every one by a tenth of
/// it: a disk that nothing is known to be done on may still be what a virtual one lies on (WSL's Windows drive).
fn state_of(d: &MachineDisk, records: &DiskStatus) -> &'static str {
    let short = (d.records && d.free_bytes < records.floor_mb * MB)
        || (d.builds && d.free_bytes < BUILD_FLOOR);
    let low =
        (d.records && d.free_bytes < records.warn_mb * MB) || d.free_bytes < d.total_bytes / 10;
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

    fn records(path: &str) -> DiskStatus {
        DiskStatus {
            path: path.into(),
            warn_mb: 5 * 1024,
            floor_mb: 1024,
            ..DiskStatus::default()
        }
    }

    /// The disk that filled up and stopped the builds is told, though the state dir is on another: by the mount the build
    /// folder is under, once, with its own warning, and before any limit cuts the list.
    #[test]
    fn the_build_disk_is_told_beside_the_one_of_the_records() {
        let mut mounts = vec![mount("/dev/a", "/")];
        mounts.extend((0..20).map(|i| mount(&format!("/dev/x{i}"), &format!("/x{i}"))));
        mounts.extend([
            mount("/dev/b", "/home/his"),
            mount("/dev/c", "/scratch"),
            mount("/dev/c", "/home/his/.state/self/target"),
        ]);
        let his = His {
            records: device_of(Path::new("/home/his/.state"), &mounts),
            builds: device_of(Path::new("/home/his/.state/self/target"), &mounts),
        };
        let first: Vec<String> = (his.first(&mounts).into_iter())
            .take(3)
            .map(|m| m.device)
            .collect();
        assert_eq!(first, ["/dev/b", "/dev/c", "/dev/c"]);
        let disk = |device: &str, point: &str, free: u64, total: u64| sys::Disk {
            mount: mount(device, point),
            space: Ok(sys::Space { total, free }),
        };
        let said = |disks: &[sys::Disk]| -> Vec<(String, bool, bool, String)> {
            told(disks, &his, &records("/home/his/.state"))
                .into_iter()
                .map(|d| (d.point, d.records, d.builds, d.state))
                .collect()
        };
        assert_eq!(
            said(&[
                disk("/dev/a", "/", 50 * GB, 100 * GB),
                disk("/dev/x1", "/mnt/c", 0, 2_000 * GB),
                disk("/dev/b", "/home/his", 200 * GB, 300 * GB),
                disk("/dev/c", "/scratch", 4 * GB, 3_500 * GB),
            ]),
            vec![
                ("/home/his".into(), true, false, "ok".into()),
                ("/scratch".into(), false, true, "short".into()),
                ("/".into(), false, false, "ok".into()),
                ("/mnt/c".into(), false, false, "low".into()),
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

    /// A folder whose disk does not say where it is is told as not known, and is laid on no healthy disk beside it; and what was read
    /// is told for a while, and no longer.
    #[test]
    fn what_is_not_known_or_is_old_is_not_told_as_fine() {
        let mounts = [mount("/dev/b", "/home/his")];
        let his = His {
            records: device_of(Path::new("/home/his/.state"), &mounts),
            builds: None,
        };
        let space = sys::Space {
            total: 300 * GB,
            free: 200 * GB,
        };
        let disks = [sys::Disk {
            mount: mounts[0].clone(),
            space: Ok(space),
        }];
        let builds = Path::new("/home/his/.state/self/target");
        let all = his.silent(
            "/home/his/.state",
            builds,
            told(&disks, &his, &records("/home/his/.state")),
        );
        let said: Vec<_> = (all.iter())
            .map(|d| (d.point.as_str(), d.records, d.builds, d.state.as_str()))
            .collect();
        assert_eq!(
            said,
            [
                ("/home/his/.state/self/target", false, true, "unknown"),
                ("/home/his", true, false, "ok")
            ]
        );
        // The build folder is a mount of its own, and does not say where it is: it is that disk all the same, under one row and by
        // the rule of a build disk.
        let mounts = [
            mount("/dev/b", "/home/his"),
            mount("/dev/c", "/home/his/.state/self/target"),
        ];
        let silent = |_: &Path| None;
        let his = His {
            records: Some("/dev/b".into()),
            builds: disk_of(builds, silent, &mounts),
        };
        assert_eq!(his.builds.as_deref(), Some("/dev/c"));
        assert_eq!(disk_of(Path::new("/elsewhere"), silent, &mounts), None);
        let disks = [sys::Disk {
            mount: mounts[1].clone(),
            space: Ok(sys::Space {
                total: 20 * GB,
                free: 5 * GB,
            }),
        }];
        let told = told(&disks, &his, &records("/home/his/.state"));
        let one = his.silent("/home/his/.state", builds, told);
        let said: Vec<_> = (one.iter())
            .map(|d| (d.point.as_str(), d.builds, d.state.as_str()))
            .collect();
        assert_eq!(said, [("/home/his/.state/self/target", true, "short")]);
        let at = Instant::now();
        let read = (at, MachineStatus::default());
        assert!(told_of(Some(&read), at + TOLD_FOR).is_some());
        assert!(told_of(Some(&read), at + TOLD_FOR + Duration::from_secs(1)).is_none());
    }

    /// Health itself says it, once it has been read, and never waits for the reading.
    #[test]
    fn health_says_the_machine_by_its_name() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::Config::example();
        cfg.server.state_dir = dir.path().join("state").to_string_lossy().into_owned();
        let store = crate::store::Store::open(&dir.path().join("store")).unwrap();
        let provider = std::sync::Arc::new(crate::provider::FakeProvider::default());
        let core =
            crate::rpc::Core::build(crate::rpc::Parts::for_tests(cfg, provider, store)).unwrap();
        let end = Instant::now() + Duration::from_secs(20);
        let m = loop {
            if let Some(m) = core.health().machine {
                break m;
            }
            assert!(Instant::now() < end, "the machine was never read");
            std::thread::sleep(Duration::from_millis(20));
        };
        assert!(m.host.is_some_and(|h| !h.is_empty() && !h.contains('\n')));
        let (all, free) = (
            m.memory_total_bytes.unwrap(),
            m.memory_available_bytes.unwrap(),
        );
        assert!(all > 0 && all >= free);
        assert!(m.cores >= Some(1) && m.load.is_some());
    }
}
