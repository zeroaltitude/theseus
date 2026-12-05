//! `proc.sudo` (lane D) with the real `theseusd`, its real job wrapper, and a
//! stand-in for sudo, driven by a stand-in for the Messages API. A debug build
//! runs as sudo only the program `THESEUS_TEST_SUDO` names, here the
//! stand-in, never a real one. The sudo password comes from a fake `op` as
//! `tv-sudo_password-7f3a9c`, so a scan for the marker finds any copy of it.
//! The stand-in never prints or keeps what it reads: each run is a line of
//! `sudo.calls`, its arguments and, with `-S`, the length of the line on its
//! input and of whatever followed it.
//! - the owner's press, from his own terminal, runs the call: sudo gets
//!   `-S -k -p ''` and the command after `--`, and the password alone on its
//!   input, then its end; no card, file of the store or the spool, log line
//!   or record of the stand-in's holds it; the ledger says who pressed, what
//!   ran (sudo's flags included), and how it ended;
//! - a decline from his terminal runs no sudo, and the result says so;
//! - with no password configured, sudo runs with `-n` and nothing on its
//!   input, and its refusal says how to name one;
//! - a turn an agent's process submitted (a socket call from no terminal) is
//!   refused before any card, and no sudo runs.
//!
//! A debug build only: the daemon takes `THESEUS_TEST_SUDO`'s stand-in in a debug build alone, and a
//! release build runs the first sudo on its PATH that root owns, which on a machine with sudo is the
//! real one. So in a release build this file holds no test at all, and no run of it reaches a real
//! sudo.
#![cfg(debug_assertions)]

mod common;

use common::{table, Fixture};

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use common::model::FakeModel;
use common::Daemon;
use serde_json::{json, Value};

/// What marks every secret's value, the sudo password's among them.
const MARK: &str = "-7f3a9c";

/// What the owner asks for; the model answers it with a `proc.sudo` call of
/// `ARGV`, whose output is the same every run.
const PROMPT: &str = "refresh the package lists";
const ARGV: [&str; 2] = ["echo", "ran-as-root"];

/// A fake `op`: each reference's value is `tv-<its item>-7f3a9c`, and
/// `broken_token` never resolves. Each run is a line of `op.calls`, naming
/// the references it was asked for.
fn fake_op(dir: &Path) -> String {
    format!(
        "#!/bin/sh\n\
         calls='{calls}'\n\
         case \"$1\" in\n\
         \x20 inject)\n\
         \x20   t=$(mktemp); cat > \"$t\"\n\
         \x20   echo \"inject $(grep -o 'op://Test/[^/]*' \"$t\" | tr '\\n' ' ')\" >> \"$calls\"\n\
         \x20   if grep -q broken_token \"$t\"; then rm -f \"$t\"; echo broken >&2; exit 1; fi\n\
         \x20   sed -E 's#\\{{\\{{ op://Test/([^/]+)/[^}}]* \\}}\\}}#tv-\\1{MARK}#g' \"$t\"; rm -f \"$t\" ;;\n\
         \x20 read)\n\
         \x20   for a; do ref=\"$a\"; done\n\
         \x20   echo \"read $ref\" >> \"$calls\"\n\
         \x20   name=$(echo \"$ref\" | cut -d/ -f4)\n\
         \x20   [ \"$name\" = broken_token ] && {{ echo '[ERROR] no such item' >&2; exit 1; }}\n\
         \x20   printf 'tv-%s{MARK}' \"$name\" ;;\n\
         \x20 *) exit 1 ;;\n\
         esac\n",
        calls = dir.join("op.calls").display()
    )
}

/// A stand-in for sudo. It never prints or keeps what it reads: each run is
/// a line of `sudo.calls`, its arguments joined by spaces (the empty prompt
/// after `-p` makes two) and, with `-S`, the length of the line on its input
/// and of everything after it, which it prints too. With `-n` and a file
/// `needpw` in the rig's directory, it refuses as sudo does when it needs a
/// password; else it runs what follows `--`.
fn stand_in(dir: &Path) -> String {
    format!(
        "#!/bin/sh\n\
         line=\"$*\"\n\
         fed=\n\
         quiet=\n\
         for a; do\n\
         \x20 case \"$a\" in\n\
         \x20   --) break ;;\n\
         \x20   -S) fed=1 ;;\n\
         \x20   -n) quiet=1 ;;\n\
         \x20 esac\n\
         done\n\
         if [ -n \"$fed\" ]; then\n\
         \x20 IFS= read -r got\n\
         \x20 rest=$(cat)\n\
         \x20 lens=\"stdin_len=${{#got}} rest_len=${{#rest}}\"\n\
         \x20 unset got rest\n\
         \x20 line=\"$line | $lens\"\n\
         \x20 printf '%s\\n' \"$lens\"\n\
         fi\n\
         printf '%s\\n' \"$line\" >> '{calls}'\n\
         readlink /proc/self/ns/user > '{userns}'\n\
         if [ -n \"$quiet\" ] && [ -e '{needpw}' ]; then\n\
         \x20 echo 'sudo: a password is required' >&2\n\
         \x20 exit 1\n\
         fi\n\
         while [ \"$#\" -gt 0 ]; do\n\
         \x20 case \"$1\" in --) shift; break ;; esac\n\
         \x20 shift\n\
         done\n\
         exec \"$@\"\n",
        calls = dir.join("sudo.calls").display(),
        needpw = dir.join("needpw").display(),
        userns = dir.join("sudo.userns").display(),
    )
}

/// One request on the socket from a process with no terminal, as an agent's
/// exec has: it leaves its session first (`setsid`), so the daemon reads it
/// as an agent's wherever this test runs (theseus-5rvss). Its answer, on one
/// line.
const NO_TERMINAL: &str = "import json, os, socket, sys\n\
    os.setsid()\n\
    s = socket.socket(socket.AF_UNIX)\n\
    s.settimeout(90)\n\
    s.connect(sys.argv[1])\n\
    req = {'jsonrpc': '2.0', 'id': 1, 'method': sys.argv[2], 'params': json.loads(sys.argv[3])}\n\
    s.sendall((json.dumps(req) + '\\n').encode())\n\
    for line in s.makefile('rb'):\n\
    \x20   v = json.loads(line)\n\
    \x20   if v.get('id') == 1:\n\
    \x20       print(json.dumps(v))\n\
    \x20       break\n";

struct Rig {
    /// Killed and reaped when the rig goes, before its directory is removed.
    _daemon: Daemon,
    _model: FakeModel,
    dir: tempfile::TempDir,
}

impl Fixture for Rig {
    fn dir(&self) -> &Path {
        self.dir.path()
    }
}

impl Rig {
    /// The daemon on the template, its model the stand-in and its sudo the
    /// stand-in above. With `password`, `[sudo] password` names the
    /// `[secrets]` entry `sudo_password`, which the fake `op` resolves.
    fn start(password: bool) -> Self {
        let model = FakeModel::start(|prompt| match prompt.starts_with(PROMPT) {
            true => vec![("proc_sudo", json!({"argv": ARGV, "timeout_secs": 30}))],
            false => vec![],
        });
        let dir = tempfile::tempdir().unwrap();
        let path = |p: &str| dir.path().join(p);
        let theseusd = PathBuf::from(env!("CARGO_BIN_EXE_theseusd"));
        for d in ["bin", "projects"] {
            std::fs::create_dir_all(path(d)).unwrap();
        }
        use std::os::unix::fs::PermissionsExt;
        let exe = |p: PathBuf, body: &str| {
            std::fs::write(&p, body).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        exe(path("bin/op"), &fake_op(dir.path()));
        exe(path("bin/sudo"), &stand_in(dir.path()));
        let mut t: toml::Table = common::safe_note(&theseusd, &path("projects"), 100.0)
            .parse()
            .unwrap();
        table(&mut t, "model").insert("api_base".into(), model.base.clone().into());
        for (_, p) in table(&mut t, "providers").iter_mut() {
            p.as_table_mut()
                .unwrap()
                .insert("api_base".into(), model.base.clone().into());
        }
        // A loose enforcement: a sudo call asks all the same.
        table(&mut t, "policy").insert("enforcement".into(), "notify".into());
        table(&mut t, "tools").insert("proc_sync_secs".into(), 10.into());
        if password {
            table(&mut t, "secrets").insert(
                "sudo_password".into(),
                "op://Test/sudo_password/credential".into(),
            );
            table(&mut t, "sudo").insert("password".into(), "sudo_password".into());
        }
        std::fs::write(path("config.toml"), toml::to_string(&t).unwrap()).unwrap();
        let log = std::fs::File::create(path("theseusd.log")).unwrap();
        let daemon = Daemon::spawn(
            Command::new(&theseusd)
                .arg("--config")
                .arg(path("config.toml"))
                .arg("--state-dir")
                .arg(path("state"))
                .arg("--socket")
                .arg(path("sock"))
                .env(
                    "PATH",
                    format!(
                        "{}:{}",
                        path("bin").display(),
                        std::env::var("PATH").unwrap_or_default()
                    ),
                )
                .env("OP_SERVICE_ACCOUNT_TOKEN", "test-not-a-token")
                // The sudo a debug build runs, and the only one.
                .env("THESEUS_TEST_SUDO", path("bin/sudo"))
                .env_remove("THESEUS_OP_TOKEN_FILE")
                .env_remove("THESEUS_CONFIG")
                .env_remove("THESEUS_STATE_DIR")
                .env_remove("THESEUS_SOCKET")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(log),
        );
        let r = Self {
            _daemon: daemon,
            _model: model,
            dir,
        };
        r.wait("the first round of secrets", || {
            r.call("health", Value::Null)
                .ok()
                .filter(|h| h["secrets"]["state"] != "resolving")
        });
        r
    }

    /// The owner's message, typed at his own terminal: the turn's result once
    /// it parks or ends.
    fn owners_turn(&self) -> Value {
        common::rpc::call_at_a_terminal(
            &self.sock(),
            "turn.submit",
            json!({"input": PROMPT, "author": "test", "attachments": []}),
        )
        .unwrap_or_else(|e| panic!("the owner's turn: {e}\n{}", self.log_tail()))
    }

    /// The same message from an agent's process (`NO_TERMINAL`'s): the
    /// turn's result once it parks or ends.
    fn agents_turn(&self) -> Value {
        let params = json!({"input": PROMPT, "author": "test", "attachments": []});
        let out = Command::new("python3")
            .args(["-I", "-c", NO_TERMINAL])
            .arg(self.sock())
            .arg("turn.submit")
            .arg(params.to_string())
            .env_remove("THESEUS_SESSION")
            .stdin(Stdio::null())
            .output()
            .expect("python3 stands in for an agent's process");
        let said = String::from_utf8_lossy(&out.stdout);
        let answer: Value = serde_json::from_str(said.trim()).unwrap_or_else(|e| {
            panic!(
                "no answer ({e}): {said}{}",
                String::from_utf8_lossy(&out.stderr)
            )
        });
        assert!(answer["error"].is_null(), "{answer}");
        answer["result"].clone()
    }

    /// The card the turn waits on, as `confirm.list` shows it: the only one,
    /// `proc.sudo`'s, asking for the owner's press whatever the enforcement
    /// says, and holding no secret's value. Its correlation id, and the card.
    fn card(&self, waiting: &Value) -> (String, Value) {
        assert_eq!(
            waiting["stop_reason"],
            "awaiting_confirm",
            "every call waits: {waiting}\n{}",
            self.log_tail()
        );
        let corr = waiting["awaiting_confirm"].as_str().unwrap().to_string();
        let list = self.call("confirm.list", Value::Null).unwrap();
        assert!(
            !list.to_string().contains(MARK),
            "a card holds a secret's value: {list}"
        );
        let cards = list["confirms"].as_array().unwrap();
        assert_eq!(cards.len(), 1, "{list}");
        let card = cards[0].clone();
        assert_eq!(card["correlation_id"], corr.as_str(), "{list}");
        assert_eq!(card["tool"], "proc.sudo", "{list}");
        let reason = card["reason"].as_str().unwrap_or("");
        assert!(reason.contains(theseus_core::sudo::ASKS), "{reason}");
        (corr, card)
    }

    /// The owner's own press on the card `corr`, from his own terminal; a
    /// decline says why.
    fn press(&self, corr: &str, approve: bool) {
        let note = (!approve).then_some("not today");
        let answer = json!({"correlation_id": corr, "approve": approve, "note": note});
        let pressed = common::rpc::call_at_a_terminal(&self.sock(), "action.confirm", answer);
        if let Err(e) = pressed {
            panic!("the owner's press was refused: {e}\n{}", self.log_tail());
        }
    }

    /// The session's tool results, their text joined.
    fn results(&self, session: &Value) -> String {
        let h = self
            .call(
                "node.list",
                json!({"session_id": session, "kind": "tool_result"}),
            )
            .unwrap();
        h["nodes"]
            .as_array()
            .map(|n| {
                n.iter()
                    .map(|n| n["text"].as_str().unwrap_or("").to_string())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default()
    }

    /// The session's tool results once they hold `done`; what they held, in
    /// the failure, if they never do.
    fn result_with(&self, session: &Value, done: &str) -> String {
        let t0 = Instant::now();
        loop {
            let out = self.results(session);
            if out.contains(done) {
                return out;
            }
            assert!(
                t0.elapsed() < Duration::from_secs(60),
                "no result holding {done:?} in 60 s: {out:?}\nthe daemon's log ends:\n{}",
                self.log_tail()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn ledger(&self, kind: &str) -> Vec<Value> {
        let t = self.call("ledger.tail", json!({"n": 2000})).unwrap();
        t["rows"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["kind"] == kind)
            .map(|r| r["data"].clone())
            .collect()
    }

    /// The row that says how the call `corr` ended: `action.succeeded` or
    /// `action.failed`.
    fn ended(&self, corr: &str) -> Option<Value> {
        ["action.succeeded", "action.failed"]
            .into_iter()
            .flat_map(|kind| self.ledger(kind))
            .find(|row| row["correlation_id"] == corr)
    }

    /// What the stand-in sudo was run with, a line a run; empty when it never
    /// ran.
    fn calls(&self) -> String {
        std::fs::read_to_string(self.path("sudo.calls")).unwrap_or_default()
    }
}

/// Every file at or under `at` whose bytes hold `needle`.
fn holding(at: &Path, needle: &[u8]) -> Vec<PathBuf> {
    let mut found = vec![];
    let holds =
        |p: &Path| std::fs::read(p).is_ok_and(|b| b.windows(needle.len()).any(|w| w == needle));
    if at.is_file() {
        return if holds(at) {
            vec![at.to_path_buf()]
        } else {
            vec![]
        };
    }
    let mut stack = vec![at.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if holds(&p) {
                found.push(p);
            }
        }
    }
    found
}

/// The owner's press, from his own terminal, runs the one call: sudo gets
/// `-S -k -p ''` and the command after `--`, and the password alone on its
/// input, then its end. The card shows the command; no card, file of the
/// store or the spool, log line or record of the stand-in's holds the
/// password; the ledger says who pressed, what ran, and how it ended.
#[test]
fn the_owners_press_runs_sudo_with_the_password_on_its_input_alone() {
    let r = Rig::start(true);
    let waiting = r.owners_turn();
    let (corr, card) = r.card(&waiting);
    let shown = card["preview"]["body"].as_str().unwrap_or("");
    assert!(
        shown.starts_with("sudo echo ran-as-root\n") && shown.contains("time limit of 30 s"),
        "the card shows the command, its directory and its limit: {card}"
    );
    r.press(&corr, true);
    // The line on sudo's input was the password, and nothing came after it.
    let password = format!("tv-sudo_password{MARK}");
    let fed = format!("stdin_len={} rest_len=0", password.len());
    let out = r.result_with(&waiting["session_id"], "stdin_len=");
    assert!(out.contains(&format!("{fed}\nran-as-root")), "{out}");
    assert!(!out.contains(MARK), "{out}");
    // One run: sudo's flags, then the command after `--`.
    let calls = r.calls();
    assert_eq!(calls, format!("-S -k -p  -- echo ran-as-root | {fed}\n"));
    // Outside any mask a shell child gets (lane A's puts a shell child in a user namespace of its
    // own, where no setuid program becomes root): sudo runs in the daemon's own, which is this
    // test's.
    let ns = std::fs::read_to_string(r.path("sudo.userns")).unwrap();
    let ours = std::fs::read_link("/proc/self/ns/user").unwrap();
    assert_eq!(
        ns.trim(),
        ours.to_string_lossy(),
        "sudo ran in another user namespace"
    );
    // The record: who pressed, what ran, and how it ended.
    let ended = r.wait("the call's completion row", || r.ended(&corr));
    assert_eq!(ended["exit_code"], 0, "{ended}");
    assert!(ended["duration_ms"].is_u64(), "{ended}");
    let answered = r.ledger("action.confirm_answered");
    let pressed = answered
        .iter()
        .find(|a| a["correlation_id"] == corr.as_str())
        .unwrap_or_else(|| panic!("no row of the press: {answered:?}"));
    assert_eq!(pressed["approved"], json!(true), "{pressed}");
    let by = pressed["by"].as_str().unwrap_or("");
    assert!(
        !by.is_empty() && !by.starts_with("agent:"),
        "his own hand: {pressed}"
    );
    let started = r.ledger("tool.job_started");
    assert_eq!(started.len(), 1, "one press, one job: {started:?}");
    let job = &started[0];
    assert_eq!(job["correlation_id"], corr.as_str(), "{job}");
    let sudo = r.path("bin/sudo").display().to_string();
    assert_eq!(job["argv"][0], sudo, "{job}");
    assert_eq!(job["argv"][1], "-S", "{job}");
    // No copy of the password anywhere it could have been kept.
    let state = holding(&r.path("state"), MARK.as_bytes());
    assert!(
        state.is_empty(),
        "the password in the store or the spool: {state:?}"
    );
    let log = holding(&r.path("theseusd.log"), MARK.as_bytes());
    assert!(log.is_empty(), "the password in the log");
    assert!(holding(&r.path("sudo.calls"), MARK.as_bytes()).is_empty());
    // A positive control: the scan reads the store, which names the tool and
    // holds what the job printed.
    assert!(!holding(&r.path("state"), b"proc.sudo").is_empty());
    assert!(!holding(&r.path("state"), b"stdin_len=").is_empty());
}

/// A decline from his own terminal runs no sudo: nothing starts, and the
/// result says the call was not run, and why.
#[test]
fn a_decline_runs_no_sudo() {
    let r = Rig::start(true);
    let waiting = r.owners_turn();
    let (corr, _) = r.card(&waiting);
    r.press(&corr, false);
    let out = r.result_with(&waiting["session_id"], "Not run");
    assert!(out.contains("declined this call (not today)"), "{out}");
    let answered = r.ledger("action.confirm_answered");
    assert!(
        answered
            .iter()
            .any(|a| a["correlation_id"] == corr.as_str() && a["approved"] == json!(false)),
        "{answered:?}"
    );
    assert!(r.ledger("tool.job_started").is_empty());
    assert!(!r.path("sudo.calls").exists(), "sudo ran: {}", r.calls());
}

/// With no password configured, sudo runs with `-n` and nothing on its
/// input. When it needs a password, its own refusal is the result, which then
/// says how to name one.
#[test]
fn with_no_password_sudo_runs_n_and_its_refusal_says_how_to_name_one() {
    let r = Rig::start(false);
    // This sudo needs a password, as one does for a command sudoers does not
    // let run without one.
    std::fs::write(r.path("needpw"), "").unwrap();
    let waiting = r.owners_turn();
    let (corr, _) = r.card(&waiting);
    r.press(&corr, true);
    let out = r.result_with(&waiting["session_id"], "sudo: a password is required");
    assert!(
        out.contains("[secrets]") && out.contains("[sudo] password"),
        "how to name one: {out}"
    );
    // `-n`, and no input read: no `-S`, and no lengths.
    assert_eq!(r.calls(), "-n -k -- echo ran-as-root\n");
    let started = r.ledger("tool.job_started");
    assert_eq!(started.len(), 1, "{started:?}");
    assert_eq!(started[0]["argv"][1], "-n", "{started:?}");
    let ended = r.wait("the call's completion row", || r.ended(&corr));
    assert_eq!(ended["exit_code"], 1, "{ended}");
}

/// With no password configured, a command sudoers lets run without one (a
/// NOPASSWD rule) runs with `-n`, its input /dev/null, and its result is the
/// command's own, with no line about naming a password.
#[test]
fn with_no_password_a_command_sudoers_allows_runs_with_n() {
    let r = Rig::start(false);
    let waiting = r.owners_turn();
    let (corr, _) = r.card(&waiting);
    r.press(&corr, true);
    let out = r.result_with(&waiting["session_id"], "ran-as-root");
    assert!(!out.contains("[sudo] password"), "{out}");
    assert_eq!(r.calls(), "-n -k -- echo ran-as-root\n");
    let ended = r.wait("the call's completion row", || r.ended(&corr));
    assert_eq!(ended["exit_code"], 0, "{ended}");
}

/// A turn an agent's process submitted (a socket call from no terminal) is
/// refused at the gate, before any card: nothing waits, nothing starts, no
/// sudo runs, and the result says why.
#[test]
fn an_agents_turn_is_refused_before_any_card() {
    let r = Rig::start(true);
    let res = r.agents_turn();
    assert_ne!(
        res["stop_reason"],
        "awaiting_confirm",
        "{res}\n{}",
        r.log_tail()
    );
    assert!(res["awaiting_confirm"].is_null(), "{res}");
    let list = r.call("confirm.list", Value::Null).unwrap();
    assert!(
        list["confirms"].as_array().is_some_and(Vec::is_empty),
        "a card was raised: {list}"
    );
    let out = r.result_with(&res["session_id"], "not his own hand");
    assert!(out.contains("proc.sudo is the owner's own act"), "{out}");
    assert!(r.ledger("tool.job_started").is_empty());
    assert!(!r.path("sudo.calls").exists(), "sudo ran: {}", r.calls());
}
