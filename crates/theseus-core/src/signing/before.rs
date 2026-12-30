//! The jobs a restart left running, which hold the daemon's preset (review r2's B1): each may hold an
//! older view in which it can reach the agent, so nothing is preset while one runs. That rule has no
//! exception here. What this adds is an end to the ones that have no more business running.
//!
//! A job's wrapper stays for whatever its command left running, and ends that itself at the job's limit
//! (`theseus_kernel::job::run_wrapper_process`). One started by a build from before that rule never does, and on
//! 2026-12-29 a forgotten headless browser kept its wrapper, and so the key locked, for hours. So a wrapper of before is asked to
//! stop what is left of its job, as a cancel asks it, when, and only when, all of this holds:
//!
//! - **its command has ended**: the spool's lingering marker names this very wrapper, and its pid file is
//!   gone, which the wrapper itself arranges once its report is written (a marker alone may be a moment early);
//! - **its limit has passed**, counted from the wrapper's own start;
//! - **it stops its tree itself** at the asking (`catches_sigterm`), and leaves only once nothing of the job is
//!   left. It is never killed: a wrapper killed over its job would let the rest of it escape unseen;
//! - **no key agent of the operator's own view is in it**, which would go with the rest
//!   (`theseus_kernel::job::own_runtime`).
//!
//! A wrapper is told by its command line (its spool, its job) and its start, read again before it is
//! asked, never by a pid alone. Each is asked once.

use std::collections::HashSet;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use theseus_kernel::{job, tree, Spool};

/// The wrappers asked so far, by pid and start.
pub(super) type Asked = Mutex<HashSet<(u32, u64)>>;

/// How far a job of before has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stage {
    /// Its command still runs, as far as can be told.
    Runs,
    /// Its command has ended, and what it left running has the job's limit still to run.
    Left,
    /// The limit has passed too: what is left is ended, if it can be.
    Over,
    /// The limit has passed, and it is not for the daemon to end, or did not end when asked.
    Stays,
}

/// A job wrapper of this daemon's spool that started before the runtime was built.
#[derive(Debug, Clone)]
pub(super) struct Before {
    pub pid: u32,
    /// The wrapper's start, in clock ticks since boot.
    pub start: u64,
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

/// Every job wrapper of `spool` that runs and started before `since`, when the runtime was built: jobs a
/// restart left running (an exec onto a new image included, which keeps the pid), each with the view
/// of the agent the build that started it gave it, or none (review r2's B1).
pub(super) fn found(spool: Option<&Spool>, since: Option<u64>, asked: &Asked) -> Vec<Before> {
    let (Some(spool), Some(since)) = (spool, since) else {
        return Vec::new();
    };
    // A clock that cannot be read ends nobody's time, and hides nobody.
    let now = super::now_ticks().unwrap_or(since);
    let Ok(rd) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    rd.flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .filter_map(|pid| {
            let start = super::started(pid).filter(|s| *s < since)?;
            let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
            wrapper(spool, (pid, start), &cmdline, now, asked)
        })
        .collect()
}

/// The wrapper of `spool` whose pid, start and command line these are, at `now`; none for any other
/// process.
fn wrapper(
    spool: &Spool,
    (pid, start): (u32, u64),
    cmdline: &[u8],
    now: u64,
    asked: &Asked,
) -> Option<Before> {
    let job = match job::job_in_cmdline(cmdline) {
        job::WrapperIdentity::Job(job) if super::wrapper_of(cmdline, spool.dir()) => job,
        _ => return None,
    };
    // SAFETY: sysconf has no preconditions.
    let hz = u64::try_from(unsafe { libc::sysconf(libc::_SC_CLK_TCK) })
        .unwrap_or(100)
        .max(1);
    let ran_ms = now.saturating_sub(start).saturating_mul(1000) / hz;
    let at_ms = theseus_protocol::now_unix_ms().saturating_sub(ran_ms);
    let limit = own_arg(cmdline, "--deadline-ms").and_then(|v| v.parse::<u64>().ok());
    let ended = spool.read_lingering(&job) == Some(pid) && spool.read_pid(&job).is_none();
    let past = limit.is_some_and(|l| ran_ms > l);
    let stage = match (ended, past) {
        (false, _) => Stage::Runs,
        (true, false) => Stage::Left,
        (true, true) if asked.lock().unwrap().contains(&(pid, start)) => Stage::Stays,
        (true, true) if !job::catches_sigterm(pid) || shares_an_agent(pid, cmdline) => Stage::Stays,
        (true, true) => Stage::Over,
    };
    Some(Before {
        pid,
        start,
        job,
        stage,
        at_ms,
        limit_ms: limit.map(|l| at_ms.saturating_add(l)),
    })
}

/// Whether the job holds a key agent that may serve the operator's whole view. A mask that does not read
/// is taken for none.
fn shares_an_agent(pid: u32, cmdline: &[u8]) -> bool {
    let mask = own_arg(cmdline, "--mask").and_then(|m| serde_json::from_str(&m).ok());
    !job::own_runtime(mask.as_ref())
        && tree::descendants(pid)
            .iter()
            .any(|p| job::is_key_agent(p.pid))
}

/// How long a wrapper asked has to end what is left and go: what a cancel gives it.
const WAIT: Duration = job::STOP_GRACE.saturating_add(job::ANSWER_WAIT);

/// The jobs of before that still run ([`found`]), once those whose time is over have been asked to end and
/// given the time to. Empty: the daemon may preset.
pub(super) async fn clear(core: &crate::Core, since: Option<u64>, asked: &Asked) -> Vec<Before> {
    let spool = core.tools.spool.as_ref();
    let look = || theseus_store::blocking(|| found(spool, since, asked));
    let jobs = look();
    let over: Vec<&Before> = jobs.iter().filter(|b| b.stage == Stage::Over).collect();
    let Some(spool) = spool.filter(|_| !over.is_empty()) else {
        return jobs;
    };
    for b in &over {
        asked.lock().unwrap().insert((b.pid, b.start));
        // Still that process, and still that job's wrapper.
        if super::started(b.pid) == Some(b.start)
            && job::holder(b.pid, &b.job) == job::Holder::Wrapper
        {
            job::ask_to_stop(b.pid, job::STOP_GRACE);
        }
    }
    let until = Instant::now() + WAIT;
    while over.iter().any(|b| job::wrapper_alive(b.pid, &b.job)) && Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    for b in over.iter().filter(|b| !job::wrapper_alive(b.pid, &b.job)) {
        // Its answer, which no cancel waits for.
        spool.remove_stop(&b.job);
        if let Ok(Some(a)) = core.kernel.action(&b.job) {
            core.session_rec(&a.session_id)
                .record(&crate::fact::driver::JobsLeft {
                    job: &b.job,
                    by: "the signing key's unlock",
                    approved_by: None,
                });
        }
    }
    look()
}
