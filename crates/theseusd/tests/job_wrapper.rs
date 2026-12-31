//! The job wrapper as its own process (theseus-6qy), run as the kernel runs
//! it: `theseusd job-wrapper`, detached. It is a child subreaper, so a
//! double-forked descendant is reparented to it instead of to init; it reaps
//! the orphans that exit while the command runs; after the command exits it
//! reports as before, then lingers until the last descendant has exited, or
//! the job's limit has come and it stops what is left in a view of the job's own; and
//! a cancel stops its whole tree (M4 18a): the wrapper is asked alone, and
//! stops every descendant, one in its own session too.

mod common;

use common::Fixture;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use theseus_kernel::job::{self, WrapperArgs};
use theseus_kernel::Spool;

struct Rig {
    dir: tempfile::TempDir,
    spool: Spool,
}

impl Fixture for Rig {
    fn dir(&self) -> &std::path::Path {
        self.dir.path()
    }
}

impl Rig {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let spool = Spool::open(&dir.path().join("spool")).unwrap();
        Self { dir, spool }
    }

    /// Start `sh -c script` under a detached wrapper, in the rig's directory,
    /// which is `$1`. Returns the wrapper's pid.
    fn start(&self, id: &str, script: &str) -> u32 {
        self.start_with(id, script, None)
    }

    /// `start`, with the umask the daemon passes for the command.
    fn start_with(&self, id: &str, script: &str, umask: Option<u32>) -> u32 {
        self.start_capped(id, script, umask, job::DEFAULT_OUTPUT_MAX_BYTES)
    }

    /// `start_with`, with the cap on the job's output file the daemon passes
    /// (theseus-102).
    fn start_capped(
        &self,
        id: &str,
        script: &str,
        umask: Option<u32>,
        output_max_bytes: u64,
    ) -> u32 {
        self.start_limited(id, script, (umask, output_max_bytes), 60_000)
    }

    /// `start_capped`, with the job's limit in milliseconds.
    fn start_limited(
        &self,
        id: &str,
        script: &str,
        limits: (Option<u32>, u64),
        deadline_ms: u64,
    ) -> u32 {
        self.start_masked(id, script, limits, deadline_ms, None)
    }

    /// `start_limited`, under the light mask `mask`.
    fn start_masked(
        &self,
        id: &str,
        script: &str,
        (umask, output_max_bytes): (Option<u32>, u64),
        deadline_ms: u64,
        mask: Option<theseus_kernel::mask::MaskSpec>,
    ) -> u32 {
        let args = WrapperArgs {
            spool_dir: self.spool.dir().to_path_buf(),
            correlation_id: id.into(),
            deadline_ms,
            notify_socket: None,
            // `$1` is the rig's directory: every loop also ends when it is
            // gone, so a test that fails leaves nothing running.
            argv: vec![
                "sh".into(),
                "-c".into(),
                script.into(),
                "sh".into(),
                self.dir.path().display().to_string(),
            ],
            cwd: Some(self.dir.path().to_path_buf()),
            env: vec![("PATH".into(), std::env::var("PATH").unwrap_or_default())],
            umask,
            redact: vec![],
            output_max_bytes,
            sandbox: None,
            cgroup: None,
            mask,
        };
        job::spawn_detached(
            Path::new(env!("CARGO_BIN_EXE_theseusd")),
            &[job::WRAPPER_MODE],
            &self.spool,
            &args,
        )
        .unwrap()
    }

    /// A pid the job wrote to `file`.
    fn pid(&self, file: &str) -> u32 {
        wait_for(&format!("{file} to be written"), || {
            std::fs::read_to_string(self.path(file))
                .ok()
                .filter(|s| s.ends_with('\n'))
                .and_then(|s| s.trim().parse().ok())
        })
    }
}

/// `/proc/<pid>/stat`: the state letter and the parent's pid.
fn stat(pid: u32) -> Option<(char, u32)> {
    let s = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let mut f = s[s.rfind(')')? + 2..].split(' ');
    let state = f.next()?.chars().next()?;
    Some((state, f.next()?.parse().ok()?))
}

/// Running or sleeping: neither gone nor a zombie.
fn alive(pid: u32) -> bool {
    stat(pid).is_some_and(|(s, _)| s != 'Z' && s != 'X')
}

/// The children of `pid` that are zombies.
fn zombie_children(pid: u32) -> Vec<u32> {
    std::fs::read_dir("/proc")
        .unwrap()
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .filter(|&p| stat(p).is_some_and(|(s, pp)| s == 'Z' && pp == pid))
        .collect()
}

fn wait_for<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let t0 = Instant::now();
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(
            t0.elapsed() < Duration::from_secs(20),
            "timed out waiting for {what}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn kill(pid: u32) {
    let _ = std::process::Command::new("kill")
        .arg("-9")
        .arg(pid.to_string())
        .status();
}

/// A change in a watched directory: its label, the file's name, the mask.
type Change = (&'static str, String, u32);

/// Changes in a few directories, in the order they were made: one inotify
/// queue for all of them keeps the order of the calls that made its events.
struct Changes {
    fd: std::os::fd::OwnedFd,
    watched: Vec<(i32, &'static str)>,
}

impl Changes {
    /// Watch each directory, under its label, for a file closed after
    /// writing, one renamed in, and one removed.
    fn watch(dirs: &[(PathBuf, &'static str)]) -> Self {
        use std::os::fd::{AsRawFd, FromRawFd};
        use std::os::unix::ffi::OsStrExt;
        // SAFETY: no pointer is passed; a new descriptor or -1 comes back.
        let raw = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        assert!(raw >= 0, "inotify: {}", std::io::Error::last_os_error());
        // SAFETY: just opened, and owned by nothing else.
        let fd = unsafe { std::os::fd::OwnedFd::from_raw_fd(raw) };
        let mask = libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO | libc::IN_DELETE;
        let watched = dirs
            .iter()
            .map(|(dir, label)| {
                let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).unwrap();
                // SAFETY: a NUL-terminated path that outlives the call.
                let wd = unsafe { libc::inotify_add_watch(fd.as_raw_fd(), path.as_ptr(), mask) };
                assert!(wd >= 0, "watching {}", dir.display());
                (wd, *label)
            })
            .collect();
        Self { fd, watched }
    }

    /// Every change, in order, up to the first that `last` names; bounded.
    fn until(&self, last: impl Fn(&Change) -> bool) -> Vec<Change> {
        use std::os::fd::AsRawFd;
        let mut seen: Vec<Change> = Vec::new();
        let mut buf = [0u8; 4096];
        let t0 = Instant::now();
        while !seen.iter().any(&last) {
            assert!(
                t0.elapsed() < Duration::from_secs(20),
                "timed out waiting for the changes; seen: {seen:?}"
            );
            let mut pfd = libc::pollfd {
                fd: self.fd.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: one pollfd, and the count says one.
            unsafe { libc::poll(&mut pfd, 1, 100) };
            // SAFETY: the buffer and its length.
            let n = unsafe { libc::read(self.fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
            let Ok(n) = usize::try_from(n) else {
                continue;
            };
            // Each event: wd, mask, cookie, the name's length, then the name,
            // padded with NULs.
            let mut at = 0;
            while at + 16 <= n {
                let word =
                    |i: usize| u32::from_ne_bytes(buf[at + i..at + i + 4].try_into().unwrap());
                let (wd, mask, len) = (word(0) as i32, word(4), word(12) as usize);
                let name = buf[at + 16..at + 16 + len]
                    .split(|&b| b == 0)
                    .next()
                    .unwrap();
                let label = self
                    .watched
                    .iter()
                    .find(|(w, _)| *w == wd)
                    .map_or("?", |(_, l)| l);
                seen.push((label, String::from_utf8_lossy(name).into_owned(), mask));
                at += 16 + len;
            }
        }
        seen
    }
}

/// Review 2's H3 (theseus-wz2): a job's raw output, which the scrubber has
/// not seen, is the operator's alone (0600) whatever the umask, and the
/// job's command runs under the umask the daemon passed it, the operator's,
/// so what it makes in the workspace is made as their shell would make it.
#[test]
fn a_jobs_raw_output_is_private_and_its_command_has_the_operators_umask() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    let rig = Rig::new();
    let script = "umask > umask.tmp; mv umask.tmp umask.txt; : > made; echo out";
    rig.start_with("act_umask", script, Some(0o027));
    wait_for("the completion", || {
        rig.spool.read_completion("act_umask").unwrap()
    });
    let out = rig.spool.result_path("act_umask");
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "out\n");
    assert_eq!(mode(&out), 0o600, "the raw output");
    assert_eq!(
        std::fs::read_to_string(rig.path("umask.txt"))
            .unwrap()
            .trim(),
        "0027"
    );
    assert_eq!(mode(&rig.path("made")), 0o640, "a file the job made");
    // Without one, the command keeps the wrapper's (this test's) umask; the
    // output is 0600 all the same.
    rig.start_with("act_none", "umask > none.tmp; mv none.tmp none.txt", None);
    wait_for("the completion", || {
        rig.spool.read_completion("act_none").unwrap()
    });
    assert_eq!(mode(&rig.spool.result_path("act_none")), 0o600);
}

/// A grandchild orphaned by a double fork is the wrapper's child at once,
/// while the job's command still runs, and not init's. The command then
/// exits and is reported, and the wrapper lingers, marked in the spool,
/// until the grandchild ends; then it exits and the mark is gone.
#[test]
fn a_double_fork_stays_under_its_wrapper_which_lingers_until_it_ends() {
    let rig = Rig::new();
    let wrapper = rig.start(
        "act_linger",
        "echo $PPID > wrapper.pid; \
         ( setsid sh -c 'echo $$ > grandchild.pid; \
             while [ ! -e release ] && [ -d \"$1\" ]; do sleep 0.02; done' sh \"$1\" \
           > /dev/null 2>&1 < /dev/null & ); \
         while [ ! -e main.exit ] && [ -d \"$1\" ]; do sleep 0.02; done; echo done",
    );
    assert_eq!(rig.pid("wrapper.pid"), wrapper, "the command's parent");
    let grandchild = rig.pid("grandchild.pid");
    // Its parent, the subshell, exited at once: it was reparented to the
    // nearest subreaper, which is the wrapper, while the command runs.
    wait_for("the grandchild's reparenting", || {
        (stat(grandchild)?.1 == wrapper).then_some(())
    });
    assert!(rig.spool.lingering().is_empty(), "the command still runs");
    // The command exits: the result is reported as before.
    std::fs::write(rig.path("main.exit"), "").unwrap();
    let c = wait_for("the completion", || {
        rig.spool.read_completion("act_linger").unwrap()
    });
    assert_eq!(c.outcome, theseus_kernel::Outcome::Succeeded);
    assert_eq!(c.producer, format!("wrapper:{wrapper}"));
    // The wrapper lingers for the grandchild, and says so. It marks itself
    // before its report, then removes its pid file (theseus-v18k).
    let lingering = wait_for("the lingering mark", || {
        Some(rig.spool.lingering()).filter(|l| !l.is_empty())
    });
    assert_eq!(lingering, vec![("act_linger".to_string(), wrapper)]);
    wait_for("the pid file's removal", || {
        rig.spool.read_pid("act_linger").is_none().then_some(())
    });
    assert!(alive(wrapper) && alive(grandchild));
    assert_eq!(stat(grandchild).unwrap().1, wrapper);
    assert_eq!(
        job::wrapper_job(wrapper),
        job::WrapperIdentity::Job("act_linger".into())
    );
    // The grandchild ends; the wrapper reaps it and exits.
    std::fs::write(rig.path("release"), "").unwrap();
    wait_for("the wrapper to exit", || (!alive(wrapper)).then_some(()));
    assert!(!alive(grandchild));
    assert!(rig.spool.lingering().is_empty());
    assert!(!rig.path("spool/lingering/act_linger").exists());
    assert_eq!(
        job::wrapper_job(wrapper),
        job::WrapperIdentity::NotWrapper,
        "an exited wrapper is none"
    );
}

impl Rig {
    /// The mask that gives a job a runtime directory of its own. It hides one of the rig's too, as the daemon's
    /// always hides one: the cover of each file is made there, and a job's own view has files at the runtime
    /// directory, so a test run by a job needs it.
    fn own_view(&self) -> theseus_kernel::mask::MaskSpec {
        let hidden = self.path("hidden");
        std::fs::create_dir_all(&hidden).unwrap();
        theseus_kernel::mask::MaskSpec {
            private: vec![runtime_dir()],
            hide: vec![hidden],
            ..Default::default()
        }
    }

    /// A job that leaves a stand-in agent running (a script named `gpg-agent`, which ends only with
    /// the rig's directory) and exits, `beside` it another process that ends with the file `release`
    /// when there is one; under the mask, `/run/user/<uid>` its own, when `masked`. The wrapper,
    /// once the job has reported, and the agent.
    fn leaves_an_agent(&self, id: &str, masked: bool, beside: bool, limit_ms: u64) -> (u32, u32) {
        use std::os::unix::fs::PermissionsExt;
        let agent = self.path("gpg-agent");
        std::fs::write(
            &agent,
            // Asleep in the shell itself: a `sleep` would be a process of the job's beside it.
            "#!/bin/bash\nexec 3<> fifo\necho $$ > agent.tmp; mv agent.tmp agent.pid\n\
             while [ -d \"$1\" ]; do read -t 0.2 x <&3; done\n",
        )
        .unwrap();
        std::fs::set_permissions(&agent, std::fs::Permissions::from_mode(0o755)).unwrap();
        let other =
            "( setsid sh -c 'while [ ! -e release ] && [ -d \"$1\" ]; do sleep 0.02; done' \
                       sh \"$1\" > /dev/null 2>&1 < /dev/null & ); ";
        let script = format!(
            "mkfifo fifo; {}( setsid ./gpg-agent \"$1\" > /dev/null 2>&1 < /dev/null & ); \
             while [ ! -e agent.pid ]; do sleep 0.02; done; \
             if [ -e hops ]; then ./hop $(cat hops) > /dev/null 2>&1 < /dev/null & fi",
            if beside { other } else { "" }
        );
        let limits = (None, job::DEFAULT_OUTPUT_MAX_BYTES);
        let mask = masked.then(|| self.own_view());
        let wrapper = self.start_masked(id, &script, limits, limit_ms, mask);
        let c = wait_for("the completion", || self.spool.read_completion(id).unwrap());
        assert_eq!(c.outcome, theseus_kernel::Outcome::Succeeded, "{c:?}");
        (wrapper, self.pid("agent.pid"))
    }
}

/// Where gpg keeps its agent's sockets, and what a masked job gets one of its own of.
fn runtime_dir() -> PathBuf {
    // SAFETY: geteuid cannot fail.
    PathBuf::from(format!("/run/user/{}", unsafe { libc::geteuid() }))
}

/// Why no job here has a view of its own, said; none when one can.
fn no_own_view() -> bool {
    // SAFETY: geteuid cannot fail.
    let no = unsafe { libc::geteuid() } == 0 || !runtime_dir().is_dir();
    if no {
        eprintln!(
            "skipped: root's jobs get no mask, and one with no {} has none of its own",
            runtime_dir().display()
        );
    }
    no
}

/// A masked job's `gpg` that finds no agent starts one, in the runtime directory that is the job's
/// own: nobody reaches it once the job's processes are gone, and it never ends by itself. The
/// wrapper stops it and ends, so the job does too; it ran on past its limit before. While another
/// process of the job is left, the agent stays with it.
#[test]
fn a_key_agent_left_alone_in_a_masked_jobs_view_does_not_keep_the_wrapper() {
    if unsafe { libc::geteuid() } == 0 {
        eprintln!("skipped: a root daemon's jobs get no mask; run as an ordinary user");
        return;
    }
    if !runtime_dir().is_dir() {
        eprintln!(
            "skipped: no {}, so no job has one of its own",
            runtime_dir().display()
        );
        return;
    }
    let rig = Rig::new();
    let (wrapper, agent) = rig.leaves_an_agent("act_agent", true, false, 60_000);
    wait_for("the wrapper to end", || (!alive(wrapper)).then_some(()));
    assert!(!alive(agent), "the agent outlived its job");
    assert!(rig.spool.lingering().is_empty());

    let rig = Rig::new();
    let (wrapper, agent) = rig.leaves_an_agent("act_beside", true, true, 60_000);
    wait_for("the lingering mark", || {
        (!rig.spool.lingering().is_empty()).then_some(())
    });
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        alive(wrapper) && alive(agent),
        "the job's other process may use it"
    );
    std::fs::write(rig.path("release"), "").unwrap();
    wait_for("the wrapper to end", || (!alive(wrapper)).then_some(()));
    assert!(!alive(agent));
}

/// The job's last process hands on to a child and exits, hundreds of times over, each exit a moment
/// at which a look at the tree can miss the next one: the agent is there for every one of them, and
/// goes when the last has ended.
#[test]
fn an_agent_is_never_ended_under_a_process_that_changes_its_parent() {
    if unsafe { libc::geteuid() } == 0 || !runtime_dir().is_dir() {
        eprintln!("skipped: no mask, or no runtime directory, for this user's jobs");
        return;
    }
    use std::os::unix::fs::PermissionsExt;
    let rig = Rig::new();
    let hop = rig.path("hop");
    std::fs::write(
        &hop,
        "#!/bin/sh\nread a < agent.pid || exit\nkill -0 $a || echo \"$1\" >> lost\n\
         if [ $1 -gt 0 ]; then ./hop $(($1 - 1)) & else : > hopped; fi\n",
    )
    .unwrap();
    std::fs::set_permissions(&hop, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(rig.path("hops"), "200").unwrap();
    let (wrapper, agent) = rig.leaves_an_agent("act_hops", true, false, 60_000);
    wait_for("the wrapper to end", || (!alive(wrapper)).then_some(()));
    assert!(rig.path("hopped").exists(), "the hops were cut short");
    let lost = std::fs::read_to_string(rig.path("lost")).unwrap_or_default();
    assert!(lost.is_empty(), "no agent at these hops: {lost}");
    assert!(!alive(agent));
}

/// Without the mask the runtime directory is the operator's own, and an agent started there can
/// serve all of it: the wrapper leaves it alone and lingers for it, as for any other process.
#[test]
fn an_agent_in_the_operators_own_view_is_left_running() {
    let rig = Rig::new();
    let (wrapper, agent) = rig.leaves_an_agent("act_open", false, false, 60_000);
    wait_for("the lingering mark", || {
        (!rig.spool.lingering().is_empty()).then_some(())
    });
    std::thread::sleep(Duration::from_millis(300));
    assert!(alive(wrapper) && alive(agent));
    kill(agent);
    wait_for("the wrapper to end", || (!alive(wrapper)).then_some(()));
}

/// Once its command has started a wrapper keeps what that left running, whether or not it can say so: the report
/// cannot be written (here its directory takes no new file, as a full disk takes none), and the wrapper stays, its
/// pid file naming it, says it when it can, and goes with the last of the job. It went at once, and what was left
/// had no wrapper for anyone to find.
#[test]
fn a_wrapper_that_cannot_report_stays_for_what_its_command_left() {
    use std::os::unix::fs::PermissionsExt;
    if unsafe { libc::geteuid() } == 0 {
        eprintln!("skipped: root writes in any directory");
        return;
    }
    let rig = Rig::new();
    let script = "( setsid sh -c 'echo $$ > left.tmp; mv left.tmp left.pid; \
         while [ ! -e release ] && [ -d \"$1\" ]; do sleep 0.02; done' sh \"$1\" > /dev/null 2>&1 < /dev/null & ); \
         while [ ! -e left.pid ]; do sleep 0.02; done; chmod 555 spool spool/lingering";
    let wrapper = rig.start("act_full", script);
    let left = rig.pid("left.pid");
    let shut = |p: &str| std::fs::metadata(rig.path(p)).unwrap().permissions().mode() & 0o200 == 0;
    wait_for("the spool to take nothing", || {
        shut("spool/lingering").then_some(())
    });
    std::thread::sleep(Duration::from_secs(2));
    let kept = alive(wrapper) && alive(left);
    let named = rig.spool.read_pid("act_full");
    for d in ["spool", "spool/lingering"] {
        std::fs::set_permissions(rig.path(d), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    if !kept {
        std::fs::write(rig.path("release"), "").unwrap();
    }
    assert!(kept, "the wrapper left its job");
    assert_eq!(named, Some(wrapper), "the spool names the wrapper");
    let c = wait_for("the report", || {
        rig.spool.read_completion("act_full").unwrap()
    });
    assert_eq!(c.outcome, theseus_kernel::Outcome::Succeeded, "{c:?}");
    wait_for("the marker alone", || {
        (rig.spool.lingering() == [("act_full".to_string(), wrapper)]
            && rig.spool.read_pid("act_full").is_none())
        .then_some(())
    });
    std::fs::write(rig.path("release"), "").unwrap();
    wait_for("the wrapper to end", || (!alive(wrapper)).then_some(()));
    assert!(!alive(left) && rig.spool.lingering().is_empty());
}

/// A stop's verdict that cannot be written ends no wrapper early either: it finishes as it does with one, and its
/// pid file goes with it.
#[test]
fn a_wrapper_that_cannot_write_its_verdict_finishes_all_the_same() {
    if unsafe { libc::geteuid() } == 0 {
        eprintln!("skipped: root writes in any directory");
        return;
    }
    let rig = Rig::new();
    let script = "chmod 555 spool/stops; echo $$ > up.tmp; mv up.tmp up.pid; \
         while [ -d \"$1\" ]; do sleep 0.02; done";
    let wrapper = rig.start("act_mute", script);
    let command = rig.pid("up.pid");
    assert!(job::ask_to_stop(wrapper, Duration::from_millis(200)));
    wait_for("the wrapper to end", || (!alive(wrapper)).then_some(()));
    assert!(!alive(command) && rig.spool.read_stop("act_mute").is_none());
    assert_eq!(
        rig.spool.read_pid("act_mute"),
        None,
        "it left by its last step"
    );
}

/// What a job's command left running in a view of the job's own has the job's limit and no more: the wrapper lingered for a
/// headless browser for as long as it lived, eight hours past the job's hour (2026-12-29), and a daemon
/// started again would not unlock the signing key meanwhile. At the limit the leftovers are stopped
/// as any stop stops them, one that ignores SIGTERM too, and the wrapper ends. The job's own report, made
/// long before, stands.
#[test]
fn what_a_job_left_running_is_ended_at_the_jobs_limit() {
    if no_own_view() {
        return;
    }
    const LIMIT: Duration = Duration::from_secs(3);
    let rig = Rig::new();
    let t0 = Instant::now();
    let left = |name: &str, trap: &str| {
        format!(
            "( setsid sh -c '{trap} echo $$ > {name}.tmp; mv {name}.tmp {name}.pid; \
             while [ -d \"$1\" ]; do sleep 0.02; done' sh \"$1\" > /dev/null 2>&1 < /dev/null & ); \
             while [ ! -e {name}.pid ]; do sleep 0.02; done; "
        )
    };
    let script = format!(
        "{}{}echo done",
        left("plain", ""),
        left("deaf", "trap \"\" TERM;")
    );
    let limits = (None, job::DEFAULT_OUTPUT_MAX_BYTES);
    let limit = LIMIT.as_millis() as u64;
    let wrapper = rig.start_masked("act_left", &script, limits, limit, Some(rig.own_view()));
    let c = wait_for("the completion", || {
        rig.spool.read_completion("act_left").unwrap()
    });
    assert_eq!(c.outcome, theseus_kernel::Outcome::Succeeded, "{c:?}");
    let (plain, deaf) = (rig.pid("plain.pid"), rig.pid("deaf.pid"));
    let before = [wrapper, plain, deaf].map(alive);
    // A loaded machine may take the whole limit to get here.
    if t0.elapsed() < LIMIT {
        assert_eq!(before, [true; 3], "until the limit they run on");
    }
    wait_for("the wrapper to end", || (!alive(wrapper)).then_some(()));
    assert!(t0.elapsed() >= LIMIT, "not before the job's limit");
    assert!(!alive(plain) && !alive(deaf), "a leftover outlived its job");
    assert!(rig.spool.lingering().is_empty());
    let c = rig.spool.read_completion("act_left").unwrap().unwrap();
    assert_eq!(c.outcome, theseus_kernel::Outcome::Succeeded, "{c:?}");
}

/// A leftover that never rests, one short orphan after another for the wrapper to reap, is stopped at the
/// limit like any other: no look at the tree waits for it to be still.
#[test]
fn a_leftover_that_keeps_forking_is_ended_at_the_limit_too() {
    if no_own_view() {
        return;
    }
    let rig = Rig::new();
    let script = "( setsid sh -c 'echo $$ > churn.tmp; mv churn.tmp churn.pid; \
         while [ -d \"$1\" ]; do ( true & ); done' sh \"$1\" > /dev/null 2>&1 < /dev/null & ); \
         while [ ! -e churn.pid ]; do sleep 0.02; done";
    let limits = (None, job::DEFAULT_OUTPUT_MAX_BYTES);
    let wrapper = rig.start_masked("act_churn", script, limits, 1_500, Some(rig.own_view()));
    let churn = rig.pid("churn.pid");
    wait_for("the wrapper to end", || (!alive(wrapper)).then_some(()));
    assert!(!alive(churn), "the leftover outlived its job");
}

/// Nobody asked for the stop at the limit, so nothing in the operator's own view is stopped by it, a key agent or
/// any other program: what runs there may serve more than the job. Any but an agent told by its name was stopped,
/// one whose name could not be read among them. The wrapper stays with them, and a cancel still ends them all.
#[test]
fn at_the_limit_nothing_in_the_operators_own_view_is_stopped() {
    let rig = Rig::new();
    let (wrapper, agent) = rig.leaves_an_agent("act_open_limit", false, true, 1_500);
    let below = || theseus_kernel::tree::descendants(wrapper);
    let other = wait_for("both leftovers", || {
        below().into_iter().map(|p| p.pid).find(|p| *p != agent)
    });
    // The limit, and a stop's grace past it.
    std::thread::sleep(Duration::from_millis(1_500) + job::STOP_GRACE);
    let other_runs = || below().iter().any(|p| p.pid != agent);
    let left = (alive(wrapper), alive(agent), other_runs());
    let v = job::terminate(&rig.spool, wrapper, "act_open_limit", job::STOP_GRACE);
    assert_eq!(left, (true, true, true), "{other}");
    assert!(!alive(agent) && !alive(wrapper), "{v:?}");
}

/// theseus-v18k: a wrapper that will linger marks itself before it reports.
/// A reader that takes the report removes the job's pid file (a turn's look
/// does so at once) and asks `wrapper_lives` before it removes the job's raw
/// output, which a lingering wrapper still writes: so from the report on,
/// the marker must name the wrapper. The order is read from inotify, whose
/// one queue for three of the spool's directories keeps the order of the
/// wrapper's calls: the marker written whole, the completion renamed into
/// place, then the pid file removed. The marker came after both before, and
/// a look between read the wrapper as gone.
#[test]
fn a_wrapper_that_will_linger_marks_itself_before_it_reports() {
    let rig = Rig::new();
    let id = "act_order";
    let wrapper = rig.start(
        id,
        "( setsid sh -c 'echo $$ > grandchild.pid; \
             while [ ! -e release ] && [ -d \"$1\" ]; do sleep 0.02; done' sh \"$1\" \
           > /dev/null 2>&1 < /dev/null & ); \
         while [ ! -e main.exit ] && [ -d \"$1\" ]; do sleep 0.02; done",
    );
    let grandchild = rig.pid("grandchild.pid");
    wait_for("the grandchild's reparenting", || {
        (stat(grandchild)?.1 == wrapper).then_some(())
    });
    let spool = rig.spool.dir();
    let changes = Changes::watch(&[
        (spool.to_path_buf(), "spool"),
        (spool.join("pids"), "pids"),
        (spool.join("lingering"), "lingering"),
    ]);
    std::fs::write(rig.path("main.exit"), "").unwrap();
    let removed =
        |(dir, name, mask): &Change| *dir == "pids" && name == id && mask & libc::IN_DELETE != 0;
    let seen = changes.until(removed);
    let report = format!("{id}.json");
    let order: Vec<&str> = seen
        .iter()
        .filter_map(|c| match c {
            ("lingering", name, mask) if name == id && mask & libc::IN_CLOSE_WRITE != 0 => {
                Some("the marker written")
            }
            ("spool", name, mask) if *name == report && mask & libc::IN_MOVED_TO != 0 => {
                Some("the report")
            }
            c if removed(c) => Some("the pid file removed"),
            _ => None,
        })
        .collect();
    assert_eq!(
        order,
        ["the marker written", "the report", "the pid file removed"],
        "the spool's changes: {seen:?}"
    );
    assert_eq!(rig.spool.lingering(), vec![(id.to_string(), wrapper)]);
    assert!(rig.spool.wrapper_lives(id));
    // The grandchild ends; the wrapper exits, and its marker goes.
    std::fs::write(rig.path("release"), "").unwrap();
    wait_for("the wrapper to exit", || (!alive(wrapper)).then_some(()));
    assert!(!rig.spool.wrapper_lives(id));
    assert!(!rig.path("spool/lingering/act_order").exists());
}

/// Orphans that exit while the command runs are reaped at once: none waits
/// as a zombie under the wrapper.
#[test]
fn orphans_that_exit_while_the_command_runs_are_reaped() {
    let rig = Rig::new();
    let wrapper = rig.start(
        "act_reap",
        "for i in 1 2 3 4 5 6 7 8; do ( sleep 0.05 & ); done; touch forked; \
         while [ ! -e main.exit ] && [ -d \"$1\" ]; do sleep 0.02; done",
    );
    wait_for("the forks", || rig.path("forked").exists().then_some(()));
    // Each orphan was reparented to the wrapper and has exited by now.
    std::thread::sleep(Duration::from_millis(300));
    assert!(alive(wrapper));
    assert_eq!(zombie_children(wrapper), Vec::<u32>::new());
    std::fs::write(rig.path("main.exit"), "").unwrap();
    wait_for("the wrapper to exit", || (!alive(wrapper)).then_some(()));
    assert!(
        rig.spool.lingering().is_empty(),
        "nothing was left to wait for"
    );
}

/// Tier 7.1 (review F2): a running wrapper sleeps until its command ends,
/// where it looked every 20 ms. Over a second of a command that does nothing,
/// its main thread is switched out a handful of times, not fifty; then the
/// command's end wakes it, and it reports.
#[test]
fn a_running_wrapper_sleeps_until_its_command_ends() {
    let rig = Rig::new();
    let wrapper = rig.start("act_sleep", "echo $$ > main.pid; exec sleep 1.6");
    rig.pid("main.pid");
    let switches = || -> u64 {
        std::fs::read_to_string(format!("/proc/{wrapper}/status"))
            .unwrap()
            .lines()
            .find_map(|l| l.strip_prefix("voluntary_ctxt_switches:"))
            .unwrap()
            .trim()
            .parse()
            .unwrap()
    };
    std::thread::sleep(Duration::from_millis(100));
    let before = switches();
    std::thread::sleep(Duration::from_secs(1));
    let woke = switches() - before;
    assert!(woke <= 5, "the wrapper woke {woke} times in a second");
    let c = wait_for("the completion", || {
        rig.spool.read_completion("act_sleep").unwrap()
    });
    assert_eq!(c.outcome, theseus_kernel::Outcome::Succeeded);
    wait_for("the wrapper to exit", || (!alive(wrapper)).then_some(()));
}

/// A command that leaves nothing running: the wrapper exits with it, and
/// never marks itself lingering.
#[test]
fn a_wrapper_with_nothing_left_exits_with_its_command() {
    let rig = Rig::new();
    let wrapper = rig.start("act_plain", "echo hi");
    let c = wait_for("the completion", || {
        rig.spool.read_completion("act_plain").unwrap()
    });
    assert_eq!(c.outcome, theseus_kernel::Outcome::Succeeded);
    wait_for("the wrapper to exit", || (!alive(wrapper)).then_some(()));
    assert!(!rig.path("spool/lingering/act_plain").exists());
    let out = std::fs::read_to_string(c.result_ref.unwrap()).unwrap();
    assert_eq!(out, "hi\n");
}

/// Review 2's R3 (theseus-102): a job that prints far past the cap leaves its
/// file within the cap, runs to its own end (the wrapper reads on and counts,
/// it never stops the command for printing), and its completion says what
/// was dropped and what the cap was. The cap reaches the wrapper on its
/// command line, as the daemon passes it. Since theseus-gsn9 the file keeps
/// both ends: the head, a marker, and the exact last bytes, its verdict
/// among them, which the wrapper's ring held until the pipe's end.
#[test]
fn a_job_that_prints_past_the_cap_keeps_both_ends_and_runs_to_its_end() {
    let rig = Rig::new();
    let cap = 64 * 1024;
    let printed = 5 * 1024 * 1024 + "the end\n".len() as u64;
    rig.start_capped(
        "act_chatty",
        "head -c 5242880 /dev/zero | tr '\\0' '\\n'; echo 'the end'; : > after; exit 3",
        None,
        cap,
    );
    let c = wait_for("the completion", || {
        rig.spool.read_completion("act_chatty").unwrap()
    });
    assert!(rig.path("after").exists(), "the job ran to its end");
    let (head, tail) = theseus_kernel::redact::split(cap);
    assert_eq!((head, tail), (32_640, 32_768));
    let dropped = printed - head - tail;
    let marker = theseus_kernel::redact::marker(dropped, tail);
    let detail = c.detail.unwrap();
    assert_eq!(detail["exit_code"], 3, "{detail}");
    assert_eq!(
        detail["bytes"],
        head + marker.len() as u64 + tail,
        "{detail}"
    );
    assert_eq!(detail["truncated"], true, "{detail}");
    assert_eq!(detail["dropped"], dropped, "{detail}");
    assert_eq!(
        (detail["head"].as_u64(), detail["tail"].as_u64()),
        (Some(head), Some(tail)),
        "{detail}"
    );
    assert_eq!(detail["output_max_bytes"], cap, "{detail}");
    let out = std::fs::read(c.result_ref.unwrap()).unwrap();
    assert!(out.len() as u64 <= cap, "{}", out.len());
    let (first, rest) = out.split_at(head as usize);
    assert!(
        first.iter().all(|&b| b == b'\n'),
        "the first bytes it printed"
    );
    let (between, end) = rest.split_at(marker.len());
    assert_eq!(between, marker.as_bytes());
    assert_eq!(end.len() as u64, tail);
    assert!(end.ends_with(b"\n\nthe end\n"), "the last bytes it printed");
    assert!(end[..end.len() - 8].iter().all(|&b| b == b'\n'));
}

/// A command that ignores SIGTERM, as `trap '' TERM` makes it (its `sleep`s
/// inherit the ignore), writing `main<i>.pid`, until the rig is gone.
fn stubborn(i: usize) -> String {
    format!("trap '' TERM; echo $$ > main{i}.pid; while [ -d \"$1\" ]; do sleep 0.05; done")
}

/// [`stubborn`], and it writes the time (microseconds since the epoch) at which its trap took the SIGTERM to
/// `term<i>` in `evidence`, a directory of memory, read with no fork, as the trap began: the order of the
/// signals, which no load changes. The trap forks nothing and makes no file on the test's disk, which waits on
/// the disk's journal when a loaded machine's journal is full (the same trap in `stops.rs` was found blocked
/// there, its file created and empty, when its grace ended).
fn stubborn_timed(i: usize, evidence: &Path) -> String {
    let evidence = evidence.display();
    format!(
        "exec bash -s \"$1\" <<'BASH'\n\
         trap 't=$EPOCHREALTIME; trap \"\" TERM; printf \"%s\\n\" \"${{t/[.,]/}}\" > {evidence}/term{i}' TERM\n\
         echo $$ > main{i}.pid\n\
         while [ -d \"$1\" ]; do sleep 0.05; done\n\
         BASH\n"
    )
}

/// What review 2's S2 hid (theseus-bzq): the wrapper died at SIGTERM, so a
/// cancel that waited on the wrapper alone said the job was gone at once,
/// and a command that ignores SIGTERM ran on, orphaned. Since 18a the
/// wrapper stops its tree: the grace passes, the freeze and SIGKILL end the
/// command, and only then is the job gone, verified.
///
/// Its wrapper has `job::ANSWER_WAIT` (3 s, the product's) after the grace to kill and answer, and on a
/// machine that starves it of a core it can miss that. Scaling the test's grace moves only where the window
/// starts, not its 3 s, so the test is not scaled (theseus-20; the answer window is the product's).
#[test]
fn a_cancel_waits_out_a_command_that_ignores_sigterm_then_kills_it() {
    let rig = Rig::new();
    let wrapper = rig.start("act_stubborn", &stubborn(0));
    let main = rig.pid("main0.pid");
    let busy = theseus_sim::busy_factor() as u32;
    let grace = Duration::from_millis(400) * busy;
    let t0 = Instant::now();
    let v = job::terminate(&rig.spool, wrapper, "act_stubborn", grace);
    assert!(v.verified(), "{v:?}");
    let took = t0.elapsed();
    assert!(!alive(main), "the command is gone");
    assert!(took >= grace, "it waited out the grace: {took:?}");
    assert!(took < grace + Duration::from_secs(1) * busy, "{took:?}");
}

/// Review 2's S2 (theseus-bzq): three jobs that ignore SIGTERM, stopped
/// together, cost one grace, not three: each group gets SIGTERM at once, the
/// grace is shared, and the stragglers get SIGKILL together. Every command
/// is gone after it.
#[test]
fn three_jobs_that_ignore_sigterm_are_stopped_in_one_grace() {
    let rig = Rig::new();
    let evidence =
        tempfile::tempdir_in("/dev/shm").unwrap_or_else(|_| tempfile::tempdir().unwrap());
    let (mut jobs, mut mains) = (vec![], vec![]);
    for i in 0..3 {
        let id = format!("act_stubborn_{i}");
        jobs.push((rig.start(&id, &stubborn_timed(i, evidence.path())), id));
        mains.push(rig.pid(&format!("main{i}.pid")));
    }
    // The grace is an input, held in proportion on a busy machine (1 on a quiet one, theseus-20).
    let grace = Duration::from_millis(600) * theseus_sim::busy_factor() as u32;
    let t0 = Instant::now();
    let mut stop = job::Stopping::start(&rig.spool, jobs, grace);
    while let Some(wait) = stop.poll() {
        std::thread::sleep(wait);
    }
    let took = t0.elapsed();
    assert!(stop.all_gone());
    for main in mains {
        assert!(!alive(main), "command {main} is gone");
    }
    assert!(took >= grace, "{took:?}");
    // One grace, not three, by order and not by a stopwatch (as `stops.rs` does): every command had its SIGTERM
    // before any command's grace was out. Stopped one after another, each next one is signalled only after the
    // last one's grace, however fast the machine; stopped together, they are signalled at once, however slow.
    let terms: Vec<u128> = (0..3)
        .map(|i| {
            let t = std::fs::read_to_string(evidence.path().join(format!("term{i}")))
                .unwrap_or_default();
            t.trim()
                .parse()
                .unwrap_or_else(|_| panic!("command {i} had no SIGTERM: {t:?}"))
        })
        .collect();
    let spread =
        Duration::from_micros((terms.iter().max().unwrap() - terms.iter().min().unwrap()) as u64);
    assert!(
        spread < grace,
        "one grace, not three: the SIGTERMs came {spread:?} apart, the grace {grace:?}"
    );
}

/// A job cut at its limit whose command ignores SIGTERM is ended, and its completion written, within the limit and
/// the worst case of its own kill (`CUT_WORST`): the sum of the product's constants that a call's wait adds to the
/// job's limit. The grace is the real cost (the command ends only at SIGKILL), so it is also not shorter than it. A
/// speed promise under `Busy`: on a machine that gives a thread a fraction of a core the bound is held in proportion,
/// never past `BOUND_CAP` times.
#[test]
fn a_job_cut_at_its_limit_that_ignores_sigterm_is_ended_within_the_worst_case_of_its_kill() {
    let rig = Rig::new();
    let limit = Duration::from_millis(500);
    let busy = theseus_sim::Busy::before();
    let t0 = Instant::now();
    rig.start_limited(
        "act_cut_worst",
        &stubborn(0),
        (None, job::DEFAULT_OUTPUT_MAX_BYTES),
        limit.as_millis() as u64,
    );
    let c = wait_for("the cut job's completion", || {
        rig.spool.read_completion("act_cut_worst").unwrap()
    });
    let took = t0.elapsed();
    assert_eq!(c.detail.unwrap()["timed_out"], true);
    assert!(
        took >= limit + job::STOP_GRACE,
        "the grace is waited out before SIGKILL: {took:?}"
    );
    assert!(
        busy.keeps(took, limit + job::CUT_WORST),
        "ended {took:?} after start; the limit {limit:?} and the worst case {:?}: {busy}",
        job::CUT_WORST
    );
}

/// A cancel ends the whole job (M4 18a; theseus-hcc): the command, the
/// descendants that stayed in its group, and one that left it with `setsid`,
/// which a cancel by the group never reached. The wrapper, `theseusd
/// job-wrapper` itself, stops its tree and exits; the verdict says how.
#[test]
fn a_cancel_kills_the_whole_tree_a_setsid_descendant_too() {
    let rig = Rig::new();
    let wrapper = rig.start(
        "act_cancel",
        "sleep 30 & echo $! > in-group.pid; \
         setsid sleep 30 > /dev/null 2>&1 < /dev/null & echo $! > own-session.pid; \
         echo $$ > main.pid; wait",
    );
    let main = rig.pid("main.pid");
    let in_group = rig.pid("in-group.pid");
    let own_session = rig.pid("own-session.pid");
    wait_for("setsid to exec sleep", || {
        std::fs::read_to_string(format!("/proc/{own_session}/comm"))
            .ok()
            .filter(|c| c.trim() == "sleep")
    });
    let v = job::terminate(&rig.spool, wrapper, "act_cancel", Duration::from_secs(2));
    if alive(own_session) {
        kill(own_session);
        panic!("the descendant in its own session survived the cancel: {v:?}");
    }
    for (what, pid) in [
        ("the wrapper", wrapper),
        ("the command", main),
        ("its child", in_group),
    ] {
        wait_for(&format!("{what} to be gone"), || {
            (!alive(pid)).then_some(())
        });
    }
    assert!(v.verified(), "{v:?}");
    assert_eq!(v.verified_by, theseus_kernel::VerifiedBy::Tree);
    assert_eq!((v.killed, v.survivors), (Some(3), Some(0)), "{v:?}");
    assert!(
        rig.spool.read_completion("act_cancel").unwrap().is_none(),
        "a cancelled job writes no completion: its verdict is the cancel's"
    );
}

/// Once the daemon has reaped a wrapper, its pid may become another
/// process's (theseus-z4b). A cancel then finds the wrapper gone and signals
/// nothing, since that process's command line does not name the job: here, a
/// `sleep` that leads its own process group, as a new wrapper would. With no
/// verdict and no report from the job, its cancel is uncertain (18a).
#[test]
fn a_cancel_leaves_a_process_that_took_the_wrappers_pid_alone() {
    use std::os::unix::process::CommandExt;
    let mut other = std::process::Command::new("sleep")
        .arg("30")
        .process_group(0)
        .spawn()
        .unwrap();
    let pid = other.id();
    // Until its exec is done, nobody can tell whose it is (theseus-mi6a).
    wait_for("sleep's exec", || {
        std::fs::read(format!("/proc/{pid}/cmdline"))
            .ok()
            .filter(|c| c.starts_with(b"sleep\0"))
    });
    assert!(!job::wrapper_alive(pid, "act_gone"));
    let rig = Rig::new();
    let v = job::terminate(&rig.spool, pid, "act_gone", Duration::from_secs(2));
    assert!(!v.verified(), "nothing says the job ended: {v:?}");
    assert!(alive(pid), "not the job's wrapper, so not signalled");
    let _ = other.kill();
    let _ = other.wait();
}

/// A child that reads as a process in its exec until it is released, then
/// execs `argv` for real (theseus-mi6a). A real exec reads so for about 0.1
/// ms after its spawn returns, from its switch to the new image until it sets
/// the image's arguments; this one holds that state open. Forked from a
/// thread of its own, it leads its own session and process group, as a
/// wrapper makes itself (theseus-ypqg), unmaps the pages that hold the
/// arguments it inherited, so that its command line reads empty, and waits
/// on a pipe. Everything it uses after the fork is made before it.
///
/// It unmaps from its arguments' page to the end of the main stack, the
/// environment's pages included. A hole below a part of the stack left
/// mapped is not empty to `/proc`: the read of a command line grows the stack
/// down over it and reads zeros.
struct InExec {
    pid: u32,
    release: std::os::fd::OwnedFd,
}

impl InExec {
    fn start(cwd: &Path, argv: &[String]) -> Self {
        use std::ffi::{c_void, CString};
        use std::os::fd::FromRawFd;
        use std::os::unix::ffi::OsStrExt;
        let path = CString::new(argv[0].as_str()).unwrap();
        let args: Vec<CString> = argv
            .iter()
            .map(|a| CString::new(a.as_str()).unwrap())
            .collect();
        let env = [CString::new(format!(
            "PATH={}",
            std::env::var("PATH").unwrap_or_default()
        ))
        .unwrap()];
        let cwd = CString::new(cwd.as_os_str().as_bytes()).unwrap();
        let null = CString::new("/dev/null").unwrap();
        // This process's arguments start at `/proc/self/stat`'s field 48
        // (arg_start); the mapping that holds them ends the stack.
        let s = std::fs::read_to_string("/proc/self/stat").unwrap();
        let arg_start: usize = s[s.rfind(')').unwrap() + 2..]
            .split_whitespace()
            .nth(45)
            .and_then(|x| x.parse().ok())
            .unwrap();
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as usize;
        let lo = arg_start & !(page - 1);
        let hi = std::fs::read_to_string("/proc/self/maps")
            .unwrap()
            .lines()
            .find_map(|l| {
                let (a, b) = l.split_whitespace().next()?.split_once('-')?;
                let (a, b) = (
                    usize::from_str_radix(a, 16).ok()?,
                    usize::from_str_radix(b, 16).ok()?,
                );
                (a <= arg_start && arg_start < b).then_some(b)
            })
            .expect("the mapping that holds the arguments");
        assert!(lo > 0 && hi > lo, "no argument area in /proc/self/stat");
        let mut fds = [0; 2];
        assert_eq!(unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) }, 0);
        let [wait_fd, release_fd] = fds;
        // The main thread's stack holds the arguments; this thread's does not.
        let pid = std::thread::spawn(move || {
            let mut argp: Vec<*const libc::c_char> = args.iter().map(|a| a.as_ptr()).collect();
            argp.push(std::ptr::null());
            let envp = [env[0].as_ptr(), std::ptr::null()];
            // SAFETY: after the fork the child makes system calls only, on
            // memory made before it, and ends in `execve` or `_exit`.
            unsafe {
                let pid = libc::fork();
                if pid == 0 {
                    libc::close(release_fd);
                    libc::setsid();
                    libc::munmap(lo as *mut c_void, hi - lo);
                    let mut b = 0u8;
                    if libc::read(wait_fd, (&mut b as *mut u8).cast(), 1) == 1 {
                        // Its own stdio, as a wrapper's is: never the test's.
                        let n = libc::open(null.as_ptr(), libc::O_RDWR);
                        for fd in 0..3 {
                            libc::dup2(n, fd);
                        }
                        libc::chdir(cwd.as_ptr());
                        libc::execve(path.as_ptr(), argp.as_ptr(), envp.as_ptr());
                    }
                    libc::_exit(127);
                }
                pid
            }
        })
        .join()
        .unwrap();
        assert!(pid > 0, "fork failed");
        unsafe { libc::close(wait_fd) };
        Self {
            pid: pid as u32,
            // SAFETY: the pipe's write end, owned here alone.
            release: unsafe { std::os::fd::OwnedFd::from_raw_fd(release_fd) },
        }
    }

    /// Wait until `holder` reads it as a process in its exec; on a timeout,
    /// say what `/proc` showed instead.
    fn wait_starting(&self, job: &str) {
        let t0 = Instant::now();
        while job::holder(self.pid, job) != job::Holder::Starting {
            if t0.elapsed() > Duration::from_secs(10) {
                let cmdline = std::fs::read(format!("/proc/{}/cmdline", self.pid));
                let stat = std::fs::read_to_string(format!("/proc/{}/stat", self.pid));
                panic!(
                    "the child never read as in its exec: {:?}; cmdline {cmdline:?}; stat {stat:?}",
                    job::holder(self.pid, job)
                );
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Let it exec.
    fn release(&self) {
        use std::io::Write;
        let mut f = std::fs::File::from(self.release.try_clone().unwrap());
        f.write_all(b"x").unwrap();
    }

    /// Reap it, killing its group first if it still runs; how it ended.
    fn reap(&self) -> libc::c_int {
        unsafe { libc::kill(-(self.pid as i32), libc::SIGKILL) };
        let mut status = 0;
        unsafe { libc::waitpid(self.pid as i32, &mut status, 0) };
        status
    }
}

/// A stop that comes while a job's wrapper is still in its exec
/// (theseus-mi6a). Its command line reads empty, as a zombie's does, but it
/// is live: the stop must not take it for another process holding the pid,
/// skip its signal, and say the job is gone while it runs on, as it did. It
/// signals nothing until the pid reads as the job's wrapper, then stops the
/// wrapper and its command as it stops any job.
#[test]
fn a_stop_waits_for_a_wrapper_still_in_its_exec_then_stops_it() {
    let rig = Rig::new();
    let id = "act_starting";
    let dir = rig.dir.path().display().to_string();
    let argv: Vec<String> = [
        env!("CARGO_BIN_EXE_theseusd"),
        job::WRAPPER_MODE,
        "--spool",
        &rig.spool.dir().display().to_string(),
        "--correlation-id",
        id,
        "--deadline-ms",
        "60000",
        "--",
        "sh",
        "-c",
        "echo $$ > main.pid; while [ -d \"$1\" ]; do sleep 0.05; done",
        "sh",
        &dir,
    ]
    .map(String::from)
    .into();
    let w = InExec::start(rig.dir.path(), &argv);
    w.wait_starting(id);
    assert!(
        job::wrapper_alive(w.pid, id),
        "in its exec, it counts as alive"
    );
    let mut stop = job::Stopping::start(&rig.spool, [(w.pid, id.to_string())], job::STOP_GRACE);
    assert!(!stop.all_gone(), "not taken for another process");
    assert!(stop.poll().is_some(), "still waiting for it");
    assert!(alive(w.pid), "nothing signalled while it cannot be told");
    // The exec completes, and the wrapper starts the job's command.
    w.release();
    let main = rig.pid("main.pid");
    assert_eq!(job::holder(w.pid, id), job::Holder::Wrapper);
    while let Some(wait) = stop.poll() {
        std::thread::sleep(wait);
    }
    assert!(stop.all_gone(), "the stop saw it end");
    assert!(!alive(main), "the command is gone");
    let v = stop.verdicts().next().unwrap().1;
    assert!(v.verified(), "{v:?}");
    let status = w.reap();
    assert!(
        libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0,
        "the wrapper stopped its tree and exited (18a): status {status:#x}"
    );
}

/// The other side of the same window (theseus-mi6a): a process in its exec
/// may be another program that took a reaped wrapper's pid. The stop waits
/// to read it, finds another program, and leaves it alone.
#[test]
fn a_stop_leaves_alone_a_process_in_its_exec_that_becomes_another_program() {
    let rig = Rig::new();
    let id = "act_reused";
    let sleep = ["/usr/bin/sleep", "/bin/sleep"]
        .into_iter()
        .find(|p| Path::new(p).exists())
        .unwrap();
    let w = InExec::start(rig.dir.path(), &[sleep.to_string(), "30".into()]);
    w.wait_starting(id);
    let mut stop = job::Stopping::start(&rig.spool, [(w.pid, id.to_string())], job::STOP_GRACE);
    assert!(!stop.all_gone());
    w.release();
    wait_for("sleep's exec", || {
        (job::holder(w.pid, id) == job::Holder::Other).then_some(())
    });
    assert_eq!(stop.poll(), None, "another program: the job is long gone");
    assert!(stop.all_gone());
    assert!(alive(w.pid), "not the job's wrapper, so not signalled");
    let status = w.reap();
    assert!(libc::WIFSIGNALED(status) && libc::WTERMSIG(status) == libc::SIGKILL);
}

/// An invented granted value: 26 bytes, two halves of 13.
const GRANTED: &str = "tv-invented_grant-5c1e9b7a";

impl Rig {
    /// `start`, with `INVENTED_GRANT` granted: its value in the wrapper's
    /// environment, its name on the wrapper's command line (`--redact`), as
    /// the daemon passes a broker's grant (theseus-l0d).
    fn start_granted(&self, id: &str, script: &str) -> u32 {
        let args = WrapperArgs {
            spool_dir: self.spool.dir().to_path_buf(),
            correlation_id: id.into(),
            deadline_ms: 60_000,
            notify_socket: None,
            argv: vec![
                "sh".into(),
                "-c".into(),
                script.into(),
                "sh".into(),
                self.dir.path().display().to_string(),
            ],
            cwd: Some(self.dir.path().to_path_buf()),
            env: vec![
                ("PATH".into(), std::env::var("PATH").unwrap_or_default()),
                ("INVENTED_GRANT".into(), GRANTED.into()),
            ],
            umask: None,
            redact: vec![("INVENTED_GRANT".into(), "invented_grant".into())],
            output_max_bytes: job::DEFAULT_OUTPUT_MAX_BYTES,
            sandbox: None,
            cgroup: None,
            mask: None,
        };
        job::spawn_detached(
            Path::new(env!("CARGO_BIN_EXE_theseusd")),
            &[job::WRAPPER_MODE],
            &self.spool,
            &args,
        )
        .unwrap()
    }
}

/// A job that prints its own granted value (theseus-l0d), through the
/// wrapper process as the daemon runs it: split across two writes, among
/// other output on stdout and stderr. Its spool file is the record of what it
/// printed: every byte as written, the value among them, and the completion
/// counts no withholding.
#[test]
fn a_granted_value_the_job_prints_is_in_its_spool_file_as_printed() {
    let rig = Rig::new();
    let wrapper = rig.start_granted(
        "act_grant",
        "printf 'one\\n%s' \"${INVENTED_GRANT%?????????????}\"; sleep 0.3; \
         printf '%s two\\n' \"${INVENTED_GRANT#?????????????}\"; echo three >&2",
    );
    let c = wait_for("the completion", || {
        rig.spool.read_completion("act_grant").unwrap()
    });
    let out = std::fs::read(rig.spool.result_path("act_grant")).unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out),
        format!("one\n{GRANTED} two\nthree\n")
    );
    let detail = c.detail.unwrap();
    assert!(detail.get("withheld").is_none(), "{detail}");
    assert!(detail.get("output_open").is_none(), "{detail}");
    assert_eq!(detail["bytes"], out.len() as u64, "{detail}");
    wait_for("the wrapper's exit", || (!alive(wrapper)).then_some(()));
}

/// A descendant that keeps the job's output open past the command's exit
/// does not hold the report: the completion comes once the command exits,
/// saying the output is still open. What the descendant prints later still
/// goes through the copy, as printed, until the wrapper, lingering for it,
/// exits.
#[test]
fn a_descendant_holding_the_output_does_not_hold_the_report_and_its_late_print_is_kept() {
    let rig = Rig::new();
    let wrapper = rig.start_granted(
        "act_late",
        "( while [ ! -e release ] && [ -d \"$1\" ]; do sleep 0.02; done; \
           printf 'late %s\\n' \"$INVENTED_GRANT\" ) & echo early",
    );
    let c = wait_for("the completion", || {
        rig.spool.read_completion("act_late").unwrap()
    });
    let detail = c.detail.unwrap();
    assert_eq!(detail["output_open"], true, "{detail}");
    assert_eq!(
        std::fs::read_to_string(rig.spool.result_path("act_late")).unwrap(),
        "early\n"
    );
    std::fs::write(rig.path("release"), "").unwrap();
    wait_for("the wrapper's exit", || (!alive(wrapper)).then_some(()));
    assert_eq!(
        std::fs::read_to_string(rig.spool.result_path("act_late")).unwrap(),
        format!("early\nlate {GRANTED}\n")
    );
}

/// A caller's loader variables never reach the wrapper (review r1's B1, 2026-12-05): the wrapper
/// runs outside the light mask and L1, so what `LD_AUDIT` or `LD_PRELOAD` names would load there
/// before any mask is made. The job's environment carries `LD_DEBUG=files` with an
/// `LD_DEBUG_OUTPUT`, and, where a C compiler is here, an `LD_AUDIT` canary that leaves a file when
/// a loader takes it: no process the job started leaves either, and its command runs. Each is first
/// shown to work in a plain `sh` given the same variable, so the test is not empty.
#[test]
fn no_loader_variable_reaches_the_wrapper_or_its_command() {
    let rig = Rig::new();
    let fired = rig.path("audit-fired");
    let control = std::process::Command::new("sh")
        .args(["-c", "true"])
        .env("LD_DEBUG", "files")
        .env("LD_DEBUG_OUTPUT", rig.path("control-debug"))
        .status()
        .unwrap();
    assert!(control.success());
    assert!(
        traces(&rig, "control-debug") > 0,
        "the loader writes where the variable reaches"
    );
    let mut env = vec![
        (
            "PATH".to_string(),
            std::env::var("PATH").unwrap_or_default(),
        ),
        ("LD_DEBUG".to_string(), "files".to_string()),
        (
            "LD_DEBUG_OUTPUT".to_string(),
            rig.path("job-debug").display().to_string(),
        ),
    ];
    match audit_canary(&rig, &fired) {
        Some(so) => {
            let plain = std::process::Command::new("sh")
                .args(["-c", "true"])
                .env("LD_AUDIT", &so)
                .status()
                .unwrap();
            assert!(
                plain.success() && fired.exists(),
                "the canary loads in a plain sh"
            );
            std::fs::remove_file(&fired).unwrap();
            env.push(("LD_AUDIT".to_string(), so.display().to_string()));
        }
        None => eprintln!(
            "no C compiler here: the LD_AUDIT canary is not built; LD_DEBUG alone is checked"
        ),
    }
    let args = WrapperArgs {
        spool_dir: rig.spool.dir().to_path_buf(),
        correlation_id: "act_loader".into(),
        deadline_ms: 60_000,
        notify_socket: None,
        argv: vec!["sh".into(), "-c".into(), "echo ran-$((1+1))".into()],
        cwd: Some(rig.dir.path().to_path_buf()),
        env,
        umask: None,
        redact: vec![],
        output_max_bytes: job::DEFAULT_OUTPUT_MAX_BYTES,
        sandbox: None,
        cgroup: None,
        mask: None,
    };
    job::spawn_detached(
        Path::new(env!("CARGO_BIN_EXE_theseusd")),
        &[job::WRAPPER_MODE],
        &rig.spool,
        &args,
    )
    .unwrap();
    wait_for("the job's completion", || {
        rig.spool.read_completion("act_loader").unwrap()
    });
    let out = std::fs::read_to_string(rig.spool.result_path("act_loader")).unwrap();
    assert!(out.contains("ran-2"), "the command ran: {out}");
    assert_eq!(
        traces(&rig, "job-debug"),
        0,
        "a loader variable reached a process of the job"
    );
    assert!(
        !fired.exists(),
        "the audit canary was loaded by a process of the job"
    );
}

/// How many files the loader wrote as `<stem>.<pid>` in the rig's directory.
fn traces(rig: &Rig, stem: &str) -> usize {
    std::fs::read_dir(rig.dir.path())
        .unwrap()
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with(&format!("{stem}."))
        })
        .count()
}

/// A shared object whose `la_version` leaves `fired` when a loader takes it as an audit module,
/// built with the C compiler `cc` when there is one.
fn audit_canary(rig: &Rig, fired: &Path) -> Option<PathBuf> {
    let (src, so) = (rig.path("canary.c"), rig.path("canary.so"));
    let code = format!(
        "#include <fcntl.h>\n#include <unistd.h>\n\
         unsigned int la_version(unsigned int v) {{\n\
           int fd = open(\"{}\", O_WRONLY | O_CREAT | O_APPEND, 0600);\n\
           if (fd >= 0) close(fd);\n\
           return v;\n\
         }}\n",
        fired.display()
    );
    std::fs::write(&src, code).ok()?;
    let built = std::process::Command::new("cc")
        .args(["-shared", "-fPIC", "-o"])
        .arg(&so)
        .arg(&src)
        .status()
        .ok()?;
    built.success().then_some(so)
}
