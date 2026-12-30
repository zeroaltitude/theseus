//! A job's cgroup (theseus-a5nv; the Linux survey's card 5). Where the
//! daemon's own cgroup is delegated to it (a systemd unit with
//! `Delegate=yes`), each L0 job's command is born in a cgroup of its own,
//! `<the daemon's cgroup>/job-<correlation id>`. It gives the job a process
//! cap (`pids.max`, threads counted), its CPU time (`cpu.stat`), and an exact
//! stop: every process in it, whatever tree, group, or session it left.
//!
//! The daemon stays in its unit's cgroup, so a restart while a job runs
//! starts as any start does: the design cut at theseus-gyin moved the daemon
//! into a leaf, and systemd then could not start the next one in the unit's
//! cgroup (219/CGROUP). With the daemon in it and `pids` on for its children,
//! the kernel takes the unit's cgroup for a thread root, whose children must
//! be threaded. A threaded cgroup has `pids.max`, `cpu.stat`, and
//! `cgroup.events`, but no `cgroup.kill`, so a stop lowers `pids.max` to 0,
//! which no new process gets past, and kills what `cgroup.threads` lists until
//! `cgroup.events` says `populated 0`.
//!
//! **Or in a group of all jobs, with a memory bound** (build 313). Where the unit
//! says `DelegateSubgroup=` (systemd 254), systemd starts the daemon in a leaf,
//! `<unit>/<that name>`, the next one too while jobs live beside it, and the
//! unit's own cgroup holds no process. So its children may have memory, CPU and
//! IO of their own: every job goes below `<unit>/jobs` ([`ready_group`]), whose
//! `memory.max` is all jobs' together, their page cache with it. Jobs at the
//! bound give back their own cache first and, when that is not enough, the
//! kernel kills a process among them, as a rule the largest: never the daemon,
//! whose memory is not theirs. A job's cgroup there is an ordinary one, not threaded, and an
//! L1 job has one too ([`Job::of_sandbox`]).
//!
//! The command is born inside by `clone3` (`crate::spawn`), never moved in: a
//! move waits for an RCU grace period. Without delegation (a daemon under
//! another unit, `cargo test`) a job has no cgroup, and a stop finds its
//! processes by its tree (`crate::tree`), as before.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Read, Seek};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use crate::tree::{self, Stopped};

/// Where a daemon's jobs get their cgroups, and the cap each gets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Jobs {
    /// The daemon's own cgroup: its unit's, delegated to it.
    pub dir: PathBuf,
    /// Each job's `pids.max`: its processes and threads at once; 0, none.
    pub pids_max: u64,
}

/// Each job's cap unless the config says otherwise (`[tools] job_pids_max`):
/// far above what a build or a test run starts, far below the unit's own
/// (systemd's `TasksMax`, 15% of the kernel's), so a fork bomb in one job
/// leaves the daemon room.
pub const DEFAULT_PIDS_MAX: u64 = 4096;

/// The group of all jobs, beside the daemon's own below its unit.
pub const GROUP: &str = "jobs";

/// The jobs' share of the CPU, and of the disk where the kernel weighs it, when
/// the daemon wants some too: it has the default, 100.
const WEIGHT: &str = "25";

static READY: OnceLock<Jobs> = OnceLock::new();

/// Where this daemon's jobs get their cgroups, once `ready` has readied its
/// own.
pub fn ready_jobs() -> Option<&'static Jobs> {
    READY.get()
}

/// This process's cgroup (v2), as a directory.
pub fn own() -> io::Result<PathBuf> {
    let s = fs::read_to_string("/proc/self/cgroup")?;
    let rel = s
        .lines()
        .find_map(|l| l.strip_prefix("0::"))
        .ok_or_else(|| io::Error::other("no cgroup v2 line in /proc/self/cgroup"))?;
    Ok(Path::new("/sys/fs/cgroup").join(rel.trim_start_matches('/')))
}

/// Ready `jobs.dir`, the daemon's delegated cgroup, for jobs: `pids` on for
/// its children, which makes it a thread root with the daemon still in it,
/// and the empty job cgroups an earlier daemon left removed. From then on
/// each job this daemon starts gets its own.
pub fn ready(jobs: Jobs) -> io::Result<()> {
    fs::write(jobs.dir.join("cgroup.subtree_control"), "+pids")?;
    sweep(&jobs.dir)?;
    let _ = READY.set(jobs);
    Ok(())
}

/// Ready `<unit>/jobs` for jobs, where systemd put this daemon in `own`, a leaf
/// below `unit`: all of them together get at most `memory_max` bytes (0: no
/// bound) and [`WEIGHT`]. Jobs an earlier daemon started there run on under it.
pub fn ready_group(unit: &Path, own: &Path, pids_max: u64, memory_max: u64) -> io::Result<Jobs> {
    // A cgroup with a process of its own can give its children nothing: what
    // stands in the unit's goes to the daemon's leaf.
    for pid in fs::read_to_string(unit.join("cgroup.procs"))?.split_whitespace() {
        let _ = fs::write(own.join("cgroup.procs"), pid);
    }
    let dir = unit.join(GROUP);
    if !dir.is_dir() {
        fs::create_dir(&dir)?;
    }
    fs::write(unit.join("cgroup.subtree_control"), "+memory +pids")?;
    fs::write(dir.join("cgroup.subtree_control"), "+memory +pids")?;
    let max = match memory_max {
        0 => "max".to_string(),
        n => n.to_string(),
    };
    fs::write(dir.join("memory.max"), max)?;
    // The weights are a kindness, not the bound: a machine without them does.
    for (controller, file) in [("+cpu", "cpu.weight"), ("+io", "io.weight")] {
        let _ = fs::write(unit.join("cgroup.subtree_control"), controller)
            .and_then(|()| fs::write(dir.join(file), WEIGHT));
    }
    sweep(&dir)?;
    let jobs = Jobs { dir, pids_max };
    let _ = READY.set(jobs.clone());
    Ok(jobs)
}

/// The empty job cgroups an earlier daemon left in `dir`, removed; one whose
/// job still runs stays.
fn sweep(dir: &Path) -> io::Result<()> {
    for e in fs::read_dir(dir)?.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("job-") {
            let _ = fs::remove_dir(e.path());
        }
    }
    Ok(())
}

/// Whether `dir` is a group of all jobs, whose children have memory of their own.
fn grouped(dir: &Path) -> bool {
    fs::read_to_string(dir.join("cgroup.subtree_control"))
        .is_ok_and(|s| s.split_whitespace().any(|c| c == "memory"))
}

/// The bound on all jobs together, in bytes; none where they have none, or no
/// group of their own (a unit's own `MemoryMax=` is the daemon's too).
pub fn memory_max(jobs: &Jobs) -> Option<u64> {
    if !grouped(&jobs.dir) {
        return None;
    }
    fs::read_to_string(jobs.dir.join("memory.max"))
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// How much more memory jobs may take before the kernel kills one, in bytes:
/// the bound less what they hold that cannot be given back, which is all but the
/// page cache's files. None where they have no bound.
pub fn memory_room(jobs: &Jobs) -> Option<u64> {
    let max = memory_max(jobs)?;
    let now: u64 = fs::read_to_string(jobs.dir.join("memory.current"))
        .ok()?
        .trim()
        .parse()
        .ok()?;
    let stat = |key| field(&jobs.dir, "memory.stat", key).unwrap_or(0);
    let back = stat("file ").saturating_sub(stat("shmem ")) + stat("slab_reclaimable ");
    Some(max.saturating_sub(now.saturating_sub(back)))
}

/// Why a job of which the kernel killed `n` processes for memory failed, in words.
/// The count does not say whose memory ran out, the jobs' or the machine's.
pub fn out_of_memory(n: u64, max: Option<u64>) -> String {
    let all = max.map_or(String::new(), |m| {
        format!(
            " (all jobs together get at most {:.1} GB, [tools] jobs_memory_percent)",
            m as f64 / (1u64 << 30) as f64
        )
    });
    let n = match n {
        1 => "one of its processes".to_string(),
        n => format!("{n} of its processes"),
    };
    format!(
        "memory ran out{all}, and the kernel killed {n}: what it did may have failed for that and \
         for nothing of its own. Run it again with less at once"
    )
}

/// The number after `key` on a line of `dir`'s `file`.
fn field(dir: &Path, file: &str, key: &str) -> Option<u64> {
    fs::read_to_string(dir.join(file))
        .ok()?
        .lines()
        .find_map(|l| l.strip_prefix(key)?.trim().parse().ok())
}

/// The CPU time, in µs, of the job with correlation id `id`, read from its
/// cgroup under `jobs`; none where the job has no cgroup.
fn job_cpu_usec_in(jobs: &Jobs, id: &str) -> Option<u64> {
    field(
        &jobs.dir.join(format!("job-{id}")),
        "cpu.stat",
        "usage_usec ",
    )
}

/// A running job's CPU time so far, in µs (`cpu.stat`), read by its
/// correlation id from the daemon's job cgroups. None where the daemon has
/// none (`ready` never ran) or the job has no cgroup of its own (L1).
pub fn job_cpu_usec(id: &str) -> Option<u64> {
    job_cpu_usec_in(ready_jobs()?, id)
}

/// One job's cgroup, made by its wrapper before the command; or a language
/// server's, made by the daemon before the server (theseus-core's
/// `lsp::confine`, build 263).
pub struct Job {
    dir: PathBuf,
    fd: OwnedFd,
}

impl Job {
    /// `<jobs.dir>/job-<id>`, with its cap; threaded, but in a group of all jobs.
    pub fn make(jobs: &Jobs, id: &str) -> io::Result<Job> {
        let dir = jobs.dir.join(format!("job-{id}"));
        fs::create_dir(&dir)?;
        let cap = match jobs.pids_max {
            0 => "max".to_string(),
            n => n.to_string(),
        };
        let kind = match grouped(&jobs.dir) {
            true => Ok(()),
            false => fs::write(dir.join("cgroup.type"), "threaded"),
        };
        let made = kind
            .and_then(|()| fs::write(dir.join("pids.max"), cap))
            .and_then(|()| fs::File::open(&dir));
        match made {
            Ok(f) => Ok(Job { dir, fd: f.into() }),
            Err(e) => {
                let _ = fs::remove_dir(&dir);
                Err(e)
            }
        }
    }

    /// The cgroup of an L1 job, in a group of all jobs alone: none where jobs
    /// have none. No cap: L1 has limits of its own.
    pub(crate) fn of_sandbox(jobs: &Jobs, id: &str) -> Option<io::Result<Job>> {
        let uncapped = Jobs {
            pids_max: 0,
            ..jobs.clone()
        };
        // A daemon's own checks share a name, and two may run at once.
        let named = |n: u32| match n {
            0 => Job::make(&uncapped, id),
            n => Job::make(&uncapped, &format!("{id}-{n}")),
        };
        grouped(&jobs.dir).then(|| {
            (0..64)
                .map(named)
                .find(|made| {
                    !made
                        .as_ref()
                        .is_err_and(|e| e.kind() == io::ErrorKind::AlreadyExists)
                })
                .unwrap_or_else(|| Err(io::ErrorKind::AlreadyExists.into()))
        })
    }

    /// Put process `pid` in it: a child of this one that has not run yet.
    pub(crate) fn take(&self, pid: libc::pid_t) -> io::Result<()> {
        fs::write(self.dir.join("cgroup.procs"), pid.to_string())
    }

    /// Its `cgroup.procs`, open to write: a child writes `0` to it between its fork and its exec to
    /// move itself in (`machine_run`, whose child std spawns and `clone3` cannot place at its birth).
    pub fn procs(&self) -> io::Result<OwnedFd> {
        Ok(fs::OpenOptions::new()
            .write(true)
            .open(self.dir.join("cgroup.procs"))?
            .into())
    }

    /// Its directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// For `clone3`'s `CLONE_INTO_CGROUP`.
    pub(crate) fn fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }

    /// Its CPU time so far, in µs (`cpu.stat`), and how many new processes
    /// its cap has refused (`pids.events`).
    pub(crate) fn usage(&self) -> (Option<u64>, u64) {
        (
            field(&self.dir, "cpu.stat", "usage_usec "),
            field(&self.dir, "pids.events", "max ").unwrap_or(0),
        )
    }

    /// How many of its processes the kernel has killed for memory; none is ever
    /// counted in a threaded cgroup, which has no memory of its own.
    pub fn oom_kills(&self) -> u64 {
        field(&self.dir, "memory.events", "oom_kill ").unwrap_or(0)
    }

    /// Stop every process in it, in `tree::stop`'s phases: SIGTERM to each,
    /// and up to `grace` for it to empty; then `pids.max` 0, so nothing new
    /// starts, and SIGKILL to each until it is empty, up to `tree::KILL_WAIT`.
    /// Each wait is woken by `cgroup.events`. `reap` runs at the end: a zombie
    /// has left the cgroup, but its parent, the wrapper, still reaps it.
    pub(crate) fn stop(&self, grace: Duration, reap: &mut dyn FnMut() -> tree::Left) -> Stopped {
        let t0 = Instant::now();
        let mut met = BTreeSet::new();
        self.signal(libc::SIGTERM, &mut met);
        let mut empty = self.wait_empty(grace);
        if !empty {
            let _ = fs::write(self.dir.join("pids.max"), "0");
            let until = Instant::now() + tree::KILL_WAIT;
            while !empty && Instant::now() < until {
                self.signal(libc::SIGKILL, &mut met);
                let left = until.saturating_duration_since(Instant::now());
                empty = self.wait_empty(left.min(Duration::from_millis(50)));
            }
        }
        let _ = reap();
        let survivors = if empty {
            vec![]
        } else {
            let left: BTreeSet<u32> = self
                .tasks()
                .into_iter()
                .map(|t| tgid(t).unwrap_or(t))
                .collect();
            left.into_iter()
                .map(|p| (p, tree::stat(p).map_or('?', |s| s.state)))
                .collect()
        };
        Stopped {
            killed: met.len() as u32,
            survivors,
            unseen: false,
            ms: t0.elapsed().as_millis() as u64,
        }
    }

    /// Every process in it stopped now: [`Job::stop`] with no grace, for a caller that started
    /// its own command in it (`procs`) and must leave nothing of it behind (theseus-core's
    /// pre-gate check). Blocking, up to `tree::KILL_WAIT`.
    pub fn kill(&self) -> Stopped {
        self.stop(Duration::ZERO, &mut || tree::Left::Unknown)
    }

    /// Its tasks now, by thread: a threaded cgroup lists no processes.
    fn tasks(&self) -> Vec<u32> {
        fs::read_to_string(self.dir.join("cgroup.threads"))
            .unwrap_or_default()
            .split_whitespace()
            .filter_map(|t| t.parse().ok())
            .collect()
    }

    /// `sig` to each process with a task in it; `met` counts each process
    /// once, by its thread group. A task listed may have ended since, and its
    /// number be another process's: each is signalled through a pidfd, once it
    /// is open and the task still reads as that process's and in this cgroup.
    fn signal(&self, sig: libc::c_int, met: &mut BTreeSet<u32>) {
        for t in self.tasks() {
            let p = tgid(t).unwrap_or(t);
            if met.insert(p) || sig == libc::SIGKILL {
                tree::signal_if(p, sig, || tgid(t) == Some(p) && self.holds(t));
            }
        }
    }

    /// Whether `task` is in this cgroup now, by its own `/proc` entry, which names it by its path from the
    /// cgroup root this process sees: told by the last part, the job's own name.
    fn holds(&self, task: u32) -> bool {
        fs::read_to_string(format!("/proc/{task}/cgroup")).is_ok_and(|s| {
            s.lines()
                .filter_map(|l| l.splitn(3, ':').nth(2))
                .any(|p| Path::new(p).file_name() == self.dir.file_name())
        })
    }

    /// Up to `limit` for `populated 0`, woken by `cgroup.events`, which polls
    /// as changed once read: whether it came.
    fn wait_empty(&self, limit: Duration) -> bool {
        let Ok(mut f) = fs::File::open(self.dir.join("cgroup.events")) else {
            return true;
        };
        let until = Instant::now() + limit;
        loop {
            let mut s = String::new();
            if f.rewind().and_then(|()| f.read_to_string(&mut s)).is_err() {
                return false;
            }
            if s.lines().any(|l| l == "populated 0") {
                return true;
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            let mut p = libc::pollfd {
                fd: f.as_raw_fd(),
                events: libc::POLLPRI,
                revents: 0,
            };
            // SAFETY: one pollfd, for the call's length.
            unsafe { libc::poll(&mut p, 1, left.as_millis().clamp(1, 60_000) as i32) };
        }
    }

    /// Remove it, once its last process has gone; one that is not empty stays,
    /// for the next daemon's `ready` to take.
    pub fn remove(&self) {
        let _ = fs::remove_dir(&self.dir);
    }
}

/// Every process in the cgroup at `dir`, or an error when one could not be told; none where there is no such
/// cgroup.
pub(crate) fn members(dir: &Path) -> io::Result<BTreeSet<u32>> {
    let tasks = match fs::read_to_string(dir.join("cgroup.threads")) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(BTreeSet::new()),
        t => t?,
    };
    let of = |t: &str| t.parse().ok().and_then(tgid);
    tasks
        .split_whitespace()
        .map(|t| of(t).ok_or_else(|| io::Error::other(format!("task {t} could not be read"))))
        .collect()
}

/// A task's thread group: its process.
fn tgid(task: u32) -> Option<u32> {
    fs::read_to_string(format!("/proc/{task}/status"))
        .ok()?
        .lines()
        .find_map(|l| l.strip_prefix("Tgid:")?.trim().parse().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A directory shaped like the daemon's cgroup, with one job's `cpu.stat`.
    #[test]
    fn a_jobs_cpu_time_is_read_from_its_cgroup_by_correlation_id() {
        let dir = tempfile::tempdir().unwrap();
        let job = dir.path().join("job-act_1");
        fs::create_dir(&job).unwrap();
        fs::write(
            job.join("cpu.stat"),
            "usage_usec 1630000000\nuser_usec 1600000000\nsystem_usec 30000000\n",
        )
        .unwrap();
        let jobs = Jobs {
            dir: dir.path().to_path_buf(),
            pids_max: 0,
        };
        assert_eq!(job_cpu_usec_in(&jobs, "act_1"), Some(1_630_000_000));
        assert_eq!(job_cpu_usec_in(&jobs, "act_2"), None);
        // No daemon cgroup is ready in a test: nothing to read.
        assert_eq!(job_cpu_usec("act_1"), None);
    }

    /// The room jobs have is the bound less what cannot be given back: the page
    /// cache's files can, what lives in memory alone (`shmem`) cannot. More held
    /// than allowed is no room, and no bound is no answer.
    #[test]
    fn the_room_for_jobs_counts_no_page_cache() {
        let dir = tempfile::tempdir().unwrap();
        let put = |f: &str, s: &str| fs::write(dir.path().join(f), s).unwrap();
        let jobs = Jobs {
            dir: dir.path().to_path_buf(),
            pids_max: 0,
        };
        put("memory.max", "100\n");
        put("memory.current", "95\n");
        assert_eq!(
            memory_max(&jobs),
            None,
            "a unit's own bound is not the jobs'"
        );
        put("cgroup.subtree_control", "memory pids\n");
        put(
            "memory.stat",
            "anon 20\nfile 60\nkernel 15\nshmem 10\nslab_reclaimable 5\n",
        );
        assert_eq!(
            (memory_max(&jobs), memory_room(&jobs)),
            (Some(100), Some(60))
        );
        put("memory.stat", "anon 90\nfile 0\n");
        put("memory.current", "120\n");
        assert_eq!(memory_room(&jobs), Some(0));
        put("memory.max", "max\n");
        assert_eq!((memory_max(&jobs), memory_room(&jobs)), (None, None));
    }

    /// A task the cgroup listed may have ended, and its number be another process's by the time it is signalled:
    /// one that is not in the job's cgroup is left alone.
    #[test]
    fn a_process_that_is_not_in_the_cgroup_is_never_signalled() {
        let dir = tempfile::tempdir().unwrap();
        let job = Job::make(
            &Jobs {
                dir: dir.path().to_path_buf(),
                pids_max: 0,
            },
            "act_reused",
        )
        .unwrap();
        let mut other = std::process::Command::new("sleep")
            .arg("60")
            .spawn()
            .unwrap();
        fs::write(
            dir.path().join("job-act_reused/cgroup.threads"),
            other.id().to_string(),
        )
        .unwrap();
        job.signal(libc::SIGKILL, &mut BTreeSet::new());
        std::thread::sleep(Duration::from_millis(200));
        let runs = other.try_wait().unwrap().is_none();
        let _ = other.kill();
        let _ = other.wait();
        assert!(runs, "a process outside the job was killed");
    }
}
