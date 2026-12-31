//! `proc.sudo` (lane D) with the real `theseusd`, its real job wrapper, and a
//! stand-in for sudo, driven by a stand-in for the Messages API. A debug build
//! runs as sudo only the program `THESEUS_TEST_SUDO` names, here the
//! stand-in, never a real one. The sudo password comes from a fake `op` as
//! `tv-sudo_password-7f3a9c`, so a scan for the marker finds any copy of it.
//! The stand-in models what sudo does here and never prints or keeps what it
//! reads (`stand_in`): each run is a line of `sudo.calls`.
//! - with no line of its own, a call runs with no card, and the owner's note and the ledger say what
//!   ran; every other test here has `[policy.tools] "proc.sudo" = "approve"`:
//! - the owner's press, from his own terminal, runs the call: one shell runs
//!   `sudo -S -p '' -v` with the password alone on its input, then `sudo -n
//!   -- <command>` with none, then `sudo -k`, which leaves nothing remembered;
//!   no card, file of the store or the spool, log line or record of the
//!   stand-in's holds the password; the ledger says who pressed, what ran,
//!   and how it ended;
//! - with a password configured and a command sudoers runs without one (a
//!   NOPASSWD rule, where `-v` reads nothing), a command that echoes its
//!   input prints none of it: while it runs, no file of the store or the
//!   spool, peek, row, log line or model request holds the password, nor
//!   once it ends or is stopped (review r1's first finding, ruled (a));
//! - a decline from his terminal runs no sudo, and the result says so;
//! - with no password configured, sudo runs with `-n` and nothing on its
//!   input: a NOPASSWD command runs, and a refusal says how to name one;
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

/// A stand-in for sudo, as `proc.sudo` calls it, keeping its state in the
/// rig's directory. It never prints or keeps the password: each run is a line
/// of `sudo.calls`, its arguments joined by spaces (the empty prompt after
/// `-p` makes two), and each records the user namespace it ran in.
/// - `-S -p '' -v` reads the line on its input and the rest, prints and
///   records their lengths, and when the line is the password has sudo
///   remember it for its parent (`ts.<ppid>`, as sudo's default timestamp does
///   with no terminal); with `nopasswd` in the directory (every rule
///   NOPASSWD) it reads nothing at all, as sudo's `-v` then does.
/// - `-n [-k] -- <argv>` runs the command, with `nopasswd`, or when its
///   parent's `ts` is there and no `-k` says to ignore it; else it refuses as
///   sudo does when it needs a password.
/// - `-k` forgets its parent's `ts`.
fn stand_in(dir: &Path) -> String {
    format!(
        r#"#!/bin/sh
d='{d}'
line="$*"
readlink /proc/self/ns/user > "$d/sudo.userns"
case "$1" in
-S)
  if [ -e "$d/nopasswd" ]; then
    printf '%s\n' "$line | read nothing" >> "$d/sudo.calls"
    exit 0
  fi
  IFS= read -r got
  rest=$(cat)
  lens="stdin_len=${{#got}} rest_len=${{#rest}}"
  ok=
  [ "$got" = '{password}' ] && ok=1
  unset got rest
  printf '%s\n' "$line | $lens" >> "$d/sudo.calls"
  printf '%s\n' "$lens"
  [ -n "$ok" ] || {{ echo 'sudo: 1 incorrect password attempt' >&2; exit 1; }}
  : > "$d/ts.$PPID"
  exit 0 ;;
-n)
  printf '%s\n' "$line" >> "$d/sudo.calls"
  shift
  fresh=
  [ "$1" = -k ] && {{ fresh=1; shift; }}
  [ "$1" = -- ] && shift
  if [ ! -e "$d/nopasswd" ] && {{ [ -n "$fresh" ] || [ ! -e "$d/ts.$PPID" ]; }}; then
    echo 'sudo: a password is required' >&2
    exit 1
  fi
  exec "$@" ;;
-k)
  printf '%s\n' "$line" >> "$d/sudo.calls"
  rm -f "$d/ts.$PPID"
  exit 0 ;;
esac
echo "a call proc.sudo never makes: $line" >&2
exit 64
"#,
        d = dir.display(),
        password = password(),
    )
}

/// The sudo password, as the fake `op` resolves `[secrets] sudo_password`.
fn password() -> String {
    format!("tv-sudo_password{MARK}")
}

/// Whether sudo remembers a password for any process: a `ts.<ppid>` the
/// stand-in's `-v` left and no `-k` removed.
fn remembered(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .any(|e| e.file_name().to_string_lossy().starts_with("ts."))
}

/// A line that echoes everything on its input, says so, and then waits for
/// the file `go` in `dir` before it ends: a job that is still running while
/// a test reads what it printed. Its markers, `echo-begins` and `echo-ends`,
/// are printed by `printf`, so the call's own text, which the store keeps,
/// holds neither.
fn echoing(dir: &Path) -> Value {
    json!({
        "command": format!(
            "printf 'echo-%s\\n' begins; cat; printf 'echo-%s\\n' ends; while [ ! -e '{}' ]; do sleep 0.05; done; echo finished",
            dir.join("go").display()
        ),
        "background": true,
        "timeout_secs": 90,
    })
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
    model: FakeModel,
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
    /// `[secrets]` entry `sudo_password`, which the fake `op` resolves. The
    /// model answers the owner's message with a `proc.sudo` call of `ARGV`.
    fn start(password: bool) -> Self {
        Self::start_with(password, |_| json!({"argv": ARGV, "timeout_secs": 30}))
    }

    /// [`Rig::start_as`], the owner's settings having the tool wait for his press.
    fn start_with(password: bool, call: impl FnOnce(&Path) -> Value) -> Self {
        Self::start_as(password, true, call)
    }

    /// [`Rig::start`], the model's `proc.sudo` call the one `call` makes
    /// for the rig's directory, and `[policy.tools]` saying `approve` for the tool, or nothing.
    fn start_as(password: bool, approve: bool, call: impl FnOnce(&Path) -> Value) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let input = call(dir.path());
        let model = FakeModel::start(move |prompt| match prompt.starts_with(PROMPT) {
            true => vec![("proc_sudo", input.clone())],
            false => vec![],
        });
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
        table(&mut t, "policy").insert("enforcement".into(), "notify".into());
        if approve {
            table(table(&mut t, "policy"), "tools").insert("proc.sudo".into(), "approve".into());
        }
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
            model,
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

/// The owner's press, from his own terminal, runs the one call: one shell
/// runs `sudo -S -p '' -v` with the password alone on its input, then its
/// end, then `sudo -n -- <command>` with no input, then `sudo -k`, which
/// leaves nothing remembered. The card shows the command; no card, file of
/// the store or the spool, log line or record of the stand-in's holds the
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
    // The line on `-v`'s input was the password, and nothing came after it.
    let fed = format!("stdin_len={} rest_len=0", password().len());
    let out = r.result_with(&waiting["session_id"], "ran-as-root");
    assert!(out.contains(&format!("{fed}\nran-as-root")), "{out}");
    assert!(!out.contains(MARK), "{out}");
    // Three runs under one shell: the check, the command after `--` with
    // the check remembered, and the forgetting.
    let ended = r.wait("the call's completion row", || r.ended(&corr));
    assert_eq!(
        r.calls(),
        format!("-S -p  -v | {fed}\n-n -- echo ran-as-root\n-k\n")
    );
    assert!(!remembered(r.dir()), "sudo -k forgot the password");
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
    assert_eq!(
        job["argv"],
        json!([
            theseus_core::sudo::SH,
            "-c",
            theseus_core::sudo::CHECK_THEN_RUN,
            "proc.sudo",
            sudo,
            "echo",
            "ran-as-root"
        ]),
        "{job}"
    );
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

/// Every copy of the password, and of `MARK` (every secret's), outside the
/// stand-in's own directory: in the store and the spool, the daemon's log,
/// the stand-in's record, the ledger's rows, the job's peek, the session's
/// results and every request the model was sent. Empty when none holds it.
fn copies(r: &Rig, corr: &str, session: &Value) -> Vec<String> {
    let mut found: Vec<String> = [
        r.path("state"),
        r.path("theseusd.log"),
        r.path("sudo.calls"),
    ]
    .iter()
    .flat_map(|p| holding(p, MARK.as_bytes()))
    .map(|p| p.display().to_string())
    .collect();
    let rows = r.call("ledger.tail", json!({"n": 2000})).unwrap();
    if rows.to_string().contains(MARK) {
        found.push("the ledger".into());
    }
    let peek = r.call("work.peek", json!({"id": corr})).unwrap();
    if peek.to_string().contains(MARK) {
        found.push(format!("the job's peek: {peek}"));
    }
    if r.results(session).contains(MARK) {
        found.push("the session's results".into());
    }
    let pw = password();
    if r.model
        .requests()
        .iter()
        .any(|q| q.to_string().contains(&pw))
    {
        found.push("a request to the model".into());
    }
    found
}

/// Review r1's first finding, ruled (a), with the real wrapper: a password
/// configured, and a command sudoers runs without one (a NOPASSWD rule, where
/// `sudo -v` reads nothing and leaves the line on the shell's input). The
/// command echoes its whole input and waits. While it runs, it has printed
/// none of the password, and nothing holds it: not the spool, the store, a
/// row, its peek, the log or the model's requests; nor once it ends, by
/// itself (`stop` false) or by a stop from the owner's terminal (`stop`
/// true). The scan's positive control: the spool and the peek hold what the
/// command printed while it ran.
fn a_nopasswd_command_echoing_its_input_prints_none_of_the_password(stop: bool) {
    let r = Rig::start_with(true, echoing);
    std::fs::write(r.path("nopasswd"), "").unwrap();
    let waiting = r.owners_turn();
    let session = waiting["session_id"].clone();
    let (corr, card) = r.card(&waiting);
    assert!(
        card["preview"]["body"]
            .as_str()
            .unwrap_or("")
            .contains("begins; cat; printf"),
        "{card}"
    );
    r.press(&corr, true);
    // The command has read all of its input, and runs on.
    r.wait("the job's echo of its whole input, in the spool", || {
        (!holding(&r.path("state"), b"echo-ends").is_empty()).then_some(())
    });
    let peek = r.call("work.peek", json!({"id": corr})).unwrap();
    let lines = peek["lines"].to_string();
    assert!(
        lines.contains("echo-begins") && lines.contains("echo-ends"),
        "the peek reads the running job's output: {peek}"
    );
    assert_eq!(peek["complete"], json!(false), "{peek}");
    assert!(r.ended(&corr).is_none(), "the job still runs");
    // `-v` read nothing; the command ran under `-n`, its input /dev/null:
    // between its two lines it echoed nothing at all.
    let calls = r.calls();
    assert!(
        calls.starts_with(
            "-S -p  -v | read nothing\n-n -- /bin/bash -c printf 'echo-%s\\n' begins; cat;"
        ),
        "{calls}"
    );
    assert!(
        !holding(&r.path("state"), b"echo-begins\necho-ends\n").is_empty(),
        "the spool holds the command's two lines, and nothing it echoed between them"
    );
    assert_eq!(
        copies(&r, &corr, &session),
        Vec::<String>::new(),
        "while it runs"
    );
    if stop {
        // The owner's own stop, from his terminal: the call is cancelled
        // (`action.cancel`), and the job ends.
        common::rpc::call_at_a_terminal(&r.sock(), "job.stop", json!({"id": corr}))
            .unwrap_or_else(|e| panic!("the owner's stop: {e}\n{}", r.log_tail()));
        r.wait("the stopped job's end", || {
            r.call("work.peek", json!({"id": corr}))
                .ok()
                .filter(|p| p["complete"] == json!(true))
        });
        let cancel = r.ledger("action.cancel");
        assert!(
            cancel.iter().any(|c| c["correlation_id"] == corr.as_str()),
            "{cancel:?}"
        );
    } else {
        std::fs::write(r.path("go"), "").unwrap();
        let ended = r.wait("the job's completion row", || r.ended(&corr));
        assert_eq!(ended["exit_code"], 0, "{ended}");
        r.wait("the shell's `sudo -k`", || {
            r.calls().ends_with("\n-k\n").then_some(())
        });
    }
    assert_eq!(
        copies(&r, &corr, &session),
        Vec::<String>::new(),
        "once it ended"
    );
    assert!(!remembered(r.dir()));
}

#[test]
fn a_nopasswd_command_echoing_its_input_prints_none_of_the_password_and_ends() {
    a_nopasswd_command_echoing_its_input_prints_none_of_the_password(false);
}

#[test]
fn a_nopasswd_command_echoing_its_input_prints_none_of_the_password_and_is_stopped() {
    a_nopasswd_command_echoing_its_input_prints_none_of_the_password(true);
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
/// input. When it needs a password (here sudoers has no NOPASSWD rule for the
/// command), its own refusal is the result, which then says how to name one.
#[test]
fn with_no_password_sudo_runs_n_and_its_refusal_says_how_to_name_one() {
    let r = Rig::start(false);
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
    std::fs::write(r.path("nopasswd"), "").unwrap();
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

/// With no line for the tool, the owner's message runs the call with no card: the stand-in sudo runs
/// it, the ledger says he was told, with what, and how it ended, and nothing holds the password.
#[test]
fn with_no_line_a_call_runs_unasked_and_is_told() {
    let r = Rig::start_as(true, false, |_| json!({"argv": ARGV, "timeout_secs": 30}));
    let res = r.owners_turn();
    assert_ne!(res["stop_reason"], "awaiting_confirm", "{res}");
    let out = r.result_with(&res["session_id"], "ran-as-root");
    assert!(!out.contains(MARK), "{out}");
    let told = r.ledger("tool.notified");
    assert_eq!(told.len(), 1, "{told:?}");
    let summary = told[0]["summary"].as_str().unwrap_or("");
    assert!(
        summary.contains("`echo ran-as-root` as root") && summary.contains("limit of 30 s"),
        "{summary}"
    );
    let corr = told[0]["correlation_id"].as_str().unwrap().to_string();
    let ended = r.wait("the call's completion row", || r.ended(&corr));
    assert_eq!(ended["exit_code"], 0, "{ended}");
    assert!(
        !holding(
            &r.path("state"),
            b"running a command as root, without asking"
        )
        .is_empty(),
        "the owner's note is in the store"
    );
    assert_eq!(copies(&r, &corr, &res["session_id"]), Vec::<String>::new());
    assert!(!remembered(r.dir()));
}
