//! A cancel verified per backend, at L0 (M4 18a; theseus-hcc), in real
//! processes. A job's wrapper, run from this binary as the daemon runs
//! `theseusd job-wrapper`, stops its whole tree at a cancel and at its
//! deadline, a `setsid` descendant included, and says how it knows. A wrapper
//! from before 18a is stopped by its process group, as before, and one that
//! never answers outlives the kill of its group, the cancel uncertain. A SIGTERM
//! any of the wrapper's threads takes wakes its wait at once (7.1). Each case
//! ends with a scan of `/proc` for its own marker, so a process the stop
//! missed fails it.
//!
//! A test binary of its own (`harness = false`): it re-execs itself as the
//! wrapper, and as the stand-ins for an older wrapper and a deaf one.

use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::time::{Duration, Instant};

use theseus_kernel::job::{self, WrapperArgs};
use theseus_kernel::{children, Outcome, Spool, VerifiedBy};

/// The role a re-exec of this binary as a wrapper plays: absent, the real
/// wrapper; `old`, one from before 18a, which dies at the first SIGTERM;
/// `deaf`, one that catches SIGTERM and never answers.
const ROLE: &str = "THESEUS_TREE_TEST_ROLE";

struct Case {
    name: &'static str,
    run: fn() -> Result<(), String>,
}

const CASES: &[Case] = &[
    Case {
        name: "a_cancel_stops_every_process_of_the_tree_a_setsid_one_too",
        run: cancel_stops_the_tree,
    },
    Case {
        name: "the_deadline_stops_the_whole_tree_too",
        run: deadline_stops_the_tree,
    },
    Case {
        name: "an_older_wrapper_is_stopped_by_its_process_group_as_before",
        run: older_wrapper_by_group,
    },
    Case {
        name: "a_wrapper_that_never_answers_loses_its_group_and_stays_and_is_uncertain",
        run: deaf_wrapper_uncertain,
    },
    Case {
        name: "a_plain_sigterm_stops_the_tree_and_the_wrapper_still_ends_by_it",
        run: plain_sigterm,
    },
    Case {
        name: "a_sigterm_another_thread_takes_still_wakes_the_wrappers_wait_at_once",
        run: sigterm_on_another_thread,
    },
];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some(job::WRAPPER_MODE) {
        let wa =
            job::parse_wrapper_args(args[1..].iter().cloned()).expect("the wrapper's arguments");
        match std::env::var(ROLE).as_deref() {
            Ok("old") => stand_in(&wa, false),
            Ok("deaf") => stand_in(&wa, true),
            _ => {
                job::run_wrapper_process(&wa).expect("the wrapper");
                std::process::exit(0)
            }
        }
    }
    let has = |flag: &str| args.iter().any(|a| a == flag);
    let filters: Vec<&str> = args
        .iter()
        .filter(|a| !a.starts_with('-') && *a != "terse")
        .map(String::as_str)
        .collect();
    let chosen: Vec<&Case> = CASES
        .iter()
        .filter(|c| {
            filters.is_empty()
                || filters.iter().any(|f| {
                    if has("--exact") {
                        c.name == *f
                    } else {
                        c.name.contains(f)
                    }
                })
        })
        .collect();
    if has("--list") {
        if !has("--ignored") {
            for c in &chosen {
                println!("{}: test", c.name);
            }
        }
        std::process::exit(0);
    }
    let mut failed = 0;
    for c in &chosen {
        let t = Instant::now();
        match (c.run)() {
            Ok(()) => println!("test {} ... ok ({} ms)", c.name, t.elapsed().as_millis()),
            Err(e) => {
                failed += 1;
                println!("test {} ... FAILED\n{e}", c.name);
            }
        }
    }
    println!(
        "test result: {}. {} passed; {failed} failed",
        if failed == 0 { "ok" } else { "FAILED" },
        chosen.len() - failed
    );
    std::process::exit(if failed == 0 { 0 } else { 101 })
}

/// A wrapper from before 18a, or a deaf one: a subreaper that runs the
/// command in its own process group and waits for every child. The older
/// one dies at the first SIGTERM; the deaf one catches it and does nothing.
/// Each leads its own session, as the daemon that started an older wrapper
/// made it (by `pre_exec`, before theseus-ypqg).
fn stand_in(wa: &WrapperArgs, deaf: bool) -> ! {
    extern "C" fn ignore(_: libc::c_int) {}
    // SAFETY: its own session, a subreaper, and for the deaf one a handler
    // that does nothing.
    unsafe {
        libc::setsid();
        libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0);
        if deaf {
            libc::signal(libc::SIGTERM, ignore as *const () as libc::sighandler_t);
        }
    }
    let mut cmd = std::process::Command::new(&wa.argv[0]);
    cmd.args(&wa.argv[1..]);
    if let Some(c) = &wa.cwd {
        cmd.current_dir(c);
    }
    // Reaped below, with every orphan, by `waitpid(-1)`, as a wrapper reaps.
    #[expect(clippy::zombie_processes, reason = "the loop below reaps it")]
    let _child = cmd.spawn().expect("the command");
    loop {
        let mut status = 0;
        if unsafe { libc::waitpid(-1, &mut status, 0) } == -1
            && std::io::Error::last_os_error().raw_os_error() != Some(libc::EINTR)
        {
            std::process::exit(0);
        }
    }
}

/// A job's directory, its spool, and the wrappers it started.
struct Rig {
    dir: tempfile::TempDir,
    spool: Spool,
}

impl Rig {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("a temp dir");
        let spool = Spool::open(&dir.path().join("spool")).expect("the spool");
        Self { dir, spool }
    }

    /// Start `sh -c script` under a wrapper of `role`, as the daemon starts a
    /// job: detached, its own session, its pid in the spool.
    fn start(&self, id: &str, script: &str, deadline_ms: u64, role: Option<&str>) -> u32 {
        let mut env = vec![(
            "PATH".to_string(),
            std::env::var("PATH").unwrap_or_default(),
        )];
        env.extend(role.map(|r| (ROLE.to_string(), r.to_string())));
        let args = WrapperArgs {
            spool_dir: self.spool.dir().to_path_buf(),
            correlation_id: id.into(),
            deadline_ms,
            notify_socket: None,
            argv: vec!["sh".into(), "-c".into(), script.into()],
            cwd: Some(self.dir.path().to_path_buf()),
            env,
            umask: None,
            redact: vec![],
            output_max_bytes: job::DEFAULT_OUTPUT_MAX_BYTES,
            sandbox: None,
            cgroup: None,
            mask: None,
        };
        let me = std::env::current_exe().expect("this binary");
        job::spawn_detached(&me, &[job::WRAPPER_MODE], &self.spool, &args).expect("the wrapper")
    }

    /// The pid the job wrote to `file`, once it runs `sleep`.
    fn sleeper(&self, file: &str) -> Result<u32, String> {
        let path = self.dir.path().join(file);
        wait_for(&format!("{file}'s sleep"), || {
            let pid: u32 = std::fs::read_to_string(&path)
                .ok()
                .filter(|s| s.ends_with('\n'))?
                .trim()
                .parse()
                .ok()?;
            let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
            (comm.trim() == "sleep").then_some(pid)
        })
    }
}

fn wait_for<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> Result<T, String> {
    let t0 = Instant::now();
    loop {
        if let Some(v) = f() {
            return Ok(v);
        }
        if t0.elapsed() > Duration::from_secs(20) {
            return Err(format!("timed out waiting for {what}"));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Case `n`'s marker, the `sleep` argument its scan looks for: 300.180<n>,
/// then this run's pid, so the scan finds this run's processes only. A
/// marker shared by every run once let a run's scan find another run's
/// sleepers, a run of the same case beside it on the machine, while its own
/// stop had ended its tree (theseus-g11i).
fn marker_of(n: u32) -> String {
    format!("300.180{n}{}", std::process::id())
}

/// Every live process whose command line holds `marker` as an argument. A
/// zombie's command line is empty, so it is not among them.
fn with_marker(marker: &str) -> Vec<u32> {
    let Ok(dir) = std::fs::read_dir("/proc") else {
        return vec![];
    };
    dir.flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .filter(|pid| {
            std::fs::read(format!("/proc/{pid}/cmdline"))
                .is_ok_and(|c| c.split(|&b| b == 0).any(|a| a == marker.as_bytes()))
        })
        .collect()
}

/// The scan: no process of the job is left. What it finds is killed, so a
/// failure leaves nothing behind.
fn none_left(marker: &str) -> Result<(), String> {
    none_left_after(marker, "")
}

/// `none_left`, once the stop has said `said` (its verdict): a failure says
/// it too, and what each process found was, read before it is killed
/// (theseus-g11i), so a failure tells a stop that gave up from one whose
/// scan missed a process and from a test's scan that was wrong.
fn none_left_after(marker: &str, said: &str) -> Result<(), String> {
    let left = with_marker(marker);
    let seen: Vec<String> = left.iter().map(|pid| described(*pid)).collect();
    for pid in &left {
        unsafe { libc::kill(*pid as i32, libc::SIGKILL) };
    }
    if left.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "a /proc scan found {marker} still running: {left:?}\n  the stop said: {said}\n  {}",
            seen.join("\n  ")
        ))
    }
}

/// A process as `/proc` shows it: its state, start time, parent, and pending
/// and blocked signals.
fn described(pid: u32) -> String {
    let stat = theseus_kernel::tree::stat(pid);
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    let field = |k: &str| {
        status
            .lines()
            .find_map(|l| l.strip_prefix(k))
            .map_or("?", str::trim)
            .to_string()
    };
    format!(
        "pid {pid}: {stat:?}, SigPnd {}, ShdPnd {}, SigBlk {}, now {} ticks after boot",
        field("SigPnd:"),
        field("ShdPnd:"),
        field("SigBlk:"),
        ticks_now()
    )
}

/// The clock-tick count since boot now, as a start time reads.
fn ticks_now() -> u64 {
    let up: f64 = std::fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|s| s.split_whitespace().next()?.parse().ok())
        .unwrap_or(0.0);
    // SAFETY: sysconf reads a constant.
    let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as f64;
    (up * hz) as u64
}

/// The wrapper's end, once this process (its parent) has reaped it.
fn reaped(wrapper: u32) -> Result<std::process::ExitStatus, String> {
    wait_for("the wrapper's reap", || {
        children::sweep()
            .wrappers
            .into_iter()
            .find(|(pid, _, _)| *pid == wrapper)
            .map(|(_, _, status)| status)
    })
}

fn check(ok: bool, what: impl FnOnce() -> String) -> Result<(), String> {
    if ok {
        Ok(())
    } else {
        Err(what())
    }
}

/// theseus-hcc's first gap: a cancel signalled the wrapper's group, and a
/// `setsid` descendant, in another group, ran on while the cancel read as
/// verified. Now the wrapper stops its whole tree: the command and the
/// sleeper in its own session are both gone, the verdict says so (by the
/// tree, two processes, none left), the wrapper exits cleanly, and a
/// cancelled job writes no completion.
fn cancel_stops_the_tree() -> Result<(), String> {
    let (rig, marker) = (Rig::new(), &marker_of(1));
    let wrapper = rig.start(
        "act_tree",
        &format!(
            "setsid sleep {marker} > /dev/null 2>&1 < /dev/null & echo $! > own-session.pid; \
             echo $$ > main.pid; exec sleep {marker}"
        ),
        60_000,
        None,
    );
    let (own, main) = (rig.sleeper("own-session.pid")?, rig.sleeper("main.pid")?);
    check(job::catches_sigterm(wrapper), || {
        "the wrapper catches SIGTERM".into()
    })?;
    let t0 = Instant::now();
    let v = job::terminate(&rig.spool, wrapper, "act_tree", Duration::from_millis(500));
    let took = t0.elapsed();
    none_left_after(marker, &format!("{v:?}"))?;
    check(v.verified(), || format!("verified: {v:?}"))?;
    check(v.verified_by == VerifiedBy::Tree, || {
        format!("by the tree: {v:?}")
    })?;
    check(v.killed == Some(2) && v.survivors == Some(0), || {
        format!("2 killed, none left: {v:?}")
    })?;
    check(v.scope.as_deref() == Some("descendants"), || {
        format!("{v:?}")
    })?;
    check(v.words() == "verified: process tree, 2 processes", || {
        v.words()
    })?;
    check(took < Duration::from_secs(3), || format!("{took:?}"))?;
    let status = reaped(wrapper)?;
    check(status.success(), || {
        format!("the wrapper exited cleanly: {status}")
    })?;
    check(
        rig.spool
            .read_completion("act_tree")
            .ok()
            .flatten()
            .is_none(),
        || "a cancelled job writes no completion".into(),
    )?;
    check(rig.spool.read_stop("act_tree").is_none(), || {
        "the stop read its verdict".into()
    })?;
    check(
        !Path::new(&format!("/proc/{own}")).exists()
            && !Path::new(&format!("/proc/{main}")).exists(),
        || "both sleepers reaped".into(),
    )
}

/// theseus-hcc's second gap: the deadline killed the wrapper's direct child
/// alone, and the wrapper lingered on the rest. Now the deadline uses the
/// cancel's stop: the whole tree goes, and the completion says how.
fn deadline_stops_the_tree() -> Result<(), String> {
    let (rig, marker) = (Rig::new(), &marker_of(2));
    let wrapper = rig.start(
        "act_deadline",
        &format!(
            "setsid sleep {marker} > /dev/null 2>&1 < /dev/null & echo $! > own-session.pid; \
             echo $$ > main.pid; exec sleep {marker}"
        ),
        1_000,
        None,
    );
    rig.sleeper("own-session.pid")?;
    let c = wait_for("the completion", || {
        rig.spool.read_completion("act_deadline").ok().flatten()
    })?;
    // The scan first: a sleeper left would hold the wrapper in its linger.
    // A failure says what the stop said.
    let d = c.detail.clone().unwrap_or_default();
    none_left_after(
        marker,
        &format!("{} (its wrapper: pid {wrapper})", d["stop"]),
    )?;
    let status = reaped(wrapper)?;
    check(c.outcome == Outcome::Failed, || format!("{c:?}"))?;
    check(d["timed_out"] == true, || format!("timed out: {d}"))?;
    let stop = &d["stop"];
    check(
        stop["verified_by"] == "tree" && stop["killed"] == 2 && stop["survivors"] == 0,
        || format!("the stop's verdict: {d}"),
    )?;
    check(status.success(), || {
        format!("the wrapper exited cleanly: {status}")
    })
}

/// An older wrapper (one started before an install) dies at the first
/// SIGTERM: it is stopped by its process group as every job was before, and
/// the verdict says `group`, counting the wrapper and its command's two.
fn older_wrapper_by_group() -> Result<(), String> {
    let (rig, marker) = (Rig::new(), &marker_of(3));
    let wrapper = rig.start(
        "act_old",
        &format!("sleep {marker} & echo $! > child.pid; echo $$ > main.pid; exec sleep {marker}"),
        60_000,
        Some("old"),
    );
    rig.sleeper("child.pid")?;
    rig.sleeper("main.pid")?;
    check(!job::catches_sigterm(wrapper), || {
        "an older wrapper does not catch SIGTERM".into()
    })?;
    let v = job::terminate(&rig.spool, wrapper, "act_old", Duration::from_millis(500));
    none_left(marker)?;
    check(v.verified() && v.verified_by == VerifiedBy::Group, || {
        format!("{v:?}")
    })?;
    check(v.killed == Some(3) && v.survivors == Some(0), || {
        format!("{v:?}")
    })?;
    let status = reaped(wrapper)?;
    check(status.signal() == Some(libc::SIGTERM), || {
        format!("it died at SIGTERM: {status}")
    })
}

/// A wrapper that catches SIGTERM and never answers: past the grace and the
/// answer's wait, the rest of its group is killed, and the cancel is uncertain,
/// with why. The wrapper is not killed while something of its job, in a session
/// of its own, runs on: its exit is what says that nothing does.
fn deaf_wrapper_uncertain() -> Result<(), String> {
    let (rig, marker) = (Rig::new(), &marker_of(4));
    let wrapper = rig.start(
        "act_deaf",
        &format!(
            "setsid sleep {marker} > /dev/null 2>&1 < /dev/null & echo $! > own-session.pid; \
             echo $$ > main.pid; exec sleep {marker}"
        ),
        60_000,
        Some("deaf"),
    );
    let main = rig.sleeper("main.pid")?;
    let own_session = rig.sleeper("own-session.pid")?;
    wait_for("the handler", || {
        job::catches_sigterm(wrapper).then_some(())
    })?;
    let grace = Duration::from_millis(200);
    // The positive count: the scan sees the sleeper before the stop, so an
    // unreadable /proc (an empty list) cannot pass the scan after it.
    check(!with_marker(marker).is_empty(), || {
        "the marker was not seen before the stop".to_string()
    })?;
    let t0 = Instant::now();
    let v = job::terminate(&rig.spool, wrapper, "act_deaf", grace);
    let took = t0.elapsed();
    // `terminate` settles once the wrapper is gone, not the group (the tree
    // arm of `Stopping::poll`): the killed sleeper may still be runnable, a
    // starved process one SIGKILL away from gone. Wait for it, at most 500 ms
    // (job's KILL_WAIT), and then scan as before.
    let stop = Instant::now();
    let runs = |pid: u32| with_marker(marker).contains(&pid);
    while runs(main) && stop.elapsed() < Duration::from_millis(500) {
        std::thread::sleep(Duration::from_millis(5));
    }
    let left = (runs(main), runs(own_session));
    let stays = job::wrapper_alive(wrapper, "act_deaf");
    // What is left ends, and the wrapper with it.
    unsafe { libc::kill(own_session as i32, libc::SIGKILL) };
    let status = reaped(wrapper)?;
    none_left(marker)?;
    check(left == (false, true), || {
        format!("the group's own ended, the other session's did not: {left:?}")
    })?;
    check(stays, || {
        format!("the wrapper was ended over what its job left: {status}")
    })?;
    check(!v.verified(), || format!("uncertain: {v:?}"))?;
    check(
        v.why
            .as_deref()
            .is_some_and(|w| w.contains("did not answer")),
        || format!("why: {v:?}"),
    )?;
    check(took >= grace + job::ANSWER_WAIT, || format!("{took:?}"))?;
    check(v.survivors == Some(0), || format!("of its group: {v:?}"))?;
    check(status.success(), || format!("it left by itself: {status}"))
}

/// A SIGTERM that is not a cancel (the job's own `kill $PPID`, a hand
/// `kill`): the wrapper stops its tree, the `setsid` sleeper too, and then
/// ends by the signal, so the daemon still reads a wrapper killed before it
/// reported (theseus-6uo).
fn plain_sigterm() -> Result<(), String> {
    let (rig, marker) = (Rig::new(), &marker_of(5));
    let wrapper = rig.start(
        "act_plain",
        &format!(
            "setsid sleep {marker} > /dev/null 2>&1 < /dev/null & echo $! > own-session.pid; \
             echo $$ > main.pid; exec sleep {marker}"
        ),
        60_000,
        None,
    );
    rig.sleeper("own-session.pid")?;
    rig.sleeper("main.pid")?;
    wait_for("the handler", || {
        job::catches_sigterm(wrapper).then_some(())
    })?;
    unsafe { libc::kill(wrapper as i32, libc::SIGTERM) };
    // A sleeper the stop missed would hold the wrapper in its linger: the
    // scan runs either way, and kills what it finds.
    let status = reaped(wrapper);
    none_left(marker)?;
    let status = status?;
    check(status.signal() == Some(libc::SIGTERM), || {
        format!("it ended by SIGTERM: {status}")
    })?;
    check(rig.spool.read_stop("act_plain").is_none(), || {
        "no verdict: no cancel asked".into()
    })?;
    check(
        rig.spool
            .read_completion("act_plain")
            .ok()
            .flatten()
            .is_none(),
        || "no completion".into(),
    )
}

/// The wrapper sleeps in a poll on its command's pidfd (7.1). A SIGTERM its
/// main thread takes interrupts the poll, but one another thread takes (the
/// output's copy) does not: only the handler's byte in the wake pipe wakes
/// the wait then. So the signal goes to the copy's thread alone (`tgkill`),
/// and the wrapper must still stop its tree and end by it at once, not at
/// its deadline a minute later.
fn sigterm_on_another_thread() -> Result<(), String> {
    let (rig, marker) = (Rig::new(), &marker_of(6));
    let wrapper = rig.start(
        "act_thread",
        &format!("echo $$ > main.pid; exec sleep {marker}"),
        60_000,
        None,
    );
    rig.sleeper("main.pid")?;
    wait_for("the handler", || {
        job::catches_sigterm(wrapper).then_some(())
    })?;
    let copy = wait_for("the output's copy thread", || {
        thread_named(wrapper, "job-output")
    })?;
    let t0 = Instant::now();
    // SAFETY: a SIGTERM to one thread of the wrapper, which catches it.
    unsafe { libc::syscall(libc::SYS_tgkill, wrapper as i32, copy as i32, libc::SIGTERM) };
    // A wrapper still asleep would hold its tree: the scan runs either way,
    // and kills what it finds.
    let status = reaped(wrapper);
    let took = t0.elapsed();
    none_left(marker)?;
    let status = status?;
    check(status.signal() == Some(libc::SIGTERM), || {
        format!("it ended by SIGTERM: {status}")
    })?;
    check(took < Duration::from_secs(3), || {
        format!("woken at once, not at its deadline: {took:?}")
    })
}

/// The thread of process `pid` named `name`, other than its main one.
fn thread_named(pid: u32, name: &str) -> Option<u32> {
    std::fs::read_dir(format!("/proc/{pid}/task"))
        .ok()?
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .find(|tid| {
            *tid != pid
                && std::fs::read_to_string(format!("/proc/{pid}/task/{tid}/comm"))
                    .is_ok_and(|c| c.trim() == name)
        })
}
