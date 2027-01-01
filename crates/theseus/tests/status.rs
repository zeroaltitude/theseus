//! `theseus status` and `theseus wait --any` (theseus-lweh), the real binary
//! against a scripted daemon on a Unix socket: the long and short forms (with
//! the zone and the width pinned), the silence of `--short`, a daemon that is
//! down, `--watch` through a restart, and `wait --any`.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

const THESEUS: &str = env!("CARGO_BIN_EXE_theseus");

/// A moment well in the past, so that a row's age is the same minute-and-second
/// in every run: `now` is the clock, and a golden cannot pin it. Rows carry
/// their `since_ms` as an offset before the real now, and the goldens leave
/// the ages out by asking for `--json` or by matching around them.
fn ago(ms: u64) -> u64 {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    now - ms
}

fn view(id: &str, state: &str, level: &str, label: &str, since: u64, position: u64) -> Value {
    json!({
        "position": position, "at_ms": since,
        "execution_id": format!("exe_{id}"), "session_id": format!("ses_{id}"),
        "kind": "task", "state": state, "pending": [], "turns": 1,
        "attention": {"level": level, "label": label, "since_ms": since},
    })
}

fn asking(id: &str, since: u64, position: u64) -> Value {
    let mut v = view(
        id,
        "waiting",
        "needs_you",
        "confirm fs.write: write regatta/paint-log.md",
        since,
        position,
    );
    v["pending"] = json!([{"correlation_id": format!("act_{id}"), "tool": "fs.write",
        "reason": "write regatta/paint-log.md"}]);
    v
}

fn snapshot(views: &[Value]) -> Value {
    json!({"position": 10, "executions": views, "confirms": [], "total": views.len()})
}

/// Answer each request on `s` from `answers` by method; send `then` after the
/// answer to `executions.watch`, each after its pause; then hold the
/// connection open for `hold`, or close it at once when `hold` is zero.
fn serve(s: UnixStream, answers: &[(&str, Value)], then: &[(Duration, Value)], hold: Duration) {
    let mut reader = BufReader::new(&s);
    let mut line = String::new();
    while reader.read_line(&mut line).unwrap_or(0) > 0 {
        let req: Value = serde_json::from_str(&line).unwrap();
        line.clear();
        let method = req["method"].as_str().unwrap().to_string();
        let result = answers
            .iter()
            .find(|(m, _)| *m == method)
            .map_or(json!({}), |(_, r)| r.clone());
        let answer = if method == "status.short" && !answers.iter().any(|(m, _)| *m == method) {
            // The board's counts, derived from the snapshot the test scripted.
            let snap = answers.iter().find(|(m, _)| *m == "executions.watch");
            json!({"jsonrpc": "2.0", "id": req["id"], "result": counts(snap.map(|(_, r)| r))})
        } else if method == "status.short" && result.get("error").is_some() {
            json!({"jsonrpc": "2.0", "id": req["id"], "error": result["error"]})
        } else {
            json!({"jsonrpc": "2.0", "id": req["id"], "result": result})
        };
        (&s).write_all(format!("{answer}\n").as_bytes()).unwrap();
        if method == "executions.watch" {
            for (pause, n) in then {
                std::thread::sleep(*pause);
                let n = json!({"jsonrpc": "2.0", "method": "execution.changed", "params": n});
                if (&s).write_all(format!("{n}\n").as_bytes()).is_err() {
                    return;
                }
            }
            if !hold.is_zero() {
                std::thread::sleep(hold);
                return;
            }
        }
    }
}

/// `status.short`'s answer for a snapshot, as the daemon's board keeps it.
fn counts(snap: Option<&Value>) -> Value {
    let empty = vec![];
    let views = snap
        .and_then(|s| s["executions"].as_array())
        .unwrap_or(&empty);
    let level = |v: &Value| v["attention"]["level"].as_str().unwrap_or("").to_string();
    let failed = |v: &Value| level(v) == "needs_you" && v["state"] == "failed";
    let needs: Vec<&Value> = views
        .iter()
        .filter(|v| level(v) == "needs_you" && !failed(v))
        .collect();
    let first = needs
        .iter()
        .min_by_key(|v| v["attention"]["since_ms"].as_u64())
        .map(|v| v["execution_id"].clone());
    json!({
        "position": 10,
        "needs_you": needs.len(),
        "working": views.iter().filter(|v| level(v) == "working").count(),
        "failed": views.iter().filter(|v| failed(v))
            .map(|v| json!({"execution_id": v["execution_id"], "position": v["position"]}))
            .collect::<Vec<_>>(),
        "first": first,
    })
}

fn theseus(sock: &Path, args: &[&str]) -> Command {
    let mut c = Command::new(THESEUS);
    c.arg("--socket")
        .arg(sock)
        .args(args)
        .env_remove("THESEUS_SOCKET")
        .env_remove("THESEUS_SESSION")
        .env_remove("TMUX")
        // The seen file (the diamond, and what the long form records) is the
        // test's own, beside its socket, never the machine's.
        .env("XDG_STATE_HOME", sock.parent().unwrap().join("state"))
        .env("TZ", "America/Phoenix")
        .env("COLUMNS", "100");
    c
}

/// Run `args` against a daemon that serves one connection as `serve` does.
fn run(args: &[&str], answers: Vec<(&'static str, Value)>) -> (String, String, i32) {
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("sock");
    let listener = UnixListener::bind(&sock).unwrap();
    let daemon = std::thread::spawn(move || {
        let (s, _) = listener.accept().unwrap();
        serve(s, &answers, &[], Duration::ZERO);
    });
    let out = theseus(&sock, args).output().unwrap();
    daemon.join().unwrap();
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.code().unwrap_or(-1),
    )
}

/// A daemon that predates `status.short` answers the method with "not found":
/// `--short` falls back to the full read and prints the same line.
#[test]
fn a_daemon_without_status_short_gets_the_full_read() {
    let (out, _, code) = run(
        &["status", "--short"],
        vec![
            (
                "status.short",
                json!({"error": {"code": -32601, "message": "method not found"}}),
            ),
            ("executions.watch", snapshot(&five())),
        ],
    );
    assert_eq!((out.as_str(), code), ("●1 ◐2 ✗1\n", 0));
}

/// `--short` makes one request, `status.short`: no snapshot of views, no
/// subscription (theseus-8kn12).
#[test]
fn the_short_form_asks_for_the_counts_alone() {
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("sock");
    let listener = UnixListener::bind(&sock).unwrap();
    let daemon = std::thread::spawn(move || {
        let (s, _) = listener.accept().unwrap();
        let mut asked = Vec::new();
        let mut reader = BufReader::new(&s);
        let mut line = String::new();
        while reader.read_line(&mut line).unwrap_or(0) > 0 {
            let req: Value = serde_json::from_str(&line).unwrap();
            line.clear();
            asked.push(req["method"].as_str().unwrap().to_string());
            let r = counts(Some(&snapshot(&five())));
            let a = json!({"jsonrpc": "2.0", "id": req["id"], "result": r});
            (&s).write_all(format!("{a}\n").as_bytes()).unwrap();
        }
        asked
    });
    let out = theseus(&sock, &["status", "--short"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "●1 ◐2 ✗1\n");
    assert_eq!(daemon.join().unwrap(), vec!["status.short"]);
}

fn five() -> Vec<Value> {
    vec![
        view("e527d2", "running", "working", "turn 5", ago(134_000), 11),
        asking("2a329e", ago(240_000), 12),
        view(
            "5a877c",
            "failed",
            "needs_you",
            "failed: the provider refused the request (400)",
            1_759_300_000_000,
            13,
        ),
        view("87e9c6", "running", "working", "turn 2", ago(31_000), 14),
    ]
}

fn titles() -> Value {
    // The store labels every task `task`: a task is named by its title.
    let s = |id: &str, title: &str| {
        json!({"session_id": format!("ses_{id}"), "kind": "task", "label": "task",
               "title": title, "created_at_unix_ms": 1, "turns": 1})
    };
    json!({"sessions": [
        s("2a329e", "Paint the south buoy red and log it."),
        s("5a877c", "Read the tide gauge at the pier."),
        s("87e9c6", "Fetch Saturday's forecast for the harbour."),
    ]})
}

#[test]
fn the_short_form_counts_and_the_long_form_lists() {
    let (out, _, code) = run(
        &["status", "--short"],
        vec![("executions.watch", snapshot(&five()))],
    );
    assert_eq!((out.as_str(), code), ("●1 ◐2 ✗1\n", 0));

    let (out, _, code) = run(
        &["status"],
        vec![
            ("executions.watch", snapshot(&five())),
            ("session.list", titles()),
        ],
    );
    assert_eq!(code, 0);
    let lines: Vec<&str> = out.lines().collect();
    // The failure's time is a local one: 2025-10-01 06:26:40 UTC is 23:26 in Phoenix the day before.
    let want_head = "● 1 needs you · ◐ 2 working · ✗ 1 failed";
    assert!(
        lines[0].starts_with("theseus ") && lines[0].ends_with(want_head),
        "{out}"
    );
    assert!(
        lines[1].starts_with("● Paint the south buoy red and log it.")
            && lines[1].ends_with("  2a329e"),
        "{out}"
    );
    assert!(
        lines[1].contains("confirm fs.write: write regatta/paint-log.md · 4:0"),
        "{out}"
    );
    assert_eq!(lines[2], "  theseus answer act_2a329e approve");
    assert!(
        lines[3].starts_with("✗ Read the tide gauge at the pier.")
            && lines[3].ends_with("failed 23:26: the provider refused the request (400)  5a877c"),
        "{out}"
    );
    assert!(
        lines[6].starts_with("◐ Fetch Saturday's forecast for the h"),
        "{out}"
    );
    assert!(
        lines[5].starts_with("◐ (task)") && lines[5].contains("turn 5 · 2:1"),
        "{out}"
    );
    // A failure says how to clear it, as a question says how to answer it (issue 155).
    assert_eq!(lines[4], "  theseus dismiss 5a877c · theseus retry 5a877c");
    assert_eq!(lines.len(), 7, "{out}");
}

#[test]
fn the_short_form_is_silent_when_nothing_works_or_waits() {
    let idle = vec![view("q1", "waiting", "ready", "ready", ago(1000), 11)];
    let (out, err, code) = run(
        &["status", "--short"],
        vec![("executions.watch", snapshot(&idle))],
    );
    assert_eq!((out.as_str(), err.as_str(), code), ("", "", 0));
}

#[test]
fn the_long_form_cuts_the_title_to_the_terminal() {
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("sock");
    let listener = UnixListener::bind(&sock).unwrap();
    let daemon = std::thread::spawn(move || {
        let (s, _) = listener.accept().unwrap();
        serve(
            s,
            &[
                ("executions.watch", snapshot(&five())),
                ("session.list", titles()),
            ],
            &[],
            Duration::ZERO,
        );
    });
    let out = theseus(&sock, &["status"])
        .env("COLUMNS", "60")
        .output()
        .unwrap();
    daemon.join().unwrap();
    let out = String::from_utf8_lossy(&out.stdout);
    for line in out.lines().skip(1) {
        if !line.starts_with("         ") {
            assert!(line.chars().count() <= 60, "{line}");
        }
    }
    assert!(out.contains('…'), "{out}");
}

/// The diamond is the seen file's count of what finished since a client last
/// showed it (theseus-yus0's `seen::done_count`): one execution finished after
/// it was displayed, one displayed since it finished.
#[test]
fn the_diamond_counts_what_finished_since_the_seen_file_last_showed_it() {
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("sock");
    let seen = dir.path().join("state").join("theseus");
    std::fs::create_dir_all(&seen).unwrap();
    let mark = |displayed: u64| {
        json!({
            "displayed": displayed,
            "finished": 9,
            "position": 9,
            "level": "ready",
            "turns": 2
        })
    };
    let file = json!({
        "version": 1,
        "board_read": true,
        "executions": {"exe_a": mark(3), "exe_b": mark(9)}
    });
    std::fs::write(seen.join("seen.json"), file.to_string()).unwrap();
    let listener = UnixListener::bind(&sock).unwrap();
    let daemon = std::thread::spawn(move || {
        let (s, _) = listener.accept().unwrap();
        serve(
            s,
            &[("executions.watch", snapshot(&[]))],
            &[],
            Duration::ZERO,
        );
    });
    let out = theseus(&sock, &["status", "--short"]).output().unwrap();
    daemon.join().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "◆1\n");
    assert_eq!(out.status.code(), Some(0));
}

/// A failure stays on the board for good, so ✗ counted it for good
/// (theseus-lweh's review). Now it counts until a client shows it: the long
/// form lists it, records it as shown in the seen file (each session's view
/// by `session.wait`), and the next `--short` leaves the ✗ out; the long form
/// still lists the row, its header naming it "failed, seen".
#[test]
fn the_cross_clears_once_the_long_form_has_shown_the_failure() {
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("sock");
    let failed = view(
        "5a877c",
        "failed",
        "needs_you",
        "failed: the gauge is gone",
        ago(60_000),
        13,
    );
    let answers = vec![
        ("executions.watch", snapshot(std::slice::from_ref(&failed))),
        ("session.list", titles()),
        (
            "session.wait",
            json!({"reached": "settled", "already": true, "execution": failed, "confirms": []}),
        ),
    ];
    let listener = UnixListener::bind(&sock).unwrap();
    let daemon = std::thread::spawn(move || {
        for _ in 0..4 {
            let (s, _) = listener.accept().unwrap();
            serve(s, &answers, &[], Duration::ZERO);
        }
    });
    let out = |args: &[&str]| {
        let o = theseus(&sock, args).output().unwrap();
        assert_eq!(o.status.code(), Some(0), "{o:?}");
        String::from_utf8_lossy(&o.stdout).into_owned()
    };
    assert_eq!(out(&["status", "--short"]), "✗1\n");
    let long = out(&["status"]);
    assert!(
        long.lines().next().unwrap().ends_with("· ✗ 1 failed"),
        "{long}"
    );
    assert_eq!(
        out(&["status", "--short"]),
        "",
        "shown since it failed: no ✗"
    );
    let long = out(&["status"]);
    let lines: Vec<&str> = long.lines().collect();
    assert!(lines[0].ends_with("· 1 failed, seen"), "{long}");
    assert!(
        lines[1].starts_with("✗ Read the tide gauge") && lines[1].ends_with("  5a877c"),
        "{long}"
    );
    daemon.join().unwrap();
}

/// The long form's count of what needs him is the daemon's one list, as the bot's status line reads it: a failure there is
/// not counted, and what has no run on the board is.
#[test]
fn the_long_form_counts_what_needs_him_by_the_daemons_list() {
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("sock");
    let row = |failed: bool| json!({"what": "Chart the reef", "why": "", "suggest": "", "failed": failed});
    let needs = json!({"tasks": [], "needs": {"tsk_a": row(false), "exe_b": row(true)}});
    let answers = vec![("executions.watch", snapshot(&[])), ("task.list", needs)];
    let listener = UnixListener::bind(&sock).unwrap();
    let daemon = std::thread::spawn(move || {
        let (s, _) = listener.accept().unwrap();
        serve(s, &answers, &[], Duration::ZERO);
    });
    let out = theseus(&sock, &["status"]).output().unwrap();
    daemon.join().unwrap();
    let long = String::from_utf8_lossy(&out.stdout);
    assert!(
        long.lines().next().unwrap().contains("● 1 needs you"),
        "{long}"
    );
}

#[test]
fn a_daemon_that_is_down_prints_nothing_and_exits_3_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("no-such-socket");
    let t = Instant::now();
    let out = theseus(&sock, &["status", "--short"]).output().unwrap();
    let took = t.elapsed();
    assert_eq!(out.status.code(), Some(3));
    assert!(out.stdout.is_empty() && out.stderr.is_empty(), "{out:?}");
    // The connect bound is 100 ms, but this times the whole process, which a loaded
    // machine starves for longer: the bound here only tells a fail at once from a wait.
    assert!(took < Duration::from_secs(1), "took {took:?}");
    // The long form says why on stderr, and exits 3 too.
    let out = theseus(&sock, &["status"]).output().unwrap();
    assert_eq!(out.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&out.stderr).contains("connecting to theseusd"));
}

/// Read lines from a child's stdout as they come, each with a deadline.
struct Lines {
    rx: std::sync::mpsc::Receiver<String>,
}

impl Lines {
    fn of(child: &mut std::process::Child) -> Self {
        let out = child.stdout.take().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for l in BufReader::new(out).lines().map_while(Result::ok) {
                if tx.send(l).is_err() {
                    break;
                }
            }
        });
        Self { rx }
    }

    fn next(&self) -> String {
        self.rx
            .recv_timeout(Duration::from_secs(20))
            .expect("a line")
    }

    fn none_within(&self, d: Duration) -> bool {
        self.rx.recv_timeout(d).is_err()
    }
}

#[test]
fn watch_prints_each_change_once_and_goes_on_through_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("sock");
    let listener = UnixListener::bind(&sock).unwrap();
    let daemon = std::thread::spawn(move || {
        // The first daemon: one working task, then a second, then it goes away.
        let (s, _) = listener.accept().unwrap();
        serve(
            s,
            &[(
                "executions.watch",
                snapshot(&[view("a", "running", "working", "turn 1", ago(5000), 11)]),
            )],
            &[(
                Duration::from_millis(200),
                view("b", "running", "working", "turn 1", ago(1000), 12),
            )],
            Duration::from_millis(200),
        );
        // The restarted daemon: `a` is waiting on you.
        let (s, _) = listener.accept().unwrap();
        serve(
            s,
            &[("executions.watch", snapshot(&[asking("a", ago(5000), 3)]))],
            &[],
            Duration::from_secs(2),
        );
    });
    let mut child = theseus(&sock, &["status", "--short", "--watch"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let lines = Lines::of(&mut child);
    let got = [lines.next(), lines.next(), lines.next(), lines.next()];
    assert_eq!(got, ["◐1", "◐2", "", "●1"]);
    // Nothing more: no timer prints.
    assert!(lines.none_within(Duration::from_millis(800)));
    child.kill().unwrap();
    child.wait().unwrap();
    drop(lines);
    daemon.join().unwrap();
}

#[test]
fn watch_tab_writes_its_sequences_to_the_terminal_and_clears_on_exit() {
    // No controlling terminal in a test: the tab says so and the lines go on.
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("sock");
    let listener = UnixListener::bind(&sock).unwrap();
    let daemon = std::thread::spawn(move || {
        let (s, _) = listener.accept().unwrap();
        serve(
            s,
            &[(
                "executions.watch",
                snapshot(&[view("a", "running", "working", "turn 1", ago(5000), 11)]),
            )],
            &[],
            Duration::from_secs(2),
        );
    });
    let mut child = theseus(&sock, &["status", "--short", "--watch", "--tab"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let lines = Lines::of(&mut child);
    assert_eq!(lines.next(), "◐1");
    child.kill().unwrap();
    child.wait().unwrap();
    drop(daemon);
}

#[test]
fn wait_any_returns_on_the_approval_and_exits_4_at_its_timeout() {
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("sock");
    let listener = UnixListener::bind(&sock).unwrap();
    let daemon = std::thread::spawn(move || {
        for _ in 0..1 {
            let (s, _) = listener.accept().unwrap();
            serve(
                s,
                &[(
                    "executions.watch",
                    snapshot(&[view("a", "running", "working", "turn 1", ago(5000), 11)]),
                )],
                &[
                    (
                        Duration::from_millis(100),
                        view("b", "running", "working", "turn 1", ago(1000), 12),
                    ),
                    (Duration::from_millis(100), asking("b", ago(10), 13)),
                ],
                Duration::from_secs(3),
            );
        }
    });
    let t = Instant::now();
    let out = theseus(&sock, &["wait", "--any", "--until", "blocked"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(
        stdout.starts_with("blocked\t13\tses_b\ttask\twaiting\t● confirm fs.write"),
        "{stdout}"
    );
    assert!(t.elapsed() < Duration::from_secs(3));

    // Nothing needs you in time: exit 4.
    let (idle_dir, idle) = (
        tempfile::tempdir().unwrap(),
        vec![view("a", "running", "working", "turn 1", ago(5000), 11)],
    );
    let sock2 = idle_dir.path().join("sock");
    let l2 = UnixListener::bind(&sock2).unwrap();
    let d2 = std::thread::spawn(move || {
        let (s, _) = l2.accept().unwrap();
        serve(
            s,
            &[("executions.watch", snapshot(&idle))],
            &[],
            Duration::from_secs(3),
        );
    });
    let out = theseus(&sock2, &["wait", "--any", "--timeout", "1s"])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(4),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    assert!(String::from_utf8_lossy(&out.stdout).starts_with("timeout"));
    drop((daemon, d2));
}
