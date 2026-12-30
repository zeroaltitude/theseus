//! The job wrapper's L1 path (M4 17b; design §2.2): the command runs below
//! `theseus_sandbox`'s init, in its own namespaces, over a view built from an
//! empty root, instead of as the wrapper's own child. Nothing falls back: a
//! job that cannot start in L1 fails with the stage and the error, and no
//! part of it runs at L0.
//!
//! The wrapper is the init's parent, so it reaps the init alone: the job's
//! own processes live in the job's pid namespace, and the kernel kills them
//! all when the init exits, so none is ever reparented to the wrapper.

use std::collections::BTreeSet;
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use theseus_sandbox::{Exit, Init, Limits, SandboxChild, Spec, Stdio};

use crate::children::{self, Kind};
use crate::job::{Reap, WrapperArgs, L1};
use crate::job_egress as egress;
use crate::own_runs;
use crate::patience::{Cut, Patience};
use crate::tree::{self, Proc};
use crate::types::{Outcome, Verdict, VerifiedBy};

/// The first words of a failed start's note.
const NOT_STARTED: &str = "the job could not start in L1";

/// The self-test that `theseusd check` runs on demand (theseus-gyin; design
/// §2.2): `/bin/true` in L1 over `l1`'s view, started as a job starts, from
/// the calling thread, which lives until it ends. The completion's `detail`
/// a job would have: its `sandbox` says how the launch went, as a real
/// job's does, and a `/bin/true` that did not succeed is an `error` there.
pub fn self_test(l1: &L1) -> Value {
    let mut env = vec![("PATH".to_string(), "/usr/bin:/bin".to_string())];
    env.extend(std::env::var("HOME").ok().map(|h| ("HOME".to_string(), h)));
    let args = WrapperArgs {
        spool_dir: PathBuf::new(),
        correlation_id: "self-test".into(),
        deadline_ms: 10_000,
        notify_socket: None,
        argv: vec!["/bin/true".into()],
        cwd: Some("/".into()),
        env,
        umask: None,
        redact: vec![],
        output_max_bytes: 0,
        sandbox: None,
        cgroup: None,
        mask: None,
    };
    let null = || -> std::io::Result<OwnedFd> {
        Ok(std::fs::OpenOptions::new()
            .write(true)
            .open("/dev/null")?
            .into())
    };
    let mut detail = json!({});
    match (null(), null()) {
        (Ok(out), Ok(err)) => {
            let (outcome, note) = run(
                &args,
                l1,
                Reap::Command,
                (out, err),
                &mut Patience::clock(args.deadline_ms, Instant::now()),
                &mut detail,
            );
            if outcome != Outcome::Succeeded && detail.pointer("/sandbox/error").is_none() {
                detail["sandbox"]["error"] = json!({"stage": "running /bin/true", "error": note});
            }
        }
        (Err(e), _) | (_, Err(e)) => {
            detail["sandbox"] = json!({"class": "l1",
                "error": {"stage": "opening /dev/null", "error": e.to_string()}});
        }
    }
    detail
}

/// Where the unit keeps all jobs in a group, a cgroup of the job's own there,
/// which its init enters before it runs a thing; one that cannot be made is said.
fn own_group<'a>(
    args: &'a WrapperArgs,
    detail: &mut Value,
) -> Option<(crate::cgroup::Job, &'a crate::cgroup::Jobs)> {
    let jobs = args.cgroup.as_ref()?;
    match crate::cgroup::Job::of_sandbox(jobs, &args.correlation_id)? {
        Ok(job) => Some((job, jobs)),
        Err(e) => {
            detail["group_error"] = json!(e.to_string());
            None
        }
    }
}

/// Runs `args`' command in L1, with its output on `stdout` and `stderr`,
/// until it exits or its deadline kills the whole job. Its outcome and the
/// completion's note; `detail` gets `sandbox` (how it started), and
/// `scratch`, what it wrote there.
pub(crate) fn run(
    args: &WrapperArgs,
    l1: &L1,
    reap: Reap,
    (stdout, stderr): (OwnedFd, OwnedFd),
    patience: &mut Patience,
    detail: &mut Value,
) -> (Outcome, String) {
    let t0 = Instant::now();
    // A wrapper process has the job's environment as its own, as
    // `spawn_detached` set it; in process, it is the arguments'.
    let env = match reap {
        Reap::Command => args.env.clone(),
        Reap::Descendants => std::env::vars().collect(),
    };
    let (mut spec, skipped) = spec(args, l1, env);
    let allow = egress::prepare(&mut spec, l1);
    let mut sandbox = json!({"class": "l1"});
    // The variables its grants gave it, names only, for its result's head.
    if !args.redact.is_empty() {
        let vars: Vec<&str> = args.redact.iter().map(|(var, _)| var.as_str()).collect();
        sandbox["granted"] = json!(vars);
    }
    if !skipped.is_empty() {
        sandbox["skipped"] = json!(skipped);
    }
    // The command is made with the operator's umask, as at L0: the init
    // takes the wrapper's, and the command the init's. Only a wrapper
    // process changes its own; a test's thread leaves its process's alone.
    let old = match (reap, args.umask) {
        (Reap::Descendants, Some(u)) => Some(unsafe { libc::umask(u) }),
        _ => None,
    };
    let group = own_group(args, detail);
    let mut outside = None;
    let start = || {
        theseus_sandbox::spawn_placed(
            &spec,
            &Init::default(),
            Stdio {
                stdin: None,
                stdout,
                stderr,
            },
            |init| outside = group.as_ref().and_then(|(job, _)| job.take(init).err()),
        )
    };
    // A thread that waits for the init itself (the daemon's own probe, not a
    // wrapper's subreaper) is its init's owner: registered as one, under the
    // registry's lock, so the daemon's sweep never takes its exit for an
    // orphan's and its wait fails with `ECHILD` (theseus-1b2zm).
    let spawned = match reap {
        Reap::Command => children::spawn(Kind::Owned, start, |c| Some(c.id())),
        Reap::Descendants => start(),
    };
    if let Some(e) = outside {
        detail["group_error"] = json!(e.to_string());
    }
    if let Some(u) = old {
        unsafe { libc::umask(u) };
    }
    sandbox["start_us"] = json!(t0.elapsed().as_micros() as u64);
    let mut child = match spawned {
        Ok(c) => c,
        Err(e) => {
            if let Some((job, jobs)) = &group {
                crate::job::note_oom(job, jobs, detail);
                job.remove();
            }
            sandbox["error"] = json!({"stage": e.stage, "error": e.error});
            detail["sandbox"] = sandbox;
            return (
                Outcome::Failed,
                format!("{NOT_STARTED}: {e}. It did not run, in L1 or at L0"),
            );
        }
    };
    let started = child.started();
    sandbox["setup_us"] = json!(started.setup_us);
    sandbox["sys"] = json!(started.sys);
    // What the bounded inode walk covered and what it did not, in the words
    // the sandbox makes once (quft-hidden-bind). theseus-core's
    // `sandbox::result_lines` puts it at the head of the job's result; the
    // statement is part of the behaviour, by the owner's word.
    sandbox["residue"] = json!(started.residue.say());
    sandbox["lo"] = json!(started.lo);
    // A limit the init could not set as configured (the process it runs in may not raise
    // its own hard limit) was set as high as it may be: what was asked and what it got, so a
    // job that ran with less than its caps can be seen, and its limit hits are read against
    // the limit it had.
    if !started.lowered.is_empty() {
        sandbox["lowered"] = json!(started.lowered);
    }
    let limits = l1.limits.lowered_by(&started.lowered);
    let proxy = egress::start(&mut child, l1, &allow, detail);
    // A daemon's own run is listed while it goes, so its stop can end it and say what it waits for.
    let _listed =
        matches!(reap, Reap::Command).then(|| own_runs::hold(&args.correlation_id, child.id()));
    let (exit, end) = wait(&mut child, reap, patience);
    // The job has ended, its whole tree with it (a stop included).
    egress::stop(proxy, &allow, detail);
    if let Some((job, jobs)) = &group {
        crate::job::note_oom(job, jobs, detail);
        job.remove();
    }
    // An init a stop could not reap (a process of its namespace in `D`):
    // its handle would wait for it, and the verdict would never be written.
    // It is reparented to the daemon, which reaps it once it ends.
    if exit.is_err() {
        std::mem::forget(child);
    }
    if let End::Stopped(v) | End::TimedOut(v, _) = &end {
        detail["stop"] = serde_json::to_value(v).unwrap_or_default();
    }
    let ended = match (exit, end) {
        (_, End::Stopped(v)) => {
            detail["stopped"] = json!(true);
            (Outcome::Failed, format!("stopped: {}", v.words()))
        }
        (Ok(e), end) => ended(&e, end, patience, &limits, &mut sandbox, detail),
        (Err(e), End::TimedOut(v, cut)) => (
            Outcome::Failed,
            patience.words(cut, &format!("{}: {e}", v.words())),
        ),
        (Err(e), End::Finished) => (Outcome::Unknown, format!("wait: {e}")),
    };
    detail["sandbox"] = sandbox;
    ended
}

/// The spec for `args`' command, and the `ro_paths` skipped because they do
/// not exist (a missing one would fail every job).
fn spec(args: &WrapperArgs, l1: &L1, env: Vec<(String, String)>) -> (Spec, Vec<String>) {
    let cwd = args.cwd.clone().unwrap_or_else(|| PathBuf::from("/"));
    let (argv, line) = crate::job_line::runner(&args.argv);
    let mut spec = Spec::new(argv, cwd);
    spec.home = env
        .iter()
        .find(|(k, _)| k == "HOME")
        .map(|(_, v)| PathBuf::from(v))
        .filter(|h| h.is_absolute() && h.parent().is_some());
    spec.env = env;
    spec.env.extend(line.map(|(k, v)| (k.to_string(), v)));
    let (present, mut missing): (Vec<&PathBuf>, Vec<&PathBuf>) =
        l1.ro_paths.iter().partition(|p| p.exists());
    // A read-write bind that is not a directory is skipped and said, as a
    // read-only one is.
    missing.extend(l1.rw.iter().filter(|p| !p.is_dir()));
    spec.ro_paths = present.into_iter().cloned().collect();
    spec.workspace = l1
        .workspace
        .iter()
        .filter(|p| p.is_dir())
        .cloned()
        .collect();
    spec.rw = l1.rw.iter().filter(|p| p.is_dir()).cloned().collect();
    spec.hidden = l1.hidden.clone();
    spec.limits = l1.limits;
    spec.facilities = l1.facilities;
    let skipped = missing.iter().map(|p| p.display().to_string()).collect();
    (spec, skipped)
}

/// How an L1 job ended: by itself, or stopped, at its deadline or when asked
/// (M4 18a), with the stop's verdict.
enum End {
    Finished,
    TimedOut(Verdict, Cut),
    Stopped(Verdict),
}

/// Waits for the job's end. Past its deadline, or asked to stop, it stops
/// the whole job (`stop`).
fn wait(
    child: &mut SandboxChild,
    reap: Reap,
    patience: &mut Patience,
) -> (std::io::Result<Exit>, End) {
    loop {
        match try_reap(child, reap) {
            Ok(Some(exit)) => return (Ok(exit), End::Finished),
            Err(e) => return (Err(e), End::Finished),
            Ok(None) => {}
        }
        if let (Reap::Descendants, Some(asked)) = (reap, crate::job::stop_asked()) {
            let (exit, v) = stop(child, reap, asked.grace());
            return (exit, End::Stopped(v));
        }
        // The daemon is stopping: its own run ends, and every process of its job with it.
        if let (Reap::Command, Some(grace)) = (reap, own_runs::asked()) {
            let (exit, v) = stop(child, reap, grace);
            return (exit, End::Stopped(v));
        }
        if let Some(cut) = patience.check() {
            // A test's thread kills at once, as it did.
            let grace = match reap {
                Reap::Descendants => crate::job::STOP_GRACE,
                Reap::Command => Duration::ZERO,
            };
            let (exit, v) = stop(child, reap, grace);
            return (exit, End::TimedOut(v, cut));
        }
        // Asleep until the init exits, a stop or a child's exit pokes the
        // wake pipe, or the deadline comes (7.1).
        crate::job_wait::wait(child.pidfd(), patience.sleep());
        #[cfg(debug_assertions)]
        planted_delay();
    }
}

/// A debug build's plant (theseus-1b2zm): `THESEUS_TEST_L1_WAIT_DELAY_MS` holds the
/// wait's next look at its init, so a test can have the daemon's own sweep come
/// first, as a loaded machine does.
#[cfg(debug_assertions)]
fn planted_delay() {
    let ms = std::env::var("THESEUS_TEST_L1_WAIT_DELAY_MS").ok();
    if let Some(ms) = ms.and_then(|v| v.parse().ok()) {
        std::thread::sleep(Duration::from_millis(ms));
    }
}

/// The init's end, if it has ended: a wrapper process reaps every child, a
/// test's thread its own.
fn try_reap(child: &mut SandboxChild, reap: Reap) -> std::io::Result<Option<Exit>> {
    match reap {
        Reap::Command => child.try_wait(),
        Reap::Descendants => reap_init(child),
    }
}

/// Stop the whole job (M4 18a; design §2.3): SIGTERM to its init, which
/// forwards it to the command, and up to `grace` for the job to end; then
/// SIGKILL to the init, whose reap means the kernel has killed its pid
/// namespace: a namespace's init does not finish exiting until every other
/// process of it has. The verdict counts the job's processes, the init and
/// each one below it, found before the stop and as it went, and checks each
/// one gone. The init's end, unless it could not be reaped within the kill's
/// wait.
fn stop(child: &mut SandboxChild, reap: Reap, grace: Duration) -> (std::io::Result<Exit>, Verdict) {
    let t0 = Instant::now();
    let init = child.id();
    let mut met: BTreeSet<Proc> = BTreeSet::new();
    let look = |met: &mut BTreeSet<Proc>| {
        if let Some(s) = tree::stat(init).filter(|s| !matches!(s.state, 'Z' | 'X')) {
            met.insert(Proc {
                pid: init,
                start: s.start,
            });
        }
        met.extend(tree::descendants(init));
    };
    look(&mut met);
    let _ = child.terminate();
    let mut exit = None;
    let until = t0 + grace;
    loop {
        match try_reap(child, reap) {
            Ok(Some(e)) => exit = Some(Ok(e)),
            Err(e) => exit = Some(Err(e)),
            Ok(None) => {}
        }
        if exit.is_some() || Instant::now() >= until {
            break;
        }
        look(&mut met);
        std::thread::sleep(Duration::from_millis(10));
    }
    // The kill: the init's, and with it its pid namespace's.
    if exit.is_none() {
        look(&mut met);
        let _ = child.kill();
    }
    let until = Instant::now() + tree::KILL_WAIT;
    while exit.is_none() && Instant::now() < until {
        match try_reap(child, reap) {
            Ok(Some(e)) => exit = Some(Ok(e)),
            Err(e) => exit = Some(Err(e)),
            Ok(None) => std::thread::sleep(Duration::from_millis(5)),
        }
    }
    let survivors = met.iter().filter(|p| tree::alive(**p)).count() as u32;
    let why = match (survivors, &exit) {
        (0, Some(Ok(_))) => None,
        (0, _) => Some("its init was not reaped".to_string()),
        (n, _) => Some(format!(
            "{} of the job outlived the kill",
            if n == 1 {
                "1 process".to_string()
            } else {
                format!("{n} processes")
            }
        )),
    };
    let v = Verdict {
        verified_by: VerifiedBy::Pidns,
        killed: Some(met.len() as u32),
        survivors: Some(survivors),
        scope: Some("namespace".into()),
        ms: t0.elapsed().as_millis() as u64,
        why,
    };
    let exit = exit.unwrap_or_else(|| Err(std::io::Error::other("its init was not reaped")));
    (exit, v)
}

/// A subreaper's wait: every child that has exited is reaped, and the
/// init's status read when it is one of them.
fn reap_init(child: &mut SandboxChild) -> std::io::Result<Option<Exit>> {
    let init = child.id() as libc::pid_t;
    let mut found = None;
    loop {
        let mut status = 0;
        match unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) } {
            0 => return Ok(found),
            -1 => {
                let e = std::io::Error::last_os_error();
                match e.raw_os_error() {
                    Some(libc::EINTR) => {}
                    Some(libc::ECHILD) if found.is_some() => return Ok(found),
                    _ => return Err(e),
                }
            }
            pid if pid == init => found = Some(child.reaped(status)),
            _ => {}
        }
    }
}

/// The limits a job reached, as its end shows them (theseus-zupk): `output_mb`
/// when the command was killed by `SIGXFSZ`, and `scratch_mb` when what its
/// writes to the workspace occupy on the scratch tmpfs has reached the limit
/// (`Scratch.allocated`, which counts pages, not file sizes, as the tmpfs
/// does). Not observed, and never reported: the process limit (L1 has no
/// cgroup, and a refused fork leaves nothing at exit), and a write that filled
/// `/tmp`, `/dev/shm` or HOME, which are not in the scratch report.
fn limit_hits(e: &Exit, limits: &Limits) -> Vec<Value> {
    let mut hits = Vec::new();
    if e.output_capped {
        hits.push(json!({"limit": "output_mb", "max_mb": limits.output_mb}));
    }
    let scratch = limits.scratch_mb.saturating_mul(1 << 20);
    if e.scratch.as_ref().is_some_and(|s| s.allocated >= scratch) {
        hits.push(json!({"limit": "scratch_mb", "max_mb": limits.scratch_mb}));
    }
    hits
}

/// How the job ended, into `detail` as an L0 job's end goes, with its
/// scratch summary: its outcome and the note.
fn ended(
    e: &Exit,
    end: End,
    patience: &Patience,
    limits: &Limits,
    sandbox: &mut Value,
    detail: &mut Value,
) -> (Outcome, String) {
    detail["exit_code"] = json!(e.code);
    detail["signal"] = json!(e.signal.or(e.init_signal));
    if e.output_capped {
        sandbox["output_capped"] = json!(true);
    }
    if let Some(s) = &e.scratch {
        detail["scratch"] = json!({"files": s.files, "bytes": s.bytes, "removed": s.removed,
            "paths": s.paths, "summary": s.summary()});
    }
    let hits = limit_hits(e, limits);
    if !hits.is_empty() {
        sandbox["limit_hits"] = json!(hits);
    }
    if let End::TimedOut(v, cut) = &end {
        detail["timed_out"] = json!(true);
        return (
            Outcome::Failed,
            patience.words(*cut, &format!("the whole job was stopped ({})", v.words())),
        );
    }
    match (e.code, e.signal.or(e.init_signal)) {
        (Some(0), _) => (Outcome::Succeeded, "exit status: 0".into()),
        (Some(c), _) => (Outcome::Failed, format!("exit status: {c}")),
        (None, Some(s)) => (Outcome::Failed, format!("signal: {s}")),
        (None, None) => (Outcome::Failed, "it ended with no status".into()),
    }
}

#[cfg(test)]
mod tests {
    use theseus_sandbox::Scratch;

    use super::*;

    fn exit(output_capped: bool, allocated: Option<u64>) -> Exit {
        Exit {
            code: None,
            signal: None,
            init_signal: None,
            output_capped,
            scratch: allocated.map(|allocated| Scratch {
                // A sparse file's size is beyond any limit and says nothing.
                bytes: 10 << 20,
                allocated,
                ..Scratch::default()
            }),
        }
    }

    fn hits(e: &Exit) -> Vec<(String, u64)> {
        let limits = Limits {
            scratch_mb: 4,
            output_mb: 2,
            ..Limits::default()
        };
        limit_hits(e, &limits)
            .iter()
            .map(|h| {
                (
                    h["limit"].as_str().unwrap().into(),
                    h["max_mb"].as_u64().unwrap(),
                )
            })
            .collect()
    }

    /// A job ends having reached the limits its end shows (theseus-zupk): the
    /// file-size limit when it was killed by `SIGXFSZ`, and the scratch limit
    /// when what it wrote there occupies the whole of it, whatever the files'
    /// sizes say; nothing otherwise, and a job that left no scratch report is
    /// not said to have hit one.
    #[test]
    fn a_job_that_ended_at_a_limit_says_which() {
        let mb = 1 << 20;
        assert_eq!(hits(&exit(true, None)), [("output_mb".into(), 2)]);
        assert_eq!(hits(&exit(false, Some(4 * mb))), [("scratch_mb".into(), 4)]);
        assert_eq!(
            hits(&exit(true, Some(4 * mb))),
            [("output_mb".into(), 2), ("scratch_mb".into(), 4)]
        );
        assert!(
            hits(&exit(false, Some(0))).is_empty(),
            "a 10 MB sparse file occupies nothing"
        );
        assert!(hits(&exit(false, Some(4 * mb - 4096))).is_empty());
        assert!(hits(&exit(false, None)).is_empty());
    }
}
