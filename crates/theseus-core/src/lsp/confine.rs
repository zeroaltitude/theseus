//! A language server's confinement (build 263, item 2; the audit's top
//! security finding). rust-analyzer runs a root's build scripts, proc macros
//! and `cargo check`, and typescript-language-server loads the root's own
//! `tsserver.js`: code from the repository. Every server the board starts,
//! with no setting needed, is born:
//!
//! - **under the light mask** (`theseus_kernel::mask`), as an L0 `proc.run`
//!   command is: Theseus's floor, the daemon's socket, the owner's
//!   multiplexers' sockets and every other door the sandbox lists
//!   (`Sandbox::mask_for`) are covered. A mask that cannot be made (a daemon
//!   that runs as root) is a server that does not start, as a job is;
//! - **with the operator's umask** (`theseus_kernel::umask::operator`);
//! - **with a memory cap per process**, `[lsp] memory_mb` (RLIMIT_DATA: its
//!   heap and private writable mappings, mapped, not resident: rust-analyzer
//!   on this repository needs 8.6 GB of it), which each program it runs
//!   (`cargo`, `rustc`, a proc-macro server) inherits;
//! - **in a cgroup of its own** where the daemon's is delegated (health's
//!   `cgroup` phase), with the process cap a job gets (`pids.max`).
//!
//! **No `memory.max`.** The daemon's delegated cgroup is a thread root (the
//! daemon stays in it, theseus-gyin) whose children are threaded, and memory
//! is a domain controller, which a threaded cgroup cannot have: a server's
//! cgroup can cap its processes but not its memory ([`NO_MEMORY_MAX`]). The
//! memory cap is therefore the per-process one above, and the start's fact
//! and health say so.
//!
//! **The environment** is the job environment (`[tools] proc_env`, whose
//! secret-like names `resolve_proc_env` refuses), and nothing else: no
//! granted secret, no `THESEUS_*` of the daemon's.
//!
//! **A self task's own tree** is not served from here (`edits::in_tree`,
//! theseus-kq4z4): a builder's `proc.run` there may run in L1 (its own
//! namespaces, seccomp, overlays, no network beyond the registries), and the
//! mask with a cgroup is L0, less than that. Its server starts where the
//! builder's own `proc.run` of the server's command would run, never looser
//! (`super::self_build`, issue 142).

use std::ffi::CString;
use std::os::fd::{AsRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{json, Value};
use theseus_kernel::mask::{Mask, MaskSpec};

use super::{capped_log, Spawned};

/// Why a server's cgroup has no `memory.max` even where the daemon's is
/// delegated.
pub const NO_MEMORY_MAX: &str = "memory.max is not set: the daemon's delegated cgroup is a \
     thread root whose children are threaded, and memory is no threaded controller; the cap is \
     per process (RLIMIT_DATA)";

/// What a server is started under.
#[derive(Debug, Clone, Default)]
pub struct Confine {
    /// The light mask; none only where the board has no sandbox (a test's).
    pub mask: Option<MaskSpec>,
    pub umask: Option<u32>,
    /// RLIMIT_DATA, in bytes, for the server and every program it runs.
    pub memory_bytes: Option<u64>,
    /// Where its own cgroup is made: the daemon's, once readied.
    pub cgroup: Option<theseus_kernel::cgroup::Jobs>,
    /// No start without its own cgroup: a self tree's server on the machine, as the builder's
    /// own commands there are watched in one (`lsp::self_build`, `rsi::precheck`).
    pub cgroup_required: bool,
}

impl Confine {
    /// What the start's fact and health say of it, with the cgroup made (or
    /// why none was).
    pub fn said(&self, cgroup: Result<&Path, &str>) -> Value {
        json!({
            "mask": self.mask.is_some(),
            "umask": self.umask.map(theseus_kernel::umask::format),
            "memory_mb": self.memory_bytes.map(|b| b >> 20),
            "memory_by": self.memory_bytes.map(|_| "rlimit_data"),
            "cgroup": cgroup.ok().map(|p| p.display().to_string()),
            "memory_max": false,
            "why": match cgroup {
                Ok(_) => NO_MEMORY_MAX.to_string(),
                Err(why) => format!("no cgroup of its own: {why}; {NO_MEMORY_MAX}"),
            },
        })
    }
}

/// One sentence of a server's confinement, for health.
pub fn line(said: &Value) -> String {
    let mut parts = Vec::new();
    if said["class"] == "l1" {
        parts.push("in the builder's L1 view".to_string());
    }
    if said["mask"] == true {
        parts.push("light mask".to_string());
    }
    if let Some(u) = said["umask"].as_str() {
        parts.push(format!("umask {u}"));
    }
    if let Some(m) = said["memory_mb"].as_u64() {
        parts.push(format!("{m} MB per process"));
    }
    match said["cgroup"].as_str() {
        Some(_) => parts.push("its own cgroup (pids.max; no memory.max)".into()),
        None => parts.push("no cgroup of its own".into()),
    }
    if said["self_tree"] == true {
        parts.push("a self task's tree, confined as its builder's commands are".into());
    }
    parts.join(", ")
}

/// Its own cgroup's name under the daemon's: `job-lsp-<n>-<pid of the daemon>`,
/// so an earlier daemon's left empty is taken by `cgroup::ready`.
fn cgroup_name() -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    format!(
        "lsp-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    )
}

/// The server's own cgroup and the descriptor its child moves itself in
/// by, or why it has none.
type OwnCgroup = (
    Option<(theseus_kernel::cgroup::Job, OwnedFd)>,
    Result<PathBuf, String>,
);

fn own_cgroup(c: &Confine) -> OwnCgroup {
    let Some(jobs) = c.cgroup.as_ref() else {
        let why = "the daemon's cgroup is not delegated (health's cgroup phase says why)";
        return (None, Err(why.into()));
    };
    let made = theseus_kernel::cgroup::Job::make(jobs, &cgroup_name()).and_then(|j| {
        let fd = j.procs()?;
        Ok((j, fd))
    });
    match made {
        Ok(j) => {
            let d = j.0.dir().to_path_buf();
            (Some(j), Ok(d))
        }
        Err(e) => (None, Err(format!("making it failed: {e}"))),
    }
}

/// The command, with what its child does before its exec: into its cgroup
/// (`procs`), under the mask, back in `cwd` under the covers, the umask and
/// the memory cap.
pub(crate) fn command(
    argv: &[String],
    cwd: &Path,
    env: &[(String, String)],
    c: &Confine,
    procs: Option<i32>,
) -> std::io::Result<tokio::process::Command> {
    use std::process::Stdio;
    let (program, args) = argv
        .split_first()
        .ok_or_else(|| std::io::Error::other("an empty command"))?;
    if let Some(why) = c.mask.as_ref().and(theseus_kernel::mask::refused_here()) {
        return Err(std::io::Error::other(why));
    }
    let mask =
        c.mask.as_ref().map(Mask::new).transpose().map_err(|e| {
            std::io::Error::other(format!("the mask over Theseus's own state: {e}"))
        })?;
    let dir = CString::new(cwd.as_os_str().as_encoded_bytes())
        .map_err(|_| std::io::Error::other("the working directory holds a NUL byte"))?;
    let (umask, memory) = (c.umask, c.memory_bytes);
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(args)
        .current_dir(cwd)
        .env_clear()
        .envs(env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    // SAFETY: between fork and exec, in the child alone: write(2) of a
    // constant to a descriptor opened before, the mask's raw system calls
    // (made before, allocating nothing), chdir(2) of a string made before,
    // umask(2) and setrlimit(2), each async-signal-safe.
    unsafe {
        cmd.pre_exec(move || {
            if let Some(fd) = procs {
                if libc::write(fd, b"0".as_ptr().cast(), 1) != 1 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            if let Some(m) = &mask {
                m.apply()
                    .map_err(|(_, n)| std::io::Error::from_raw_os_error(n))?;
                if libc::chdir(dir.as_ptr()) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            if let Some(u) = umask {
                libc::umask(u);
            }
            if let Some(bytes) = memory {
                let l = libc::rlimit {
                    rlim_cur: bytes,
                    rlim_max: bytes,
                };
                if libc::setrlimit(libc::RLIMIT_DATA, &l) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
    Ok(cmd)
}

/// Start `argv` in `cwd` with exactly `env`, under `c`: the daemon's spawn
/// ([`super::ChildrenSpawn`]). Its cgroup (when made) is emptied and removed once it has
/// ended, or at its stop ([`Spawned::end`]). Returns what it was started under, for the record.
pub fn spawn(
    argv: &[String],
    cwd: &Path,
    env: &[(String, String)],
    log: &Path,
    c: &Confine,
) -> std::io::Result<(Spawned, Value)> {
    spawn_then(argv, cwd, env, log, c, None)
}

/// What runs once a started server has ended and its cgroup with it (a self tree's watched run's
/// end, `self_build`).
pub(crate) type OnExit = Box<dyn FnOnce() + Send>;

/// [`spawn`], with `on_exit` run once the server's leader has ended and everything left in its
/// cgroup has been killed.
pub(crate) fn spawn_then(
    argv: &[String],
    cwd: &Path,
    env: &[(String, String)],
    log: &Path,
    c: &Confine,
    on_exit: Option<OnExit>,
) -> std::io::Result<(Spawned, Value)> {
    let (job, made) = own_cgroup(c);
    if let (true, Err(why)) = (c.cgroup_required, &made) {
        return Err(std::io::Error::other(format!(
            "no cgroup of its own ({why}), and without one a process that left its group could \
             outlive it"
        )));
    }
    let procs = job.as_ref().map(|(_, fd)| fd.as_raw_fd());
    let started = command(argv, cwd, env, c, procs).and_then(|mut cmd| {
        theseus_kernel::children::spawn(
            theseus_kernel::children::Kind::Owned,
            || cmd.spawn(),
            tokio::process::Child::id,
        )
    });
    let job = job.map(|(j, _fd)| j);
    let child = match started {
        Ok(c) => c,
        Err(e) => {
            if let Some(j) = &job {
                j.remove();
            }
            return Err(e);
        }
    };
    let said = c.said(made.as_deref().map_err(String::as_str));
    Ok((handed(child, log, job, on_exit)?, said))
}

/// A server's own cgroup, until it is ended once.
type OwnJob = Arc<Mutex<Option<theseus_kernel::cgroup::Job>>>;

/// Every process in the server's cgroup killed, whatever group or session it moved to (a build
/// script's `setsid`, a double fork), then the cgroup removed: as the pre-gate check's
/// `Group::end` and a job's stop do (review r2, finding 1: only the group was signalled, and a
/// process that left it outlived the stop). Once; blocking, the kill waits for it to empty.
fn end_job(job: &OwnJob) {
    let taken = job.lock().unwrap_or_else(PoisonError::into_inner).take();
    if let Some(j) = taken {
        let _ = j.kill();
        j.remove();
    }
}

/// A started server handed over: its pipes, its log, its wait (which empties
/// and removes its cgroup once it has ended), its group's signals, and its end.
fn handed(
    mut child: tokio::process::Child,
    log: &Path,
    job: Option<theseus_kernel::cgroup::Job>,
    on_exit: Option<OnExit>,
) -> std::io::Result<Spawned> {
    let pid = child
        .id()
        .ok_or_else(|| std::io::Error::other("the server exited at once"))?;
    let (Some(stdin), Some(stdout), Some(stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        return Err(std::io::Error::other("the server's pipes are missing"));
    };
    tokio::spawn(capped_log(stderr, log.to_path_buf()));
    let exited = Arc::new(AtomicBool::new(false));
    let flag = exited.clone();
    // Its owner waits for it, so the registry's sweep never reaps it; once it has ended (stopped,
    // or dead at its memory cap) whatever it left in its cgroup is killed and the cgroup goes.
    let job: OwnJob = Arc::new(Mutex::new(job));
    let ended = job.clone();
    tokio::spawn(async move {
        let _ = child.wait().await;
        flag.store(true, Ordering::SeqCst);
        let _ = tokio::task::spawn_blocking(move || {
            end_job(&ended);
            if let Some(f) = on_exit {
                f();
            }
        })
        .await;
    });
    let signal = move |exited: &AtomicBool, sig: libc::c_int| {
        if exited.load(Ordering::SeqCst) {
            return;
        }
        let Ok(pgid) = i32::try_from(pid) else { return };
        // SAFETY: kill(2) only sends a signal. The group is the one
        // `process_group(0)` made, whose leader is not yet reaped (checked
        // above), so it is still this daemon's.
        unsafe {
            libc::kill(-pgid, sig);
        }
    };
    let (e1, e2, e3) = (exited.clone(), exited.clone(), exited);
    let end = move |wait: bool| {
        signal(&e3, libc::SIGKILL);
        if job.lock().unwrap_or_else(PoisonError::into_inner).is_none() {
            return;
        }
        let job = job.clone();
        match wait {
            true => end_job(&job),
            false => drop(std::thread::spawn(move || end_job(&job))),
        }
    };
    Ok(Spawned {
        server: theseus_lsp::Server {
            reader: Box::new(stdout),
            writer: Box::new(stdin),
            kill: Some(Box::new(move || signal(&e1, libc::SIGKILL))),
            pid: Some(pid),
        },
        pid: Some(pid),
        term: Some(Box::new(move || signal(&e2, libc::SIGTERM))),
        end: Some(Box::new(end)),
    })
}
