//! The config copy with the real `theseusd` (theseus-2fo, theseus-zmgb). A
//! first start reads the vault's note and keeps the copy, its digest in the
//! store; a later start serves from the copy, and acts on it, while the vault
//! is read; an edited copy is not used, and that start reads the vault first;
//! a changed note restarts the daemon onto the vault's version through
//! `exec`, in the same process; a comment-only change confirms; a vault that
//! does not answer is said in health while the copy serves. The vault is a fake `op`,
//! first on the daemon's PATH, that answers after `OP_MS`, and not while
//! the test holds it (`hold`). Each daemon is
//! held by a guard that kills and reaps it, so an assertion that fails
//! before its stop leaves none running.

mod common;

use common::Fixture;

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixDatagram, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use common::stdio::StdioClient;
use common::Daemon;
use serde_json::{json, Value};
use theseus_core::config_copy;

const NOTE_REF: &str = "op://Test/theseus-config/notesPlain";
/// How long the fake vault takes to answer. A start from the copy is proved
/// to serve first by order, not by this: the vault is held until health has
/// answered (theseus-a2ec).
const OP_MS: u64 = 500;

struct Rig {
    theseusd: PathBuf,
    dir: tempfile::TempDir,
}

impl Fixture for Rig {
    fn dir(&self) -> &std::path::Path {
        self.dir.path()
    }
}

impl Rig {
    fn new() -> Self {
        let r = Self {
            theseusd: PathBuf::from(env!("CARGO_BIN_EXE_theseusd")),
            dir: tempfile::tempdir().unwrap(),
        };
        let op = r.path("bin").join("op");
        std::fs::create_dir_all(op.parent().unwrap()).unwrap();
        std::fs::write(
            &op,
            fake_op(
                &r.path("note.toml"),
                &r.path("down"),
                &r.path("hold"),
                &r.path("hold-read"),
            ),
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&op, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::create_dir_all(r.path("projects")).unwrap();
        r
    }

    fn command(&self) -> Command {
        let mut c = Command::new(&self.theseusd);
        c.arg("--config")
            .arg(NOTE_REF)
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
            .env_remove("THESEUS_RESTARTED_ONTO_VAULT")
            .env_remove("THESEUS_CONFIG_VAULT_FIRST")
            .stdin(Stdio::null());
        c
    }

    fn spawn(&self) -> (Daemon, Instant) {
        let log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.path("theseusd.log"))
            .unwrap();
        let t0 = Instant::now();
        let daemon = Daemon::spawn(self.command().stdout(Stdio::null()).stderr(log));
        (daemon, t0)
    }

    /// Spawn to the first `health` answer.
    fn start(&self) -> (Daemon, Value, Duration) {
        let (mut daemon, t0) = self.spawn();
        let h = self.until(&mut daemon, "a first answer", |_| true);
        (daemon, h, t0.elapsed())
    }

    /// Ask `health` until `ok` says so, at most 15 s; a restart in between
    /// closes the socket, and the next ask finds the new one.
    fn until(&self, daemon: &mut Daemon, what: &str, ok: impl Fn(&Value) -> bool) -> Value {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            if let Ok(h) = self.call("health", Value::Null) {
                if ok(&h) {
                    return h;
                }
            }
            if let Some(status) = daemon.try_wait() {
                panic!("theseusd exited ({status}) before {what}:\n{}", self.log());
            }
            assert!(
                Instant::now() < deadline,
                "no {what} in 15 s:\n{}",
                self.log()
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        let s = UnixStream::connect(self.path("sock")).map_err(|e| e.to_string())?;
        s.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
        let req = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        (&s).write_all(format!("{req}\n").as_bytes())
            .map_err(|e| e.to_string())?;
        let mut lines = BufReader::new(&s).lines();
        loop {
            let line = lines
                .next()
                .ok_or("the connection closed")?
                .map_err(|e| e.to_string())?;
            let v: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
            if v["id"] == 1 {
                return match v.get("error") {
                    Some(e) if !e.is_null() => Err(e.to_string()),
                    _ => Ok(v["result"].clone()),
                };
            }
        }
    }

    /// The protocol's `shutdown`, to the process's exit: a clean stop. The
    /// guard kills one that does not stop.
    fn stop(&self, mut daemon: Daemon) {
        let _ = self.call("shutdown", Value::Null);
        let deadline = Instant::now() + Duration::from_secs(10);
        while daemon.try_wait().is_none() {
            assert!(
                Instant::now() < deadline,
                "theseusd did not stop:\n{}",
                self.log()
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn log(&self) -> String {
        self.log_tail()
    }

    /// The copy as the daemon keeps one, its digest in the store
    /// (theseus-zmgb), so the next start serves from it.
    fn keep_copy(&self, text: &str) {
        self.keep_copy_in(false, text);
    }

    /// `keep_copy`, its digest in the store the given mode serves — resolved
    /// through `rpc::store_dir`, the one list the daemon and the tool floor
    /// both read, so this rig does not become a third place mapping a mode to
    /// a directory name (theseus-rq78r, the floor review's F4).
    fn keep_copy_in(&self, stdio: bool, text: &str) {
        let dir = theseus_core::rpc::store_dir(&self.path("state"), stdio);
        let store = theseus_core::store::Store::open(&dir).unwrap();
        config_copy::keep(
            &store,
            &config_copy::path(Some(&self.path("state"))),
            NOTE_REF,
            text,
        )
        .unwrap();
    }

    fn ledger(&self, kind: &str) -> Vec<Value> {
        let t = self.call("ledger.tail", json!({"n": 1000})).unwrap();
        t["rows"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["kind"] == kind)
            .map(|r| r["data"].clone())
            .collect()
    }
}

/// The fake vault: `read` answers the note from its file, and `inject`
/// gives every secret one value, each after `OP_MS`, and not while `hold`
/// exists; `read` not while `hold_read` exists either, so the secrets
/// resolve and the daemon settles while the note waits. While `down`
/// exists it answers nothing.
fn fake_op(note: &Path, down: &Path, hold: &Path, hold_read: &Path) -> String {
    format!(
        "#!/bin/sh\n\
         sleep {}\n\
         while [ -e '{}' ]; do sleep 0.01; done\n\
         if [ \"$1\" = read ]; then while [ -e '{}' ]; do sleep 0.01; done; fi\n\
         if [ -e '{}' ]; then echo '[ERROR] 2026/09/29 12:00:00 network down' >&2; exit 1; fi\n\
         case \"$1\" in\n\
         \x20 read) cat '{}' ;;\n\
         \x20 inject) sed -e 's/{{{{ [^}}]* }}}}/test-secret-value-0000/g' ;;\n\
         \x20 *) exit 1 ;;\n\
         esac\n",
        OP_MS as f64 / 1000.0,
        hold.display(),
        hold_read.display(),
        down.display(),
        note.display()
    )
}

/// Whether a daemon, asked through `ask`, has settled after serving: since
/// its start the driver has started, the start's last writer, and the
/// secrets have settled. The history check is left out: it writes no frame,
/// and it waits out a busy machine (`pressure::quiet_blocking`), so a loaded
/// one holds it back for many seconds.
fn settled(ask: &mut dyn FnMut(&str, Value) -> Option<Value>) -> bool {
    let Some(t) = ask("ledger.tail", json!({"n": 200})) else {
        return false;
    };
    let rows = t["rows"].as_array().cloned().unwrap_or_default();
    let started = rows
        .iter()
        .rposition(|r| r["kind"] == "server.started")
        .unwrap_or(0);
    let has = |k: &str| rows[started..].iter().any(|r| r["kind"] == k);
    has("driver.started") && (has("secrets.resolved") || has("secrets.failed"))
}

/// The longest a test holds the fake vault's read: the daemon gives up on an
/// `op` that has not answered within `OP_TIMEOUT`, and then no restart comes.
const HOLD_READ: Duration = Duration::from_secs(theseus_core::secrets::OP_TIMEOUT.as_secs() / 2);

/// The template, made safe to serve here, with every secret on the fake vault.
fn test_note(r: &Rig, spend_limit_usd: f64) -> String {
    common::safe_note(&r.theseusd, &r.path("projects"), spend_limit_usd)
}

#[test]
#[expect(clippy::cognitive_complexity, reason = "shape budget: split it")]
#[expect(clippy::too_many_lines, reason = "shape budget: split it")]
fn the_copy_serves_the_next_start_and_a_changed_note_restarts_the_daemon_in_place() {
    let r = Rig::new();
    let note = test_note(&r, 100.0);
    std::fs::write(r.path("note.toml"), &note).unwrap();
    let copy = config_copy::path(Some(&r.path("state")));

    // A first start: no copy, so it reads the vault before serving, and it
    // keeps the copy once serving.
    let (mut daemon, h, took) = r.start();
    assert_eq!(h["config"]["started_from"], "vault", "{}", h["config"]);
    assert_eq!(h["config"]["state"], "confirmed");
    assert!(
        took >= Duration::from_millis(OP_MS),
        "it read the vault first: {took:?}"
    );
    r.until(&mut daemon, "the copy kept", |h| {
        h["config"]["detail"]
            .as_str()
            .is_some_and(|d| d.contains("the copy is kept"))
    });
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(&copy).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    assert_eq!(
        config_copy::read(&copy, NOTE_REF).unwrap().unwrap().text,
        note
    );
    r.stop(daemon);

    // From the copy: health answers while the vault is held, so before it
    // could answer, by order and not by a stopwatch (theseus-a2ec); it says
    // confirming, and once the vault answers, confirmed. A start that waited
    // for the vault would not answer at all until the hold is lifted.
    std::fs::write(r.path("hold"), "").unwrap();
    let (mut daemon, h, _) = r.start();
    std::fs::remove_file(r.path("hold")).unwrap();
    assert_eq!(h["config"]["state"], "confirming", "{}", h["config"]);
    assert_eq!(h["config"]["started_from"], "copy");
    let h = r.until(&mut daemon, "confirmed", |h| {
        h["config"]["state"] == "confirmed"
    });
    assert_eq!(h["config"]["detail"], "the same text as the copy");
    let phases = h["startup"].as_array().unwrap();
    assert!(phases
        .iter()
        .any(|p| p["name"] == "config.vault" && p["background"] == true));
    r.stop(daemon);
    let shown = r.command().arg("config").output().unwrap();
    let shown = String::from_utf8(shown.stdout).unwrap();
    assert!(
        shown.contains(&format!(
            "# copy: {} matches the vault's note",
            copy.display()
        )),
        "{shown}"
    );

    // A copy edited by hand (or by a job running as the operator's user) is
    // not the one the daemon wrote, whatever the edit: the start execs
    // itself, in place, to read the vault first, and keeps the copy again.
    {
        let raw = std::fs::read_to_string(&copy).unwrap();
        std::fs::write(&copy, format!("{raw}# edited\n")).unwrap();
    }
    let (mut daemon, h, _) = r.start();
    let pid = daemon.id();
    assert_eq!(h["config"]["started_from"], "vault", "{}", h["config"]);
    assert!(
        h["config"]["detail"]
            .as_str()
            .is_some_and(|d| d.starts_with("the copy was not used: its sha256 is not the one")),
        "{}",
        h["config"]
    );
    r.until(&mut daemon, "the copy kept", |h| {
        h["config"]["detail"]
            .as_str()
            .is_some_and(|d| d.contains("the copy is kept"))
    });
    assert!(daemon.try_wait().is_none(), "the same process: pid {pid}");
    assert_eq!(
        config_copy::read(&copy, NOTE_REF).unwrap().unwrap().text,
        note
    );
    r.stop(daemon);

    // The next start serves from the copy, which acts at once.
    let (mut daemon, h, _) = r.start();
    assert_eq!(h["config"]["started_from"], "copy", "{}", h["config"]);
    r.until(&mut daemon, "confirmed", |h| {
        h["config"]["state"] == "confirmed"
    });
    r.stop(daemon);

    // The note changes: the daemon serves from the old copy, finds the
    // change, and restarts itself onto the vault's version, in place.
    // The first answer comes while the vault is held, so before it could
    // say the note changed, whatever the load (theseus-a2ec).
    let changed = test_note(&r, 42.5);
    std::fs::write(r.path("note.toml"), &changed).unwrap();
    std::fs::write(r.path("hold"), "").unwrap();
    let (mut daemon, h, _) = r.start();
    std::fs::remove_file(r.path("hold")).unwrap();
    assert_eq!(h["config"]["state"], "confirming");
    let pid = daemon.id();
    let h = r.until(&mut daemon, "the restart confirmed", |h| {
        h["config"]["state"] == "confirmed" && !h["config"]["restarted"].is_null()
    });
    assert!(daemon.try_wait().is_none(), "the same process: pid {pid}");
    assert_eq!(h["config"]["restarted"]["tables"], json!(["kernel"]));
    assert_eq!(
        h["kernel"]["spend_limit_usd"], 42.5,
        "the vault's version governs"
    );
    let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap();
    assert!(
        String::from_utf8_lossy(&cmdline).contains(NOTE_REF),
        "the same arguments"
    );
    // Exec'd as /proc/self/exe, it keeps its own name for ps and pgrep.
    let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).unwrap();
    assert_eq!(comm.trim_end(), "theseusd");
    let c = r.ledger("config.changed");
    assert_eq!(c.len(), 1);
    assert_eq!(c[0]["tables"], json!(["kernel"]));
    assert_eq!(c[0]["vault_sha256"], config_copy::sha256(&changed));
    assert_eq!(c[0]["copy_sha256"], config_copy::sha256(&note));
    assert_eq!(
        config_copy::read(&copy, NOTE_REF).unwrap().unwrap().text,
        changed
    );
    r.stop(daemon);

    // A comment-only change confirms, with no restart.
    let commented = format!("# pasted again\n{changed}");
    std::fs::write(r.path("note.toml"), &commented).unwrap();
    let (mut daemon, _, _) = r.start();
    let h = r.until(&mut daemon, "confirmed", |h| {
        h["config"]["state"] == "confirmed"
    });
    assert!(h["config"]["restarted"].is_null());
    assert_eq!(
        h["config"]["detail"],
        "only comments or formatting differed, and the copy was rewritten"
    );
    assert_eq!(
        config_copy::read(&copy, NOTE_REF).unwrap().unwrap().text,
        commented
    );
    r.stop(daemon);

    // A vault that does not answer: held, saying why, and serving the copy,
    // which acts; and shutdown works.
    std::fs::write(r.path("down"), "").unwrap();
    let (mut daemon, _, _) = r.start();
    let h = r.until(&mut daemon, "held", |h| h["config"]["state"] == "held");
    let why = h["config"]["detail"].as_str().unwrap();
    assert!(why.starts_with("the vault did not answer: "), "{why}");
    assert!(why.contains("network down"), "{why}");
    let opened = r.call("session.open", json!({})).unwrap();
    assert!(opened["session_id"].is_string(), "{opened}");
    r.stop(daemon);
}

/// A restart onto a changed note is an exec in the same process, which keeps
/// every child (theseus-z4b). The daemon is a child subreaper again after it,
/// and it reaps what the old image left. Here the vault answers the note at
/// once, and takes 2 s over the secrets, so an `op inject` is still running
/// when the daemon restarts: the old image's runtime kills that `op` as it
/// stops, and the `sleep` the fake `op` was running comes to the daemon. The
/// new image learns it as an orphan and reaps it, while its own `op` runs.
#[test]
fn after_a_restart_in_place_the_daemon_adopts_and_reaps_what_the_old_image_left() {
    let r = Rig::new();
    let op = r.path("bin").join("op");
    std::fs::write(
        &op,
        format!(
            "#!/bin/sh\n\
             case \"$1\" in\n\
             \x20 read) cat '{}' ;;\n\
             \x20 inject) sleep 2; sed -e 's/{{{{ [^}}]* }}}}/test-secret-value-0000/g' ;;\n\
             \x20 *) exit 1 ;;\n\
             esac\n",
            r.path("note.toml").display()
        ),
    )
    .unwrap();
    let changed = test_note(&r, 42.5);
    std::fs::write(r.path("note.toml"), &changed).unwrap();
    r.keep_copy(&test_note(&r, 100.0));
    let (mut daemon, _, _) = r.start();
    let pid = daemon.id();
    let h = r.until(&mut daemon, "the restart", |h| {
        !h["config"]["restarted"].is_null()
    });
    assert!(daemon.try_wait().is_none(), "the same process: pid {pid}");
    assert_eq!(h["children"]["subreaper"], true, "{}", h["children"]);
    let h = r.until(&mut daemon, "what the old image left, reaped", |h| {
        let c = &h["children"];
        c["reaped_orphans"].as_u64() >= Some(1) && c["orphans"] == 0 && c["zombies"] == 0
    });
    assert_eq!(h["children"]["subreaper"], true);
    let log = std::fs::read_to_string(r.path("theseusd.log")).unwrap();
    assert!(
        log.contains("children kept across the restart"),
        "the new image learned its children:\n{}",
        r.log()
    );
    // The new image's own `op` got its status: the secrets resolved by it.
    let h = r.until(&mut daemon, "the secrets", |h| {
        h["secrets"]["state"] == "ready"
    });
    assert_eq!(h["secrets"]["method"], "inject", "{}", h["secrets"]);
    // None stays: a child of the daemon's own is one from its exit until its
    // waiter runs, and a look can fall between the two.
    let h = r.until(&mut daemon, "every child reaped", |h| {
        h["children"]["zombies"] == 0
    });
    assert_eq!(h["children"]["zombies"], 0);
    r.stop(daemon);
}

impl Rig {
    /// A daemon on a copy of the note at a $100 limit, the vault's note at
    /// $42.5: once the vault answers, it restarts in place. `stdio` keeps
    /// the copy's digest in the `--stdio` daemon's store.
    fn restart_ahead(&self, stdio: bool) {
        std::fs::write(self.path("note.toml"), test_note(self, 42.5)).unwrap();
        self.keep_copy_in(stdio, &test_note(self, 100.0));
    }

    /// A `--stdio` daemon, `env` set, and its client; not yet asked
    /// anything.
    fn spawn_stdio(&self, env: &[(&str, &str)]) -> (Daemon, StdioClient) {
        let log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.path("theseusd.log"))
            .unwrap();
        let mut d = Daemon::spawn(
            self.command()
                .arg("--stdio")
                .envs(env.iter().copied())
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(log),
        );
        let c = StdioClient::new(&mut d);
        (d, c)
    }

    /// Until `settled` says so of `daemon`, asked through `ask`, or until
    /// `HOLD_READ` after its spawn at `t0`; then its vault's read goes.
    fn release_once_settled(
        &self,
        daemon: &mut Daemon,
        t0: Instant,
        ask: &mut dyn FnMut(&str, Value) -> Option<Value>,
    ) {
        while !settled(ask) && t0.elapsed() < HOLD_READ {
            if let Some(status) = daemon.try_wait() {
                panic!(
                    "theseusd exited ({status}) before it settled:\n{}",
                    self.log()
                );
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        if t0.elapsed() >= HOLD_READ {
            eprintln!("not settled in {HOLD_READ:?}: the vault's read goes now");
        }
        std::fs::remove_file(self.path("hold-read")).unwrap();
    }

    /// Until the daemon's whole log holds `what` `n` times, at most 40 s.
    fn logged(&self, what: &str, n: usize) {
        let t0 = Instant::now();
        loop {
            let s = std::fs::read_to_string(self.path("theseusd.log")).unwrap_or_default();
            if s.matches(what).count() >= n {
                return;
            }
            assert!(
                t0.elapsed() < Duration::from_secs(40),
                "no {what:?} ×{n} in 40 s:\n{}",
                self.log()
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// A start's `store` phase: what its open replayed and repaired.
fn store_phase(h: &Value) -> Value {
    h["startup"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "store")
        .map(|p| p["detail"].clone())
        .unwrap()
}

/// Whether the daemon's stdout relay (its thread `stdio-out`) is blocked in a
/// write to stdout, holding what it has not written: its syscall, as
/// `/proc` says, and asleep in it. A write to a pipe sleeps only for room, so
/// a relay seen in its write while running is only mid-line, as it often is on
/// a host fast enough that no pipe fills.
fn relay_blocked_on_stdout(pid: u32) -> bool {
    let Ok(tasks) = std::fs::read_dir(format!("/proc/{pid}/task")) else {
        return false;
    };
    tasks.flatten().any(|t| {
        let read = |f: &str| std::fs::read_to_string(t.path().join(f)).unwrap_or_default();
        let call = read("syscall");
        let mut words = call.split_whitespace();
        read("comm").trim_end() == "stdio-out"
            && read("status").lines().any(|l| l.starts_with("State:\tS"))
            && words.next() == Some(&libc::SYS_write.to_string())
            && words.next() == Some("0x1")
    })
}

/// A restart in place ends as a stop does (theseus-jo7f): the old image's
/// runtime is dropped, which waits for its tasks, so the store closes before
/// the exec. A task on the blocking pool that holds the core 1.5 s past the
/// stop's start (the debug build's plant, as a slow warm build can on a
/// loaded machine) kept the store open into the exec under the runtime's
/// 500 ms shutdown bound: redb never closed, the stop's last checkpoint was
/// lost, and the next image replayed the run. A record written after the
/// stop's last checkpoint (the second plant, as a writer the stop never
/// waited for writes one) was replayed by the next image too; the store's
/// close now checkpoints it (theseus-fts6). Now the next image's open
/// replays nothing and repairs nothing, on the socket and on `--stdio`. The
/// vault's note is held until the daemon has settled (at most `HOLD_READ`),
/// so the restart does not meet the start's own work, as it did on a loaded
/// machine, 48 ms after serving.
#[test]
fn a_restart_in_place_closes_the_store_before_the_exec() {
    const HOLD: (&str, &str) = ("THESEUS_TEST_HOLD_CORE_MS", "1500");
    const LATE: (&str, &str) = ("THESEUS_TEST_LATE_WRITE", "1");
    let r = Rig::new();
    r.restart_ahead(false);
    std::fs::write(r.path("hold-read"), "").unwrap();
    let t0 = Instant::now();
    let mut d = Daemon::spawn(
        r.command().envs([HOLD, LATE]).stdout(Stdio::null()).stderr(
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(r.path("theseusd.log"))
                .unwrap(),
        ),
    );
    r.release_once_settled(&mut d, t0, &mut |m, p| r.call(m, p).ok());
    let h = r.until(&mut d, "the restart", |h| {
        !h["config"]["restarted"].is_null()
    });
    let s = store_phase(&h);
    assert_eq!(
        (&s["replayed_into_index"], &s["index_repaired"]),
        (&json!(0), &json!(false)),
        "the socket daemon's exec left its store open: {s}\n{}",
        r.log()
    );
    r.stop(d);

    let r = Rig::new();
    r.restart_ahead(true);
    std::fs::write(r.path("hold-read"), "").unwrap();
    let t0 = Instant::now();
    let (mut d, mut c) = r.spawn_stdio(&[HOLD, LATE]);
    r.release_once_settled(&mut d, t0, &mut |m, p| c.call(m, p).ok());
    r.logged("serving protocol on stdio", 2);
    let h = c.call("health", Value::Null).unwrap();
    assert!(!h["config"]["restarted"].is_null(), "{}", h["config"]);
    let s = store_phase(&h);
    assert_eq!(
        (&s["replayed_into_index"], &s["index_repaired"]),
        (&json!(0), &json!(false)),
        "the stdio daemon's exec left its store open: {s}\n{}",
        r.log()
    );
    assert_eq!(c.call("shutdown", Value::Null), Ok(json!({"ok": true})));
    let t0 = Instant::now();
    while d.try_wait().is_none() {
        assert!(t0.elapsed() < Duration::from_secs(20), "{}", r.log());
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A `--stdio` daemon's restart in place leaves every line whole
/// (theseus-jo7f): what the core wrote before the exec reaches stdout
/// before it, as at a stop (`stdio::flush`). The client holds its reads, so
/// more answers than the pipe holds (set to 64 KB) back up in it and the
/// relay is blocked mid-copy as the old image ends; it reads again 100 ms after the old
/// image's runtime is dropped, well inside the flush's 500 ms, and long
/// after an exec with no flush would have come. An exec with no
/// flush ended the relay mid-copy: the pipe's last line was cut, and glued
/// to the new image's first. A request sent once the new image serves is
/// answered; one sent during the restart may be read by the old image's
/// stdin thread, and dies with it, unanswered, as a socket client's
/// request in flight at a restart does.
#[test]
fn a_stdio_restart_in_place_keeps_every_line_whole() {
    let r = Rig::new();
    r.restart_ahead(true);
    // The vault is held until the backlog is in place.
    std::fs::write(r.path("hold"), "").unwrap();
    let (mut d, mut c) = r.spawn_stdio(&[("THESEUS_LOG", "info,theseus_core::startup=debug")]);
    let one = c.call("health", Value::Null).unwrap().to_string().len();
    c.hold();
    // The pipe is 64 KB, whatever the host's page size (the default is 16
    // pages: 256 KB on a 16 KB-page host, which 150 KB never fills).
    let pipe = c.set_pipe_capacity(65_536);
    // The pipe's capacity and 86 KB more in answers: past the pipe, so the
    // relay blocks holding the rest, and short of what the pipe, the relay's
    // buffer and the socket pair hold together, so the core never blocks
    // mid-line.
    let n = (pipe + 86_000) / (one + 64);
    let ids: Vec<u64> = (0..n).map(|_| c.send("health", Value::Null)).collect();
    let t0 = Instant::now();
    while !relay_blocked_on_stdout(d.id()) {
        assert!(
            t0.elapsed() < Duration::from_secs(40),
            "the relay never blocked: {} bytes in the {pipe}-byte pipe\n{}",
            c.pending(),
            r.log()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    std::fs::remove_file(r.path("hold")).unwrap();
    r.logged("runtime dropped", 1);
    // Long after an exec with no flush would have come, and well inside the
    // flush's bound.
    std::thread::sleep(Duration::from_millis(100));
    c.release();
    r.logged("serving protocol on stdio", 2);
    let after = c.send("health", Value::Null);
    let mut answered = Vec::new();
    let h = loop {
        let l = match c.line(Duration::from_secs(60)) {
            Some(Ok(l)) => l,
            other => panic!("no answer to {after}: {other:?}\n{}", r.log()),
        };
        let v: Value = serde_json::from_str(&l)
            .unwrap_or_else(|e| panic!("a line cut at the restart ({e}): {l:?}\n{}", r.log()));
        assert!(l.ends_with('\n'), "{l:?}");
        let id = v["id"].as_u64().unwrap_or(0);
        if id == after {
            break v["result"].clone();
        }
        if id != 0 {
            answered.push(id);
        }
    };
    assert!(!h["config"]["restarted"].is_null(), "{}", h["config"]);
    assert!(
        answered.len() * (one + 64) > pipe,
        "the backlog came through: {} of {n} answers",
        answered.len()
    );
    let mut sorted = answered.clone();
    sorted.dedup();
    assert_eq!(sorted.len(), answered.len(), "each once: {answered:?}");
    assert!(answered.iter().all(|i| ids.contains(i)), "{answered:?}");
    assert_eq!(c.call("shutdown", Value::Null), Ok(json!({"ok": true})));
    let t0 = Instant::now();
    while d.try_wait().is_none() {
        assert!(t0.elapsed() < Duration::from_secs(20), "{}", r.log());
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A restart in place ends a self build that would not end by itself (issue 63), as a stop does: a self build's
/// command started through the gate's own launcher (the debug build's plant, `THESEUS_TEST_SELF_JOB`) runs for an
/// hour, and the restart onto the vault's changed note comes within seconds of the vault's answer, not an hour.
/// After it, the same process holds nothing of the cut build: its job's processes are gone and its log is closed.
/// The next image starts the plant again, a run of its own (another init), and its stop ends that one too.
/// `stop_job.rs` holds the stop.
#[test]
fn a_restart_in_place_ends_a_self_build_that_would_not_end_by_itself() {
    if unsafe { libc::geteuid() } == 0 {
        eprintln!(
            "skipped: L1 refuses a root daemon's jobs (theseus-pv6i); run as an ordinary user"
        );
        return;
    }
    let r = Rig::new();
    let (mut d, job) = r.planted_restart_ahead(&[]);
    let pid = d.id();
    let dir = r.path("state").join("planted-self-job");
    let logs = gate_logs(&dir);
    assert_eq!(logs.len(), 1, "one gate log: {logs:?}");
    let h = r.restart_now(&mut d);
    assert!(!h["config"]["restarted"].is_null());
    assert_eq!(d.id(), pid, "the restart is in place");
    for p in &job {
        assert!(
            !common::alive(*p),
            "the cut build's sleep {p} outlived the restart"
        );
    }
    assert!(
        !common::holds_open(pid, &logs[0]),
        "the restarted daemon still holds the cut build's log open"
    );
    let second = sleeps_below(&mut d, &r, &job);
    r.stop(d);
    for p in &second {
        assert!(
            !common::alive(*p),
            "the second image's sleep {p} outlived its stop"
        );
    }
}

/// A join cut by a restart in place does not keep its lock (issue 63): the plant takes a real join lock, as the
/// join holds it across its merge gate, and its gate never ends by itself. The runtime's end drops the join with the
/// lock unreleased; the stop releases it by the lock's own release, so the next image's join takes it again.
#[test]
fn a_restart_in_place_releases_the_join_lock_a_stop_cut() {
    if unsafe { libc::geteuid() } == 0 {
        eprintln!(
            "skipped: L1 refuses a root daemon's jobs (theseus-pv6i); run as an ordinary user"
        );
        return;
    }
    let r = Rig::new();
    let lock = r.path("locks").join("join.lock");
    let lock_s = lock.display().to_string();
    let (mut d, _) = r.planted_restart_ahead(&[("THESEUS_TEST_SELF_JOB_LOCK", lock_s.as_str())]);
    r.logged("planted self job: took the join lock", 1);
    let owner = std::fs::read_to_string(lock.join("owner")).unwrap();
    assert!(owner.starts_with("theseus self-join planted\n"), "{owner}");
    r.restart_now(&mut d);
    let t0 = Instant::now();
    loop {
        let log = std::fs::read_to_string(r.path("theseusd.log")).unwrap_or_default();
        if log.matches("planted self job: took the join lock").count() >= 2 {
            break;
        }
        assert!(
            !log.contains("planted self job: the join lock is held"),
            "the restarted daemon's join found the lock still held:\n{}",
            r.log()
        );
        assert!(
            t0.elapsed() < Duration::from_secs(30),
            "no second take:\n{}",
            r.log()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    r.stop(d);
}

/// systemd's end of `NOTIFY_SOCKET`, for a daemon of `r`: what it is told, message by message.
struct Notified(UnixDatagram);

impl Notified {
    fn at(r: &Rig) -> (Self, String) {
        let path = r.path("n");
        let s = UnixDatagram::bind(&path).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(40))).unwrap();
        (Self(s), path.display().to_string())
    }

    /// The next message's state, its status left out.
    fn next(&self, r: &Rig) -> String {
        let mut buf = [0u8; 1024];
        let n = self
            .0
            .recv(&mut buf)
            .unwrap_or_else(|e| panic!("systemd was told nothing more ({e}):\n{}", r.log()));
        let said = String::from_utf8_lossy(&buf[..n]).into_owned();
        said.lines().next().unwrap_or_default().to_string()
    }

    /// Nothing more was said.
    fn silent(&self) -> bool {
        self.0.set_nonblocking(true).unwrap();
        self.0.recv(&mut [0u8; 1024]).is_err()
    }
}

/// A restart in place is not a stop, and systemd never hears that it is (build 313). `STOPPING=1` cannot be taken
/// back: the unit kept its 90 s for a stop, and the daemon was killed at their end, serving, its jobs and turns with
/// it. A restart wakes the loop's arm for a restart and its arm for a `shutdown` at once, and `select!` takes either;
/// the plant leaves only the second, so the order is no luck. On the socket and on `--stdio`, both ways: `READY=1`
/// from each image and nothing between them, and `STOPPING=1` at the stop that is one.
#[test]
fn a_restart_in_place_is_never_told_to_systemd_as_a_stop() {
    const LAST: (&str, &str) = ("THESEUS_TEST_RESTART_ARM_LAST", "1");
    for (stdio, planted) in [(false, true), (false, false), (true, true), (true, false)] {
        let what = format!("stdio: {stdio}, planted: {planted}");
        let r = Rig::new();
        r.restart_ahead(stdio);
        std::fs::write(r.path("hold-read"), "").unwrap();
        let (notified, address) = Notified::at(&r);
        let mut env = vec![("NOTIFY_SOCKET", address.as_str())];
        env.extend(planted.then_some(LAST));
        let t0 = Instant::now();
        let (mut d, mut client) = if stdio {
            let (d, c) = r.spawn_stdio(&env);
            (d, Some(c))
        } else {
            (r.spawn_with(&env), None)
        };
        let pid = d.id();
        let mut ask = |m: &str, p: Value| match &mut client {
            Some(c) => c.call(m, p).map_err(|e| e.to_string()),
            None => r.call(m, p),
        };
        assert_eq!(notified.next(&r), "READY=1", "{what}");
        r.release_once_settled(&mut d, t0, &mut |m, p| ask(m, p).ok());
        assert_eq!(
            notified.next(&r),
            "READY=1",
            "{what}: the next image's, and nothing before it\n{}",
            r.log()
        );
        let h = ask("health", Value::Null).unwrap();
        assert!(!h["config"]["restarted"].is_null(), "{what}: {h}");
        assert_eq!((d.id(), d.try_wait()), (pid, None), "{what}");

        assert_eq!(ask("shutdown", Value::Null), Ok(json!({"ok": true})));
        assert_eq!(notified.next(&r), "STOPPING=1", "{what}\n{}", r.log());
        r.ends_well(d);
    }
}

/// SIGTERM, or the unit's `KillSignal=SIGINT`, during a restart in place is a stop (build 313): systemd waits for
/// the process to end, and kills it at its timeout if it has only become the next image. The old image is held at a
/// FIFO right before its exec, the serving loop and the runtime long over, until the signal has been sent. The start
/// after it is onto the note the restart was for.
#[test]
fn a_signal_during_a_restart_in_place_stops_the_daemon() {
    for signal in [libc::SIGTERM, libc::SIGINT] {
        let r = Rig::new();
        r.restart_ahead(false);
        std::fs::write(r.path("hold-read"), "").unwrap();
        let t0 = Instant::now();
        let (notified, address) = Notified::at(&r);
        let hold = r.path("exec-hold");
        let c = std::ffi::CString::new(hold.to_str().unwrap()).unwrap();
        // SAFETY: a valid path, a mode.
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0, "mkfifo");
        let mut d = r.spawn_with(&[
            ("NOTIFY_SOCKET", &address),
            ("THESEUS_TEST_EXEC_HOLD", hold.to_str().unwrap()),
        ]);
        assert_eq!(notified.next(&r), "READY=1");
        r.release_once_settled(&mut d, t0, &mut |m, p| r.call(m, p).ok());
        r.held_before_the_exec(&mut d);
        let pid = i32::try_from(d.id()).unwrap();
        // SAFETY: a signal to the daemon this test started and has not reaped.
        assert_eq!(unsafe { libc::kill(pid, signal) }, 0);
        // Its end of the FIFO opens, and the old image goes on.
        drop(std::fs::OpenOptions::new().write(true).open(&hold).unwrap());
        r.ends_well(d);
        assert!(notified.silent(), "a second image served:\n{}", r.log());

        let (d, h, _) = r.start();
        assert_eq!(h["kernel"]["spend_limit_usd"], 42.5, "{}", h["config"]);
        r.stop(d);
    }
}

impl Rig {
    /// A daemon ahead of a restart onto the vault's note, with the plant's hour-long self build running (`env`
    /// beside it), the vault's read held: the daemon, and the build's `sleep` pids.
    fn planted_restart_ahead(&self, env: &[(&str, &str)]) -> (Daemon, Vec<u32>) {
        self.restart_ahead(false);
        std::fs::write(self.path("hold-read"), "").unwrap();
        let mut d = Daemon::spawn(
            self.command()
                .env("THESEUS_TEST_SELF_JOB", "exec sleep 3600")
                .envs(env.iter().copied())
                .stdout(Stdio::null())
                .stderr(
                    std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(self.path("theseusd.log"))
                        .unwrap(),
                ),
        );
        let job = sleeps_below(&mut d, self, &[]);
        (d, job)
    }

    /// A socket daemon with `env`, not yet asked anything.
    fn spawn_with(&self, env: &[(&str, &str)]) -> Daemon {
        let log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.path("theseusd.log"))
            .unwrap();
        Daemon::spawn(
            self.command()
                .envs(env.iter().copied())
                .stdout(Stdio::null())
                .stderr(log),
        )
    }

    /// Until the old image stands at the FIFO before its exec, at most 40 s.
    fn held_before_the_exec(&self, d: &mut Daemon) {
        let t0 = Instant::now();
        while !self.path("exec-hold.in").exists() {
            if let Some(status) = d.try_wait() {
                panic!("theseusd exited ({status}):\n{}", self.log());
            }
            assert!(
                t0.elapsed() < Duration::from_secs(40),
                "it never came to the exec:\n{}",
                self.log()
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The daemon ends by itself within 20 s, and well.
    fn ends_well(&self, mut d: Daemon) {
        let t0 = Instant::now();
        let status = loop {
            if let Some(status) = d.try_wait() {
                break status;
            }
            assert!(
                t0.elapsed() < Duration::from_secs(20),
                "theseusd is still there:\n{}",
                self.log()
            );
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(status.success(), "{status}\n{}", self.log());
    }

    /// The vault answers: the daemon restarts onto its note. Its health once restarted.
    fn restart_now(&self, d: &mut Daemon) -> Value {
        std::fs::remove_file(self.path("hold-read")).unwrap();
        self.until(d, "the restart", |h| !h["config"]["restarted"].is_null())
    }
}

/// The plant's `sleep 3600` processes below `d` that are not in `old`, once there is one, at most 30 s. The fake
/// vault's own short `sleep`s are not among them.
fn sleeps_below(d: &mut Daemon, r: &Rig, old: &[u32]) -> Vec<u32> {
    let t0 = Instant::now();
    loop {
        let sleeps: Vec<u32> = common::descendants(d.id())
            .into_iter()
            .filter(|(p, c)| {
                c == "sleep"
                    && !old.contains(p)
                    && std::fs::read(format!("/proc/{p}/cmdline"))
                        .is_ok_and(|l| l == b"sleep\x003600\0")
            })
            .map(|(p, _)| p)
            .collect();
        if !sleeps.is_empty() {
            return sleeps;
        }
        if let Some(status) = d.try_wait() {
            panic!(
                "theseusd exited ({status}) before the job ran:\n{}",
                r.log()
            );
        }
        assert!(
            t0.elapsed() < Duration::from_secs(30),
            "the planted self job never ran:\n{}",
            r.log()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The gate logs the plant wrote under `dir`.
fn gate_logs(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "log"))
        .collect()
}
