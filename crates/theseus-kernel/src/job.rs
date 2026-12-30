//! The job wrapper (§3.16, §7): detached, durable, cancellable.
//!
//! `spawn_detached` starts *this binary* in wrapper mode, which makes its own
//! session (setsid) as it starts, so its lifetime does not depend on the
//! harness. The wrapper
//! (`run_wrapper_process`) runs the real command, enforces its own deadline, captures
//! output to the spool's `results/`, writes the `Completion` to the spool
//! (tmp+rename), then pokes the harness over a Unix socket if one is given.
//! It is a child subreaper, so a descendant that a double fork orphans stays
//! under it, and it lingers until the last one has exited (theseus-6qy), or the
//! job's limit has passed, when it stops what is left.
//! The daemon reaps each wrapper it spawned once it exits (`children`,
//! theseus-z4b), so a wrapper's pid can be another process's afterwards: a
//! wrapper is alive only while its pid's command line still names its job.
//! Cancellation kills the wrapper's process group by correlation id and
//! verifies that no live process is left in it (`Stopping`, several jobs at
//! once); `WrapperEvidence` is what the reconciler asks.

use std::os::fd::AsFd;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use theseus_protocol::now_unix_ms;

use anyhow::{Context, Result};

use crate::kernel::{Evidence, Probe};
use crate::spool::Spool;
use crate::types::{Action, Completion, Outcome, Verdict, VerifiedBy};

/// Arguments the wrapper mode receives.
#[derive(Clone)]
pub struct WrapperArgs {
    pub spool_dir: PathBuf,
    pub correlation_id: String,
    pub deadline_ms: u64,
    pub notify_socket: Option<PathBuf>,
    pub argv: Vec<String>,
    /// Working directory for the command.
    pub cwd: Option<PathBuf>,
    /// The complete environment of the wrapper and its command. The spawner
    /// clears everything else, so nothing the harness holds (the 1Password
    /// service-account token above all) leaks into a job. It may hold a
    /// secret the broker granted (theseus-dcy): it goes to the wrapper as its
    /// environment, never as an argument, and its Debug names only.
    pub env: Vec<(String, String)>,
    /// The operator's umask, for the command (theseus-wz2): the daemon and
    /// its wrapper run under 077, so the spool stays private, and the job's
    /// files are made as the operator's shell would make them. `None`: the
    /// command keeps the wrapper's.
    pub umask: Option<u32>,
    /// The broker's grants (theseus-l0d): each variable that holds a granted
    /// secret, and the secret's name. Names only: the values reach the job as
    /// its environment. An L1 job's result names the variables it was given;
    /// nothing is withheld from its output, which is the record of what it
    /// printed (`crate::redact` caps it and no more).
    pub redact: Vec<(String, String)>,
    /// The most bytes of the job's output its raw output file keeps
    /// (theseus-102, `[tools] job_output_max_bytes`). Past it the wrapper
    /// reads on and counts what it drops; the command is never stopped for
    /// printing.
    pub output_max_bytes: u64,
    /// An L1 job's view and limits (M4 17b): the command runs below the
    /// sandbox's init, never at L0. `None`: an L0 job.
    pub sandbox: Option<L1>,
    /// The daemon's delegated cgroup (theseus-a5nv): an L0 job's command is
    /// born in a cgroup of its own there, with its cap. `None`: no cgroup,
    /// and a stop finds the job's processes by its tree.
    pub cgroup: Option<crate::cgroup::Jobs>,
    /// The light mask over an L0 command (2026-12-05, `crate::mask`): what it
    /// is born unable to see. Paths only, so it rides on the wrapper's command
    /// line (`--mask <json>`). `None`: no mask, as for every job that is not a
    /// shell's (an L1 job has its own view).
    pub mask: Option<crate::mask::MaskSpec>,
}

/// An L1 job's view and limits (M4 17b; design §2.2): what the wrapper
/// hands `theseus_sandbox::spawn`. Paths and numbers only, so it rides on
/// the wrapper's command line (`--sandbox <json>`): the job's environment is
/// the wrapper's own, a granted secret's value in it as at L0 (theseus-w5op),
/// which reaches the init over its spec's pipe, never a command line.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct L1 {
    /// The workspace roots: read-only, under overlays whose writes go to
    /// scratch and are discarded.
    pub workspace: Vec<PathBuf>,
    /// `[sandbox] ro_paths`: more read-only binds. One that does not exist is
    /// skipped, and the completion says so.
    pub ro_paths: Vec<PathBuf>,
    /// On the view's hidden list, whichever bind would otherwise show them:
    /// Theseus's floor (its store, spool, bindings, the 1Password token and
    /// credentials) and its socket. An entry that resolves to something in
    /// the view is covered there; one that resolves to nothing is skipped,
    /// and a bind is a live window, so the list promises what exists when the
    /// job starts, not what the job can read — `theseus_sandbox::view::mask`'s
    /// doc is the whole of it (theseus-3i6d1).
    pub hidden: Vec<PathBuf>,
    pub limits: theseus_sandbox::Limits,
    /// The hosts the job's egress proxy lets it reach (M4 18c): `[sandbox]
    /// egress`, and the hosts its call named, as its proposal binds them.
    /// Empty: no listener and no proxy, so no network at all, at no cost.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub egress: Vec<String>,
    /// Tests: the proxy's stand-in names, and the addresses it takes as
    /// public (DD5's `Dns.hosts` pattern). Only a debug build's daemon sets
    /// it (`THESEUS_TEST_EGRESS_DNS`); None everywhere else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub egress_dns: Option<theseus_sandbox::egress::Resolver>,
    /// Read-write binds at the same paths (theseus-pw1q.21.1): the only
    /// writes an L1 job keeps. **Only a self builder's view sets it**
    /// (`sandbox::Sandbox::with_builder_folder`, its item's build folder):
    /// `proc.run`'s plan and every other builder leave it empty, so no model
    /// input reaches it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rw: Vec<PathBuf>,
    /// The host facilities the view grants beyond the contract's floor: a
    /// pty, more device nodes, the calls that build a sandbox of its own
    /// (theseus-1eemp). **Only the core's self-build launcher sets it**, for
    /// the same reason `rw` says, and it reaches no floor path, no
    /// credential, no sealed set and no store: see
    /// `theseus_sandbox::Facilities`.
    #[serde(default, skip_serializing_if = "theseus_sandbox::Facilities::is_none")]
    pub facilities: theseus_sandbox::Facilities,
}

/// A job's output file keeps this much unless the config says otherwise
/// (theseus-102): 64 MiB, sixteen times what the runtime reads of it.
pub const DEFAULT_OUTPUT_MAX_BYTES: u64 = 64 * 1024 * 1024;

impl std::fmt::Debug for WrapperArgs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<&str> = self.env.iter().map(|(k, _)| k.as_str()).collect();
        f.debug_struct("WrapperArgs")
            .field("spool_dir", &self.spool_dir)
            .field("correlation_id", &self.correlation_id)
            .field("deadline_ms", &self.deadline_ms)
            .field("notify_socket", &self.notify_socket)
            .field("argv", &self.argv)
            .field("cwd", &self.cwd)
            .field("env", &names)
            .field("umask", &self.umask.map(crate::umask::format))
            .field("redact", &self.redact)
            .field("output_max_bytes", &self.output_max_bytes)
            .field("mask", &self.mask.as_ref().map(|m| m.hide.len()))
            .field("sandbox", &self.sandbox)
            .field("cgroup", &self.cgroup)
            .finish()
    }
}

/// Whether `name` steers the dynamic loader of the program it reaches
/// (`LD_AUDIT`, `LD_PRELOAD` and every other `LD_*`, `GLIBC_TUNABLES`,
/// `GCONV_PATH`). A job wrapper runs outside every mask and sandbox, so it never
/// starts with one ([`spawn_detached`]): what such a variable loads would run
/// there, before the mask is made (review r1's B1, 2026-12-05). The core
/// refuses a call that sets one (`toolrun::kept_env`).
pub fn loader_var(name: &str) -> bool {
    name.starts_with("LD_") || name == "GLIBC_TUNABLES" || name == "GCONV_PATH"
}

/// Start `self_exe` in wrapper mode, detached. Returns the wrapper's pid,
/// which is also written to the spool so a restarted harness can find it.
/// The wrapper's environment, which its command inherits, is the job's
/// without any loader variable ([`loader_var`]).
/// `self_exe_args` is the prefix that puts the binary into wrapper mode
/// (e.g. `["job-wrapper"]`); the wrapper flags follow.
pub fn spawn_detached(
    self_exe: &Path,
    self_exe_args: &[&str],
    spool: &Spool,
    args: &WrapperArgs,
) -> Result<u32> {
    spawn_detached_fed(self_exe, self_exe_args, spool, args, None)
}

/// The most bytes a job may be given to read (`spawn_detached_fed`): what a
/// pipe takes whole, in one write, with no reader yet.
pub const FED_MAX: usize = 4096;

/// [`spawn_detached`], with `stdin` the bytes the job's command reads first,
/// and then the end of its input (the sudo tool's password, lane D). They go
/// into a pipe that becomes the wrapper's own standard input, whose write end
/// is closed before the wrapper starts; the wrapper hands that input to the
/// command (`spawn_l0`). So they are never on a command line, in an
/// environment, in the spool or in the store, and a job given none reads
/// /dev/null, as every job always has. An L0 job's only: an L1 job's command
/// reads its sandbox's /dev/null.
pub fn spawn_detached_fed(
    self_exe: &Path,
    self_exe_args: &[&str],
    spool: &Spool,
    args: &WrapperArgs,
    stdin: Option<&[u8]>,
) -> Result<u32> {
    anyhow::ensure!(
        stdin.is_none() || args.sandbox.is_none(),
        "a job's input is given to an L0 job only"
    );
    let input = match stdin {
        Some(bytes) => Stdio::from(fed(bytes)?),
        None => Stdio::null(),
    };
    let mut cmd = Command::new(self_exe);
    cmd.args(self_exe_args)
        .arg("--spool")
        .arg(&args.spool_dir)
        .arg("--correlation-id")
        .arg(&args.correlation_id)
        .arg("--deadline-ms")
        .arg(args.deadline_ms.to_string());
    if let Some(s) = &args.notify_socket {
        cmd.arg("--notify").arg(s);
    }
    if let Some(c) = &args.cwd {
        cmd.arg("--cwd").arg(c);
    }
    if let Some(u) = args.umask {
        cmd.arg("--umask").arg(crate::umask::format(u));
    }
    for (var, secret) in &args.redact {
        cmd.arg("--redact").arg(format!("{var}={secret}"));
    }
    cmd.arg("--output-max-bytes")
        .arg(args.output_max_bytes.to_string());
    if let Some(l1) = &args.sandbox {
        cmd.arg("--sandbox")
            .arg(serde_json::to_string(l1).context("encoding the L1 view")?);
    }
    if let Some(cg) = &args.cgroup {
        cmd.arg("--cgroup")
            .arg(&cg.dir)
            .arg("--pids-max")
            .arg(cg.pids_max.to_string());
    }
    if let Some(m) = &args.mask {
        cmd.arg("--mask")
            .arg(serde_json::to_string(m).context("encoding the mask")?);
    }
    // The job's argv goes by the spool, not by this command line: its text
    // would sit on the wrapper's command line, where `pkill -f` finds it.
    spool.write_argv(&args.correlation_id, &args.argv)?;
    cmd.arg("--");
    cmd.env_clear();
    cmd.envs(
        args.env
            .iter()
            .filter(|(k, _)| !loader_var(k))
            .map(|(k, v)| (k.as_str(), v.as_str())),
    );
    cmd.stdin(input).stdout(Stdio::null()).stderr(Stdio::null());
    // Spawned as /proc/self/exe, it still shows as theseusd in ps. No
    // `pre_exec`, so std spawns it by posix_spawn, which copies nothing of
    // the daemon, whatever its size (theseus-ypqg): the wrapper makes its own
    // session as it starts (`run_wrapper_process`).
    std::os::unix::process::CommandExt::arg0(&mut cmd, "theseusd");
    // Registered as this job's wrapper as it is spawned, so the daemon's
    // sweep reaps it by its pid once it exits (theseus-z4b).
    let child = crate::children::spawn(
        crate::children::Kind::Wrapper(&args.correlation_id),
        || cmd.spawn(),
        |c| Some(c.id()),
    )
    .inspect_err(|_| spool.remove_argv(&args.correlation_id))
    .context("spawning job wrapper")?;
    let pid = child.id();
    spool.write_pid(&args.correlation_id, pid)?;
    // Nothing waits here: it is detached by design, and the sweep reaps it.
    std::mem::forget(child);
    Ok(pid)
}

/// A pipe holding `bytes`, its write end already closed: its read end, which
/// reads them and then the end of input. At most [`FED_MAX`], so the one write
/// never waits for a reader.
fn fed(bytes: &[u8]) -> Result<std::io::PipeReader> {
    anyhow::ensure!(
        bytes.len() <= FED_MAX,
        "a job's input is at most {FED_MAX} bytes, not {}",
        bytes.len()
    );
    let (reader, mut writer) = std::io::pipe().context("a pipe for the job's input")?;
    std::io::Write::write_all(&mut writer, bytes).context("writing the job's input")?;
    drop(writer);
    Ok(reader)
}

/// The mode word that puts a binary into wrapper mode. A wrapper's command
/// line is `<binary> job-wrapper --spool … --correlation-id <id> … --`, the
/// job's argv in the spool (`Spool::argv_path`); a non-empty argv after `--` is
/// used as given.
pub const WRAPPER_MODE: &str = "job-wrapper";

pub use crate::job_l1::self_test;
/// An L1 job's limits, as `L1` carries them.
pub use theseus_sandbox::Limits as SandboxLimits;

/// The wrapper's body as its own process (`theseusd job-wrapper`).
///
/// It is a child subreaper (theseus-6qy): a descendant orphaned by a double
/// fork (`setsid nohup … &`) is reparented to the wrapper, not to init, so it
/// stays a descendant of its job, which is what the core's check of who
/// answers an approval looks for. While the command runs, the wrapper reaps
/// every child that exits, so orphans never pile up as zombies. It reports
/// the command's result as `run_wrapper` does, then lingers until no
/// descendant remains, and only then exits. Until the job's limit it kills
/// nothing but key agents left alone in a view of the job's own
/// (`agents_left_alone`); at the limit it stops what is left (`linger`).
pub fn run_wrapper_process(args: &WrapperArgs) -> Result<()> {
    let end = Instant::now().checked_add(Duration::from_millis(args.deadline_ms));
    // Its own session and process group, first: the daemon dying does not
    // take the job with it, and a stop's kill of the group reaches the
    // command. Made here, since the spawn copied nothing to make it in
    // (theseus-ypqg); a posix_spawned child leads no group, so it succeeds.
    // SAFETY: setsid shares no memory.
    let session = (unsafe { libc::setsid() } == -1)
        .then(|| format!("setsid: {}", std::io::Error::last_os_error()));
    // The wake pipe before the handlers that write to it (7.1).
    let armed = crate::job_wait::arm();
    // First after it, so the daemon reads this wrapper as one that stops its
    // tree (`catches_sigterm`) from as early as it can (M4 18a).
    let caught = catch_sigterm();
    let subreaper = crate::children::set_subreaper();
    let errors: Vec<String> = [session, subreaper.err(), caught.err(), armed.err()]
        .into_iter()
        .flatten()
        .collect();
    // Asked now, as the command's view is about to be made: what is there later may have come since.
    let own = own_runtime(args.mask.as_ref());
    let (spool, mut copier, marked) = run(
        args,
        Reap::Descendants,
        (!errors.is_empty()).then(|| errors.join("; ")),
    )?;
    linger(&spool, &args.correlation_id, marked, own, end);
    // What a descendant printed after the report goes through the copy too,
    // to the pipe's end, which comes once the last descendant has gone.
    copier.wait_behind(crate::redact::DRAIN);
    if let Some(cg) = CGROUP.get() {
        cg.remove();
    }
    // A SIGTERM that was not a cancel ends the wrapper by it, as it did
    // before 18a, once its tree is stopped: the daemon still reads a wrapper
    // killed before it reported (theseus-6uo).
    if stop_asked() == Some(StopAsked::Signal) {
        // SAFETY: the default action back, then the signal to this thread.
        unsafe {
            libc::signal(libc::SIGTERM, libc::SIG_DFL);
            libc::raise(libc::SIGTERM);
        }
    }
    Ok(())
}

/// Whether a job under `mask` has a runtime directory of its own, where a `gpg`
/// that finds no agent starts one that nobody outside the job can reach. False
/// for a job in the operator's own view, whose agent may serve all of it.
pub fn own_runtime(mask: Option<&crate::mask::MaskSpec>) -> bool {
    // SAFETY: geteuid cannot fail.
    let runtime = PathBuf::from(format!("/run/user/{}", unsafe { libc::geteuid() }));
    mask.is_some_and(|m| m.private.contains(&runtime)) && runtime.is_dir()
}

/// What asked the wrapper to stop its job (M4 18a), as its SIGTERM handler
/// noted it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StopAsked {
    /// The daemon's cancel (`ask_to_stop`): the grace rides in the signal's
    /// value. The wrapper stops its tree, writes its verdict to the spool,
    /// and exits, with no completion.
    Cancel { grace: Duration },
    /// A SIGTERM from anything else: the job itself, a `kill` by hand, a
    /// daemon from before 18a stopping the group. The tree is stopped, then
    /// the wrapper ends by the signal.
    Signal,
}

impl StopAsked {
    pub(crate) fn grace(self) -> Duration {
        match self {
            StopAsked::Cancel { grace } => grace,
            StopAsked::Signal => STOP_GRACE,
        }
    }
}

/// The stop's signal, as the handler noted it: 0, none; `u64::MAX`, a plain
/// SIGTERM; otherwise a cancel's grace in milliseconds, plus one.
static STOP_ASKED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The wrapper's SIGTERM handler: it only notes what came, with an atomic
/// store, and wakes the wrapper's wait (7.1), both async-signal-safe; the
/// wrapper's loop acts on it.
extern "C" fn on_sigterm(_: libc::c_int, info: *mut libc::siginfo_t, _: *mut libc::c_void) {
    // SAFETY: the kernel's siginfo, read in the handler it was given to.
    let asked = unsafe {
        match info.as_ref() {
            Some(i) if i.si_code == libc::SI_QUEUE => {
                (i.si_value().sival_ptr as usize as u64).clamp(0, u64::MAX - 2) + 1
            }
            _ => u64::MAX,
        }
    };
    let _ = STOP_ASKED.compare_exchange(
        0,
        asked,
        std::sync::atomic::Ordering::SeqCst,
        std::sync::atomic::Ordering::SeqCst,
    );
    crate::job_wait::poke();
}

/// Catch SIGTERM (M4 18a). Without `SA_RESTART`, so a blocking wait returns
/// to look. `/proc/<pid>/status` then shows it caught, which is
/// how the daemon tells this wrapper from one from before 18a.
fn catch_sigterm() -> std::result::Result<(), String> {
    // SAFETY: a handler that only stores to an atomic, installed for SIGTERM.
    unsafe {
        let mut sa: libc::sigaction = std::mem::zeroed();
        sa.sa_sigaction = on_sigterm as *const () as usize;
        sa.sa_flags = libc::SA_SIGINFO;
        libc::sigemptyset(&mut sa.sa_mask);
        if libc::sigaction(libc::SIGTERM, &sa, std::ptr::null_mut()) == -1 {
            return Err(format!(
                "catching SIGTERM: {}",
                std::io::Error::last_os_error()
            ));
        }
    }
    Ok(())
}

/// What asked this wrapper to stop, if anything has.
pub(crate) fn stop_asked() -> Option<StopAsked> {
    match STOP_ASKED.load(std::sync::atomic::Ordering::SeqCst) {
        0 => None,
        u64::MAX => Some(StopAsked::Signal),
        ms => Some(StopAsked::Cancel {
            grace: Duration::from_millis(ms - 1),
        }),
    }
}

/// Ask job `pid`'s wrapper to stop its job (M4 18a): SIGTERM to the wrapper
/// alone, by `sigqueue`, the grace in its value. Whether it was sent.
pub fn ask_to_stop(pid: u32, grace: Duration) -> bool {
    let value = libc::sigval {
        sival_ptr: grace.as_millis().min(u32::MAX as u128) as usize as *mut libc::c_void,
    };
    // SAFETY: sigqueue sends a signal and a value; no memory is shared.
    unsafe { libc::sigqueue(pid as libc::pid_t, libc::SIGTERM, value) == 0 }
}

/// Whether `pid` catches SIGTERM: its `/proc/<pid>/status` lists it among
/// the signals it catches (`SigCgt`). A wrapper from 18a on does from its
/// first moments; one from before dies at it.
pub fn catches_sigterm(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/status"))
        .ok()
        .and_then(|s| {
            let hex = s.lines().find_map(|l| l.strip_prefix("SigCgt:"))?;
            u64::from_str_radix(hex.trim(), 16).ok()
        })
        .is_some_and(|mask| mask & (1 << (libc::SIGTERM - 1)) != 0)
}

/// The wrapper's body on a thread of this process (the tests' in-process
/// launcher). It waits for its own command only: a thread that waited for
/// any child, or made its process a subreaper, would take other threads'
/// children.
pub fn run_wrapper(args: &WrapperArgs) -> Result<()> {
    run(args, Reap::Command, None).map(|_| ())
}

/// What a wrapper waits for while its command runs.
#[derive(Clone, Copy)]
pub(crate) enum Reap {
    /// The command alone.
    Command,
    /// Every child: the command, and each descendant reparented here.
    Descendants,
}

/// The command, L1 or L0, under the job's limit: a bound on its silence, with
/// a ceiling past it (theseus-x1zz8). Its outcome and the completion's note.
fn run_command(
    args: &WrapperArgs,
    reap: Reap,
    (write, err): (std::io::PipeWriter, std::io::PipeWriter),
    (copier, t0): (&crate::redact::Copier, Instant),
    detail: &mut serde_json::Value,
) -> (Outcome, String) {
    let mut patience = crate::patience::Patience::silence(args.deadline_ms, t0, copier.life());
    let ended = match &args.sandbox {
        Some(l1) => crate::job_l1::run(
            args,
            l1,
            reap,
            (write.into(), err.into()),
            &mut patience,
            detail,
        ),
        None => run_l0(args, reap, (write, err), &mut patience, detail),
    };
    patience.note(detail);
    ended
}

/// The command, its deadline, and the report. `subreaper_error` is why the
/// wrapper could not become a subreaper, recorded in the completion. Also
/// the copy of the command's output, which may outlive the report while a
/// descendant holds the output open, and whether the wrapper marked itself
/// lingering before it reported (`mark_if_lingering`).
fn run(
    args: &WrapperArgs,
    reap: Reap,
    subreaper_error: Option<String>,
) -> Result<(Spool, crate::redact::Copier, bool)> {
    let spool = Spool::open(&args.spool_dir)?;
    let started = now_unix_ms();
    let t0 = Instant::now();
    let out_path = spool.result_path(&args.correlation_id);
    // The output as the job printed it, which can hold a secret a
    // program printed: the operator's alone, whatever the umask, and
    // whatever a file already there had (theseus-wz2). The core deletes it
    // once the result is absorbed.
    let out_file = {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&out_path)?;
        f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        f
    };
    // The command writes into a pipe, and a copy writes what it reads into
    // the file as it was written, and no more than the cap (theseus-102).
    // Past the cap the copy reads on and counts, so a job that prints 20 GB
    // runs as it would, and its file stays at the cap.
    let (read, write) = std::io::pipe()?;
    let err = write.try_clone()?;
    let mut copier = crate::redact::Copier::spawn(read, out_file, args.output_max_bytes)?;
    let mut detail = serde_json::json!({});
    if let Some(e) = subreaper_error {
        detail["subreaper_error"] = serde_json::Value::String(e);
    }
    // An L1 job runs below the sandbox's init, and never at L0 instead (17b).
    let (outcome, note) = run_command(args, reap, (write, err), (&copier, t0), &mut detail);
    // A stop ended the job (M4 18a). Its verdict goes to the spool for the
    // cancel that asked, and no completion, as a cancelled job wrote none
    // before; once the copy has ended, since the stop left no writer.
    if detail.get("stopped").is_some() {
        // The plain wait, not `wait_behind`: the daemon kills a wrapper that has not answered within a few seconds
        // of the grace (`ANSWER_WAIT`), and a stop's verdict carries no output to wait for.
        let _ = copier.wait(crate::redact::DRAIN);
        let marked = mark_if_lingering(&spool, &args.correlation_id, reap);
        // What the job reached on the network ends with the wrapper unless it is left: first, so that
        // whoever reads the verdict finds it (theseus-zupk).
        let _ = spool.write_detail(&args.correlation_id, &detail);
        if let (Some(StopAsked::Cancel { .. }), Ok(v)) = (
            stop_asked(),
            serde_json::from_value::<Verdict>(detail["stop"].clone()),
        ) {
            spool.write_stop(&args.correlation_id, &v)?;
        }
        spool.remove_pid(&args.correlation_id);
        return Ok((spool, copier, marked));
    }
    // The copy ends once the command and every descendant sharing its output
    // have closed it (theseus-l0d). One that keeps it open does not hold the
    // report: the copy goes on after it, and the report says what was
    // dropped so far, and what of the output's end the ring still holds
    // (`held`, theseus-gsn9), which the file takes only at the pipe's end.
    let (dropped, held) = match copier.wait_behind(crate::redact::DRAIN) {
        Some(Ok(c)) => {
            // The output's two ends, when bytes between them were dropped and
            // the marker written: either may be empty, a run longer than its
            // room left out.
            let ends = c.dropped > 0
                && c.write_error.is_none()
                && crate::redact::split(args.output_max_bytes).1 > 0;
            if let Some(e) = c.write_error {
                detail["output_error"] = serde_json::Value::String(e);
            }
            if ends {
                detail["head"] = serde_json::json!(c.head);
                detail["tail"] = serde_json::json!(c.tail);
            }
            (c.dropped, 0)
        }
        Some(Err(e)) => {
            detail["output_error"] = serde_json::Value::String(e);
            (copier.dropped_so_far(), copier.held_so_far())
        }
        None => {
            detail["output_open"] = serde_json::Value::Bool(true);
            let (dropped, held) = (copier.dropped_so_far(), copier.held_so_far());
            // Past the head, with bytes dropped, the report names the two ends
            // as they stand, as a finished copy's does: the head is full (the
            // ring takes bytes only then), and the end so far is what the ring
            // holds. Without them the result read the head-only file as the
            // whole of what was kept (theseus-z3de).
            if dropped > 0 && held > 0 {
                detail["head"] = serde_json::json!(crate::redact::split(args.output_max_bytes).0);
                detail["tail"] = serde_json::json!(held);
            }
            (dropped, held)
        }
    };
    if dropped > 0 {
        detail["truncated"] = serde_json::Value::Bool(true);
        detail["dropped"] = serde_json::json!(dropped);
        detail["output_max_bytes"] = serde_json::json!(args.output_max_bytes);
    }
    if held > 0 {
        detail["held"] = serde_json::json!(held);
    }
    cgroup_usage(args, &mut detail);
    detail["duration_ms"] = serde_json::json!(t0.elapsed().as_millis() as u64);
    detail["bytes"] = serde_json::json!(std::fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0));
    detail["note"] = serde_json::Value::String(note);
    let c = Completion {
        correlation_id: args.correlation_id.clone(),
        outcome,
        result_ref: Some(out_path.to_string_lossy().into_owned()),
        external_op_id: None,
        started_at_ms: started,
        finished_at_ms: now_unix_ms(),
        producer: format!("wrapper:{}", std::process::id()),
        signature: None,
        cost_micros: None,
        detail: Some(detail),
    };
    let marked = mark_if_lingering(&spool, &args.correlation_id, reap);
    spool.write(&c)?; // durable before any delivery attempt
    spool.remove_pid(&args.correlation_id);
    if let Some(sock) = &args.notify_socket {
        notify(sock, &args.correlation_id);
    }
    Ok((spool, copier, marked))
}

/// A wrapper process that will linger (`linger`) marks itself before its
/// report, while its pid file still names it, so from its start to its exit
/// one of the two does. A reader that takes the report removes the pid file
/// (a turn's look does so at once), then asks `Spool::wrapper_lives` before
/// it removes the job's raw output, which a lingering wrapper still writes.
/// With the marker written after the report, that read could come first,
/// and take the file (theseus-v18k). This is `linger`'s first look, made
/// before the report. Whether it marked. A wrapper on a thread
/// (`Reap::Command`) never looks: a wait for any child would take other
/// threads' children.
fn mark_if_lingering(spool: &Spool, correlation_id: &str, reap: Reap) -> bool {
    matches!(reap, Reap::Descendants)
        && descendants_left()
        && spool
            .write_lingering(correlation_id, std::process::id())
            .is_ok()
}

/// Whether a descendant is left, once every one that has exited is reaped.
fn descendants_left() -> bool {
    #[cfg(unix)]
    {
        loop {
            let mut status = 0;
            match unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) } {
                0 => return true,
                -1 if std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) => {}
                // ECHILD: none is left.
                -1 => return false,
                _ => {}
            }
        }
    }
    #[cfg(not(unix))]
    {
        false
    }
}

/// An L0 job: the command as the wrapper's own child, its output into the
/// copy's pipe, until it exits or its deadline kills it. Its outcome, and
/// the completion's note.
fn run_l0(
    args: &WrapperArgs,
    reap: Reap,
    pipes: (std::io::PipeWriter, std::io::PipeWriter),
    patience: &mut crate::patience::Patience,
    detail: &mut serde_json::Value,
) -> (Outcome, String) {
    let (pid, mut child) = match spawn_l0(args, reap, pipes, detail) {
        Err(e) => {
            detail["spawn_error"] = serde_json::Value::String(e.to_string());
            return (Outcome::Failed, format!("spawn: {e}"));
        }
        Ok(started) => started,
    };
    // Asleep between looks until the command exits, a stop or a child's exit
    // pokes the wake pipe, or the limit's next look comes (7.1).
    let pidfd = crate::job_wait::pidfd(pid);
    loop {
        let exited = match &mut child {
            Some(c) => c.try_wait(),
            None => reap_children(pid),
        };
        match exited {
            Ok(Some(status)) => {
                detail["exit_code"] = serde_json::json!(status.code());
                #[cfg(unix)]
                {
                    use std::os::unix::process::ExitStatusExt;
                    detail["signal"] = serde_json::json!(status.signal());
                }
                return if status.success() {
                    (Outcome::Succeeded, format!("exit {status}"))
                } else {
                    (Outcome::Failed, format!("exit {status}"))
                };
            }
            Ok(None) => {
                // A stop asked of a wrapper process ends its whole tree (18a).
                if let (Reap::Descendants, Some(asked)) = (reap, stop_asked()) {
                    let v = stop_tree(asked.grace(), detail);
                    detail["stopped"] = serde_json::Value::Bool(true);
                    return (Outcome::Failed, format!("stopped: {}", v.words()));
                }
                if let Some(cut) = patience.check() {
                    detail["timed_out"] = serde_json::Value::Bool(true);
                    // The deadline's stop is the cancel's: the whole tree,
                    // not only the command (theseus-hcc). A thread in a test
                    // process kills its command alone.
                    let how = match &mut child {
                        None => stop_tree(STOP_GRACE, detail).words(),
                        Some(c) => {
                            let _ = c.kill();
                            let _ = c.wait();
                            "killed".into()
                        }
                    };
                    return (Outcome::Failed, patience.words(cut, &how));
                }
                let left = patience.sleep();
                match &pidfd {
                    Some(fd) => crate::job_wait::wait(fd.as_fd(), left),
                    None => std::thread::sleep(crate::job_wait::NO_PIDFD_LOOK.min(left)),
                }
            }
            Err(e) => return (Outcome::Unknown, format!("wait: {e}")),
        }
    }
}

/// The job's cgroup, in a wrapper process whose job has one (theseus-a5nv).
static CGROUP: std::sync::OnceLock<crate::cgroup::Job> = std::sync::OnceLock::new();

/// What the job's cgroup counted (theseus-a5nv): its CPU time, and the new
/// processes its cap refused, which its result names.
fn cgroup_usage(args: &WrapperArgs, detail: &mut serde_json::Value) {
    if let (Some(cg), Some(jobs)) = (CGROUP.get(), &args.cgroup) {
        let (cpu_us, refused) = cg.usage();
        detail["cpu_us"] = serde_json::json!(cpu_us);
        if refused > 0 {
            detail["pids_refused"] = serde_json::json!(refused);
            detail["pids_max"] = serde_json::json!(jobs.pids_max);
        }
        note_oom(cg, jobs, detail);
    }
}

/// What the kernel killed of the job for memory, for its result's words.
pub(crate) fn note_oom(
    cg: &crate::cgroup::Job,
    jobs: &crate::cgroup::Jobs,
    detail: &mut serde_json::Value,
) {
    let killed = cg.oom_kills();
    if killed > 0 {
        detail["oom_kills"] = serde_json::json!(killed);
        detail["jobs_memory_max"] = serde_json::json!(crate::cgroup::memory_max(jobs));
    }
}

/// The L0 command's pid, and on a test's thread its `Child`. A wrapper
/// process starts it by `crate::spawn`, which copies nothing of the wrapper
/// (theseus-ypqg), in the job's cgroup when it has one (theseus-a5nv); a test's
/// thread by std, with the job's environment and the operator's umask. Under
/// the light mask when the job has one (`crate::mask`), in both: a mask that
/// cannot be made is a command that does not start, never one that runs
/// without it. The completion's `detail.mask` counts what it covered.
fn spawn_l0(
    args: &WrapperArgs,
    reap: Reap,
    (write, err): (std::io::PipeWriter, std::io::PipeWriter),
    detail: &mut serde_json::Value,
) -> std::io::Result<(u32, Option<std::process::Child>)> {
    use std::os::fd::AsRawFd;
    let mask = match args.mask.as_ref().map(crate::mask::Mask::new) {
        Some(Ok(m)) => {
            detail["mask"] = serde_json::json!({ "covered": m.covered.len() });
            Some(m)
        }
        Some(Err(e)) => {
            return Err(std::io::Error::other(format!(
                "the mask over Theseus's own state could not be made: {e}"
            )))
        }
        None => None,
    };
    if matches!(reap, Reap::Descendants) {
        let cgroup = match args
            .cgroup
            .as_ref()
            .map(|j| crate::cgroup::Job::make(j, &args.correlation_id))
        {
            Some(Ok(cg)) => Some(CGROUP.get_or_init(|| cg)),
            Some(Err(e)) => {
                detail["cgroup_error"] = serde_json::Value::String(e.to_string());
                None
            }
            None => None,
        };
        // The command reads the wrapper's own input: /dev/null, as
        // `spawn_detached` starts every wrapper, or the pipe of what
        // `spawn_detached_fed` was given (lane D). A copy at 3 or above, as
        // `spawn` wants each of its descriptors. A wrapper started with no
        // input at all reads /dev/null, as before.
        let input = match std::io::stdin().as_fd().try_clone_to_owned() {
            Ok(fd) => fd,
            Err(_) => std::fs::File::open("/dev/null")?.into(),
        };
        let (argv, line) = crate::job_line::runner(&args.argv);
        let exec = crate::spawn::Exec::new(&argv, args.cwd.as_deref())?.with_env(line)?;
        let stdio = [input.as_raw_fd(), write.as_raw_fd(), err.as_raw_fd()];
        let cgroup = cgroup.map(crate::cgroup::Job::fd);
        let pid = crate::spawn::spawn(&exec, stdio, args.umask, cgroup, mask.as_ref())?;
        // The wrapper keeps no copy of a fed input once its command has it:
        // its own reads /dev/null from here on.
        drop(input);
        input_to_null();
        // Made by the older call where `clone3` is refused (theseus-f7tz).
        if crate::spawn::by_clone() {
            detail["spawn_fallback"] = serde_json::json!(crate::spawn::FALLBACK);
        }
        return Ok((pid, None));
    }
    let (argv, line) = crate::job_line::runner(&args.argv);
    let mut command = Command::new(&argv[0]);
    command
        .args(&argv[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::from(write))
        .stderr(Stdio::from(err))
        .env_clear()
        .envs(args.env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .envs(line);
    if let Some(c) = &args.cwd {
        command.current_dir(c);
    }
    let umask = args.umask;
    // std takes the working directory before `pre_exec`: the mask takes it again, under the covers.
    let cwd = args
        .cwd
        .as_ref()
        .map(|c| std::ffi::CString::new(c.as_os_str().as_encoded_bytes()))
        .transpose()
        .map_err(|_| std::io::Error::other("the working directory holds a NUL byte"))?;
    if umask.is_some() || mask.is_some() {
        use std::os::unix::process::CommandExt;
        // SAFETY: umask, chdir and the mask's raw system calls are async-signal-safe, allocate
        // nothing, and touch only the child.
        unsafe {
            command.pre_exec(move || {
                if let Some(m) = &mask {
                    m.apply()
                        .map_err(|(_, n)| std::io::Error::from_raw_os_error(n))?;
                    if let Some(d) = &cwd {
                        if libc::chdir(d.as_ptr()) != 0 {
                            return Err(std::io::Error::last_os_error());
                        }
                    }
                }
                if let Some(u) = umask {
                    libc::umask(u);
                }
                Ok(())
            });
        }
    }
    let child = command.spawn()?;
    Ok((child.id(), Some(child)))
}

/// Point the wrapper process's own standard input at /dev/null, once its
/// command holds a copy of what it was: a fed input (the sudo tool's
/// password, lane D) then lives only in the command's processes. A wrapper
/// started with /dev/null is left as it was.
fn input_to_null() {
    use std::os::fd::AsRawFd;
    if let Ok(null) = std::fs::File::open("/dev/null") {
        // SAFETY: dup2 onto this process's descriptor 0, which nothing in
        // the wrapper reads; the command has its own copy already.
        unsafe {
            libc::dup2(null.as_raw_fd(), 0);
        }
    }
}

/// Stop this wrapper's whole job (M4 18a) and put its verdict in
/// `detail.stop`: by its cgroup when it has one (theseus-a5nv), every process
/// in it, and then what is left of its tree, a process that moved itself out;
/// else by its tree (`tree::stop`), everything below the wrapper (`scope:
/// descendants`). Verified when nothing is left.
fn stop_tree(grace: Duration, detail: &mut serde_json::Value) -> Verdict {
    let me = std::process::id();
    let (s, by, scope) = match CGROUP.get() {
        Some(cg) => {
            let mut s = cg.stop(grace, &mut reap_all);
            let rest = crate::tree::stop(me, Duration::ZERO, &mut reap_all);
            s.killed += rest.killed;
            s.survivors.extend(rest.survivors);
            s.unseen |= rest.unseen;
            (s, VerifiedBy::Cgroup, "cgroup")
        }
        None => (
            crate::tree::stop(me, grace, &mut reap_all),
            VerifiedBy::Tree,
            "descendants",
        ),
    };
    let v = Verdict {
        verified_by: by,
        killed: Some(s.killed),
        survivors: Some(s.left()),
        scope: Some(scope.into()),
        ms: s.ms,
        why: s.why(),
    };
    detail["stop"] = serde_json::to_value(&v).unwrap_or_default();
    v
}

/// Reap every child that has exited, and nothing more: what a stop waits on
/// is its tree. What is left: a wrapper is a subreaper whose children are
/// its job's alone, so ECHILD means no process of the job is left at all,
/// and no `/proc` scan can miss what this answer counts (theseus-g11i).
fn reap_all() -> crate::tree::Left {
    loop {
        let mut status = 0;
        match unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) } {
            0 => return crate::tree::Left::Some,
            -1 => match std::io::Error::last_os_error().raw_os_error() {
                Some(libc::EINTR) => {}
                Some(libc::ECHILD) => return crate::tree::Left::None,
                _ => return crate::tree::Left::Unknown,
            },
            _ => {}
        }
    }
}

/// Reap every child that has exited, orphans reparented here among them.
/// The command's status, when it was one of them.
fn reap_children(command: u32) -> std::io::Result<Option<std::process::ExitStatus>> {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        let mut found = None;
        loop {
            let mut status = 0;
            match unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) } {
                0 => return Ok(found),
                -1 => {
                    let e = std::io::Error::last_os_error();
                    match e.raw_os_error() {
                        Some(libc::EINTR) => continue,
                        Some(libc::ECHILD) if found.is_some() => return Ok(found),
                        _ => return Err(e),
                    }
                }
                pid if pid as u32 == command => {
                    found = Some(std::process::ExitStatus::from_raw(status));
                }
                _ => {}
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = command;
        Err(std::io::Error::other("reaping needs Unix"))
    }
}

/// After the report: wait for every descendant that outlived the command,
/// each reparented here as its parent exited (theseus-6qy). While any
/// remains, the spool's `lingering/<id>` names this wrapper, which health
/// counts; `marked`, it was written before the report (theseus-v18k).
///
/// **It ends.** The job's limit is its whole tree's: at `end`, the limit
/// counted from the wrapper's start (at once when the command itself ran past
/// it, printing), what is left is stopped as a stop does it
/// (`stop_at_the_limit`). With no such end one forgotten browser kept its
/// wrapper for as long as it lived, and a daemon started since, which takes the
/// wrapper for a job of before, would not unlock the signing key.
///
/// Before that the wrapper signals nothing unless it is asked to stop (18a):
/// then it stops what is left of its tree, and a cancel gets its verdict. One
/// exception: `own_runtime`, a job whose runtime directory was its own (the
/// light mask's), and nothing left of it but key agents
/// ([`agents_left_alone`]), which are ended.
fn linger(
    spool: &Spool,
    correlation_id: &str,
    marked: bool,
    own_runtime: bool,
    mut end: Option<Instant>,
) {
    #[cfg(unix)]
    {
        let mut marked = marked;
        let mut stopped = false;
        loop {
            if own_runtime {
                for agent in agents_left_alone() {
                    crate::tree::signal(agent, libc::SIGKILL);
                }
            }
            if let Some(asked) = stop_asked().filter(|_| !stopped) {
                stopped = true;
                let mut detail = serde_json::json!({});
                let v = stop_tree(asked.grace(), &mut detail);
                // A stop that ended the command has written its verdict.
                if matches!(asked, StopAsked::Cancel { .. })
                    && spool.read_stop(correlation_id).is_none()
                {
                    let _ = spool.write_stop(correlation_id, &v);
                }
            }
            if end.is_some_and(|e| Instant::now() >= e) {
                end = match stop_at_the_limit(own_runtime) {
                    true => None,
                    false => Instant::now().checked_add(STOP_GRACE),
                };
            }
            let mut status = 0;
            match unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) } {
                0 => {
                    // Descendants remain, and none has exited: say so, then sleep
                    // until one does, a stop is asked, or the limit comes.
                    if !marked {
                        let _ = spool.write_lingering(correlation_id, std::process::id());
                        marked = true;
                    }
                    crate::job_wait::wait_woken(end.map_or(Duration::MAX, |e| {
                        e.saturating_duration_since(Instant::now())
                    }));
                }
                -1 if std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) => {}
                // ECHILD: no descendant remains.
                -1 => break,
                _ => {}
            }
        }
        if marked {
            spool.remove_lingering(correlation_id);
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (spool, correlation_id, marked, own_runtime, &mut end);
    }
}

/// Stop what a job left running, its limit past: the whole tree, as a stop
/// does. In the operator's own view (not `own_runtime`) all but the key agents
/// and what they started: an agent there may serve programs that are no part of
/// the job, and the wrapper stays for it, as it does before the limit. False when the
/// looks could not say that nothing else is left: it is stopped again.
fn stop_at_the_limit(own_runtime: bool) -> bool {
    if own_runtime {
        stop_tree(STOP_GRACE, &mut serde_json::json!({}));
        return true;
    }
    let mut sure = true;
    let mut scan = |_: u32| {
        let left = all_but_agents();
        sure = left.is_some();
        left.unwrap_or_default()
    };
    // An agent left is a child left, so the reap cannot say the rest is gone:
    // a scan that finds nothing does.
    let mut reap = || match reap_all() {
        crate::tree::Left::Some => crate::tree::Left::Unknown,
        left => left,
    };
    crate::tree::stop_with(std::process::id(), STOP_GRACE, &mut reap, &mut scan);
    sure
}

/// The daemons GnuPG starts by itself and leaves running, by process name.
const KEY_AGENTS: [&str; 4] = ["gpg-agent", "keyboxd", "dirmngr", "scdaemon"];

/// What is left below this wrapper, when all of it is GnuPG's own daemons;
/// nothing when any other process is. A `gpg` that finds no agent (a `git
/// commit -S`, a listing of secret keys) starts one, which never ends by
/// itself. In a job whose runtime directory is its own, that agent's sockets
/// are in that directory: once the job's last process is gone nobody can reach
/// it, and it kept the wrapper, and so the job, running past its limit without
/// end; the daemon, started again, then took it for a job of before and would
/// not unlock the signing key.
///
/// A look at a live tree can miss a process whose parent exits meanwhile
/// (`tree::descendants`), and one missed may be using the agent. Whatever is
/// left hangs below the wrapper's own children, so such an exit is one of
/// theirs, and the wrapper's to reap: with none to reap once the look is over,
/// it missed nothing; with one, it looks again. The agents alone are ended,
/// each by its own pid.
fn agents_left_alone() -> Vec<crate::tree::Proc> {
    loop {
        reap_all();
        let left = crate::tree::descendants(std::process::id());
        if !left.iter().all(is_key_agent) {
            return Vec::new();
        }
        let mut status = 0;
        // SAFETY: waitpid writes the status alone.
        match unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) } {
            0 => return left,
            // None is left at all, or the wait was cut short: the caller's own says which.
            -1 => return Vec::new(),
            _ => {}
        }
    }
}

/// Whether `p` is one of GnuPG's own daemons, by its name.
fn is_key_agent(p: &crate::tree::Proc) -> bool {
    std::fs::read_to_string(format!("/proc/{}/comm", p.pid))
        .is_ok_and(|c| KEY_AGENTS.contains(&c.trim_end()))
}

/// How often [`all_but_agents`] looks again for what a look may have missed.
const LOOKS: u32 = 100;

/// What is below this wrapper but the key agents and what they started. One look
/// is enough while it finds something, which the stop then sees to; that nothing
/// is left is said only of a look that missed nothing (`agents_left_alone`).
/// None when `LOOKS` of them did: a tree that never rests holds up no stop.
fn all_but_agents() -> Option<Vec<crate::tree::Proc>> {
    for _ in 0..LOOKS {
        reap_all();
        let mut left = crate::tree::descendants(std::process::id());
        let agents: Vec<_> = left.iter().copied().filter(is_key_agent).collect();
        for agent in &agents {
            let below = crate::tree::descendants(agent.pid);
            left.retain(|p| p != agent && !below.contains(p));
        }
        let mut status = 0;
        // SAFETY: waitpid writes the status alone.
        let missed = unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) } > 0;
        if !left.is_empty() || !missed {
            return Some(left);
        }
    }
    None
}

/// What a command line says of the job wrapper it may be (theseus-6qy). The
/// states are kept apart on purpose: a reader that was handed "I could not
/// tell" in the shape of a job id (the old `"?"`) answered *which job holds
/// this pid* with a job that is none, and could not tell it from a wrapper
/// whose id it read (theseus-3i6d1). Only `Job` is an identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WrapperIdentity {
    /// Not a wrapper's: its first argument is not the mode word, or it has no
    /// arguments at all (a zombie's; a process in its exec, which `holder`
    /// tells from a zombie by its state).
    NotWrapper,
    /// A wrapper's whose `--correlation-id`, before the `--` that starts the
    /// job's own argv, names its job: read whole through the id, though a cut
    /// on an argument's boundary may have taken the `--` and what follows.
    Job(String),
    /// A wrapper's, whole, with no `--correlation-id`: a wrapper of no job.
    Unnamed,
    /// Cut short: a read that raced the process's exit and came back
    /// mid-argument, with no NUL ending its last argument. It says nothing of
    /// who the process is; a caller must look again, or leave what it holds.
    Unreadable,
}

/// The job a live wrapper runs, from its command line: see `WrapperIdentity`.
/// A process that is gone is `NotWrapper`.
pub fn wrapper_job(pid: u32) -> WrapperIdentity {
    match std::fs::read(format!("/proc/{pid}/cmdline")) {
        Ok(cmdline) => job_in_cmdline(&cmdline),
        Err(_) => WrapperIdentity::NotWrapper,
    }
}

/// `wrapper_job` over a NUL-separated command line, as `/proc` gives it. A
/// complete one ends on the NUL that ends its last argument; one that does
/// not was cut mid-argument and is `Unreadable`, whatever it names so far:
/// even a whole `--correlation-id` and id may be the front of a longer id.
/// A line that ends on a NUL but is a wrapper's with no job named and no `--`
/// yet is `Unreadable` too: `spawn_detached` always passes the `--` that
/// starts the job's argv, so it was cut on an argument's boundary before it
/// got there. Only that boundary cut can still name the job: one that came
/// after the `--correlation-id` and its id is `Job`.
pub fn job_in_cmdline(cmdline: &[u8]) -> WrapperIdentity {
    if cmdline.last().is_some_and(|&b| b != 0) {
        return WrapperIdentity::Unreadable;
    }
    let whole = cmdline.strip_suffix(&[0]).unwrap_or(cmdline);
    let mut args = whole.split(|&b| b == 0);
    args.next();
    if args.next() != Some(WRAPPER_MODE.as_bytes()) {
        return WrapperIdentity::NotWrapper;
    }
    let mut own: Vec<&[u8]> = Vec::new();
    let mut ended = false;
    for a in args {
        if a == b"--" {
            ended = true;
            break;
        }
        own.push(a);
    }
    match own.windows(2).find(|w| w[0] == b"--correlation-id") {
        Some(w) => WrapperIdentity::Job(String::from_utf8_lossy(w[1]).into_owned()),
        None if ended => WrapperIdentity::Unnamed,
        None => WrapperIdentity::Unreadable,
    }
}

/// Best-effort poke: one line on a Unix stream socket. Failure is fine; the
/// spool is the truth and the reconciler will find it.
#[cfg(unix)]
pub fn notify(sock: &Path, correlation_id: &str) {
    use std::io::Write;
    if let Ok(mut s) = std::os::unix::net::UnixStream::connect(sock) {
        let _ = s.set_write_timeout(Some(Duration::from_millis(500)));
        let _ = writeln!(s, "{correlation_id}");
    }
}
#[cfg(not(unix))]
pub fn notify(_: &Path, _: &str) {}

/// What holds a job's wrapper pid now (theseus-mi6a).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holder {
    /// The job's wrapper: its command line names the job.
    Wrapper,
    /// A live process that cannot be told yet, by what `/proc` gave: its
    /// command line is still empty (in its exec, or ending), or it came back
    /// cut short, torn by a read that raced its exit
    /// (`WrapperIdentity::Unreadable`). Whose it is shows at the next look.
    Starting,
    /// Another process, which took the pid once the wrapper was reaped, or a
    /// kernel thread.
    Other,
    /// No live process: none at all, or a zombie.
    Gone,
}

/// The flag of a kernel thread in `/proc/<pid>/stat` (`PF_KTHREAD`), whose
/// command line is empty for good.
const PF_KTHREAD: u64 = 0x0020_0000;

/// What holds `pid` now, for `job` (theseus-mi6a). Told by content, in this
/// order: a command line that is whole names the process (`Wrapper` if it
/// is `job`'s, else `Other`); one cut short is `Starting`; one that is empty
/// is told by the state. A process in its exec has an empty command line, as
/// a zombie has: the exec has switched to the new image, and has not set its
/// arguments yet. A spawn returns inside that window, so a wrapper spawned a
/// moment ago may read so. Measured 2026-10-01: a quarter of reads made at
/// once came back empty at load 12, for about 0.1 ms, and the window lasted
/// up to 84 ms for a child starved at nice 19, in state R, S, or D. Its
/// state tells it from a zombie.
pub fn holder(pid: u32, job: &str) -> Holder {
    let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).ok();
    let stat = match &cmdline {
        Some(c) if c.is_empty() => proc_stat(pid).map(|s| (s.state, s.flags)),
        _ => None,
    };
    decide(cmdline.as_deref(), stat, job)
}

/// `holder`'s rule, over what `/proc` gave: the command line (`None`: no such
/// process) and, for an empty one, the state letter and the flags.
fn decide(cmdline: Option<&[u8]>, stat: Option<(char, u64)>, job: &str) -> Holder {
    match (cmdline, stat) {
        (None, _) => Holder::Gone,
        // A cut buffer (`Unreadable`) can still name `job-wrapper` at argv[1]
        // with its `--correlation-id` pair sheared off: a read that raced a
        // page boundary while the mm was being torn down. It must not be read
        // as another process's pid (theseus-3i6d1 L208); whose it is shows at
        // the next look, same as an exec in flight.
        (Some(c), _) if !c.is_empty() => match job_in_cmdline(c) {
            WrapperIdentity::Job(j) if j == job => Holder::Wrapper,
            WrapperIdentity::Unreadable => Holder::Starting,
            WrapperIdentity::Job(_) | WrapperIdentity::Unnamed | WrapperIdentity::NotWrapper => {
                Holder::Other
            }
        },
        (Some(_), None | Some(('Z' | 'X', _))) => Holder::Gone,
        (Some(_), Some((_, flags))) if flags & PF_KTHREAD != 0 => Holder::Other,
        (Some(_), Some(_)) => Holder::Starting,
    }
}

/// Is `pid` the live wrapper of `job`, as far as can be told? Its command
/// line names the job, which a zombie's (empty) does not, and no other
/// process's can: the daemon reaps its wrappers (theseus-z4b), so a
/// wrapper's pid may be reused once it has gone. A live process still in its
/// exec counts as alive too (theseus-mi6a): it is the wrapper a moment after
/// its spawn, and a reader that keeps or waits on a live wrapper decides
/// again at its next look. A stop, which signals, waits for the exec instead
/// (`Stopping`).
pub fn wrapper_alive(pid: u32, job: &str) -> bool {
    matches!(holder(pid, job), Holder::Wrapper | Holder::Starting)
}

/// How long `execution.cancel` and `/stop` give the jobs they stop, after
/// SIGTERM, before SIGKILL.
pub const STOP_GRACE: Duration = Duration::from_secs(2);

/// The longest a job takes to be ended once its limit has cut it, whatever it holds open: one look of its output
/// (the limit is noticed at the next look), the grace its processes get after SIGTERM, the wait for the SIGKILLed
/// tree to be gone, and the egress proxy's stop (the tunnels' drain, then the wait for their threads). A call waits
/// for its job's result this long past its limit, so it never says "still running" of a job that is being killed.
/// The sum of the product's own constants, never scaled.
pub const CUT_WORST: Duration = crate::patience::LOOK_MAX
    .saturating_add(STOP_GRACE)
    .saturating_add(crate::tree::KILL_WAIT)
    .saturating_add(crate::job_egress::DRAIN)
    .saturating_add(theseus_sandbox::egress::CLOSE_WAIT);

/// How long a SIGKILLed job has to be gone before a stop says it may still
/// run.
const KILL_WAIT: Duration = Duration::from_millis(500);

/// How long past the grace a wrapper asked to stop its tree has to answer
/// (M4 18a): its freeze (up to 500 ms) and its kill's wait
/// (`tree::KILL_WAIT`, 2 s since theseus-g11i) take up to 2.5 s, and its
/// verdict and exit the rest. Then the daemon kills its group, and the
/// cancel is uncertain.
pub const ANSWER_WAIT: Duration = Duration::from_millis(3000);

/// The longest a stop waits between two looks at its jobs.
const STOP_POLL_MAX: Duration = Duration::from_millis(50);

/// Jobs stopped together (theseus-bzq): each is asked at once, they share one
/// grace, and the stragglers are killed together, so N jobs that ignore
/// SIGTERM cost one grace, not N. It never sleeps: its owner waits between
/// polls, a task on the runtime's timer (the daemon's cancel and stop) or a
/// thread (`terminate`), so no runtime worker is held while a job takes its
/// time. The owner sleeps on the asked wrappers' pidfds (`exits`), woken by
/// the first to exit, its verdict written, or at the next deadline; `poll`'s
/// own answer, a backoff, only while a job's end no exit tells
/// (theseus-dwoj).
///
/// **How a job is stopped (M4 18a).** A wrapper from 18a on catches SIGTERM
/// (`catches_sigterm`): it gets SIGTERM alone, by `ask_to_stop`, stops its
/// whole tree itself (`tree::stop`, or the L1 job's init), writes
/// its verdict to the spool, and exits. Its job is gone once it has, and its
/// verdict says how that is known. One that has not answered within the
/// grace and `ANSWER_WAIT`, or that exits with no verdict and no completion,
/// has its process group killed, and its verdict is uncertain, with why.
///
/// A wrapper from before 18a dies at the first SIGTERM, so it is stopped as
/// every job was before: its process group gets SIGTERM, then SIGKILL past the
/// grace, and it is gone when no live process is left in the group (a zombie
/// is not live), its verdict `group`. A descendant that left the group
/// (`setsid`) is out of that stop's reach.
///
/// A group is signalled only while `pid` is still this job's wrapper, or no
/// live process at all: while any process of the group lives, its id is not
/// handed out again, but once the wrapper has been reaped and the group is
/// empty, `pid` may be another process's, which is left alone. A live process
/// that cannot be told yet, `Holder::Starting` (its command line empty, in its
/// exec, theseus-mi6a; or cut short by a read that raced its exit), may be
/// either: it is asked once it reads as the wrapper, at a later look, and
/// never if it reads as another process.
pub struct Stopping {
    spool: Spool,
    jobs: Vec<Stopped>,
    grace: Duration,
    started: Instant,
    polls: u32,
}

/// One job a stop reaches: its wrapper's pid, which is its process group.
struct Stopped {
    pid: u32,
    job: String,
    /// How it was asked: `None` until its pid read as its wrapper, or as no
    /// live process.
    asked: Option<Asked>,
    /// When its group got SIGKILL.
    killed: Option<Instant>,
    /// Its group's live members when it was asked (an older wrapper's).
    members: u32,
    /// Its verdict, once it is settled.
    verdict: Option<Verdict>,
    /// Its wrapper's pidfd, once it was asked to stop its tree: opened while
    /// its pid read as the job's wrapper, so it names that process and never
    /// a later one given its pid (theseus-dwoj). Readable once it exits,
    /// just after writing its verdict.
    exit: Option<std::os::fd::OwnedFd>,
}

/// How a job was asked to stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asked {
    /// Its wrapper stops its tree and answers with a verdict.
    Tree,
    /// Its process group, as before 18a: a wrapper that dies at SIGTERM, or
    /// one already gone.
    Group,
}

impl Stopping {
    /// Ask every job to stop, now; a job whose wrapper is still in its exec,
    /// at the first look that reads it as the job's. `spool` is where a
    /// wrapper's verdict is.
    pub fn start(
        spool: &Spool,
        jobs: impl IntoIterator<Item = (u32, String)>,
        grace: Duration,
    ) -> Self {
        let mut s = Self {
            spool: spool.clone(),
            jobs: jobs
                .into_iter()
                .map(|(pid, job)| Stopped {
                    pid,
                    job,
                    asked: None,
                    killed: None,
                    members: 0,
                    verdict: None,
                    exit: None,
                })
                .collect(),
            grace,
            started: Instant::now(),
            polls: 0,
        };
        s.ask_known();
        s
    }

    /// Ask each job not yet asked whose pid now reads as its wrapper or as
    /// no live process. A pid another process holds means the job's wrapper
    /// is long gone: its verdict is whatever it left. One not told yet
    /// (`Holder::Starting`) waits for the next look.
    fn ask_known(&mut self) {
        let late = self.started.elapsed() >= self.grace;
        for i in 0..self.jobs.len() {
            let j = &self.jobs[i];
            if j.asked.is_some() || j.verdict.is_some() {
                continue;
            }
            let (pid, grace) = (j.pid, self.grace);
            match holder(pid, &j.job) {
                Holder::Starting => {}
                Holder::Other => {
                    let v = self.left_behind(i, false);
                    self.jobs[i].verdict = Some(v);
                }
                // A wrapper that answered an earlier ask (a stop at its launch, then the cancel's).
                Holder::Gone if self.spool.read_stop(&self.jobs[i].job).is_some() => {
                    let v = self.left_behind(i, true);
                    self.jobs[i].verdict = Some(v);
                }
                Holder::Wrapper if catches_sigterm(pid) => {
                    // Opened before the check, the pidfd names the process
                    // the check reads, or one that has since exited.
                    let exit = crate::tree::open_pidfd(pid)
                        .filter(|_| holder(pid, &self.jobs[i].job) == Holder::Wrapper);
                    ask_to_stop(pid, grace.saturating_sub(self.started.elapsed()));
                    self.jobs[i].asked = Some(Asked::Tree);
                    self.jobs[i].exit = exit;
                }
                Holder::Wrapper | Holder::Gone => {
                    let j = &mut self.jobs[i];
                    j.members = group_members(pid);
                    j.asked = Some(Asked::Group);
                    if late {
                        signal_group(pid, libc::SIGKILL);
                        j.killed = Some(Instant::now());
                    } else {
                        signal_group(pid, libc::SIGTERM);
                    }
                }
            }
        }
    }

    /// The verdict of job `i`, whose wrapper was asked to stop its tree and
    /// is gone: what it wrote; or, with no verdict but a completion, a job
    /// that ended before the stop reached it, whose wrapper left only once
    /// its tree was empty; or neither, and its group is killed, uncertain.
    /// `asked`: whether it was asked at all (its pid read as another
    /// process's at the first look).
    fn left_behind(&self, i: usize, asked: bool) -> Verdict {
        let j = &self.jobs[i];
        let ms = self.started.elapsed().as_millis() as u64;
        if let Some(v) = self.spool.read_stop(&j.job) {
            self.spool.remove_stop(&j.job);
            return v;
        }
        if self.spool.has_completion(&j.job) {
            return Verdict {
                verified_by: VerifiedBy::Tree,
                killed: Some(0),
                survivors: Some(0),
                scope: Some("descendants".into()),
                ms,
                why: None,
            };
        }
        // Its group: what is left of it, killed, when the pid is free (a
        // pid another process holds left an empty group).
        if holder(j.pid, &j.job) == Holder::Gone {
            signal_group(j.pid, libc::SIGKILL);
        }
        let why = if asked {
            "its wrapper ended without a verdict or a report"
        } else {
            "its wrapper had ended before the stop, with no report"
        };
        Verdict {
            ms,
            ..Verdict::uncertain(VerifiedBy::Tree, why)
        }
    }

    /// Look at every job not yet settled; kill the groups whose time is up.
    /// How long to wait before the next look, or `None` once every job has
    /// its verdict.
    pub fn poll(&mut self) -> Option<Duration> {
        self.ask_known();
        let now = Instant::now();
        let ms = self.started.elapsed().as_millis() as u64;
        let grace_over = now >= self.started + self.grace;
        let answer_over = now >= self.started + self.grace + ANSWER_WAIT;
        let groups: Vec<u32> = self
            .jobs
            .iter()
            .filter(|j| j.verdict.is_none() && j.asked == Some(Asked::Group))
            .map(|j| j.pid)
            .collect();
        let live = live_groups(&groups);
        for i in 0..self.jobs.len() {
            let j = &self.jobs[i];
            if j.verdict.is_some() {
                continue;
            }
            let (pid, alive, in_group) =
                (j.pid, wrapper_alive(j.pid, &j.job), live.contains(&j.pid));
            let killed_over = j.killed.is_some_and(|k| now >= k + KILL_WAIT);
            let verdict = match j.asked {
                // Never read as its wrapper: once the kill's time is past too.
                None => (now >= self.started + self.grace + ANSWER_WAIT + KILL_WAIT).then(|| Verdict {
                    ms,
                    ..Verdict::uncertain(VerifiedBy::None, "its wrapper never read as the job's")
                }),
                Some(Asked::Group) if !alive && !in_group => Some(Verdict {
                    verified_by: VerifiedBy::Group,
                    killed: Some(j.members),
                    survivors: Some(0),
                    scope: Some("group".into()),
                    ms,
                    why: None,
                }),
                Some(Asked::Group) if killed_over => {
                    let left = group_members(pid);
                    Some(Verdict {
                        killed: Some(j.members),
                        survivors: Some(left),
                        ms,
                        ..Verdict::uncertain(
                            VerifiedBy::Group,
                            format!("{left} of its process group outlived the kill"),
                        )
                    })
                }
                Some(Asked::Group) => {
                    if j.killed.is_none() && grace_over {
                        signal_group(pid, libc::SIGKILL);
                        self.jobs[i].killed = Some(now);
                    }
                    None
                }
                Some(Asked::Tree) if !alive && j.killed.is_none() => Some(self.left_behind(i, true)),
                Some(Asked::Tree) if killed_over || (!alive && j.killed.is_some()) => Some(Verdict {
                    survivors: Some(group_members(pid)),
                    ms,
                    ..Verdict::uncertain(
                        VerifiedBy::Tree,
                        format!(
                            "its wrapper did not answer within {} ms, so its process group was killed",
                            (self.grace + ANSWER_WAIT).as_millis()
                        ),
                    )
                }),
                Some(Asked::Tree) => {
                    if j.killed.is_none() && answer_over {
                        signal_group(pid, libc::SIGKILL);
                        self.jobs[i].killed = Some(now);
                    }
                    None
                }
            };
            if verdict.is_some() {
                self.jobs[i].verdict = verdict;
            }
        }
        if self.all_gone() {
            return None;
        }
        let next = self.next_deadline(now);
        // Soon at first, since most jobs end at once; then less often.
        self.polls += 1;
        let step = Duration::from_millis(5 << self.polls.min(4)).min(STOP_POLL_MAX);
        Some(step.min(next).max(Duration::from_millis(1)))
    }

    /// How long from `now` to the next deadline: the grace's end, the
    /// answer's, or a kill's wait.
    fn next_deadline(&self, now: Instant) -> Duration {
        [
            Some(self.started + self.grace),
            Some(self.started + self.grace + ANSWER_WAIT),
            Some(self.started + self.grace + ANSWER_WAIT + KILL_WAIT),
        ]
        .into_iter()
        .chain(self.jobs.iter().map(|j| j.killed.map(|k| k + KILL_WAIT)))
        .flatten()
        .filter(|t| *t > now)
        .min()
        .map_or(STOP_POLL_MAX, |t| t - now)
    }

    /// What the owner may sleep on after a `poll` that left a job unsettled,
    /// instead of `poll`'s step (theseus-dwoj): the pidfds of the wrappers
    /// asked to stop their trees, each of which writes its verdict and then
    /// exits, and the time to the next deadline, past which `poll` must
    /// look whatever happened. `None` when an unsettled job has no such
    /// pidfd (one still in its exec, or stopped by its group, whose end no
    /// exit tells): then the owner waits `poll`'s step.
    pub fn exits(&self) -> Option<(Vec<&std::os::fd::OwnedFd>, Duration)> {
        let mut fds = Vec::new();
        for j in self.jobs.iter().filter(|j| j.verdict.is_none()) {
            match (&j.exit, j.asked) {
                (Some(fd), Some(Asked::Tree)) => fds.push(fd),
                _ => return None,
            }
        }
        (!fds.is_empty()).then(|| {
            (
                fds,
                self.next_deadline(Instant::now())
                    .max(Duration::from_millis(1)),
            )
        })
    }

    /// Each job, and its verdict (uncertain while it has none).
    pub fn verdicts(&self) -> impl Iterator<Item = (&str, Verdict)> {
        self.jobs.iter().map(|j| {
            (
                j.job.as_str(),
                j.verdict.clone().unwrap_or_else(|| {
                    Verdict::uncertain(VerifiedBy::None, "the stop ended before its verdict")
                }),
            )
        })
    }

    /// Every job has its verdict.
    pub fn all_gone(&self) -> bool {
        self.jobs.iter().all(|j| j.verdict.is_some())
    }
}

/// Stop one job and wait for it on this thread, as `Stopping` stops several.
/// Its verdict.
pub fn terminate(spool: &Spool, pid: u32, job: &str, grace: Duration) -> Verdict {
    let mut s = Stopping::start(spool, [(pid, job.to_string())], grace);
    while let Some(wait) = s.poll() {
        match s.exits() {
            Some((fds, until)) => crate::tree::wait_any(fds.into_iter(), until),
            None => std::thread::sleep(wait),
        }
    }
    let v = s.verdicts().next().map(|(_, v)| v);
    v.expect("one job")
}

/// Signal the process group `pgid`. One with no member left is a no-op.
fn signal_group(pgid: u32, signal: libc::c_int) {
    // SAFETY: kill(2) on a negated pid signals that group; no memory is shared.
    unsafe {
        libc::kill(-(pgid as i32), signal);
    }
}

/// The live members of process group `pgid`: running, sleeping, or stopped,
/// never a zombie. A group with no member costs no scan.
fn group_members(pgid: u32) -> u32 {
    // SAFETY: signal 0 only checks that the group exists.
    if unsafe { libc::kill(-(pgid as i32), 0) } != 0 {
        return 0;
    }
    let Ok(dir) = std::fs::read_dir("/proc") else {
        return 1;
    };
    dir.flatten()
        .filter_map(|e| e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()))
        .filter_map(proc_stat)
        .filter(|s| s.pgrp == pgid && !matches!(s.state, 'Z' | 'X'))
        .count() as u32
}

/// The process groups among `pgids` with a live member: running, sleeping,
/// or stopped, never a zombie. A group with no member at all fails
/// `kill(-pgid, 0)` and costs no scan; the rest are found in one pass over
/// `/proc`. When `/proc` cannot be read, every group that has a member is
/// taken for live.
fn live_groups(pgids: &[u32]) -> Vec<u32> {
    // SAFETY: signal 0 only checks that the group exists and may be signalled.
    let members: Vec<u32> = pgids
        .iter()
        .copied()
        .filter(|&g| unsafe { libc::kill(-(g as i32), 0) } == 0)
        .collect();
    if members.is_empty() {
        return members;
    }
    let Ok(dir) = std::fs::read_dir("/proc") else {
        return members;
    };
    let mut live = Vec::new();
    for e in dir.flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        if let Some(s) = proc_stat(pid) {
            if members.contains(&s.pgrp) && !matches!(s.state, 'Z' | 'X') && !live.contains(&s.pgrp)
            {
                live.push(s.pgrp);
            }
        }
    }
    live
}

/// What `/proc/<pid>/stat` says of a process.
struct ProcStat {
    state: char,
    pgrp: u32,
    flags: u64,
}

/// A process's state letter, process group, and flags, from
/// `/proc/<pid>/stat`.
fn proc_stat(pid: u32) -> Option<ProcStat> {
    let s = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let mut f = s[s.rfind(')')? + 1..].split_whitespace();
    let state = f.next()?.chars().next()?;
    f.next()?; // the parent's pid
    let pgrp = f.next()?.parse().ok()?;
    // After the session, the terminal, and its process group.
    let flags = f.nth(3)?.parse().ok()?;
    Some(ProcStat { state, pgrp, flags })
}

/// Evidence from the spool and the wrapper pids.
pub struct WrapperEvidence {
    pub spool: Spool,
}

impl Evidence for WrapperEvidence {
    fn probe(&self, action: &Action) -> Probe {
        if let Ok(Some(c)) = self.spool.read_completion(&action.correlation_id) {
            return Probe::Completed(c);
        }
        match self.spool.read_pid(&action.correlation_id) {
            Some(pid) if wrapper_alive(pid, &action.correlation_id) => Probe::StillRunning,
            _ => Probe::Gone,
        }
    }

    fn stopped(&self, action: &Action) -> Option<Verdict> {
        self.spool.read_stop(&action.correlation_id)
    }

    fn stop_taken(&self, action: &Action) {
        self.spool.remove_stop(&action.correlation_id);
    }
}

/// Parse wrapper-mode argv (everything after the mode word). Kept here so
/// every binary that offers wrapper mode parses it identically.
pub fn parse_wrapper_args<I: IntoIterator<Item = String>>(args: I) -> Result<WrapperArgs> {
    let mut it = args.into_iter();
    let mut spool_dir = None;
    let mut correlation_id = None;
    let mut deadline_ms = 600_000u64;
    let mut notify_socket = None;
    let mut cwd = None;
    let mut umask = None;
    let mut redact = Vec::new();
    let mut output_max_bytes = DEFAULT_OUTPUT_MAX_BYTES;
    let mut sandbox = None;
    let mut mask = None;
    let mut cgroup = None;
    let mut pids_max = 0;
    let mut argv = Vec::new();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--cgroup" => cgroup = it.next().map(PathBuf::from),
            "--pids-max" => {
                let v = it.next().unwrap_or_default();
                pids_max = v.parse().with_context(|| format!("bad --pids-max {v:?}"))?;
            }
            "--sandbox" => {
                let v = it.next().unwrap_or_default();
                sandbox =
                    Some(serde_json::from_str(&v).with_context(|| format!("bad --sandbox {v:?}"))?);
            }
            "--mask" => {
                let v = it.next().unwrap_or_default();
                mask = Some(serde_json::from_str(&v).with_context(|| format!("bad --mask {v:?}"))?);
            }
            "--output-max-bytes" => {
                let v = it.next().unwrap_or_default();
                output_max_bytes = v
                    .parse()
                    .with_context(|| format!("bad --output-max-bytes {v:?}"))?;
            }
            "--redact" => {
                let v = it.next().unwrap_or_default();
                let (var, secret) = v
                    .split_once('=')
                    .with_context(|| format!("bad --redact {v:?}: VARIABLE=secret"))?;
                redact.push((var.to_string(), secret.to_string()));
            }
            "--umask" => {
                let v = it.next().unwrap_or_default();
                umask =
                    Some(crate::umask::parse(&v).with_context(|| format!("bad --umask {v:?}"))?);
            }
            "--spool" => spool_dir = it.next().map(PathBuf::from),
            "--correlation-id" => correlation_id = it.next(),
            "--deadline-ms" => {
                deadline_ms = it
                    .next()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(deadline_ms)
            }
            "--notify" => notify_socket = it.next().map(PathBuf::from),
            "--cwd" => cwd = it.next().map(PathBuf::from),
            "--" => {
                argv = it.collect();
                break;
            }
            other => anyhow::bail!("unknown wrapper argument {other:?}"),
        }
    }
    let spool_dir = spool_dir.context("--spool required")?;
    let correlation_id = correlation_id.context("--correlation-id required")?;
    if argv.is_empty() {
        argv = Spool::read_argv_in(&spool_dir, &correlation_id).with_context(|| {
            format!("wrapper: no command after --, and none in the spool for {correlation_id}")
        })?;
    }
    if argv.is_empty() {
        anyhow::bail!("wrapper: no command after --");
    }
    Ok(WrapperArgs {
        spool_dir,
        correlation_id,
        deadline_ms,
        notify_socket,
        argv,
        cwd,
        env: Vec::new(),
        umask,
        redact,
        output_max_bytes,
        sandbox,
        cgroup: cgroup.map(|dir| crate::cgroup::Jobs { dir, pids_max }),
        mask,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmdline(args: &[&str]) -> Vec<u8> {
        let mut v = args.join("\0").into_bytes();
        v.push(0);
        v
    }

    fn spawn_args(dir: &Path, id: &str) -> WrapperArgs {
        WrapperArgs {
            spool_dir: dir.to_path_buf(),
            correlation_id: id.into(),
            deadline_ms: 10_000,
            notify_socket: None,
            argv: vec!["echo".into(), "a typed path /home/someone/notes".into()],
            cwd: None,
            env: vec![],
            umask: None,
            redact: vec![],
            output_max_bytes: DEFAULT_OUTPUT_MAX_BYTES,
            sandbox: None,
            cgroup: None,
            mask: None,
        }
    }

    /// A wrapper that never started leaves no argv file: the job's command
    /// text would sit in the spool for good (theseus-vymxh). A wrapper that
    /// did start still finds its file while it runs.
    #[test]
    fn a_failed_spawn_leaves_no_argv_file() {
        let d = tempfile::tempdir().unwrap();
        let spool = Spool::open(d.path()).unwrap();
        let args = spawn_args(d.path(), "act_nospawn");
        let missing = d.path().join("no-such-wrapper");
        assert!(spawn_detached(&missing, &[WRAPPER_MODE], &spool, &args).is_err());
        assert!(!spool.argv_path("act_nospawn").exists());

        // `sh` stands in for a wrapper that runs: it sleeps, ignoring the flags.
        let args = spawn_args(d.path(), "act_spawned");
        let pid = spawn_detached(
            Path::new("sh"),
            &["-c", "sleep 5", "job-wrapper"],
            &spool,
            &args,
        )
        .unwrap();
        assert!(spool.argv_path("act_spawned").exists());
        let _ = std::process::Command::new("kill")
            .arg(pid.to_string())
            .status();
    }

    /// A job's raw output is 0600 whatever the process's umask (theseus-wz2):
    /// here the test's own, not the daemon's 077, and over a file a retried
    /// job left open to others. `--umask` round-trips through the command
    /// line.
    #[test]
    fn a_jobs_raw_output_is_0600_whatever_the_umask() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let spool = Spool::open(d.path()).unwrap();
        let out = spool.result_path("act_mode");
        std::fs::write(&out, "stale").unwrap();
        std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o644)).unwrap();
        let args = WrapperArgs {
            spool_dir: d.path().to_path_buf(),
            correlation_id: "act_mode".into(),
            deadline_ms: 10_000,
            notify_socket: None,
            argv: vec!["sh".into(), "-c".into(), "echo out".into()],
            cwd: None,
            env: vec![("PATH".into(), std::env::var("PATH").unwrap_or_default())],
            umask: None,
            redact: vec![],
            output_max_bytes: DEFAULT_OUTPUT_MAX_BYTES,
            sandbox: None,
            cgroup: None,
            mask: None,
        };
        run_wrapper(&args).unwrap();
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "out\n");
        let mode = std::fs::metadata(&out).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let parsed = parse_wrapper_args(
            [
                "--spool",
                "/s",
                "--correlation-id",
                "act_x",
                "--umask",
                "0027",
                "--",
                "true",
            ]
            .map(String::from),
        )
        .unwrap();
        assert_eq!(parsed.umask, Some(0o027));
        assert!(parse_wrapper_args(
            [
                "--spool",
                "/s",
                "--correlation-id",
                "act_x",
                "--umask",
                "9",
                "--",
                "true"
            ]
            .map(String::from)
        )
        .is_err());
    }

    /// A job that prints its own granted value (theseus-l0d), split across
    /// two writes, among other output on stdout and stderr: its raw output is
    /// the record of what it printed, every byte as written, the value among
    /// them, and the completion counts no withholding. `--redact` round-trips
    /// through the command line, names only.
    #[test]
    fn a_granted_value_a_job_prints_is_in_its_raw_output_as_printed() {
        let d = tempfile::tempdir().unwrap();
        let spool = Spool::open(d.path()).unwrap();
        // 26 bytes: two halves of 13.
        let value = "tv-invented_grant-5c1e9b7a";
        let args = WrapperArgs {
            spool_dir: d.path().to_path_buf(),
            correlation_id: "act_grant".into(),
            deadline_ms: 10_000,
            notify_socket: None,
            argv: vec![
                "sh".into(),
                "-c".into(),
                "printf 'one\\n%s' \"${INVENTED_GRANT%?????????????}\"; sleep 0.2; \
                 printf '%s two\\n' \"${INVENTED_GRANT#?????????????}\"; echo three >&2"
                    .into(),
            ],
            cwd: None,
            env: vec![
                ("PATH".into(), std::env::var("PATH").unwrap_or_default()),
                ("INVENTED_GRANT".into(), value.into()),
            ],
            umask: None,
            redact: vec![("INVENTED_GRANT".into(), "invented_grant".into())],
            output_max_bytes: DEFAULT_OUTPUT_MAX_BYTES,
            sandbox: None,
            cgroup: None,
            mask: None,
        };
        run_wrapper(&args).unwrap();
        let out = std::fs::read(spool.result_path("act_grant")).unwrap();
        assert_eq!(
            String::from_utf8_lossy(&out),
            format!("one\n{value} two\nthree\n")
        );
        let c = spool.read_completion("act_grant").unwrap().unwrap();
        let detail = c.detail.unwrap();
        assert!(detail.get("withheld").is_none(), "{detail}");
        assert_eq!(detail["bytes"], out.len() as u64, "{detail}");
        let parsed = parse_wrapper_args(
            [
                "--spool",
                "/s",
                "--correlation-id",
                "act_x",
                "--redact",
                "GH_TOKEN=github_token",
                "--",
                "gh",
            ]
            .map(String::from),
        )
        .unwrap();
        assert_eq!(
            parsed.redact,
            vec![("GH_TOKEN".to_string(), "github_token".to_string())]
        );
        assert_eq!(parsed.output_max_bytes, DEFAULT_OUTPUT_MAX_BYTES);
        assert!(!format!("{args:?}").contains(value), "Debug names only");
    }

    /// Review 2's R3 (theseus-102), with a grant: the file keeps the cap, the
    /// value as printed. Since theseus-gsn9 the cap keeps both ends: the head,
    /// a marker that counts the bytes dropped between, and the last bytes,
    /// the value there as printed too. The command runs to its end.
    /// `--output-max-bytes` round-trips.
    #[test]
    fn a_granted_job_that_prints_past_the_cap_keeps_both_ends_with_its_value_as_printed() {
        let d = tempfile::tempdir().unwrap();
        let spool = Spool::open(d.path()).unwrap();
        let value = "tv-invented_grant-5c1e9b7a";
        let after = d.path().join("after");
        let args = WrapperArgs {
            spool_dir: d.path().to_path_buf(),
            correlation_id: "act_capped".into(),
            deadline_ms: 30_000,
            notify_socket: None,
            argv: vec![
                "sh".into(),
                "-c".into(),
                "echo \"$INVENTED_GRANT\"; head -c 1000000 /dev/zero | tr '\\0' '\\n'; \
                 echo \"$INVENTED_GRANT\"; : > \"$0\""
                    .into(),
                after.display().to_string(),
            ],
            cwd: None,
            env: vec![
                ("PATH".into(), std::env::var("PATH").unwrap_or_default()),
                ("INVENTED_GRANT".into(), value.into()),
            ],
            umask: None,
            redact: vec![("INVENTED_GRANT".into(), "invented_grant".into())],
            output_max_bytes: 4096,
            sandbox: None,
            cgroup: None,
            mask: None,
        };
        run_wrapper(&args).unwrap();
        assert!(after.exists(), "the job ran to its end");
        let out = std::fs::read(spool.result_path("act_capped")).unwrap();
        // Printed: the value's line (27 bytes), a million line ends, the
        // value's line again: 1,000,054 bytes. The cap of 4,096 keeps a head
        // of 1,920 and an end of 2,048, with the marker between.
        let (head, tail) = crate::redact::split(4096);
        assert_eq!((head, tail), (1_920, 2_048));
        let dropped = 1_000_054 - head - tail;
        let marker = crate::redact::marker(dropped, tail);
        assert!(out.len() <= 4096, "{}", out.len());
        assert_eq!(out.len() as u64, head + marker.len() as u64 + tail);
        let mark = format!("{value}\n");
        let mark = mark.as_bytes();
        assert_eq!(&out[..mark.len()], mark);
        assert!(out[mark.len()..head as usize].iter().all(|&b| b == b'\n'));
        let (between, end) = out[head as usize..].split_at(marker.len());
        assert_eq!(between, marker.as_bytes());
        assert_eq!(&end[end.len() - mark.len()..], mark, "the end, as printed");
        assert!(end[..end.len() - mark.len()].iter().all(|&b| b == b'\n'));
        let c = spool.read_completion("act_capped").unwrap().unwrap();
        assert_eq!(c.outcome, Outcome::Succeeded);
        let detail = c.detail.unwrap();
        assert_eq!(detail["dropped"], dropped, "{detail}");
        assert_eq!(detail["truncated"], true, "{detail}");
        assert_eq!(detail["output_max_bytes"], 4096, "{detail}");
        assert_eq!(
            (&detail["head"], &detail["tail"]),
            (&serde_json::json!(head), &serde_json::json!(tail)),
            "{detail}"
        );
        assert!(detail.get("withheld").is_none(), "{detail}");
        assert_eq!(detail["bytes"], out.len(), "{detail}");
        let parsed = parse_wrapper_args(
            [
                "--spool",
                "/s",
                "--correlation-id",
                "act_x",
                "--output-max-bytes",
                "4096",
                "--",
                "true",
            ]
            .map(String::from),
        )
        .unwrap();
        assert_eq!(parsed.output_max_bytes, 4096);
    }

    /// A job whose output past the cap is one run of non-space bytes keeps
    /// neither end of it: the file holds the marker alone, and the report
    /// names the two ends, both empty, and every byte as dropped.
    #[test]
    fn a_job_that_prints_one_run_past_the_cap_names_two_empty_ends() {
        let d = tempfile::tempdir().unwrap();
        let spool = Spool::open(d.path()).unwrap();
        let args = WrapperArgs {
            spool_dir: d.path().to_path_buf(),
            correlation_id: "act_run".into(),
            deadline_ms: 30_000,
            notify_socket: None,
            argv: vec!["sh".into(), "-c".into(), "head -c 100000 /dev/zero".into()],
            cwd: None,
            env: vec![("PATH".into(), std::env::var("PATH").unwrap_or_default())],
            umask: None,
            redact: vec![],
            output_max_bytes: 4096,
            sandbox: None,
            cgroup: None,
            mask: None,
        };
        run_wrapper(&args).unwrap();
        let out = std::fs::read(spool.result_path("act_run")).unwrap();
        assert_eq!(out, crate::redact::marker(100_000, 0).as_bytes());
        let c = spool.read_completion("act_run").unwrap().unwrap();
        let detail = c.detail.unwrap();
        assert_eq!(detail["dropped"], 100_000, "{detail}");
        assert_eq!(
            (&detail["head"], &detail["tail"]),
            (&serde_json::json!(0), &serde_json::json!(0)),
            "{detail}"
        );
    }

    /// A wrapper is known by its command line, as `spawn_detached` makes it,
    /// and names its job; the job's own argv, after `--`, names nothing.
    #[test]
    fn a_wrapper_is_known_by_its_command_line() {
        let wrapper = |id_args: &[&str], argv: &[&str]| {
            let mut a = vec!["theseusd", WRAPPER_MODE, "--spool", "/s/spool"];
            a.extend_from_slice(id_args);
            a.extend_from_slice(&["--deadline-ms", "600000", "--"]);
            a.extend_from_slice(argv);
            job_in_cmdline(&cmdline(&a))
        };
        assert_eq!(
            wrapper(&["--correlation-id", "act_1"], &["sh", "-c", "true"]),
            WrapperIdentity::Job("act_1".into())
        );
        // The job's argv cannot name another job, and a wrapper with no id is
        // still a wrapper: of no job, not of a job called "?".
        assert_eq!(
            wrapper(&[], &["x", "--correlation-id", "act_2"]),
            WrapperIdentity::Unnamed
        );
        for other in [
            cmdline(&["theseusd", "--config", "x"]),
            cmdline(&["sh", "-c", "theseusd job-wrapper --correlation-id act_3"]),
            cmdline(&["theseusd"]),
            vec![],
        ] {
            assert_eq!(
                job_in_cmdline(&other),
                WrapperIdentity::NotWrapper,
                "{other:?}"
            );
        }
    }

    /// "I could not tell" is not an identity: a wrapper's command line cut at
    /// any byte reads `Unreadable` until its job is named, and names the job
    /// from the cut that completes the id, and never as a wrapper of no job
    /// (the old `"?"`) or of another. That holds at the cuts a NUL-only guard
    /// misses, the ones that land on an argument's boundary. The one cut that
    /// cannot be told by content is right after argv[0]: `theseusd\0` is a
    /// whole line of a process with one argument.
    #[test]
    fn a_cut_command_line_is_unreadable_at_every_cut_never_a_job() {
        let whole = cmdline(&[
            "theseusd",
            WRAPPER_MODE,
            "--spool",
            "/s",
            "--correlation-id",
            "act_1",
            "--deadline-ms",
            "9",
            "--",
            "sh",
        ]);
        let upto = |s: &str| {
            whole
                .windows(s.len())
                .position(|w| w == s.as_bytes())
                .unwrap()
                + s.len()
        };
        let (arg0, id) = (upto("theseusd\0"), upto("act_1\0"));
        for n in 1..=whole.len() {
            let want = if n == arg0 {
                WrapperIdentity::NotWrapper
            } else if whole[n - 1] != 0 || n < id {
                WrapperIdentity::Unreadable
            } else {
                WrapperIdentity::Job("act_1".into())
            };
            let got = job_in_cmdline(&whole[..n]);
            assert_eq!(
                got,
                want,
                "cut at {n}: {:?}",
                String::from_utf8_lossy(&whole[..n])
            );
        }
        // A wrapper's line with its `--` and no id is a wrapper of no job.
        let unnamed = cmdline(&["theseusd", WRAPPER_MODE, "--spool", "/s", "--", "sh"]);
        assert_eq!(job_in_cmdline(&unnamed), WrapperIdentity::Unnamed);
    }

    /// A zombie is not alive: it has exited, and waits only to be reaped.
    #[test]
    fn a_zombie_is_not_alive() {
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let pid = child.id();
        let t0 = Instant::now();
        while !proc_stat(pid).is_some_and(|s| matches!(s.state, 'Z' | 'X')) {
            assert!(t0.elapsed() < Duration::from_secs(10), "true never exited");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(holder(pid, "act_1"), Holder::Gone);
        assert!(!wrapper_alive(pid, "act_1"));
        child.wait().unwrap();
    }

    /// What holds a wrapper's pid (theseus-mi6a), from its command line and,
    /// when that is empty, its state. A process in its exec and a zombie both
    /// have an empty command line; the state tells them apart, and a kernel
    /// thread's flag tells it from a process starting. Only the wrapper and
    /// a process still in its exec count as alive.
    #[test]
    fn the_holder_of_a_wrappers_pid_is_told_by_its_command_line_then_its_state() {
        let job = "act_1";
        let wrapper = cmdline(&[
            "theseusd",
            WRAPPER_MODE,
            "--correlation-id",
            job,
            "--",
            "sh",
        ]);
        let others = [
            cmdline(&[
                "theseusd",
                WRAPPER_MODE,
                "--correlation-id",
                "act_2",
                "--",
                "sh",
            ]),
            cmdline(&["sleep", "30"]),
            cmdline(&["sh", "-c", "theseusd job-wrapper --correlation-id act_1"]),
        ];
        // Running, sleeping, and waiting on the disk, as a starved exec was
        // seen to be; also stopped, traced, and idle.
        let live = ['R', 'S', 'D', 'T', 't', 'I'];
        for state in live {
            assert_eq!(decide(Some(&wrapper), None, job), Holder::Wrapper);
            assert_eq!(
                decide(Some(&[]), Some((state, 0)), job),
                Holder::Starting,
                "{state}"
            );
            assert_eq!(
                decide(Some(&[]), Some((state, 0x40_0140)), job),
                Holder::Starting,
                "{state}, other flags"
            );
            assert_eq!(
                decide(Some(&[]), Some((state, PF_KTHREAD | 0x8040)), job),
                Holder::Other,
                "a kernel thread, {state}"
            );
        }
        for other in &others {
            assert_eq!(decide(Some(other), None, job), Holder::Other, "{other:?}");
        }
        for zombie in ['Z', 'X'] {
            assert_eq!(decide(Some(&[]), Some((zombie, 0)), job), Holder::Gone);
        }
        // No such process, or none left by the time its state was read.
        assert_eq!(decide(None, None, job), Holder::Gone);
        assert_eq!(decide(Some(&[]), None, job), Holder::Gone);
    }

    /// A `/proc/<pid>/cmdline` read that races a page boundary while the
    /// wrapper's mm is being torn down cuts the buffer mid-argument, with no
    /// terminating NUL (theseus-3i6d1 L208, measured 2/1200 under 8-way
    /// load). This one is cut right after `--correlation-id`, before its
    /// value, as the production capture was. It reads `Unreadable`, which is
    /// no job id, so the pid is still starting, not another process's. The
    /// old reader returned `Some("?")` for it, and `decide` called that
    /// `Holder::Other`, which is the bug this test pins.
    #[test]
    fn a_page_torn_cmdline_is_starting_not_another_process() {
        let job = "act_steps";
        let torn = format!("theseusd\0{WRAPPER_MODE}\0--correlation-id").into_bytes();
        assert_ne!(
            torn.last(),
            Some(&0),
            "must not end on a NUL: that is the complete case"
        );
        assert_eq!(
            job_in_cmdline(&torn),
            WrapperIdentity::Unreadable,
            "a torn read is no identity"
        );
        assert_eq!(decide(Some(&torn), None, job), Holder::Starting);

        // Plant: a COMPLETE (NUL-terminated) command line for a genuinely
        // different job must still read `Other`. A torn-only verdict must not
        // swallow a real "someone else" answer.
        let whole = cmdline(&[
            "theseusd",
            WRAPPER_MODE,
            "--correlation-id",
            "act_someone_else",
            "--",
            "sh",
        ]);
        assert_eq!(
            whole.last(),
            Some(&0),
            "the complete case this plant relies on"
        );
        assert_eq!(decide(Some(&whole), None, job), Holder::Other);
        // A whole wrapper line that names no job is another's too, not torn.
        let unnamed = cmdline(&["theseusd", WRAPPER_MODE, "--", "sh"]);
        assert_eq!(decide(Some(&unnamed), None, job), Holder::Other);
    }

    /// `holder` over live processes: this one is another process, and a
    /// stand-in wrapper, once its exec is done, is the wrapper of its job and
    /// of no other.
    #[test]
    fn a_live_wrapper_and_another_process_are_told_apart() {
        let me = std::process::id();
        assert_eq!(holder(me, "act_1"), Holder::Other);
        assert!(!wrapper_alive(me, "act_1"));
        let d = tempfile::tempdir().unwrap();
        std::fs::write(
            d.path().join(WRAPPER_MODE),
            "while [ -d \"$PWD\" ]; do sleep 0.05; done\n",
        )
        .unwrap();
        let mut w = Command::new("sh")
            .args([WRAPPER_MODE, "--correlation-id", "act_1"])
            .current_dir(d.path())
            .spawn()
            .unwrap();
        let pid = w.id();
        let t0 = Instant::now();
        while holder(pid, "act_1") == Holder::Starting {
            assert!(
                t0.elapsed() < Duration::from_secs(10),
                "its exec never ended"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(holder(pid, "act_1"), Holder::Wrapper);
        assert!(wrapper_alive(pid, "act_1"));
        assert_eq!(holder(pid, "act_2"), Holder::Other);
        assert!(!wrapper_alive(pid, "act_2"));
        let _ = w.kill();
        let _ = w.wait();
    }
}
