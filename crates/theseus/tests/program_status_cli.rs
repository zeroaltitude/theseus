//! The CLI tells the terminal what its conversation is doing (issue 78): the real
//! binary against a scripted daemon, with stdout a pseudo-terminal or a pipe.
//! A terminal gets each report as the exact bytes, in order, between the reply's
//! own; a pipe, `NO_COLOR`, `TERM=dumb`, `--plain` and `--json` get none; inside
//! tmux each is wrapped in tmux's passthrough.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

const THESEUS: &str = env!("CARGO_BIN_EXE_theseus");
const S: &str = "ses_q7f3k2";
const T: &str = "turn_m4p8z1";
const REPLY: &str = "The tide table is ready.\n\nIt reads `HH:MM height` lines.\n";

/// The base64 of what the reports say, computed by `base64 -w0`.
const THINKING: &str = "dGhpbmtpbmc=";
const READ_README: &str = "UmVhZCBSRUFETUUubWQ=";
const FIRST_LINE: &str = "VGhlIHRpZGUgdGFibGUgaXMgcmVhZHku";
const OVERLOADED: &str = "cHJvdmlkZXIgb3ZlcmxvYWRlZCwgdHJ5IGFnYWlu";
const PAINT_LOG: &str = "UGFpbnQgbG9n";

struct Run<'a> {
    tty: bool,
    env: &'a [(&'a str, &'a str)],
    args: &'a [&'a str],
}

fn pty() -> (std::fs::File, OwnedFd) {
    let (mut m, mut s) = (0, 0);
    // SAFETY: openpty fills two fds we own from here on.
    let rc = unsafe {
        libc::openpty(
            &mut m,
            &mut s,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null(),
        )
    };
    assert_eq!(rc, 0);
    // SAFETY: both are fresh, valid fds.
    unsafe { (std::fs::File::from_raw_fd(m), OwnedFd::from_raw_fd(s)) }
}

/// What the daemon sends for one request: notifications first, then the
/// answer, a result or a JSON-RPC error.
type Step = (
    &'static str,
    Result<Value, (i64, &'static str, Value)>,
    Vec<Value>,
);

/// A daemon on `sock` that answers each request of `script` in order. An
/// `ask` is over in one answer, so the daemon leaves 400 ms after the last; a
/// watch stays until the client closes the connection (`patient`).
fn daemon(sock: &Path, script: Vec<Step>, patient: bool) -> std::thread::JoinHandle<()> {
    let listener = UnixListener::bind(sock).unwrap();
    std::thread::spawn(move || {
        let (s, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(&s);
        let mut script = script.into_iter();
        if !patient {
            s.set_read_timeout(Some(std::time::Duration::from_millis(400)))
                .unwrap();
        }
        let mut line = String::new();
        while reader.read_line(&mut line).unwrap_or(0) > 0 {
            let req: Value = serde_json::from_str(&line).unwrap();
            line.clear();
            let method = req["method"].as_str().unwrap_or("?").to_string();
            let mut out = String::new();
            let answer = if method == "session.wait" {
                json!({"result": {"reached": "timeout", "already": false, "confirms": []}})
            } else {
                let (want, result, before) = script.next().expect("a request past the script");
                assert_eq!(method, want);
                for n in before {
                    out.push_str(&format!("{n}\n"));
                }
                match result {
                    Ok(v) => json!({"result": v}),
                    Err((code, message, data)) => {
                        json!({"error": {"code": code, "message": message, "data": data}})
                    }
                }
            };
            let mut reply = json!({"jsonrpc": "2.0", "id": req["id"]});
            reply
                .as_object_mut()
                .unwrap()
                .extend(answer.as_object().unwrap().clone());
            out.push_str(&format!("{reply}\n"));
            (&s).write_all(out.as_bytes()).unwrap();
        }
    })
}

/// Runs the CLI against a daemon that answers each request of `script` in order.
/// Returns what the child wrote to its stdout.
fn run(r: &Run, script: Vec<Step>) -> String {
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("sock");
    let daemon = daemon(&sock, script, false);
    let mut cmd = Command::new(THESEUS);
    cmd.arg("--socket")
        .arg(&sock)
        .args(r.args)
        .env("XDG_STATE_HOME", dir.path().join("state"))
        .env_remove("THESEUS_SOCKET")
        .env_remove("THESEUS_SESSION")
        .env_remove("NO_COLOR")
        .env_remove("TMUX")
        .env("TERM", "xterm-256color")
        .env("TZ", "<-07>7")
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    for (k, v) in r.env {
        cmd.env(k, v);
    }
    let got = if r.tty {
        let (mut master, slave) = pty();
        let mut child = cmd.stdout(Stdio::from(slave)).spawn().unwrap();
        child.wait().unwrap();
        // The child and its copy of the slave are gone: the master reads to its end.
        drop(cmd);
        let mut buf = Vec::new();
        let _ = master.read_to_end(&mut buf);
        String::from_utf8_lossy(&buf).replace("\r\n", "\n")
    } else {
        let out = cmd.stdout(Stdio::piped()).output().unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    daemon.join().unwrap();
    got
}

fn result(output: &str) -> Value {
    json!({"session_id": S, "turn_id": T, "loops": 1, "output": output, "stop_reason": "end_turn",
           "provider_stop_reason": "end_turn", "model": "glm-x", "provider": "zed", "profile": "quick",
           "usage": {"input_tokens": 10, "output_tokens": 5}, "elapsed_ms": 900, "cost_usd": 0.001,
           "tool_calls": 1, "continuation": false, "cites": []})
}

fn note(method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "method": method, "params": params})
}

/// A turn that reads a file, answers, and ends: the daemon's notifications,
/// then `turn.submit`'s answer.
fn ask() -> Vec<Step> {
    let notes = vec![
        note(
            "turn.started",
            json!({"session_id": S, "turn_id": T, "execution_id": "exe_1"}),
        ),
        note(
            "tool.proposed",
            json!({"session_id": S, "turn_id": T, "tool_use_id": "tu_1", "tool": "fs.read",
                   "input": {"path": "README.md"}}),
        ),
        note(
            "tool.ended",
            json!({"session_id": S, "turn_id": T, "tool_use_id": "tu_1", "tool": "fs.read",
                   "status": "ok"}),
        ),
        note(
            "model.delta",
            json!({"turn_id": T, "loop_index": 0, "text": REPLY}),
        ),
        note("turn.ended", result(REPLY)),
    ];
    vec![("turn.submit", Ok(result(REPLY)), notes)]
}

/// The reports in a capture, each as it was written, in order.
fn reports(out: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = out;
    while let Some(at) = rest.find("\x1b]7501;") {
        let tail = &rest[at..];
        let end = tail.find('\x07').expect("a report ends with BEL") + 1;
        found.push(tail[..end].to_string());
        rest = &tail[end..];
    }
    found
}

fn seq(keys: &str) -> String {
    format!("\x1b]7501;{keys}\x07")
}

/// A terminal is told the turn's states in order: `working` with nothing but
/// `thinking`, the call in words, `thinking` again, and `done` with the reply's
/// first line, once, though the end came as a notification and as the answer.
#[test]
fn a_terminal_is_told_each_state_of_a_turn_in_order() {
    let out = run(
        &Run {
            tty: true,
            env: &[],
            args: &["ask", "tides?"],
        },
        ask(),
    );
    assert_eq!(
        reports(&out),
        [
            seq(&format!("state=working:app=theseus:msg={THINKING}")),
            seq(&format!("state=working:app=theseus:msg={READ_README}")),
            seq(&format!("state=working:app=theseus:msg={THINKING}")),
            seq(&format!("state=done:app=theseus:msg={FIRST_LINE}")),
        ]
    );
    // The reply is still there, whole, around them.
    assert!(out.contains("The tide table is ready."), "{out:?}");
}

/// A failed turn is `error` with the daemon's own words, no class and no code.
#[test]
fn a_failed_turn_is_error_with_the_daemons_words() {
    let script = vec![(
        "turn.submit",
        Err((-32000, "provider overloaded, try again", Value::Null)),
        vec![note(
            "turn.started",
            json!({"session_id": S, "turn_id": T, "execution_id": "exe_1"}),
        )],
    )];
    let out = run(
        &Run {
            tty: true,
            env: &[],
            args: &["ask", "tides?"],
        },
        script,
    );
    assert_eq!(
        reports(&out),
        [
            seq(&format!("state=working:app=theseus:msg={THINKING}")),
            seq(&format!("state=error:app=theseus:msg={OVERLOADED}")),
        ]
    );
}

/// Nothing is sent where the terminal cannot show it: a pipe, `NO_COLOR` set and
/// not empty, `TERM=dumb`, and `--plain`, though stdout is a terminal for the
/// last three; and `--json`, whose stdout is for machines.
#[test]
fn nothing_is_sent_where_a_terminal_cannot_show_it() {
    type Case<'a> = (bool, &'a [(&'a str, &'a str)], &'a [&'a str]);
    let cases: [Case; 5] = [
        (false, &[], &["ask", "tides?"]),
        (true, &[("NO_COLOR", "1")], &["ask", "tides?"]),
        (true, &[("TERM", "dumb")], &["ask", "tides?"]),
        (true, &[], &["--plain", "ask", "tides?"]),
        (true, &[], &["--json", "ask", "tides?"]),
    ];
    for (tty, env, args) in cases {
        let out = run(&Run { tty, env, args }, ask());
        assert!(
            !out.contains("\x1b]7501"),
            "no report for tty={tty} {env:?} {args:?}: {out:?}"
        );
    }
    // An empty NO_COLOR does not count (no-color.org).
    let out = run(
        &Run {
            tty: true,
            env: &[("NO_COLOR", "")],
            args: &["ask", "tides?"],
        },
        ask(),
    );
    assert_eq!(reports(&out).len(), 4, "{out:?}");
}

/// Inside tmux each report is wrapped in tmux's passthrough with each escape
/// doubled, the same bytes otherwise.
#[test]
fn inside_tmux_each_report_is_wrapped() {
    let out = run(
        &Run {
            tty: true,
            env: &[("TMUX", "/tmp/tmux-1000/default,1,0")],
            args: &["ask", "tides?"],
        },
        ask(),
    );
    let wrap = |keys: &str| format!("\x1bPtmux;\x1b\x1b]7501;{keys}\x07\x1b\\");
    for report in [
        wrap(&format!("state=working:app=theseus:msg={THINKING}")),
        wrap(&format!("state=done:app=theseus:msg={FIRST_LINE}")),
    ] {
        assert!(out.contains(&report), "{report:?} in {out:?}");
    }
    // Every report there is, is inside the wrapper.
    assert_eq!(
        out.matches("\x1b]7501;").count(),
        out.matches("\x1bPtmux;\x1b\x1b]7501;").count(),
        "{out:?}"
    );
}

// ------------------------------------------------------------ an interactive watch

/// Runs `theseus watch SESSION --interactive`, with `more` after it, against a
/// daemon that stays up, with stdout a pseudo-terminal and stdin a pipe held
/// open. When the capture holds `until`, stdin closes (the owner's Ctrl-D) and
/// the child leaves. Returns what it wrote to its stdout.
fn watch(script: Vec<Step>, more: &[&str], until: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("sock");
    let daemon = daemon(&sock, script, true);
    let (mut master, slave) = pty();
    let mut cmd = Command::new(THESEUS);
    cmd.arg("--socket")
        .arg(&sock)
        .args(["watch", S, "--interactive"])
        .args(more)
        .env("XDG_STATE_HOME", dir.path().join("state"))
        .env_remove("THESEUS_SOCKET")
        .env_remove("THESEUS_SESSION")
        .env_remove("NO_COLOR")
        .env_remove("TMUX")
        .env_remove("HERDR_ENV")
        .env("TERM", "xterm-256color")
        .env("TZ", "<-07>7")
        .stdin(Stdio::piped())
        .stdout(Stdio::from(slave))
        .stderr(Stdio::null());
    let mut child = cmd.spawn().unwrap();
    // The child has its own copy of the slave: ours goes, so the master reads
    // to its end when the child is gone.
    drop(cmd);
    let seen = Arc::new(Mutex::new(Vec::<u8>::new()));
    let reader = {
        let seen = seen.clone();
        std::thread::spawn(move || {
            let mut chunk = [0u8; 4096];
            while let Ok(n) = master.read(&mut chunk) {
                if n == 0 {
                    break;
                }
                seen.lock().unwrap().extend_from_slice(&chunk[..n]);
            }
        })
    };
    let text = || String::from_utf8_lossy(&seen.lock().unwrap()).into_owned();
    let started = std::time::Instant::now();
    while !text().contains(until) {
        assert!(
            started.elapsed() < std::time::Duration::from_secs(20),
            "never saw {until:?} in {:?}",
            text()
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    drop(child.stdin.take());
    child.wait().unwrap();
    reader.join().unwrap();
    daemon.join().unwrap();
    text().replace("\r\n", "\n")
}

fn session_info() -> Value {
    json!({"session_id": S, "kind": "conversation", "label": null,
           "created_at_unix_ms": 1_759_300_000_000u64, "turns": 1,
           "usage": {"input_tokens": 1, "output_tokens": 1}, "execution_id": null,
           "execution_state": null, "last_active_ms": 1_759_300_900_000u64,
           "cost_usd": 0.0, "tool_calls": 0, "model": "glm-x", "title": "Pier"})
}

/// A task that works through a plan.
fn paint_log() -> Value {
    json!({"id": "exe_0192a8b3c4d57e6f8091a2b3c4d5e6f7", "kind": "task", "position": 9,
           "at_ms": 9, "root": "exe_conv", "parent": "exe_conv", "title": "Paint log",
           "state": "running", "session_id": "ses_paint2a329e",
           "attention": {"level": "working", "label": "turn 1", "since_ms": 5},
           "started_at_ms": 1, "state_since_ms": 5,
           "progress": {"steps_done": 2, "steps_total": 5, "at_ms": 6}})
}

/// What an interactive watch is told at its start: the session, a turn that
/// reads a file, and a board with a task that works.
fn watched() -> Vec<Step> {
    vec![
        (
            "session.watch",
            Ok(json!({"watching": S, "watchers": 1})),
            vec![],
        ),
        (
            "session.list",
            Ok(json!({"sessions": [session_info()]})),
            vec![
                note(
                    "turn.started",
                    json!({"session_id": S, "turn_id": T, "execution_id": "exe_1"}),
                ),
                note(
                    "tool.proposed",
                    json!({"session_id": S, "turn_id": T, "tool_use_id": "tu_1",
                           "tool": "fs.read", "input": {"path": "README.md"}}),
                ),
            ],
        ),
        (
            "work.watch",
            Ok(json!({"position": 9, "views": [paint_log()], "total": 1})),
            vec![],
        ),
    ]
}

/// An interactive watch (`chat --plain`'s line mode) tells its terminal the
/// conversation's state from its start: idle, a record for the task that works,
/// the turn's states as the daemon tells them, and the record cleared when the
/// owner leaves.
#[test]
fn an_interactive_watch_tells_its_terminal_and_clears_when_it_leaves() {
    let script = watched();
    let out = watch(
        script,
        &[],
        &seq(&format!("state=working:app=theseus:msg={READ_README}")),
    );
    // The terminal is told the end as the child leaves: wait for it to be there.
    assert_eq!(
        reports(&out),
        [
            seq("state=idle:app=theseus"),
            seq(&format!(
                "state=working:id=tasks/0192a8b3c4d57e6f8091a2b3c4d5e6f7:progress=40:app=theseus:title={PAINT_LOG}"
            )),
            seq(&format!("state=working:app=theseus:msg={THINKING}")),
            seq(&format!("state=working:app=theseus:msg={READ_README}")),
            seq("state=clear:app=theseus"),
        ]
    );
}

/// `--json`'s stdout is for machines: an interactive watch under it tells its
/// terminal nothing, the daemon's notifications as JSON lines and no report.
#[test]
fn an_interactive_watch_under_json_tells_its_terminal_nothing() {
    let out = watch(watched(), &["--json"], "\"method\":\"tool.proposed\"");
    assert!(out.contains("\"method\":\"turn.started\""), "{out:?}");
    assert!(!out.contains("\x1b]7501"), "{out:?}");
}

/// A turn a stop aborted comes back as the daemon's `stopped`: the owner's
/// interrupt, so the terminal is told `idle`, not `error`.
#[test]
fn a_stopped_turn_is_idle_not_error() {
    let script = vec![(
        "turn.submit",
        Err((-32000, "stopped by discord:dm", json!({"class": "stopped"}))),
        vec![note(
            "turn.started",
            json!({"session_id": S, "turn_id": T, "execution_id": "exe_1"}),
        )],
    )];
    let out = run(
        &Run {
            tty: true,
            env: &[],
            args: &["ask", "tides?"],
        },
        script,
    );
    assert_eq!(
        reports(&out),
        [
            seq(&format!("state=working:app=theseus:msg={THINKING}")),
            seq("state=idle:app=theseus"),
        ]
    );
}
