//! `theseus content` against a scripted daemon (theseus-9ymz0): the list of a
//! conversation's labelled items, the clearing of one label of one item, and its
//! refusal inside a job. Each runs the real binary over a Unix socket that answers its
//! requests in order. Kept apart from golden.rs, which is at its line ceiling.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::process::Command;

use serde_json::{json, Value};

const THESEUS: &str = env!("CARGO_BIN_EXE_theseus");
/// The zone the times are written in: UTC-7, all year.
const GOLDEN_TZ: &str = "<-07>7";
const S: &str = "ses_q7f3k2";

/// Run `theseus --socket <sock> ARGS` against a daemon that answers each
/// request with the next of `steps` (its method, and its result), inside the
/// job `job` names when it does. What it printed, with the requests it saw.
fn run_in(args: &[&str], steps: Vec<(&'static str, Value)>, job: Option<&str>) -> String {
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("sock");
    let listener = UnixListener::bind(&sock).unwrap();
    let daemon = std::thread::spawn(move || {
        let (s, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(&s);
        let mut seen = Vec::new();
        for (method, result) in steps {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                break;
            }
            let req: Value = serde_json::from_str(&line).unwrap();
            seen.push(req["method"].as_str().unwrap_or("?").to_string());
            let a = if req["method"] == method {
                json!({"jsonrpc": "2.0", "id": req["id"], "result": result})
            } else {
                json!({"jsonrpc": "2.0", "id": req["id"], "error": {"code": -32601,
                    "message": format!("the script expected {method}")}})
            };
            (&s).write_all(format!("{a}\n").as_bytes()).unwrap();
        }
        seen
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
    let seen = daemon.join().unwrap();
    format!(
        "$ theseus {}\n--- requests\n{}\n--- stdout\n{}--- stderr\n{}--- exit {}\n",
        args.join(" "),
        seen.join(" "),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
        out.status.code().unwrap_or(-1)
    )
}

fn run(args: &[&str], steps: Vec<(&'static str, Value)>) -> String {
    run_in(args, steps, None)
}

/// The one item `content.list` gives: a page, labelled `injection`.
fn listed() -> Value {
    json!({"items": [{"node": "trs_e1", "state": "labelled", "kind": "fetched_page",
        "source": "http.fetch notes.example/today", "questions": [], "topics": [],
        "flags": [{"flag": "injection", "band": "act", "confidence": 0.93,
                   "source": "http.fetch notes.example/today", "pack": "content.v5",
                   "at_ms": 1_759_300_400_000u64}]}]})
}

/// `theseus content SESSION` lists the labelled items, one line for each label
/// with the item, its kind and where it came from; none says so.
#[test]
fn content_lists_the_labelled_items() {
    let out = run(&["content", S], vec![("content.list", listed())]);
    assert!(out.contains("--- requests\ncontent.list\n"), "{out}");
    assert!(
        out.contains("trs_e1  fetched page from http.fetch notes.example/today\n"),
        "{out}"
    );
    assert!(out.contains("injection "), "{out}");
    assert!(out.ends_with("--- exit 0\n"), "{out}");
    let none = run(
        &["content", S],
        vec![("content.list", json!({"items": []}))],
    );
    assert!(none.contains("no item here is labelled\n"), "{none}");
}

/// `theseus content clear NODE FLAG` is one `content.clear`.
#[test]
fn content_clear_takes_one_label_off_one_item() {
    let done = json!({"node": "trs_e1", "session_id": S, "flag": "injection",
        "kind": "fetched_page", "source": "http.fetch notes.example/today", "by": "the CLI",
        "who": "sock#3", "via": "cli", "at_ms": 1_759_300_500_000u64});
    let one = run(
        &["content", "clear", "trs_e1", "injection"],
        vec![("content.clear", done)],
    );
    assert!(one.contains("--- requests\ncontent.clear\n"), "{one}");
    assert!(
        one.contains(
            "cleared injection from trs_e1 (fetched page from http.fetch notes.example/today)\n"
        ),
        "{one}"
    );
}

/// A clearing loosens, so inside a Theseus job the CLI refuses it before it
/// sends anything, as it refuses `policy untighten` (theseus-zmgb), and a word
/// that is not a flag is a usage error.
#[test]
fn content_clear_is_refused_inside_a_job_and_takes_only_a_flag() {
    let out = run_in(
        &["content", "clear", "trs_e1", "injection"],
        vec![("content.clear", json!({}))],
        Some("ses_job01"),
    );
    assert!(
        out.contains("theseus content clear refused: it is the operator's to run"),
        "{out}"
    );
    assert!(out.contains("--- requests\n\n"), "nothing was sent: {out}");
    assert!(out.contains("--- exit 1\n"), "{out}");
    // A usage error is the CLI's own, before it connects to anything.
    let bad = Command::new(THESEUS)
        .args([
            "--socket",
            "/nonexistent/sock",
            "content",
            "clear",
            "trs_e1",
            "open",
        ])
        .output()
        .unwrap();
    assert_eq!(bad.status.code(), Some(2), "{bad:?}");
    assert!(String::from_utf8_lossy(&bad.stderr).contains("injection"));
}
