//! The daemon's own cgroup, found and readied for its jobs after serving
//! (theseus-a5nv): each L0 job then gets a cgroup of its own, with a process
//! cap and an exact stop (`theseus_kernel::cgroup`). Only a cgroup systemd
//! delegated to the daemon (`Delegate=yes`, as `theseusd install` writes) is
//! touched, and only systemd can say it is: the daemon asks it once. Where the
//! unit also says `DelegateSubgroup=` (systemd 254), all jobs share a group
//! beside the daemon's own, with a bound on their memory (build 313). Health's
//! `cgroup` phase holds the answer, `delegated`, or what jobs fall back to and
//! why; until it is ready, a job stops by its process tree.

use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::json;
use theseus_kernel::cgroup::{self, Jobs};
use theseus_kernel::children::{self, Kind};

use crate::startup::StartupLog;

/// Ready the group of all jobs before anything is served, where the unit keeps
/// one (`DelegateSubgroup=`): a job started in the first moments would be in the
/// daemon's own cgroup for as long as it runs, under no bound. A few writes to
/// cgroupfs, and only there. What does not work is said, and left to
/// `find_after_serving`, which asks systemd.
pub fn ready_group_at_start(pids_max: u64, memory_percent: u64) {
    let Ok(own) = cgroup::own() else { return };
    let Some(unit) = unit_dir(&own).filter(|u| *u != own) else {
        return;
    };
    let readied = match is_units_own() {
        true => cgroup::ready_group(unit, &own, pids_max, share(memory_percent)).map(drop),
        false => Err(std::io::Error::other(
            "systemd did not start this process itself (SYSTEMD_EXEC_PID)",
        )),
    };
    if let Err(e) = readied {
        tracing::warn!(error = %e, unit = %unit.display(),
            "the group of all jobs could not be readied at the start: a job started before it is has no cgroup and no memory bound");
    }
}

/// Whether this is the process systemd started for its unit: it gives that one its own pid (systemd 248), which an exec in
/// place keeps. What the daemon starts, a scratch one in a terminal say, has the word too, and another pid. In a leaf below
/// its unit systemd puts that process only where the unit is delegated. The mark it leaves on a delegated cgroup
/// (`user.delegate`) says nothing here: only the system's manager sets it, never a user's.
fn is_units_own() -> bool {
    exec_pid().is_some_and(|p| p == std::process::id().to_string())
}

fn exec_pid() -> Option<String> {
    std::env::var("SYSTEMD_EXEC_PID").ok()
}

/// Ask, as long after serving as the index tender waits to start, so no
/// daemon that lives a moment, as each of the lifecycle bench's does, spawns
/// `systemctl` beside its measured stop; and ready the cgroup if it is
/// delegated. Each job gets `pids_max` (`[tools] job_pids_max`), and all of
/// them together, in a group of their own, `memory_percent` of this machine's
/// memory (`[tools] jobs_memory_percent`).
pub fn find_after_serving(log: Arc<StartupLog>, pids_max: u64, memory_percent: u64) {
    tokio::spawn(async move {
        tokio::time::sleep(crate::tender::START_AFTER).await;
        let phase = log.begin("cgroup", true, Instant::now());
        let detail = match find(pids_max, memory_percent).await {
            Ok(jobs) => json!({"state": "delegated", "dir": jobs.dir, "pids_max": jobs.pids_max,
                "memory_max": cgroup::memory_max(&jobs)}),
            Err(why) => json!({"state": "none", "why": why}),
        };
        log.end(phase, detail);
    });
}

/// The unit's cgroup for a daemon whose own is `own`: that one, or its parent's
/// where the unit's `DelegateSubgroup=` put the daemon in a leaf.
fn unit_dir(own: &Path) -> Option<&Path> {
    own.ancestors().take(2).find(|d| {
        d.extension()
            .is_some_and(|x| x == "service" || x == "scope")
    })
}

/// `percent` of this machine's memory, in bytes; 0, no bound, where it cannot be read.
fn share(percent: u64) -> u64 {
    std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|t| theseus_tools::sys::parse_meminfo(&t))
        .map_or(0, |m| m.total / 100 * percent)
}

async fn find(pids_max: u64, memory_percent: u64) -> Result<Jobs, String> {
    // The group of all jobs, readied at the start.
    if let Some(jobs) = cgroup::ready_jobs() {
        return Ok(jobs.clone());
    }
    let own = cgroup::own().map_err(|e| format!("no cgroup v2 here ({e})"))?;
    let dir = unit_dir(&own).unwrap_or(&own).to_path_buf();
    let unit = dir
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|u| u.ends_with(".service") || u.ends_with(".scope"))
        .ok_or_else(|| {
            format!(
                "the daemon runs in {}, not in a unit of its own (`theseusd install --user` makes one)",
                dir.display()
            )
        })?
        .to_string();
    // A scratch daemon in a terminal of the real one's stands in that one's unit, whose jobs' group is not its to take. A
    // scope is no matter of this: systemd starts no process for one, so the word there is its shell's.
    if let Some(pid) = exec_pid().filter(|_| unit.ends_with(".service") && !is_units_own()) {
        return Err(format!(
            "{unit} is another process's ({pid}, SYSTEMD_EXEC_PID): its jobs' group is not this daemon's"
        ));
    }
    let delegate = delegate(&unit, dir.to_string_lossy().contains("/user@")).await?;
    if delegate != "yes" {
        return Err(format!(
            "{unit} is not delegated (Delegate={delegate}): its unit needs Delegate=yes, as `theseusd \
             install` writes"
        ));
    }
    let at = dir.display().to_string();
    tokio::task::spawn_blocking(move || {
        if own != dir {
            return cgroup::ready_group(&dir, &own, pids_max, share(memory_percent));
        }
        let jobs = Jobs { dir, pids_max };
        cgroup::ready(jobs.clone()).map(|()| jobs)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| format!("readying {at} for jobs: {e}"))
}

/// systemd's `Delegate` for `unit`, by `systemctl [--user] show`.
async fn delegate(unit: &str, user: bool) -> Result<String, String> {
    let mut cmd = tokio::process::Command::new("systemctl");
    if user {
        cmd.arg("--user");
    }
    cmd.args(["show", "--property=Delegate", "--value", unit])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let child = children::spawn(Kind::Owned, || cmd.spawn(), tokio::process::Child::id)
        .map_err(|e| format!("could not ask systemd about {unit}: {e}"))?;
    let out = tokio::time::timeout(Duration::from_secs(5), child.wait_with_output())
        .await
        .map_err(|_| format!("systemd gave no answer about {unit} in 5 s"))?
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!(
            "`systemctl show {unit}` exited with {}",
            out.status
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The unit is found from the daemon's own cgroup, and from the leaf below it
    /// that `DelegateSubgroup=` names; never from further down, and never the user
    /// manager's for a daemon a shell started.
    #[test]
    fn the_unit_is_the_daemons_own_cgroup_or_the_one_above() {
        let app = "/sys/fs/cgroup/user.slice/user@1000.service/app.slice";
        let of = |p: &str| unit_dir(Path::new(p)).map(|d| d.display().to_string());
        let unit = format!("{app}/theseusd.service");
        assert_eq!(of(&unit), Some(unit.clone()));
        assert_eq!(of(&format!("{unit}/daemon")), Some(unit.clone()));
        assert_eq!(of(&format!("{unit}/jobs/job-act_1")), None);
        assert_eq!(of(&format!("{app}/herdr")), None);
    }
}
