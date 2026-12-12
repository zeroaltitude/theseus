//! What a test's `Rig` shares when it keeps its daemon's files in one temp
//! dir: paths in it, the daemon's log, a call on its socket, a wait with the
//! log in the failure, and the spawn that serves the rig's `config.toml`.
//! A `Rig` says where the dir is; a method it defines itself wins over these.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::{rpc, tail, Daemon};

/// How long one `health` try reads for its answer while a test waits for the socket.
pub const HEALTH_TRY_SECS: u64 = 5;

/// Each thread of process `pid`: its name, its state and the kernel function it waits in, one a line, so a
/// daemon that took a connection and answered nothing says where it is.
pub fn threads_of(pid: u32) -> String {
    let read = |p: std::path::PathBuf| std::fs::read_to_string(p).unwrap_or_default();
    let Ok(dir) = std::fs::read_dir(format!("/proc/{pid}/task")) else {
        return format!("(no /proc/{pid}/task)");
    };
    let mut out: Vec<String> = dir
        .flatten()
        .map(|t| {
            let p = t.path();
            let stat = read(p.join("stat"));
            let state = stat
                .rsplit_once(") ")
                .and_then(|(_, rest)| rest.split_whitespace().next())
                .unwrap_or("?")
                .to_string();
            format!(
                "{} {} {} {}",
                t.file_name().to_string_lossy(),
                read(p.join("comm")).trim(),
                state,
                read(p.join("wchan")).trim()
            )
        })
        .collect();
    out.sort();
    out.join("\n")
}

pub trait Fixture {
    /// The temp dir the daemon's files are in.
    fn dir(&self) -> &Path;

    /// Where the daemon's socket is.
    fn sock(&self) -> PathBuf {
        self.path("sock")
    }

    fn path(&self, p: &str) -> PathBuf {
        self.dir().join(p)
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.path("theseusd.log")).unwrap_or_default()
    }

    /// The log's last 30 lines.
    fn log_tail(&self) -> String {
        tail(&self.log(), 30)
    }

    fn call(&self, method: &str, params: Value) -> Result<Value, Value> {
        rpc::call(&self.sock(), method, params)
    }

    /// Wait for `f` to give something: 40 s on a quiet machine, and in proportion to what
    /// `busy_factor` measured on a busy one, up to 100 s (nextest ends a test at 120 s).
    /// The factor is measured once, at the first wait; a failure says it beside the one now.
    fn wait<T>(&self, what: &str, mut f: impl FnMut() -> Option<T>) -> T {
        static FACTOR: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
        static LIMIT: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
        let limit =
            *LIMIT.get_or_init(|| (40 * *FACTOR.get_or_init(theseus_sim::busy_factor)).min(100));
        let t0 = Instant::now();
        loop {
            if let Some(v) = f() {
                return v;
            }
            assert!(
                t0.elapsed() < Duration::from_secs(limit),
                "no {what} in {limit} s (busy factor {} at the first wait, {} now); the daemon's log ends:\n{}",
                FACTOR.get().copied().unwrap_or(0),
                theseus_sim::busy_factor(),
                tail(&self.log(), 30)
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// `health` on the socket once it answers; a daemon that has exited is said at once, with its
    /// status and log, and not waited for as a slow one.
    ///
    /// Each try reads its answer for at most [`HEALTH_TRY_SECS`] (issue 112): a try that read for
    /// `call`'s 60 s spent the whole of `wait`'s 40 s in one call, so a daemon that took a connection
    /// and did not answer it was reported as "no socket in 40 s" after 60. A try that times out is said
    /// in the daemon's log's place in the failure, with each of its threads and where it waits.
    fn socket_or_exit(&self, d: &mut Daemon) -> Option<Value> {
        if let Some(status) = d.try_wait() {
            panic!(
                "theseusd exited ({status}) before the socket; the daemon's log ends:\n{}",
                tail(&self.log(), 30)
            );
        }
        match super::rpc::call_within(&self.sock(), HEALTH_TRY_SECS, "health", Value::Null) {
            Ok(v) => Some(v),
            Err(e) => {
                // A read that timed out: `EAGAIN` ("temporarily unavailable") as Linux says it, or "timed out".
                let unanswered = e.as_str().is_some_and(|m| {
                    m.contains("temporarily unavailable") || m.contains("timed out")
                });
                if unanswered {
                    let threads = threads_of(d.id());
                    let _ = std::fs::write(
                        self.path("health-unanswered.txt"),
                        format!(
                            "health unanswered in {HEALTH_TRY_SECS} s; its threads:\n{threads}"
                        ),
                    );
                    eprintln!("health unanswered in {HEALTH_TRY_SECS} s; the daemon's threads:\n{threads}");
                }
                None
            }
        }
    }

    /// The daemon on the rig's `config.toml`, its `bin` first on `PATH`, once
    /// its socket answers.
    fn spawn(&self) -> Daemon {
        let log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.path("theseusd.log"))
            .unwrap();
        let mut d = Daemon::spawn(
            std::process::Command::new(env!("CARGO_BIN_EXE_theseusd"))
                .arg("--config")
                .arg(self.path("config.toml"))
                .arg("--state-dir")
                .arg(self.path("state"))
                .arg("--socket")
                .arg(self.path("sock"))
                .env(
                    "PATH",
                    format!(
                        "{}:{}",
                        self.path("bin").display(),
                        std::env::var("PATH").unwrap_or_default()
                    ),
                )
                .env("OP_SERVICE_ACCOUNT_TOKEN", "test-not-a-token")
                .env_remove("THESEUS_OP_TOKEN_FILE")
                .env_remove("THESEUS_CONFIG")
                .env_remove("THESEUS_STATE_DIR")
                .env_remove("THESEUS_SOCKET")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(log),
        );
        self.wait("the socket", || self.socket_or_exit(&mut d));
        d
    }

    /// `spawn`, with a debug build's plant that opens the DM place's session
    /// at the bind, as before theseus-emqx, for tests that submit to it by hand.
    fn spawn_open_at_bind(&self) -> Daemon {
        let log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.path("theseusd.log"))
            .unwrap();
        let mut d = Daemon::spawn(
            std::process::Command::new(env!("CARGO_BIN_EXE_theseusd"))
                .arg("--config")
                .arg(self.path("config.toml"))
                .arg("--state-dir")
                .arg(self.path("state"))
                .arg("--socket")
                .arg(self.path("sock"))
                .env(
                    "PATH",
                    format!(
                        "{}:{}",
                        self.path("bin").display(),
                        std::env::var("PATH").unwrap_or_default()
                    ),
                )
                .env("OP_SERVICE_ACCOUNT_TOKEN", "test-not-a-token")
                .env("THESEUS_TEST_OPEN_AT_BIND", "1")
                .env_remove("THESEUS_OP_TOKEN_FILE")
                .env_remove("THESEUS_CONFIG")
                .env_remove("THESEUS_STATE_DIR")
                .env_remove("THESEUS_SOCKET")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(log),
        );
        self.wait("the socket", || self.socket_or_exit(&mut d));
        d
    }
}
