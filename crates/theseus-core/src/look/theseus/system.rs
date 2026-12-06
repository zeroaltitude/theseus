//! The two programs `look.theseus`'s `process` and `log` parts ask: `systemctl --user show` for the daemon's unit,
//! and `journalctl --user` for the journal of the theseus units (the owner's amendment to #230, 2026-12-05).
//!
//! **No shell, no `PATH`, no line a model wrote.** Each is a fixed absolute program run with an argument list built
//! from parts this code checked (a unit name read from the daemon's own cgroup and validated, a time this code
//! computed, a count): nothing a model typed reaches a command line, and the filter (`match`) is applied here, to
//! what came back. The child gets none of the daemon's environment but the three variables a user session's tools
//! need to find their bus and their home, with `LC_ALL=C`; it is killed when the call is dropped, is given
//! [`WAIT`] to answer (`System::wait`), and has its output read to a cap (past which its pipe is closed).
//!
//! **A failure is a class** ([`Failed`]), in one short line: that the program is not here, did not answer in time,
//! stopped with a status and its first line of complaint (cleaned, cut), or said more than the cap.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt};

/// How long a program has to answer.
pub(crate) const WAIT: Duration = Duration::from_secs(8);
/// The most of a program's answer read, and of its complaint.
const OUT_MAX: usize = 4 * 1024 * 1024;
const ERR_MAX: usize = 4 * 1024;

/// Where the two programs are, where the daemon's cgroup is read, and how long a program has to answer. A test
/// points them at stand-ins; a daemon uses the system's.
#[derive(Debug, Clone)]
pub struct System {
    pub systemctl: PathBuf,
    pub journalctl: PathBuf,
    /// The file that says which unit this process runs in.
    pub cgroup: PathBuf,
    pub wait: Duration,
}

impl Default for System {
    fn default() -> Self {
        Self {
            systemctl: first_of(&["/usr/bin/systemctl", "/bin/systemctl"]),
            journalctl: first_of(&["/usr/bin/journalctl", "/bin/journalctl"]),
            cgroup: PathBuf::from("/proc/self/cgroup"),
            wait: WAIT,
        }
    }
}

/// The first of `paths` that exists, else the first (so a missing program says so by its own path).
fn first_of(paths: &[&str]) -> PathBuf {
    let found = paths.iter().find(|p| Path::new(p).exists());
    PathBuf::from(found.unwrap_or(&paths[0]))
}

/// Why a program gave no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Failed {
    /// It is not on this machine.
    Missing,
    /// It did not answer in the time it was given.
    Slow(Duration),
    /// It stopped with a status, and its first line of complaint.
    Stopped(String),
    /// Its answer passed the cap.
    TooLong,
    /// It could not be started.
    Unstartable(String),
}

impl Failed {
    /// One short line, which names the program.
    pub(crate) fn words(&self, program: &str) -> String {
        match self {
            Failed::Missing => format!("{program} is not on this machine"),
            Failed::Slow(wait) => format!(
                "{program} did not answer in {} s",
                wait.as_secs_f64().ceil() as u64
            ),
            Failed::Stopped(why) if why.is_empty() => format!("{program} stopped with an error"),
            Failed::Stopped(why) => format!("{program} stopped: {why}"),
            Failed::TooLong => format!(
                "{program}'s answer was longer than it is read ({} MiB)",
                OUT_MAX >> 20
            ),
            Failed::Unstartable(why) => format!("{program} could not be started: {why}"),
        }
    }
}

/// What of the daemon's own environment a child is given: where the user bus is, and the home a user's tools look
/// in. Nothing else, and no value of it is ever read back or shown.
const KEEP: [&str; 3] = ["XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS", "HOME"];

/// Run `program` with `args` and give its standard output, within `wait` and the cap.
pub(crate) async fn run(program: &Path, args: &[String], wait: Duration) -> Result<String, Failed> {
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(args)
        .env_clear()
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for key in KEEP {
        if let Some(v) = std::env::var_os(key) {
            cmd.env(key, v);
        }
    }
    // Registered as every child the daemon starts is (`Owned`: this call waits for it), so that the daemon's
    // SIGCHLD sweep does not reap it as an orphan first (`tests_children_complete`).
    let mut child = theseus_kernel::children::spawn(
        theseus_kernel::children::Kind::Owned,
        || cmd.spawn(),
        tokio::process::Child::id,
    )
    .map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => Failed::Missing,
        _ => Failed::Unstartable(theseus_tools::sys::clean(&e.to_string())),
    })?;
    let (out, err) = (child.stdout.take(), child.stderr.take());
    let read = async {
        let over_cap = async {
            let o = read_capped(out, OUT_MAX + 1).await;
            if o.len() > OUT_MAX {
                // Its pipe is closed, so it would stop on its next write; it is not waited for to do so.
                let _ = child.start_kill();
            }
            o
        };
        let (o, e) = tokio::join!(over_cap, read_capped(err, ERR_MAX));
        let status = child.wait().await;
        (o, e, status)
    };
    let Ok((o, e, status)) = tokio::time::timeout(wait, read).await else {
        return Err(Failed::Slow(wait));
    };
    if o.len() > OUT_MAX {
        return Err(Failed::TooLong);
    }
    match status {
        Ok(s) if s.success() => Ok(String::from_utf8_lossy(&o).into_owned()),
        _ => {
            let first = String::from_utf8_lossy(&e)
                .lines()
                .find(|l| !l.trim().is_empty())
                .map(|l| theseus_tools::sys::clean(l.trim()))
                .unwrap_or_default();
            Err(Failed::Stopped(crate::scrub::safe::head_marked(
                &first, 160,
            )))
        }
    }
}

/// At most `max` bytes of a pipe, which is closed when this returns.
async fn read_capped<R: AsyncRead + Unpin>(pipe: Option<R>, max: usize) -> Vec<u8> {
    let mut buf = Vec::new();
    if let Some(p) = pipe {
        let _ = p.take(max as u64).read_to_end(&mut buf).await;
    }
    buf
}
