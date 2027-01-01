//! A job's cgroup (theseus-a5nv), where systemd delegated the daemon's own
//! (`Delegate=yes`): the real wrapper's command is born in a cgroup of its own
//! there. A stop of a fork loop that ignores SIGTERM ends every process in
//! it, none left (`verified_by: cgroup`); a job past its cap is refused new
//! processes, and its completion says so; and a unit restarts while a job
//! lives in its cgroup, the case the cut design failed (219/CGROUP). And all
//! jobs in a group with a memory bound (build 313): the kernel kills there and
//! nowhere else, each kind of job says so, and a unit with `DelegateSubgroup=`
//! restarts while a job lives in it. Each
//! needs systemd's user manager (`systemd-run --user`), and says `SKIPPED` in
//! one line when it has none: nothing was tested then, though the test
//! passes. On the gate all of them do, which hides the user's systemd from
//! every test, and nextest keeps a passing test's lines to itself: run them
//! in a login session, `cargo nextest run -p theseusd --test cgroup
//! --success-output final`.

mod common;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use theseus_kernel::cgroup::{self, Jobs};
use theseus_kernel::job::{self, WrapperArgs};
use theseus_kernel::Spool;

fn wait_for<T>(what: &str, limit: Duration, mut f: impl FnMut() -> Option<T>) -> T {
    let t0 = Instant::now();
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(t0.elapsed() < limit, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// `systemctl --user show -p NAME --value UNIT`.
fn show(unit: &str, name: &str) -> String {
    let out = Command::new("systemctl")
        .args(["--user", "show", "-p", name, "--value", unit])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
    out.unwrap_or_default()
}

/// A unit's cgroup, once systemd has made it.
fn unit_dir(unit: &str) -> Option<PathBuf> {
    let cg = show(unit, "ControlGroup");
    let dir = Path::new("/sys/fs/cgroup").join(cg.trim_start_matches('/'));
    (!cg.is_empty() && dir.join("cgroup.procs").exists()).then_some(dir)
}

/// A delegated scope that holds one `sleep`: its cgroup stands in for a
/// daemon's unit's. Stopped, with everything in it, when dropped.
struct Scope {
    unit: String,
    dir: PathBuf,
    holder: std::process::Child,
}

impl Scope {
    fn start(name: &str) -> Option<Scope> {
        let unit = format!("theseus-test-{name}-{}.scope", std::process::id());
        let mut holder = Command::new("systemd-run")
            .args([
                "--user",
                "--scope",
                "-q",
                "-p",
                "Delegate=yes",
                "--unit",
                &unit,
            ])
            .args(["sleep", "600"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let t0 = Instant::now();
        loop {
            if let Some(dir) = unit_dir(&unit) {
                return Some(Scope { unit, dir, holder });
            }
            if holder.try_wait().ok().flatten().is_some() || t0.elapsed() > Duration::from_secs(10)
            {
                let _ = holder.kill();
                let _ = holder.wait();
                return None;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Its cgroup as `DelegateSubgroup=` leaves a unit's: the holder, the
    /// daemon's stand-in, in a leaf, and beside it the group of all jobs, with
    /// `memory_max` bytes. Its swap is off: a job at the bound is to meet it.
    fn group(&self, memory_max: u64) -> Jobs {
        let leaf = self.dir.join("daemon");
        std::fs::create_dir(&leaf).unwrap();
        // `ready_group` moves what the unit's own cgroup holds.
        let jobs = cgroup::ready_group(&self.dir, &leaf, 512, memory_max).unwrap();
        let _ = std::fs::write(jobs.dir.join("memory.swap.max"), "0");
        assert_eq!(tasks(&leaf), 1, "the holder is in the leaf");
        jobs
    }

    fn holds(&mut self) -> bool {
        matches!(self.holder.try_wait(), Ok(None))
    }

    /// Its cgroup, readied for jobs as a delegated daemon readies its own.
    fn jobs(&self, pids_max: u64) -> Jobs {
        let jobs = Jobs {
            dir: self.dir.clone(),
            pids_max,
        };
        cgroup::ready(jobs.clone()).unwrap();
        jobs
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        let _ = Command::new("systemctl")
            .args(["--user", "stop", &self.unit])
            .status();
        let _ = self.holder.kill();
        let _ = self.holder.wait();
        // Systemd leaves its cgroup when a job's was still there as it
        // stopped: empty now, it goes.
        for d in ["jobs", "daemon"] {
            let _ = std::fs::remove_dir(self.dir.join(d));
        }
        let _ = std::fs::remove_dir(&self.dir);
    }
}

fn skip(why: &str) {
    eprintln!("SKIPPED, nothing was tested: {why}: no delegated scope (systemd-run --user) here");
}

/// A spool, and `sh -c script` under a detached wrapper with `jobs` as its
/// cgroup, in the rig's directory, which is `$1`.
struct Rig {
    dir: tempfile::TempDir,
    spool: Spool,
}

impl Rig {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let spool = Spool::open(&dir.path().join("spool")).unwrap();
        Self { dir, spool }
    }

    fn start(&self, jobs: &Jobs, id: &str, script: &str) -> u32 {
        self.start_in(jobs, id, script, None)
    }

    fn start_in(&self, jobs: &Jobs, id: &str, script: &str, sandbox: Option<job::L1>) -> u32 {
        let args = WrapperArgs {
            spool_dir: self.spool.dir().to_path_buf(),
            correlation_id: id.into(),
            // Past every wait of a test, each up to a minute: a job that is to
            // live on lives until the test stops it.
            deadline_ms: 900_000,
            notify_socket: None,
            argv: vec![
                "sh".into(),
                "-c".into(),
                script.into(),
                "sh".into(),
                self.dir.path().display().to_string(),
            ],
            cwd: Some(self.dir.path().to_path_buf()),
            env: vec![("PATH".into(), std::env::var("PATH").unwrap_or_default())],
            umask: Some(0o022),
            redact: vec![],
            output_max_bytes: job::DEFAULT_OUTPUT_MAX_BYTES,
            sandbox,
            cgroup: Some(jobs.clone()),
            mask: None,
        };
        let theseusd = Path::new(env!("CARGO_BIN_EXE_theseusd"));
        job::spawn_detached(theseusd, &[job::WRAPPER_MODE], &self.spool, &args).unwrap()
    }
}

/// The tasks a cgroup lists now.
fn tasks(dir: &Path) -> usize {
    std::fs::read_to_string(dir.join("cgroup.threads"))
        .map(|s| s.split_whitespace().count())
        .unwrap_or(0)
}

/// Survey card 5's gate: a fork loop that ignores SIGTERM, with 40 sleepers,
/// one in its own session and one double-forked, is stopped whole by its
/// cgroup: SIGTERM, the grace, then no new process let in and SIGKILL to
/// each, with none left. The wrapper then removes the job's cgroup.
///
/// The wrapper has `job::ANSWER_WAIT` (3 s, the product's) after the grace to kill all that and answer; a
/// machine that starves it of a core can miss it, and the grace the test passes moves only where that
/// window starts, so the test is not scaled (theseus-20; the answer window is the product's).
#[test]
fn a_fork_loop_that_ignores_sigterm_is_stopped_whole_by_its_cgroup() {
    let Some(scope) = Scope::start("stop") else {
        return skip("a_fork_loop_that_ignores_sigterm_is_stopped_whole_by_its_cgroup");
    };
    let jobs = scope.jobs(512);
    let rig = Rig::new();
    let wrapper = rig.start(
        &jobs,
        "act_loop",
        "trap '' TERM; setsid sleep 60 < /dev/null > /dev/null 2>&1 & (sleep 60 &); \
         i=0; while [ $i -lt 40 ]; do sleep 60 & i=$((i+1)); done; : > up; \
         while [ -d \"$1\" ]; do sleep 0.01 & done",
    );
    let job = scope.dir.join("job-act_loop");
    wait_for("the loop", Duration::from_secs(20), || {
        rig.dir.path().join("up").exists().then_some(())
    });
    assert!(tasks(&job) >= 43, "{} tasks", tasks(&job));
    let v = job::terminate(&rig.spool, wrapper, "act_loop", Duration::from_millis(300));
    assert!(v.verified(), "{v:?}");
    assert_eq!(v.verified_by, theseus_kernel::VerifiedBy::Cgroup, "{v:?}");
    assert_eq!(
        (v.survivors, v.scope.as_deref()),
        (Some(0), Some("cgroup")),
        "{v:?}"
    );
    assert!(v.killed.unwrap_or(0) >= 43, "{v:?}");
    assert_eq!(tasks(&job), 0, "nothing is left in the job's cgroup");
    wait_for(
        "the job's cgroup to be removed",
        Duration::from_secs(10),
        || (!job.exists()).then_some(()),
    );
}

/// The cap holds: a job allowed 10 processes and threads that starts 30
/// sleepers is refused the rest, and its completion counts the refusals, with
/// its cap and its CPU time, for its result's words.
#[test]
fn a_job_past_its_cap_is_refused_new_processes_and_its_completion_says_so() {
    let Some(scope) = Scope::start("cap") else {
        return skip("a_job_past_its_cap_is_refused_new_processes_and_its_completion_says_so");
    };
    let jobs = scope.jobs(10);
    let rig = Rig::new();
    rig.start(
        &jobs,
        "act_cap",
        "i=0; while [ $i -lt 30 ]; do sleep 2 & i=$((i+1)); done; exit 0",
    );
    let c = wait_for("the completion", Duration::from_secs(20), || {
        rig.spool.read_completion("act_cap").unwrap()
    });
    let d = c.detail.unwrap_or_default();
    assert!(d["pids_refused"].as_u64().unwrap_or(0) > 0, "{d}");
    assert_eq!(d["pids_max"], 10, "{d}");
    assert!(d["cpu_us"].as_u64().is_some(), "{d}");
    // Its sleepers end within 2 s, and its wrapper then removes its cgroup.
    let job = scope.dir.join("job-act_cap");
    wait_for(
        "the job's cgroup to be removed",
        Duration::from_secs(20),
        || (!job.exists()).then_some(()),
    );
}

/// Where `clone3` is refused (theseus-f7tz), a job's command is still in its
/// cgroup before it runs a thing: the wrapper makes it by `clone`, and the
/// child moves itself into the threaded `job-<id>` by its `cgroup.procs`, in
/// the delegated case a daemon's jobs live in. The wrapper is started from a
/// thread whose seccomp filter answers `clone3` with ENOSYS, as Docker's
/// default profile does, and inherits it. The command reads its own cgroup,
/// its cap refuses its sleepers, and its completion says the fallback; one
/// started without the filter is born there by `clone3` and says none.
/// (tests_enosys's own cgroup case needs a cgroup it may make at the root, so
/// it skips where the tests do not run as root.)
#[test]
fn a_job_started_by_clone_where_clone3_is_refused_is_in_its_cgroup() {
    let Some(scope) = Scope::start("clone") else {
        return skip("a_job_started_by_clone_where_clone3_is_refused_is_in_its_cgroup");
    };
    let jobs = scope.jobs(10);
    let rig = Rig::new();
    for (id, refused) in [("act_by_clone3", false), ("act_by_clone", true)] {
        let script = format!(
            "cat /proc/self/cgroup > \"$1/cgroup-{id}\"; \
             i=0; while [ $i -lt 30 ]; do sleep 2 & i=$((i+1)); done; exit 0"
        );
        std::thread::scope(|t| {
            t.spawn(|| {
                if refused {
                    theseus_sandbox::seccomp::refuse_here(&[(libc::SYS_clone3, libc::ENOSYS)])
                        .unwrap();
                }
                rig.start(&jobs, id, &script);
            })
            .join()
            .unwrap();
        });
        let c = wait_for("the completion", Duration::from_secs(20), || {
            rig.spool.read_completion(id).unwrap()
        });
        let d = c.detail.unwrap_or_default();
        let own = std::fs::read_to_string(rig.dir.path().join(format!("cgroup-{id}"))).unwrap();
        assert!(
            own.lines()
                .any(|l| l.starts_with("0::") && l.ends_with(&format!("/job-{id}"))),
            "{id} ran outside its cgroup: {own}"
        );
        assert!(d["pids_refused"].as_u64().unwrap_or(0) > 0, "{id}: {d}");
        let fallback = d.get("spawn_fallback").and_then(|v| v.as_str());
        match refused {
            true => assert_eq!(
                fallback,
                Some("clone: clone3 is refused here (ENOSYS)"),
                "{d}"
            ),
            false => assert_eq!(fallback, None, "{d}"),
        }
        let job = scope.dir.join(format!("job-{id}"));
        wait_for(
            "the job's cgroup to be removed",
            Duration::from_secs(20),
            || (!job.exists()).then_some(()),
        );
    }
}

/// The 219 case (theseus-gyin's cut, survey card 5): a unit as `theseusd
/// install` writes it (`Delegate=yes`, `KillMode=process`,
/// `Restart=on-failure`) whose daemon is killed while a job lives in its
/// cgroup starts again: the daemon stayed in the unit's cgroup, and only
/// threaded children with the threaded `pids` controller are below it.
#[test]
fn a_unit_restarts_while_a_job_lives_in_its_cgroup() {
    let dir = tempfile::tempdir().unwrap();
    let path = |p: &str| dir.path().join(p);
    let unit = format!("theseus-test-restart-{}.service", std::process::id());
    let sock = path("sock");
    if !daemon_unit(dir.path(), &unit, &[]) {
        return skip("a_unit_restarts_while_a_job_lives_in_its_cgroup");
    }
    let stop = Stop(unit.clone());
    let log = || std::fs::read_to_string(path("theseusd.log")).unwrap_or_default();
    // Its cgroup's phase, once the daemon has asked systemd and readied it.
    let phase = || -> Option<serde_json::Value> {
        let h = call(&sock, "health").ok()?;
        let p = h["startup"]
            .as_array()?
            .iter()
            .find(|p| p["name"] == "cgroup")?
            .clone();
        p["end_us"].as_u64().map(|_| p["detail"].clone())
    };
    let d = wait_for("the daemon's cgroup phase", Duration::from_secs(20), &phase);
    assert_eq!(d["state"], "delegated", "{d}\n{}", log());
    let jobs = Jobs {
        dir: PathBuf::from(d["dir"].as_str().unwrap()),
        pids_max: 64,
    };
    // A job in its cgroup, started as the daemon's launcher starts one.
    let rig = Rig::new();
    let wrapper = rig.start(&jobs, "act_alive", "echo $$ > main.pid; exec sleep 60");
    let main: u32 = wait_for("the job", Duration::from_secs(20), || {
        std::fs::read_to_string(rig.dir.path().join("main.pid"))
            .ok()?
            .trim()
            .parse()
            .ok()
    });
    assert_eq!(tasks(&jobs.dir.join("job-act_alive")), 1);
    // The daemon crashes: systemd starts the next one in the unit's cgroup.
    let first: i32 = show(&unit, "MainPID").parse().unwrap();
    // SAFETY: a signal to the unit's main process, this test's daemon.
    unsafe { libc::kill(first, libc::SIGKILL) };
    wait_for("the restart", Duration::from_secs(20), || {
        let again = show(&unit, "MainPID").parse::<i32>().ok()?;
        (show(&unit, "NRestarts") == "1"
            && show(&unit, "SubState") == "running"
            && again != first
            && again != 0)
            .then_some(())
    });
    let d = wait_for(
        "the next daemon's cgroup phase",
        Duration::from_secs(20),
        &phase,
    );
    assert_eq!(d["state"], "delegated", "{d}\n{}", log());
    assert_ne!(show(&unit, "ExecMainStatus"), "219", "{}", log());
    assert!(
        std::fs::metadata(format!("/proc/{main}")).is_ok(),
        "the job lives on"
    );
    let v = job::terminate(&rig.spool, wrapper, "act_alive", Duration::from_millis(300));
    assert!(v.verified(), "{v:?}");
    let job = jobs.dir.join("job-act_alive");
    wait_for(
        "the job's cgroup to be removed",
        Duration::from_secs(20),
        || (!job.exists()).then_some(()),
    );
    drop(stop);
}

/// This program is the init of the sandboxes it starts itself, as the daemon is
/// of its own (`/proc/self/exe job-sandbox`): taken before the tests' own main.
/// Its arguments are read from the kernel: std has none this early on musl.
#[used]
#[link_section = ".init_array"]
static ROLE: extern "C" fn() = {
    extern "C" fn role() {
        let line = std::fs::read("/proc/self/cmdline").unwrap_or_default();
        if line.split(|b| *b == 0).nth(1) == Some(theseus_sandbox::INIT_ROLE.as_bytes()) {
            theseus_sandbox::init_main();
        }
    }
    role
};

/// Takes some 600 MB and keeps them: `tail` holds the one line it is given.
const EATER: &str = "head -c 600000000 /dev/zero | tail -n 1 > /dev/null";

/// The bound the group's tests set, with room for a small job.
const BOUND: u64 = 200 << 20;

/// The bound holds and is nobody else's (build 313): of two jobs in the group
/// the kernel kills the one that takes more than there is, and its completion
/// says how many processes and what the bound was. The other job runs on, and so
/// does the holder, the daemon's stand-in. A job that reads and writes more than
/// the bound in files is no such job: the page cache is given back.
#[test]
fn a_job_past_the_groups_memory_is_killed_and_says_so_and_no_other() {
    let Some(mut scope) = Scope::start("oom") else {
        return skip("a_job_past_the_groups_memory_is_killed_and_says_so_and_no_other");
    };
    let jobs = scope.group(BOUND);
    let rig = Rig::new();
    let done = |id: &str| {
        let c = wait_for("the completion", Duration::from_secs(60), || {
            rig.spool.read_completion(id).unwrap()
        });
        c.detail.unwrap_or_default()
    };
    let small = rig.start(&jobs, "act_small", "echo up > small; exec sleep 900");
    wait_for("the small job", Duration::from_secs(20), || {
        rig.dir.path().join("small").exists().then_some(())
    });
    // On a disk, not in a /tmp that is memory itself.
    let files = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let f = files.path().join("big").display().to_string();
    rig.start(
        &jobs,
        "act_files",
        &format!("head -c 600000000 /dev/zero > {f} && cat {f} > /dev/null"),
    );
    let d = done("act_files");
    assert_eq!(
        (&d["exit_code"], d.get("oom_kills")),
        (&0.into(), None),
        "{d}"
    );

    rig.start(&jobs, "act_eater", EATER);
    let d = done("act_eater");
    assert!(d["oom_kills"].as_u64() >= Some(1), "{d}");
    assert_eq!(d["jobs_memory_max"], BOUND, "{d}");
    assert_eq!(tasks(&jobs.dir.join("job-act_small")), 1, "the other lives");
    assert!(scope.holds(), "the daemon's stand-in lives");
    let v = job::terminate(&rig.spool, small, "act_small", Duration::from_millis(300));
    assert!(v.verified(), "{v:?}");
    assert_eq!(v.verified_by, theseus_kernel::VerifiedBy::Cgroup, "{v:?}");
    for id in ["act_small", "act_files", "act_eater"] {
        let job = jobs.dir.join(format!("job-{id}"));
        wait_for("its cgroup to go", Duration::from_secs(20), || {
            (!job.exists()).then_some(())
        });
    }
}

/// A job in L1 is in the group too, which it never was in a cgroup before (build
/// 313): a sandboxed build is the largest there is. While it runs its processes
/// are in its cgroup and its wrapper is not; past the bound it says so; and its
/// cgroup goes with it.
#[test]
fn a_sandboxed_job_is_under_the_groups_bound() {
    // SAFETY: geteuid cannot fail.
    if unsafe { libc::geteuid() } == 0 {
        return skip("a_sandboxed_job_is_under_the_groups_bound (L1 refuses root)");
    }
    let Some(scope) = Scope::start("l1") else {
        return skip("a_sandboxed_job_is_under_the_groups_bound");
    };
    let jobs = scope.group(BOUND);
    let rig = Rig::new();
    let l1 = || {
        Some(job::L1 {
            workspace: vec![rig.dir.path().to_path_buf()],
            limits: job::SandboxLimits::default(),
            ..Default::default()
        })
    };
    let cg = |id: &str| jobs.dir.join(format!("job-{id}"));
    let wrapper = rig.start_in(&jobs, "act_quiet", "exec sleep 60", l1());
    wait_for("the sandboxed job", Duration::from_secs(20), || {
        (tasks(&cg("act_quiet")) >= 2).then_some(())
    });
    let inside = std::fs::read_to_string(cg("act_quiet").join("cgroup.procs")).unwrap();
    wait_for("its wrapper out of it", Duration::from_secs(5), || {
        let now = std::fs::read_to_string(cg("act_quiet").join("cgroup.procs")).unwrap();
        (!now.lines().any(|p| p == wrapper.to_string())).then_some(())
    });
    let v = job::terminate(&rig.spool, wrapper, "act_quiet", Duration::from_millis(300));
    assert!(v.verified(), "{v:?}; {inside}");

    rig.start_in(&jobs, "act_eater", EATER, l1());
    let c = wait_for("the completion", Duration::from_secs(60), || {
        rig.spool.read_completion("act_eater").unwrap()
    });
    let d = c.detail.unwrap_or_default();
    assert_eq!(d.get("group_error"), None, "{d}");
    assert!(d["oom_kills"].as_u64() >= Some(1), "{d}");
    assert_eq!(d["jobs_memory_max"], BOUND, "{d}");
    for id in ["act_quiet", "act_eater"] {
        wait_for("its cgroup to go", Duration::from_secs(20), || {
            (!cg(id).exists()).then_some(())
        });
    }
}

/// A check of the daemon's own in L1, which it starts itself and not through a
/// wrapper (build 313): its processes are under the bound, this process, the
/// daemon's stand-in, is where it was, and one cut for memory has no answer. Two
/// of one name run at once, each in a cgroup of its own.
#[test]
fn the_daemons_own_sandboxed_check_is_under_the_groups_bound() {
    // SAFETY: geteuid cannot fail.
    if unsafe { libc::geteuid() } == 0 {
        return skip("the_daemons_own_sandboxed_check_is_under_the_groups_bound (L1 refuses root)");
    }
    let Some(scope) = Scope::start("check") else {
        return skip("the_daemons_own_sandboxed_check_is_under_the_groups_bound");
    };
    let jobs = scope.group(BOUND);
    let dir = tempfile::tempdir().unwrap();
    let l1 = job::L1 {
        workspace: vec![dir.path().to_path_buf()],
        limits: job::SandboxLimits::default(),
        ..Default::default()
    };
    let run = |script: &str| {
        let argv = ["sh", "-c", script].map(String::from);
        theseus_kernel::probe_run::run_in(&l1, &argv, (dir.path(), &[]), "check", 120_000, 4096)
    };
    let home = cgroup::own().unwrap();
    std::thread::scope(|t| {
        // Each runs until its cgroup is killed below: nothing here is a race with a sleep.
        let two = [t.spawn(|| run("sleep 900")), t.spawn(|| run("sleep 900"))];
        let own = ["job-check", "job-check-1"].map(|d| jobs.dir.join(d));
        wait_for("both, each in its own", Duration::from_secs(40), || {
            own.iter().all(|d| tasks(d) >= 2).then_some(())
        });
        assert_eq!(cgroup::own().unwrap(), home, "this process did not move");
        for d in &own {
            std::fs::write(d.join("cgroup.kill"), "1").unwrap();
        }
        for r in two.map(|h| h.join().unwrap()) {
            assert_eq!(r.code, None, "killed, not ended: {:?}", r.failed);
        }
    });
    let r = run("echo a");
    assert_eq!((r.code, r.failed, r.stdout.trim()), (Some(0), None, "a"));
    let r = run(EATER);
    let why = r.failed.unwrap_or_default();
    assert!(why.starts_with("memory ran out"), "{:?}: {why}", r.code);
    for d in ["job-check", "job-check-1"] {
        assert!(!jobs.dir.join(d).exists(), "{d} was left");
    }
}

/// The loop's own build on the machine, past the bound (build 313): it has no
/// answer, with words for why, so a gate the machine's memory cut is never taken
/// for a red one. One that fits answers as ever.
#[test]
fn an_own_run_past_the_groups_memory_has_no_answer() {
    let Some(scope) = Scope::start("self") else {
        return skip("an_own_run_past_the_groups_memory_has_no_answer");
    };
    let _jobs = scope.group(BOUND);
    let dir = tempfile::tempdir().unwrap();
    let run = |script: &str| {
        let log = std::fs::File::create(dir.path().join("log")).unwrap();
        let argv = ["bash", "-c", script].map(String::from);
        let env = vec![("PATH".into(), std::env::var("PATH").unwrap_or_default())];
        theseus_kernel::machine_run::run_logged(&argv, dir.path(), env, log, 60_000)
    };
    let l = run(&format!("set -o pipefail; {EATER}"));
    let why = l.failed.unwrap_or_default();
    assert!(
        why.starts_with("memory ran out (all jobs together get at most 0.2 GB"),
        "{:?}: {why}",
        l.code
    );
    let l = run("exit 3");
    assert_eq!((l.code, l.failed), (Some(3), None));
}

/// The unit as docs/user-service.md has it for the group (build 313): the real
/// daemon in the leaf `DelegateSubgroup=` names, its jobs beside it under the
/// configured part of the memory. Killed while a job lives there, it starts
/// again, which it could not in a leaf of its own making (219/CGROUP), and the
/// job lives on under the bound. Before systemd 254 there is no such line.
#[test]
fn a_unit_with_a_jobs_group_restarts_while_a_job_lives_in_it() {
    let version = Command::new("systemctl").arg("--version").output();
    let version: u32 = version
        .ok()
        .and_then(|o| {
            let text = String::from_utf8_lossy(&o.stdout).into_owned();
            text.split_whitespace().nth(1)?.parse().ok()
        })
        .unwrap_or(0);
    if version < 254 {
        return skip("a_unit_with_a_jobs_group_restarts_while_a_job_lives_in_it (systemd < 254)");
    }
    let dir = tempfile::tempdir().unwrap();
    let path = |p: &str| dir.path().join(p);
    let unit = format!("theseus-test-group-{}.service", std::process::id());
    if !daemon_unit(dir.path(), &unit, &["DelegateSubgroup=daemon"]) {
        return skip("a_unit_with_a_jobs_group_restarts_while_a_job_lives_in_it");
    }
    let stop = Stop(unit.clone());
    let log = || std::fs::read_to_string(path("theseusd.log")).unwrap_or_default();
    let phase = || -> Option<serde_json::Value> {
        let h = call(&path("sock"), "health").ok()?;
        let p = h["startup"]
            .as_array()?
            .iter()
            .find(|p| p["name"] == "cgroup")?
            .clone();
        p["end_us"].as_u64().map(|_| p["detail"].clone())
    };
    let main = || show(&unit, "MainPID").parse::<i32>().unwrap_or(0);
    let limit = Duration::from_secs(20);
    // The group has its bound before the first answer, so before a job can start: systemd is asked only seconds later.
    wait_for("the daemon's first answer", limit, || {
        call(&path("sock"), "health").ok()
    });
    let bound = std::fs::read_to_string(unit_dir(&unit).unwrap().join("jobs/memory.max"));
    assert!(phase().is_none(), "too late to tell");
    assert!(
        bound.as_ref().is_ok_and(|b| b.trim() != "max"),
        "{bound:?}\n{}",
        log()
    );
    let d = wait_for("the daemon's cgroup phase", limit, &phase);
    assert_eq!(d["state"], "delegated", "{d}\n{}", log());
    let jobs = Jobs {
        dir: PathBuf::from(d["dir"].as_str().unwrap()),
        pids_max: 64,
    };
    assert_eq!(jobs.dir, unit_dir(&unit).unwrap().join("jobs"));
    let total = std::fs::read_to_string("/proc/meminfo").unwrap();
    let total: u64 = total
        .lines()
        .find_map(|l| {
            l.strip_prefix("MemTotal:")?
                .split_whitespace()
                .next()?
                .parse()
                .ok()
        })
        .unwrap();
    let share = d["memory_max"].as_u64().unwrap() as f64 / (total * 1024) as f64;
    assert!((0.79..0.81).contains(&share), "{share} of the memory: {d}");
    let own = std::fs::read_to_string(format!("/proc/{}/cgroup", main())).unwrap();
    assert!(
        own.trim_end().ends_with(&format!("/{unit}/daemon")),
        "{own}"
    );

    let rig = Rig::new();
    let wrapper = rig.start(&jobs, "act_alive", "echo up > up; exec sleep 60");
    wait_for("the job", limit, || {
        rig.dir.path().join("up").exists().then_some(())
    });
    let first = main();
    // SAFETY: a signal to the unit's main process, this test's daemon.
    unsafe { libc::kill(first, libc::SIGKILL) };
    wait_for("the restart", limit, || {
        (show(&unit, "NRestarts") == "1"
            && show(&unit, "SubState") == "running"
            && ![0, first].contains(&main()))
        .then_some(())
    });
    let again = wait_for("the next daemon's cgroup phase", limit, &phase);
    assert_eq!(again, d, "the same group, the same bound\n{}", log());
    assert_eq!(
        tasks(&jobs.dir.join("job-act_alive")),
        1,
        "the job lives on"
    );
    another_daemon_in_the_unit_takes_nothing(&path("daemon-of-another"), &jobs, main());
    let v = job::terminate(&rig.spool, wrapper, "act_alive", Duration::from_millis(300));
    assert!(v.verified(), "{v:?}");
    drop(stop);
    for d in ["jobs/job-act_alive", "jobs", "daemon", ""] {
        let _ = std::fs::remove_dir(jobs.dir.parent().unwrap().join(d));
    }
}

/// A scratch daemon that runs in the unit of the daemon `main`, as one started in a terminal of that one's does, with the
/// pid systemd gave `main` in its environment: it takes neither the group of `jobs` nor its bound for its own.
fn another_daemon_in_the_unit_takes_nothing(dir: &Path, jobs: &Jobs, main: i32) {
    let theseusd = PathBuf::from(env!("CARGO_BIN_EXE_theseusd"));
    std::fs::create_dir_all(dir.join("projects")).unwrap();
    let mut note: toml::Table = common::safe_note(&theseusd, &dir.join("projects"), 100.0)
        .parse()
        .unwrap();
    common::table(&mut note, "tools").insert("jobs_memory_percent".into(), 3.into());
    std::fs::write(dir.join("config.toml"), toml::to_string(&note).unwrap()).unwrap();
    let bound = || std::fs::read_to_string(jobs.dir.join("memory.max")).unwrap();
    let before = bound();
    let mut other = Command::new("sh")
        .args(["-c", "echo $$ > \"$0\" && : > moved && exec \"$@\""])
        .arg(jobs.dir.parent().unwrap().join("daemon/cgroup.procs"))
        .arg(&theseusd)
        .args([
            "--scratch",
            "--config",
            "config.toml",
            "--state-dir",
            "state",
        ])
        .args(["--socket", "sock"])
        .env("SYSTEMD_EXEC_PID", main.to_string())
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(std::fs::File::create(dir.join("log")).unwrap())
        .spawn()
        .unwrap();
    let t0 = Instant::now();
    let said = loop {
        let h = call(&dir.join("sock"), "health").unwrap_or_default();
        let p = (h["startup"].as_array().into_iter().flatten())
            .find(|p| p["name"] == "cgroup" && p["end_us"].is_u64())
            .map(|p| p["detail"].clone());
        let ended = other.try_wait().unwrap().is_some();
        if p.is_some() || ended || t0.elapsed() > Duration::from_secs(20) {
            break p;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let _ = other.kill();
    let _ = other.wait();
    if !dir.join("moved").exists() {
        return skip("another_daemon_in_the_unit_takes_nothing (no process may be moved there)");
    }
    let log = std::fs::read_to_string(dir.join("log")).unwrap_or_default();
    let said = said.unwrap_or_else(|| panic!("no cgroup phase\n{log}"));
    assert_eq!(said["state"], "none", "{said}");
    assert_eq!(bound(), before, "{said}");
}

/// `theseusd` on `common::safe_note` in `dir`, as a transient user service
/// named `unit` with the lines `theseusd install` writes that matter here:
/// `Delegate=yes`, `KillMode=process`, `Restart=on-failure`, and `more` (its socket
/// `sock`, its log `theseusd.log`). Whether systemd started it.
fn daemon_unit(dir: &Path, unit: &str, more: &[&str]) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let theseusd = PathBuf::from(env!("CARGO_BIN_EXE_theseusd"));
    let path = |p: &str| dir.join(p);
    std::fs::create_dir_all(path("bin")).unwrap();
    std::fs::create_dir_all(path("projects")).unwrap();
    std::fs::write(path("bin/op"), "#!/bin/sh\nexit 1\n").unwrap();
    std::fs::set_permissions(path("bin/op"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let note = common::safe_note(&theseusd, &path("projects"), 100.0);
    std::fs::write(path("config.toml"), note).unwrap();
    let props = [
        "Delegate=yes",
        "KillMode=process",
        "Restart=on-failure",
        "RestartSec=100ms",
    ];
    Command::new("systemd-run")
        .args(["--user", "-q", "--unit", unit])
        .args(props.iter().chain(more).map(|p| format!("--property={p}")))
        .arg(format!(
            "--property=StandardError=file:{}",
            path("theseusd.log").display()
        ))
        .arg(format!(
            "--setenv=PATH={}:{}",
            path("bin").display(),
            std::env::var("PATH").unwrap_or_default()
        ))
        .arg("--setenv=OP_SERVICE_ACCOUNT_TOKEN=test-not-a-token")
        .arg("--")
        .arg(&theseusd)
        .arg("--config")
        .arg(path("config.toml"))
        .arg("--state-dir")
        .arg(path("state"))
        .arg("--socket")
        .arg(path("sock"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Stops the transient unit, and forgets it, when dropped.
struct Stop(String);

impl Drop for Stop {
    fn drop(&mut self) {
        let dir = unit_dir(&self.0);
        for verb in ["stop", "reset-failed"] {
            let _ = Command::new("systemctl")
                .args(["--user", verb, &self.0])
                .stderr(Stdio::null())
                .status();
        }
        // As a scope's: a cgroup systemd left, now empty.
        if let Some(d) = dir {
            let _ = std::fs::remove_dir(d);
        }
    }
}

/// One JSON-RPC call on a daemon's socket: its result, or its error.
fn call(sock: &Path, method: &str) -> Result<serde_json::Value, String> {
    use std::io::{BufRead, Write};
    let s = std::os::unix::net::UnixStream::connect(sock).map_err(|e| e.to_string())?;
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let req = serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": null});
    (&s).write_all(format!("{req}\n").as_bytes())
        .map_err(|e| e.to_string())?;
    for line in std::io::BufReader::new(&s).lines() {
        let v: serde_json::Value =
            serde_json::from_str(&line.map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        if v["id"] == 1 {
            return Ok(v["result"].clone());
        }
    }
    Err("the connection closed".into())
}
