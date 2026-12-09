//! A self build's command on the machine (issue 96): the branch's gate, its tests, the planted
//! revert's runs and the install's build, run as the daemon's own user, with the machine's own
//! processes, devices, network and files as any build of the repository sees them, under the light
//! mask (`crate::mask`) the caller gives it and nothing else. It replaces the L1 path these took
//! (`probe_run`'s `run_logged` and `run_with` over a self-build view), whose user and pid
//! namespaces gave the build a picture of the machine that was not the machine's: root's files
//! as the overflow uid, a private process table.
//!
//! The command starts from the calling thread, with no job record and no frame, as a probe's does:
//! the caller waits on a blocking thread. **Where the daemon's cgroup is delegated to it** (the
//! owner's install: a systemd unit with `Delegate=yes`, readied by `cgroup::ready`), the command
//! moves itself into a cgroup of the run's own before its exec, and the end is exact: when the
//! command exits, its limit passes or the daemon's stop asks, every process in that cgroup is
//! stopped (`cgroup::Job::stop`), whatever tree, group, session or environment it left, and the run
//! is not over until the cgroup is empty. A command that cannot be moved there does not start.
//! **Without delegation** (a test, a daemon outside such a unit) the end is found three ways, each a
//! process of the daemon's own user: the command's session (`setsid`), its tree, and a mark every
//! process of it carries in its environment ([`MARK`]); a process that left all three and cleared its
//! environment is not found there. A clocked run's output is read for at most [`DRAIN`] past the
//! end, and then its readers are stopped and their pipes closed, so a process that kept a copy
//! holds nothing of the run's open.
//!
//! A mask that cannot be made is a command that does not start, as for every shell child: there is
//! no run without it.

use std::fs::File;
use std::io::Read;
use std::os::fd::AsFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::children::{self, Kind};
use crate::mask::{Mask, MaskSpec};
use crate::patience::{Cut, Patience};
use crate::probe_run::{Logged, ProbeRun};
use crate::tree::{self, Left};

/// What the stop gives the tree after SIGTERM before it is frozen and killed.
const GRACE: Duration = Duration::from_secs(2);

/// The variable every process of a run carries, its value the run's own: how the end finds a
/// process that left the run's session and tree.
pub const MARK: &str = "THESEUS_RUN_MARK";

/// How long a clocked run's output is read for after the run has ended.
pub const DRAIN: Duration = Duration::from_secs(5);

/// The longest one wait of a clocked run's reader for bytes before it looks at the clock.
const LOOK: Duration = Duration::from_millis(100);

/// A mark no other run of this process has: the pid, the time, a count.
fn mark() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let ns = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!(
        "{}-{ns}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    )
}

/// The mark `env` gives a run as [`MARK`], when it gives one that names nothing but itself: no
/// `=`, no NUL, no `/` (it names the run's cgroup), at most 200 bytes.
fn given_mark(env: &[(String, String)]) -> Option<String> {
    env.iter()
        .rev()
        .find(|(k, _)| k == MARK)
        .map(|(_, v)| v.clone())
        .filter(|v| {
            !v.is_empty()
                && v.len() <= 200
                && !v.contains(['=', '\0', '/'])
                && v != "."
                && v != ".."
        })
}

/// The cgroup a run of `mark` is in, where the daemon's is delegated: its name under the daemon's
/// jobs' cgroup.
pub fn cgroup_name(mark: &str) -> String {
    format!("self-{mark}")
}

/// Which of a command's streams carried more than the bytes kept of it.
pub use crate::probe_run::Cut as Kept;

/// One run: its mark, and its cgroup where the daemon's is delegated.
struct Run {
    mark: String,
    cg: Option<crate::cgroup::Job>,
}

impl Run {
    /// A run of its own mark, in a cgroup of its own when the daemon's is delegated; an error when
    /// the cgroup cannot be made where it should be. The mark is the one `env` gives as [`MARK`]
    /// when it gives one (issue 99: the daemon's watch names the run by it, finds its processes by
    /// it and its cgroup, `self-<mark>`), and a fresh one otherwise.
    fn new(env: &[(String, String)]) -> Result<Self, String> {
        let mark = given_mark(env).unwrap_or_else(mark);
        let cg = match crate::cgroup::ready_jobs() {
            Some(jobs) => Some(
                crate::cgroup::Job::make(jobs, &cgroup_name(&mark))
                    .map_err(|e| format!("the run's cgroup could not be made: {e}"))?,
            ),
            None => None,
        };
        Ok(Self { mark, cg })
    }

    /// Stop every process of the run, `pid` the command's: its cgroup's, all of them; without one,
    /// its tree. With `grace` for SIGTERM first. What it left, in words, when anything.
    fn stop(&self, pid: u32, grace: Duration) -> Option<String> {
        let stopped = match &self.cg {
            Some(cg) => cg.stop(grace, &mut || Left::Unknown),
            None => tree::stop(pid, grace, &mut || Left::Unknown),
        };
        stopped.why()
    }

    /// What is left of the run once its command has ended: its cgroup emptied, its session and
    /// marked processes killed. What outlived that, in words, when anything did: the run is then no
    /// clean end (review r3's B3).
    fn end(&self, pid: u32) -> Option<String> {
        let left = self
            .cg
            .as_ref()
            .and_then(|cg| cg.stop(Duration::ZERO, &mut || Left::Unknown).why());
        end_session(pid, &self.mark);
        left
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        if let Some(cg) = &self.cg {
            cg.remove();
        }
    }
}

/// The command `argv` in `cwd` with `env` as its whole environment, its standard input
/// `/dev/null`, under `mask`, in `run`'s cgroup: started, or why it could not be (the mask, the
/// cgroup, the spawn).
fn start(
    mask: &MaskSpec,
    argv: &[String],
    cwd: &Path,
    (mut env, run): (Vec<(String, String)>, &Run),
    (out, err): (Stdio, Stdio),
) -> Result<Child, String> {
    // With a cgroup of its own, the run sees every cgroup read-only once it is in its own (review
    // r3's B3): the daemon's user owns its delegated cgroups and its session's, so a process of the
    // run could otherwise move itself out of the run's, or make one below it, and outlive the end.
    let mut spec;
    let mask = match &run.cg {
        Some(_) => {
            spec = mask.clone();
            spec.read_only.push(std::path::PathBuf::from(CGROUPS));
            &spec
        }
        None => mask,
    };
    env.retain(|(k, _)| k != MARK);
    env.push((MARK.to_string(), run.mark.clone()));
    let procs = match &run.cg {
        Some(cg) => Some(
            cg.procs()
                .map_err(|e| format!("the run's cgroup could not be opened: {e}"))?,
        ),
        None => None,
    };
    let procs_fd = procs.as_ref().map(std::os::fd::AsRawFd::as_raw_fd);
    let Some(program) = argv.first() else {
        return Err("no command".into());
    };
    let made = Mask::new(mask).map_err(|e| format!("the mask could not be made: {e}"))?;
    let dir = std::ffi::CString::new(cwd.as_os_str().as_bytes())
        .map_err(|_| "the working directory holds a NUL byte".to_string())?;
    let mut command = Command::new(program);
    command
        .args(&argv[1..])
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(err)
        .env_clear()
        .envs(env)
        .current_dir(cwd);
    // SAFETY: setsid, the mask's raw system calls and chdir are async-signal-safe, allocate
    // nothing, and touch only the child.
    unsafe {
        command.pre_exec(move || {
            // Into the run's cgroup first, so nothing it starts is born outside it.
            if let Some(fd) = procs_fd {
                if libc::write(fd, c"0".as_ptr().cast(), 1) != 1 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            if libc::setsid() < 0 {
                return Err(std::io::Error::last_os_error());
            }
            made.apply()
                .map_err(|(_, n)| std::io::Error::from_raw_os_error(n))?;
            // The mask took the working directory again under its covers; this is the caller's.
            if libc::chdir(dir.as_ptr()) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let child = children::spawn(Kind::Owned, || command.spawn(), |c: &Child| Some(c.id()))
        .map_err(|e| format!("the command could not start under the mask: {e}"));
    drop(procs);
    child
}

/// Where the cgroups are, which a run with a cgroup of its own sees read-only.
const CGROUPS: &str = "/sys/fs/cgroup";

/// What the end of a run did, in words, and its exit code.
struct Ended {
    code: Option<i32>,
    signal: Option<i32>,
    cut: Option<Cut>,
    how: String,
    /// What outlived the end, in words: no clean end, whatever the exit code.
    left: Option<String>,
}

/// Wait for `child` under `patience`; at its end, whatever is left of its session is killed. Cut by
/// its limit, or by the daemon's stop (`own_runs`, which lists the run while it goes so its stop can
/// end it and say what it waits for): its tree, then it, then its session.
fn wait(child: &mut Child, patience: &mut Patience, run: &Run) -> Result<Ended, String> {
    let pid = child.id();
    let pidfd = crate::job_wait::pidfd(pid);
    let _listed = crate::own_runs::hold("self-build", pid);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let left = run.end(pid);
                return Ok(Ended {
                    code: status.code(),
                    signal: status.signal(),
                    cut: None,
                    how: format!("exit {status}"),
                    left,
                });
            }
            Ok(None) => {
                // The daemon is stopping: its own run ends, and every process of it with it.
                if let Some(grace) = crate::own_runs::asked() {
                    let left = run.stop(pid, grace);
                    let _ = child.kill();
                    let status = child.wait().ok();
                    let after = run.end(pid);
                    return Ok(Ended {
                        code: status.and_then(|s| s.code()),
                        signal: status.and_then(|s| s.signal()),
                        cut: None,
                        left: after,
                        how: match left {
                            Some(left) => format!("stopped by the daemon's stop, and {left}"),
                            None => "stopped by the daemon's stop".into(),
                        },
                    });
                }
                if let Some(cut) = patience.check() {
                    let left = run.stop(pid, GRACE);
                    let _ = child.kill();
                    let status = child.wait().ok();
                    let after = run.end(pid);
                    let how = match left {
                        Some(left) => format!("its tree was stopped, and {left}"),
                        None => "its tree was stopped".into(),
                    };
                    return Ok(Ended {
                        code: status.and_then(|s| s.code()),
                        signal: status.and_then(|s| s.signal()),
                        cut: Some(cut),
                        how,
                        left: after,
                    });
                }
                let left = patience.sleep();
                match &pidfd {
                    Some(fd) => crate::job_wait::wait(fd.as_fd(), left),
                    None => std::thread::sleep(crate::job_wait::NO_PIDFD_LOOK.min(left)),
                }
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = run.end(pid);
                return Err(format!("the command could not be waited for: {e}"));
            }
        }
    }
}

/// Why a run that ended is no answer of the command's, or none: its limit's words, the daemon's
/// stop, or the signal that ended it.
fn failure(e: &Ended, patience: &Patience) -> Option<String> {
    if let Some(left) = &e.left {
        return Some(format!("the run did not end whole: {left}"));
    }
    if let Some(c) = e.cut {
        return Some(patience.words(c, &e.how));
    }
    if e.how.starts_with("stopped") {
        return Some(e.how.clone());
    }
    e.signal.map(|s| format!("ended by signal {s}"))
}

/// Kill every process of the run still there: the command's process group (its id is the command's
/// pid), every process `/proc` shows in its session (a group of its own made inside it, a test
/// runner's, included), and every process of this user whose environment carries the run's mark.
fn end_session(pid: u32, mark: &str) {
    let Ok(group) = libc::pid_t::try_from(pid) else {
        return;
    };
    // SAFETY: a signal to a process group this code made; ESRCH when none is left.
    unsafe {
        libc::kill(-group, libc::SIGKILL);
    }
    let me = std::process::id();
    for member in in_session(pid)
        .into_iter()
        .chain(marked(mark))
        .filter(|p| *p != me)
    {
        if let Ok(p) = libc::pid_t::try_from(member) {
            // SAFETY: a process of the session this code made; ESRCH when it is gone.
            unsafe {
                libc::kill(p, libc::SIGKILL);
            }
        }
    }
}

/// The processes `/proc` shows whose environment holds `MARK=mark`: those of this user, whose
/// environment it may read.
fn marked(mark: &str) -> Vec<u32> {
    let want = format!("{MARK}={mark}");
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .filter(|pid| {
            std::fs::read(format!("/proc/{pid}/environ"))
                .is_ok_and(|env| env.split(|b| *b == 0).any(|var| var == want.as_bytes()))
        })
        .collect()
}

/// The processes `/proc` shows in session `sid`.
fn in_session(sid: u32) -> Vec<u32> {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .filter(|pid| session_of(*pid) == Some(sid))
        .collect()
}

/// A process's session, from `/proc/<pid>/stat`: the fourth field after the command's name.
fn session_of(pid: u32) -> Option<u32> {
    let s = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    s.get(s.rfind(')')? + 1..)?
        .split_whitespace()
        .nth(3)?
        .parse()
        .ok()
}

/// `argv` on the machine under `mask`, with `env` as its whole environment, its output on `log`,
/// stopped when it has printed nothing for `limit_ms` (with the ceiling past it, as every job's
/// limit is: `patience`). The same answer as `probe_run::run_logged`'s, which it replaces for a self
/// build.
pub fn run_logged(
    mask: &MaskSpec,
    argv: &[String],
    cwd: &Path,
    env: Vec<(String, String)>,
    log: File,
    limit_ms: u64,
) -> Logged {
    let failed = |why: String| Logged {
        code: None,
        timed_out: false,
        failed: Some(why),
        ran_past_limit_ms: None,
        silent_ms: None,
    };
    let (err, sized) = match (log.try_clone(), log.try_clone()) {
        (Ok(e), Ok(s)) => (e, s),
        (Err(e), _) | (_, Err(e)) => {
            return failed(format!("could not open the command's output: {e}"))
        }
    };
    let mut patience = Patience::silence(limit_ms, Instant::now(), move || {
        sized.metadata().map_or(0, |m| m.len())
    });
    let owned = match Run::new(&env) {
        Ok(r) => r,
        Err(why) => return failed(why),
    };
    let mut child = match start(mask, argv, cwd, (env, &owned), (log.into(), err.into())) {
        Ok(c) => c,
        Err(why) => return failed(why),
    };
    let ended = wait(&mut child, &mut patience, &owned);
    let mut detail = serde_json::json!({});
    patience.note(&mut detail);
    match ended {
        Err(why) => failed(why),
        Ok(e) => Logged {
            code: e.code,
            timed_out: e.cut.is_some(),
            failed: failure(&e, &patience),
            ran_past_limit_ms: detail
                .pointer("/ran_past_limit_ms/noticed_at_ms")
                .and_then(|v| v.as_u64()),
            silent_ms: detail["silent_ms"].as_u64(),
        },
    }
}

/// `argv` on the machine under `mask`, bounded by the clock: stopped `limit_ms` after it starts,
/// printing or not. At most `max_bytes` of each stream are kept, and which were cut is said. The
/// same answer as `probe_run::run_with`'s, which it replaces for a self build.
pub fn run_with(
    mask: &MaskSpec,
    argv: &[String],
    (cwd, env): (&Path, Vec<(String, String)>),
    limit_ms: u64,
    max_bytes: usize,
) -> (ProbeRun, Kept) {
    let none = |why: String| {
        let run = ProbeRun {
            code: None,
            stdout: String::new(),
            stderr: String::new(),
            failed: Some(why),
        };
        (run, Kept::default())
    };
    let owned = match Run::new(&env) {
        Ok(r) => r,
        Err(why) => return none(why),
    };
    let started = start(
        mask,
        argv,
        cwd,
        (env, &owned),
        (Stdio::piped(), Stdio::piped()),
    );
    let mut child = match started {
        Ok(c) => c,
        Err(why) => return none(why),
    };
    // Each stream is read as it is written and only its head kept, so a command that prints
    // without end costs its limit and no memory; what was kept is taken at the end, or at most
    // `DRAIN` after it, so a process that kept a copy of a stream holds nothing open.
    let streams = [
        child
            .stdout
            .take()
            .map(|o| File::from(std::os::fd::OwnedFd::from(o))),
        child
            .stderr
            .take()
            .map(|e| File::from(std::os::fd::OwnedFd::from(e))),
    ];
    let until = std::sync::Arc::new(std::sync::Mutex::new(None::<Instant>));
    let readers = streams.map(|s| {
        let kept: Kept1 = std::sync::Arc::default();
        let (into, by) = (kept.clone(), until.clone());
        let reader = std::thread::spawn(move || {
            if let Some(f) = s {
                head(f, max_bytes, &into, &by);
            }
        });
        (kept, reader)
    });
    let mut patience = Patience::clock(limit_ms, Instant::now());
    let ended = wait(&mut child, &mut patience, &owned);
    if let Ok(mut u) = until.lock() {
        *u = Some(Instant::now() + DRAIN);
    }
    // Each reader ends at its stream's end or at `DRAIN` past the run's, whichever is first, and its
    // pipe closes with it: nothing of the run's is left open.
    let [(stdout, out_cut), (stderr, err_cut)] = readers.map(|(kept, reader)| {
        let _ = reader.join();
        let k = kept.lock().map(|k| k.clone()).unwrap_or_default();
        (String::from_utf8_lossy(&k.0).into_owned(), k.1)
    });
    let kept = Kept {
        stdout: out_cut,
        stderr: err_cut,
    };
    let run = match ended {
        Err(why) => ProbeRun {
            code: None,
            stdout,
            stderr,
            failed: Some(why),
        },
        Ok(e) => ProbeRun {
            code: e.code,
            stdout,
            stderr,
            failed: failure(&e, &patience),
        },
    };
    (run, kept)
}

/// What a reader has kept of one stream: its head, and whether the stream carried more.
type Kept1 = std::sync::Arc<std::sync::Mutex<(Vec<u8>, bool)>>;

/// The first `max` bytes a stream carries, kept in `into` as they come, and whether it carried
/// more; the rest is read and dropped until the writer closes, or until the time `until` names once
/// it names one. Each wait for bytes is at most [`LOOK`], so that time is seen.
fn head(
    mut f: File,
    max: usize,
    into: &std::sync::Mutex<(Vec<u8>, bool)>,
    until: &std::sync::Mutex<Option<Instant>>,
) {
    use std::os::fd::AsRawFd;
    let mut chunk = [0u8; 8192];
    loop {
        let due = until.lock().ok().and_then(|u| *u);
        if due.is_some_and(|u| Instant::now() >= u) {
            break;
        }
        let mut p = libc::pollfd {
            fd: f.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one pollfd over this reader's own descriptor, for the call's length.
        if unsafe { libc::poll(&mut p, 1, LOOK.as_millis() as i32) } <= 0 {
            continue;
        }
        match f.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let Ok(mut k) = into.lock() else {
                    break;
                };
                let room = max.saturating_sub(k.0.len());
                k.1 |= n > room;
                k.0.extend_from_slice(&chunk[..n.min(room)]);
            }
        }
    }
}

#[cfg(test)]
mod tests;
