//! Golden output for the ledger's window and the spend report (issue 86): `theseus ledger --since/--until`
//! sends the window to `ledger.tail`, and `theseus budgets --by/--since/--until` prints `ledger.spend`'s one
//! aggregation as a table. Each runs the real binary against a scripted daemon on a Unix socket and compares its
//! requests (with their params, so the window is seen), stdout, stderr and exit code with `tests/golden/spend_*.txt`
//! and `ledger_window.txt` (`THESEUS_GOLDEN=write` rewrites them). Kept apart from golden.rs, which is at its
//! line ceiling.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::process::Command;

use serde_json::{json, Value};

const THESEUS: &str = env!("CARGO_BIN_EXE_theseus");
/// The zone every golden's times are written in: UTC−7, all year.
const GOLDEN_TZ: &str = "<-07>7";

/// Run `theseus --socket <sock> ARGS` against a daemon that answers `answer`
/// to its one request (none when `answer` is none), inside the job `job`
/// names when it does.
fn run(args: &[&str], answer: Option<Value>, job: Option<&str>) -> String {
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("sock");
    let listener = UnixListener::bind(&sock).unwrap();
    let daemon = std::thread::spawn(move || {
        let (s, _) = listener.accept().unwrap();
        let mut seen = Vec::new();
        let mut reader = BufReader::new(&s);
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return (seen, Value::Null);
        }
        let req: Value = serde_json::from_str(&line).unwrap();
        seen.push(req["method"].as_str().unwrap_or("?").to_string());
        let a = json!({"jsonrpc": "2.0", "id": req["id"], "result": answer.unwrap_or(Value::Null)});
        (&s).write_all(format!("{a}\n").as_bytes()).unwrap();
        (seen, req["params"].clone())
    });
    let mut cmd = Command::new(THESEUS);
    cmd.arg("--socket")
        .arg(&sock)
        .args(args)
        .env("XDG_STATE_HOME", dir.path().join("state"))
        .env_remove("THESEUS_SOCKET")
        .env_remove("THESEUS_SESSION")
        .env("TZ", GOLDEN_TZ);
    if let Some(job) = job {
        cmd.env("THESEUS_SESSION", job);
    }
    let out = cmd.output().unwrap();
    let (seen, params) = daemon.join().unwrap();
    format!(
        "$ theseus {}\n--- requests\n{} {}\n--- stdout\n{}--- stderr\n{}--- exit {}\n",
        args.join(" "),
        seen.join(" "),
        params,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
        out.status.code().unwrap_or(-1)
    )
}

fn golden(name: &str, got: &str) {
    let path: PathBuf = [
        env!("CARGO_MANIFEST_DIR"),
        "tests",
        "golden",
        &format!("{name}.txt"),
    ]
    .iter()
    .collect();
    if std::env::var("THESEUS_GOLDEN").as_deref() == Ok("write") {
        std::fs::write(&path, got).unwrap();
        return;
    }
    let want = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "{}: {e} (write it with THESEUS_GOLDEN=write)",
            path.display()
        )
    });
    assert_eq!(
        got,
        want,
        "{name}: the output differs from {}",
        path.display()
    );
}

const S: &str = "ses_lighthouse";

fn group(key: &str, label: &str, usd: f64, turns: u64, sessions: u64, held: Option<u64>) -> Value {
    let mut g =
        json!({"key": key, "label": label, "usd": usd, "turns": turns, "sessions": sessions});
    if let Some(h) = held {
        g["held"] = json!(h);
    }
    g
}

fn spend(by: &str, groups: Vec<Value>, total: f64, turns: u64, sessions: u64) -> Value {
    json!({"by": by, "groups": groups, "more": 0, "more_usd": 0.0, "total_usd": total, "turns": turns,
           "sessions": sessions, "turns_without_cost": 0, "no_cost_recorded": false, "overlaps": false,
           "building": false})
}

/// `--since` and `--until` are sent to `ledger.tail` as the window, in unix milliseconds.
#[test]
fn ledger_sends_its_window() {
    let rows = json!({"total": 2048, "rows": [
        {"position": 2040, "at_unix_ms": 1_796_000_000_123u64, "kind": "action.failed",
         "session_id": S, "turn_id": null, "data": {"producer": "harness:proc.run"}}]});
    golden(
        "ledger_window",
        &run(
            &[
                "ledger",
                "-k",
                "action.failed",
                "--since",
                "2026-12-01T00:00:00-07:00",
                "--until",
                "2026-12-02T00:00:00-07:00",
            ],
            Some(rows),
            None,
        ),
    );
}

/// The table: one line per group, the total beneath it, and the words that say what is and is not counted.
#[test]
fn spend_by_day_and_by_person_print_a_table_and_the_total() {
    let days = spend(
        "day",
        vec![
            group("2026-12-01", "2026-12-01", 1.25, 12, 3, None),
            group("2026-12-02", "2026-12-02", 0.5, 4, 2, None),
        ],
        1.75,
        16,
        4,
    );
    golden(
        "spend_by_day",
        &run(
            &[
                "budgets",
                "--by",
                "day",
                "--since",
                "2026-12-01T00:00:00-07:00",
            ],
            Some(days),
            None,
        ),
    );
    let mut people = spend(
        "person",
        vec![
            group("person:ada-quill", "Ada Quill", 1.5, 10, 3, Some(167)),
            group("unknown", "no person recorded", 0.25, 6, 1, None),
        ],
        1.75,
        16,
        4,
    );
    people["turns_without_cost"] = json!(2);
    golden(
        "spend_by_person",
        &run(&["budgets", "--by", "person"], Some(people), None),
    );
    let mut topics = spend(
        "topic",
        vec![group("topic:harbor", "Harbor", 1.0, 8, 2, Some(9468))],
        1.75,
        16,
        4,
    );
    topics["overlaps"] = json!(true);
    topics["more"] = json!(3);
    topics["more_usd"] = json!(0.5);
    golden(
        "spend_by_topic",
        &run(&["budgets", "--by", "topic", "-n", "1"], Some(topics), None),
    );
    let mut parts = vec![
        group("place:cli", "The terminal", 1.0, 8, 2, None),
        group("work:rest", "3 smaller", 0.75, 8, 2, None),
        group("upkeep:judging", "Judging", 0.25, 40, 0, None),
    ];
    for (g, part) in parts.iter_mut().zip(["place", "work", "upkeep"]) {
        g["part"] = json!(part);
    }
    let mut parts = spend("part", parts, 1.75, 16, 4);
    parts["beside_usd"] = json!(0.25);
    golden(
        "spend_by_part",
        &run(&["budgets", "--by", "part"], Some(parts), None),
    );
}

/// A window alone groups by day; an imported session says it has no cost recorded, not zero; a window with no
/// turns says so; the flags and a subcommand are refused together.
#[test]
fn a_window_alone_is_by_day_and_an_imported_session_is_not_zero() {
    let none = spend("day", vec![], 0.0, 0, 0);
    golden(
        "spend_none",
        &run(
            &["budgets", "--since", "2026-12-01T00:00:00-07:00"],
            Some(none),
            None,
        ),
    );
    let mut imported = spend("day", vec![], 0.0, 0, 0);
    imported["no_cost_recorded"] = json!(true);
    golden(
        "spend_imported",
        &run(&["budgets", "--session", "ses_epabc"], Some(imported), None),
    );
    golden(
        "spend_with_a_subcommand",
        &run(&["budgets", "--by", "day", "forgive", "corr_1"], None, None),
    );
}
