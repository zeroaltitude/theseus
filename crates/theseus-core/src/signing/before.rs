//! The jobs a restart left running, which hold the daemon's preset (review r2's B1): each may hold an
//! older view in which it can reach the agent, so nothing is preset while one runs. That rule has no
//! exception here: a look that fails refuses the preset, and a job once found holds it until its wrapper is
//! known to have gone. What this adds is an end to the ones that have no more business running.
//!
//! A job's wrapper stays for whatever its command left running, and ends that itself at the job's limit
//! (`theseus_kernel::job::run_wrapper_process`). One started by a build from before that rule never does, and on
//! 2026-12-29 a forgotten headless browser kept its wrapper, and so the key locked, for hours. So a wrapper of
//! before is asked to stop what is left of its job when, and only when, all of this holds:
//!
//! - **its command has ended**, by the job's report as the daemon took it into its record: made by this very wrapper
//!   (its producer names the pid), and naming how the command it waited for exited, which a wrapper writes of no
//!   other end. The spool must say the same: its lingering marker names the wrapper, and its pid file is gone.
//!   (Whoever can forge both runs as the daemon's user, and could signal the wrapper himself);
//! - **its limit has passed**, counted from the wrapper's own start;
//! - **the job's runtime directory was its own** (`theseus_kernel::job::own_runtime`): a job in the operator's
//!   view may hold the key agent all of it uses, which the stop would take along;
//! - **it stops its tree itself** at the asking (`catches_sigterm`), and leaves only once nothing of the job is
//!   left. It is never killed: a wrapper killed over its job would let the rest of it escape unseen.
//!
//! A wrapper is told by its command line (its spool, its job) and its start, and asked through a pidfd checked
//! against both, never by a pid alone. Each is asked once, by a plain SIGTERM, which leaves no verdict in the
//! spool for a cancel to mistake for its own.

use std::collections::HashSet;
use std::os::fd::OwnedFd;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use theseus_kernel::{job, tree, Completion, Outcome, Spool};
use theseus_store::Store as _;

/// The wrappers asked so far.
pub(super) type Asked = Mutex<HashSet<tree::Proc>>;

/// How far a job of before has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stage {
    /// Its command still runs, as far as is proven.
    Runs,
    /// Its command has ended, and what it left running has the job's limit still to run.
    Left,
    /// The limit has passed too: what is left is to be asked to end.
    Over,
    /// The limit has passed, and it is not for the daemon to end, or not proven over, or did not end when asked.
    Stays,
}

/// A job wrapper of this daemon's spool that started before the runtime was built.
#[derive(Debug, Clone)]
pub(super) struct Before {
    pub proc: tree::Proc,
    /// The job's id, or `?` for one no daemon gives.
    pub job: String,
    pub stage: Stage,
    /// When it started, and when its limit is up, on the wall's clock.
    pub at_ms: u64,
    pub limit_ms: Option<u64>,
}

/// The value of the wrapper's own argument `name` (those before `--`).
fn own_arg(cmdline: &[u8], name: &str) -> Option<String> {
    let own: Vec<&[u8]> = cmdline
        .split(|&b| b == 0)
        .take_while(|a| *a != b"--")
        .collect();
    own.windows(2)
        .find(|w| w[0] == name.as_bytes())
        .map(|w| String::from_utf8_lossy(w[1]).into_owned())
}

/// Whether `id` is one a daemon gives: it names files of the spool, so nothing else is looked up by it.
fn is_job_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// `/proc/<pid>/<file>`: none when the process is gone, or is another user's, whose no job's wrapper is; an
/// error when it could not be told.
fn proc_file(pid: u32, file: &str) -> Result<Option<Vec<u8>>, String> {
    match std::fs::read(format!("/proc/{pid}/{file}")) {
        Ok(b) => Ok(Some(b)),
        Err(e)
            if matches!(
                e.raw_os_error(),
                Some(libc::ENOENT | libc::ESRCH | libc::EACCES | libc::EPERM)
            ) =>
        {
            use std::os::unix::fs::MetadataExt;
            // SAFETY: geteuid cannot fail.
            let me = unsafe { libc::geteuid() };
            let mine = std::fs::metadata(format!("/proc/{pid}")).is_ok_and(|m| m.uid() == me);
            match e.kind() == std::io::ErrorKind::PermissionDenied && mine {
                false => Ok(None),
                true => Err(format!(
                    "process {pid} of this user's could not be read: {e}"
                )),
            }
        }
        Err(e) => Err(format!(
            "the jobs of before the last restart could not be looked for (process {pid}: {e})"
        )),
    }
}

/// Every job wrapper of this daemon's spool that runs and started before `since`, when the runtime was built:
/// jobs a restart left running (an exec onto a new image included, which keeps the pid), each with the view of
/// the agent the build that started it gave it, or none (review r2's B1). An error when a look failed.
pub(super) fn found(
    core: &crate::Core,
    since: Option<u64>,
    asked: &Asked,
) -> Result<Vec<Before>, String> {
    let Some(spool) = core.tools.spool.as_ref() else {
        return Ok(Vec::new());
    };
    let since = since
        .ok_or("when this daemon started could not be read, so no job of before can be told")?;
    // A clock that cannot be read ends nobody's time, and hides nobody.
    let now = super::now_ticks().unwrap_or(since);
    let failed = |e| format!("the jobs of before the last restart could not be looked for: {e}");
    let mut out: Vec<Before> = Vec::new();
    for e in std::fs::read_dir("/proc").map_err(failed)? {
        let name = e.map_err(failed)?.file_name();
        let Some(pid) = name.to_str().and_then(|n| n.parse::<u32>().ok()) else {
            continue;
        };
        let Some(stat) = proc_file(pid, "stat")? else {
            continue;
        };
        if start_in(&stat).is_some_and(|s| s >= since) {
            continue;
        }
        let Some(cmdline) = proc_file(pid, "cmdline")? else {
            continue;
        };
        if !super::wrapper_of(&cmdline, spool.dir()) {
            continue;
        }
        let start = start_in(&stat).ok_or_else(|| {
            format!("the start of process {pid}, a job's wrapper, could not be read")
        })?;
        let proc = tree::Proc { pid, start };
        out.push(wrapper(core, spool, proc, &cmdline, now, asked));
    }
    // One the spool names whose command line said nothing yet (its exec, or a read cut short).
    for (job, pid) in spool.running() {
        let start = super::started(pid).filter(|s| *s < since);
        let Some(start) = start.filter(|_| out.iter().all(|b| b.proc.pid != pid)) else {
            continue;
        };
        if job::wrapper_alive(pid, &job) {
            let line = [
                b"theseusd\0job-wrapper\0--correlation-id\0",
                job.as_bytes(),
                b"\0--\0",
            ]
            .concat();
            let proc = tree::Proc { pid, start };
            out.push(wrapper(core, spool, proc, &line, now, asked));
        }
    }
    Ok(out)
}

/// The start in a `/proc/<pid>/stat`, as [`super::started`] reads it.
fn start_in(stat: &[u8]) -> Option<u64> {
    let text = String::from_utf8_lossy(stat);
    text.get(text.rfind(')')? + 1..)?
        .split_whitespace()
        .nth(19)?
        .parse()
        .ok()
}

/// The wrapper `proc` of `spool`, whose command line is `cmdline`, as it stands at `now`.
fn wrapper(
    core: &crate::Core,
    spool: &Spool,
    proc: tree::Proc,
    cmdline: &[u8],
    now: u64,
    asked: &Asked,
) -> Before {
    let job = own_arg(cmdline, "--correlation-id").filter(|j| is_job_id(j));
    // SAFETY: sysconf has no preconditions.
    let hz = u64::try_from(unsafe { libc::sysconf(libc::_SC_CLK_TCK) })
        .unwrap_or(100)
        .max(1);
    let ran_ms = now.saturating_sub(proc.start).saturating_mul(1000) / hz;
    let at_ms = theseus_protocol::now_unix_ms().saturating_sub(ran_ms);
    let limit = own_arg(cmdline, "--deadline-ms").and_then(|v| v.parse::<u64>().ok());
    let lingers = job.as_deref().is_some_and(|j| lingers(spool, j, proc.pid));
    let past = limit.is_some_and(|l| ran_ms > l);
    let stage = match (lingers, past) {
        (false, _) => Stage::Runs,
        (true, false) => Stage::Left,
        // It says its command ended, and the record does not: somebody must look.
        (true, true) if !job.as_deref().is_some_and(|j| reported(core, j, proc.pid)) => {
            Stage::Stays
        }
        (true, true) => {
            let mask = own_arg(cmdline, "--mask").and_then(|m| serde_json::from_str(&m).ok());
            let ours = !asked.lock().unwrap().contains(&proc)
                && job::own_runtime(mask.as_ref())
                && job::catches_sigterm(proc.pid);
            match ours {
                true => Stage::Over,
                false => Stage::Stays,
            }
        }
    };
    Before {
        proc,
        job: job.unwrap_or_else(|| "?".into()),
        stage,
        at_ms,
        limit_ms: limit.map(|l| at_ms.saturating_add(l)),
    }
}

/// Whether the record holds job `job`'s own report, made by the wrapper `pid`, of a command that exited. A
/// report of any other end (its limit, a stop, a spawn that failed) names no exit.
fn reported(core: &crate::Core, job: &str, pid: u32) -> bool {
    let kind = theseus_store::kinds::COMPLETION;
    let record = core.store.inner().latest_by_key(kind, job);
    record
        .ok()
        .flatten()
        .and_then(|r| r.decode::<Completion>().ok())
        .filter(|c| c.outcome != Outcome::Unknown && c.producer == format!("wrapper:{pid}"))
        .and_then(|c| c.detail)
        .is_some_and(|d| d["exit_code"].is_i64() || d["signal"].is_i64())
}

/// Whether the spool says its command has ended: the wrapper `pid` lingers, and has no pid file.
fn lingers(spool: &Spool, job: &str, pid: u32) -> bool {
    let gone = |e: std::io::Error| e.kind() == std::io::ErrorKind::NotFound;
    spool.read_lingering(job) == Some(pid)
        && std::fs::symlink_metadata(spool.dir().join("pids").join(job)).is_err_and(gone)
}

/// How long a wrapper asked has to end what is left and go: what a cancel gives it.
const WAIT: Duration = job::STOP_GRACE.saturating_add(job::ANSWER_WAIT);

/// Ask the wrapper `b` to stop what is left of its job, once: its pidfd, or none when nothing was sent.
fn ask(b: &Before, asked: &Asked) -> Option<OwnedFd> {
    let same = job::holder(b.proc.pid, &b.job) == job::Holder::Wrapper;
    let fd = same.then(|| tree::signal_through_pidfd(b.proc, libc::SIGTERM))??;
    asked.lock().unwrap().insert(b.proc);
    Some(fd)
}

/// The jobs of before that hold the preset ([`found`]), once those whose time is over have been asked to end
/// and given the time to. Empty: the daemon may preset. One that was found and not seen to go is in it,
/// whatever a later look finds.
pub(super) async fn clear(
    core: &crate::Core,
    since: Option<u64>,
    asked: &Asked,
) -> Result<Vec<Before>, String> {
    let look = || theseus_store::blocking(|| found(core, since, asked));
    let (over, mut hold): (Vec<Before>, Vec<Before>) =
        look()?.into_iter().partition(|b| b.stage == Stage::Over);
    if over.is_empty() {
        return Ok(hold);
    }
    let over: Vec<(Before, Option<OwnedFd>)> = theseus_store::blocking(|| {
        let asked_now = |b: Before| {
            let fd = ask(&b, asked);
            (b, fd)
        };
        over.into_iter().map(asked_now).collect()
    });
    let goes = |fd: &Option<OwnedFd>| fd.as_ref().is_some_and(tree::exited);
    let until = Instant::now() + WAIT;
    while over.iter().any(|(_, fd)| fd.is_some() && !goes(fd)) && Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let (gone, stay): (Vec<_>, Vec<_>) = over.into_iter().partition(|(_, fd)| goes(fd));
    theseus_store::blocking(|| gone.iter().for_each(|(b, _)| say(core, b)));
    hold.extend(stay.into_iter().map(|(b, _)| Before {
        stage: Stage::Stays,
        ..b
    }));
    match hold.is_empty() {
        // One the first look missed is still seen.
        true => look(),
        false => Ok(hold),
    }
}

/// What was ended, in its session's record.
fn say(core: &crate::Core, b: &Before) {
    if let Ok(Some(a)) = core.kernel.action(&b.job) {
        core.session_rec(&a.session_id)
            .record(&crate::fact::driver::JobsLeft {
                job: &b.job,
                by: "the signing key's unlock",
                approved_by: None,
            });
    }
}
