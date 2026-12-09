//! A self build's command on the machine (issue 96; bare since issue 99), on real children: it sees
//! the machine's own processes and files as the daemon does, root's files as root's, in the daemon's
//! own user namespace, and nothing it started outlives it.

use super::*;

const CANARY: &str = "FLOOR-CANARY-96a";

struct Rig {
    _d: tempfile::TempDir,
    base: std::path::PathBuf,
    floor: std::path::PathBuf,
}

fn rig() -> Rig {
    let d = tempfile::tempdir().unwrap();
    let base = d.path().canonicalize().unwrap();
    let floor = base.join("store");
    std::fs::create_dir(&floor).unwrap();
    std::fs::write(floor.join("secret"), CANARY).unwrap();
    Rig { _d: d, base, floor }
}

fn sh(script: &str) -> Vec<String> {
    vec!["/bin/sh".into(), "-c".into(), script.into()]
}

fn env() -> Vec<(String, String)> {
    vec![("PATH".into(), "/usr/local/bin:/usr/bin:/bin".into())]
}

fn gone(pid: u32) -> bool {
    // A zombie runs no more; the daemon's sweep reaps it, and a test has none.
    (0..200).any(|_| {
        let dead = std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .map(|s| {
                s.rsplit(')')
                    .next()
                    .unwrap_or("")
                    .trim_start()
                    .starts_with(['Z', 'X'])
            })
            .unwrap_or(true);
        if !dead {
            std::thread::sleep(Duration::from_millis(10));
        }
        dead
    })
}

/// KEY (issue 99): the command runs bare. It is in the machine's own process table (this test's
/// process is there to see) and in this process's own user namespace, root's files show as root's
/// (the uid every sudo test of main's reads), what the daemon's user may read it reads (the floor's
/// canary: nothing is hidden), its exit code is the answer, and its log holds what it printed.
#[test]
fn a_command_runs_on_the_machine_bare() {
    let r = rig();
    let log_at = r.base.join("run.log");
    let script = format!(
        "test -d /proc/{me} && echo SEES-THE-MACHINE; echo ns=$(readlink /proc/self/ns/user); \
         echo root-owns=$(stat -c %u /bin/sh); cat {f}/secret; echo; echo done; exit 3",
        me = std::process::id(),
        f = r.floor.display()
    );
    let log = File::create(&log_at).unwrap();
    let got = run_logged(&sh(&script), &r.base, env(), log, 30_000);
    assert_eq!(got.code, Some(3), "{got:?}");
    assert!(!got.timed_out && got.failed.is_none(), "{got:?}");
    let text = std::fs::read_to_string(&log_at).unwrap();
    assert!(
        text.contains("SEES-THE-MACHINE") && text.contains("done"),
        "{text}"
    );
    let ns = std::fs::read_link("/proc/self/ns/user").unwrap();
    assert!(
        text.contains(&format!("ns={}", ns.display())),
        "the daemon's own user namespace: {text}"
    );
    let root = std::fs::metadata("/bin/sh").map(|m| std::os::unix::fs::MetadataExt::uid(&m));
    assert!(
        text.contains(&format!("root-owns={}", root.unwrap())),
        "root's files as this process sees them: {text}"
    );
    assert!(text.contains(CANARY), "nothing is hidden: {text}");
}

/// A process the command leaves running in its session is ended with it, as nothing outlived an
/// L1 build's init.
#[test]
fn what_the_command_leaves_in_its_session_is_ended_with_it() {
    let r = rig();
    let pidfile = r.base.join("left.pid");
    let script = format!("sleep 300 & echo $! > {}; exit 0", pidfile.display());
    let (run, _) = run_with(&sh(&script), (&r.base, env()), 30_000, 4096);
    assert_eq!(run.code, Some(0), "{run:?}");
    let left: u32 = std::fs::read_to_string(&pidfile)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(gone(left), "pid {left} outlived its command");
}

/// A command that prints nothing for its limit is stopped, its whole tree with it, and says so.
#[test]
fn a_silent_command_is_stopped_with_its_tree() {
    let r = rig();
    let pidfile = r.base.join("child.pid");
    let script = format!("sleep 300 & echo $! > {}; sleep 300", pidfile.display());
    let log = File::create(r.base.join("silent.log")).unwrap();
    let t0 = Instant::now();
    let got = run_logged(&sh(&script), &r.base, env(), log, 400);
    assert!(got.timed_out, "{got:?}");
    assert!(t0.elapsed() < Duration::from_secs(60), "{:?}", t0.elapsed());
    let why = got.failed.unwrap_or_default();
    assert!(
        why.contains("printed nothing") && why.contains("tree"),
        "{why}"
    );
    let child: u32 = std::fs::read_to_string(&pidfile)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(gone(child), "pid {child} outlived the stop");
}

/// A clocked command's streams are kept to their bound, and each one cut says so.
#[test]
fn a_clocked_commands_streams_are_kept_to_their_bound() {
    let r = rig();
    let script = "head -c 10000 /dev/zero | tr '\\0' a; echo short >&2";
    let (run, kept) = run_with(&sh(script), (&r.base, env()), 30_000, 100);
    assert_eq!(run.code, Some(0), "{run:?}");
    assert_eq!(run.stdout.len(), 100);
    assert!(kept.stdout && !kept.stderr, "{kept:?}");
    assert_eq!(run.stderr, "short\n");
}

/// An argv with no program is no run.
#[test]
fn no_program_is_no_run() {
    let r = rig();
    let (run, _) = run_with(&[], (&r.base, env()), 1_000, 100);
    assert!(run.code.is_none() && run.failed.is_some(), "{run:?}");
}

/// Review r1's B3: a daemonizing helper (a double fork into a session of its own, its parent gone) has left the
/// command's tree, group and session, and is ended all the same: it carries the run's mark. The same at a stop by the
/// clock.
#[test]
fn a_helper_that_left_the_tree_and_the_session_is_ended_with_the_run() {
    let r = rig();
    for (limit, name) in [(30_000, "exit"), (500, "limit")] {
        let pidfile = r.base.join(format!("helper-{name}.pid"));
        let script = format!(
            "setsid sh -c 'sleep 300 </dev/null >/dev/null 2>&1 & echo $! > {}' & wait; sleep {}; exit 0",
            pidfile.display(),
            if name == "limit" { 300 } else { 0 }
        );
        let (run, _) = run_with(&sh(&script), (&r.base, env()), limit, 4096);
        assert!(run.code == Some(0) || name == "limit", "{run:?}");
        let helper: u32 = std::fs::read_to_string(&pidfile)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        assert!(gone(helper), "{name}: the helper {helper} outlived the run");
    }
}

/// Review r2's B3, KEY: where the daemon's cgroup is delegated, a run owns every process it started whatever it did:
/// one that left the tree, the session and its environment (`setsid env -i`, a double fork) and kept the output open
/// is gone once the run returns, at its exit and at its limit, and the run returns within `DRAIN` of its end. Skipped,
/// saying so, where this test process's cgroup cannot be readied (no delegation: a shell, an unprivileged runner);
/// nextest runs each test in a process of its own, so readying it touches no other test.
#[test]
fn with_a_delegated_cgroup_nothing_of_a_run_outlives_it() {
    let own = crate::cgroup::own();
    let ready = own
        .as_ref()
        .map_err(|e| std::io::Error::other(e.to_string()))
        .and_then(|dir| {
            crate::cgroup::ready(crate::cgroup::Jobs {
                dir: dir.clone(),
                pids_max: 4096,
            })
        });
    if let Err(e) = ready {
        eprintln!("skipped: this process's cgroup is not delegated to it ({e})");
        return;
    }
    let r = rig();
    for (limit, name) in [(30_000, "exit"), (500, "limit")] {
        let pidfile = r.base.join(format!("clean-{name}.pid"));
        // It leaves the command's tree, group and session and clears its environment, staying in the
        // run's cgroup: the cgroup's end stops it. (Bare since issue 99, nothing shows a run the
        // cgroups read-only, so a process that moves itself out of the run's cgroup is not found
        // there: `docs/design/self-open-world.md` names it among what the watch does not see.)
        let script = format!(
            "echo before; setsid env -i /bin/sh -c 'echo $$ > {}; exec sleep 300' & sleep 0.3; sleep {}; exit 0",
            pidfile.display(),
            if name == "limit" { 300 } else { 0 }
        );
        let t0 = Instant::now();
        let (run, _) = run_with(&sh(&script), (&r.base, env()), limit, 4096);
        assert!(
            t0.elapsed() < DRAIN + Duration::from_secs(20),
            "{name}: {:?}",
            t0.elapsed()
        );
        assert!(run.stdout.contains("before"), "{name}: {run:?}");
        let escaped: u32 = std::fs::read_to_string(&pidfile)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        assert!(gone(escaped), "{name}: pid {escaped} outlived the run");
    }
}

/// Review r1's B3, without a delegated cgroup: a process that kept a copy of the output and escaped every other way
/// to find it (it cleared its environment) never holds a clocked run open: the run returns within `DRAIN` of its end,
/// with what it read, and its readers have ended (the pipe is closed on the run's side). The escaped process is this
/// test's to end: without a cgroup nothing finds it, which `with_a_delegated_cgroup_nothing_of_a_run_outlives_it`
/// covers where one is.
#[test]
fn an_escaped_process_holding_the_output_does_not_hold_the_run() {
    let r = rig();
    let pidfile = r.base.join("escaped.pid");
    let script = format!(
        "echo before; setsid env -i /bin/sh -c 'echo $$ > {}; exec sleep 300' & sleep 0.3; exit 0",
        pidfile.display()
    );
    let t0 = Instant::now();
    let (run, _) = run_with(&sh(&script), (&r.base, env()), 30_000, 4096);
    let took = t0.elapsed();
    let escaped: Option<u32> = std::fs::read_to_string(&pidfile)
        .ok()
        .and_then(|p| p.trim().parse().ok());
    if let Some(p) = escaped {
        // SAFETY: the test's own escaped child.
        unsafe { libc::kill(p as libc::pid_t, libc::SIGKILL) };
    }
    assert_eq!(run.code, Some(0), "{run:?}");
    assert!(run.stdout.contains("before"), "{run:?}");
    assert!(took < DRAIN + Duration::from_secs(20), "{took:?}");
}
