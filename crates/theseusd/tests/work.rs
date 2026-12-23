//! The work board against a real daemon (theseus-hkx30): `work.watch` over real
//! turns from the stand-in model, and the real `theseus` binary beside it. A
//! conversation with a job and a task that holds one, another that asks a
//! question and is answered, one whose task ends and whose wake fires: the
//! tree the board holds, `theseus work`'s lines, and `theseus status`'s counts
//! say the same. And a connection that closes stops being a watcher.

mod common;

use common::{table, Fixture, FAKE_OP};

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use common::model::FakeModel;
use serde_json::{json, Value};

/// What the stand-in model calls for a prompt that contains a phrase.
fn script(prompt: &str) -> Vec<(&'static str, Value)> {
    if prompt.contains("Run the slow job.") {
        return vec![("proc_run", json!({"argv": ["sleep", "30"]}))];
    }
    if prompt.starts_with("[Task ") && prompt.contains("Count to three.") {
        return vec![];
    }
    let calls: [(&str, Vec<(&'static str, Value)>); 5] = [
        (
            "hold a long job",
            vec![("proc_run", json!({"argv": ["sleep", "30"]}))],
        ),
        (
            "write the note",
            vec![("fs_write", json!({"path": "note.txt", "content": "kept\n"}))],
        ),
        (
            "start a small task",
            vec![(
                "task_create",
                json!({"brief": "Count to three.", "arrangement":
                       {"pieces": [{"quote": "Please start a small task.", "role": "objective"}]}}),
            )],
        ),
        (
            "set a timer",
            vec![("wake_at", json!({"after": "1s", "note": "tick-tock"}))],
        ),
        (
            "start a slow task",
            vec![(
                "task_create",
                json!({"brief": "Run the slow job.", "arrangement":
                       {"pieces": [{"quote": "Please start a slow task.", "role": "objective"}]}}),
            )],
        ),
    ];
    calls
        .into_iter()
        .find(|(p, _)| prompt.contains(p))
        .map(|(_, c)| c)
        .unwrap_or_default()
}

struct Rig {
    dir: tempfile::TempDir,
    _model: FakeModel,
}

impl Fixture for Rig {
    fn dir(&self) -> &std::path::Path {
        self.dir.path()
    }
}

impl Rig {
    fn new() -> Self {
        let model = FakeModel::start(script);
        let dir = tempfile::tempdir().unwrap();
        let path = |p: &str| dir.path().join(p);
        let theseusd = PathBuf::from(env!("CARGO_BIN_EXE_theseusd"));
        for d in ["bin", "projects", "state"] {
            std::fs::create_dir_all(path(d)).unwrap();
        }
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(path("bin/op"), FAKE_OP).unwrap();
        std::fs::set_permissions(path("bin/op"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut t: toml::Table = common::safe_note(&theseusd, &path("projects"), 100.0)
            .parse()
            .unwrap();
        table(&mut t, "model").insert("api_base".into(), model.base.clone().into());
        for (_, p) in table(&mut t, "providers").iter_mut() {
            p.as_table_mut()
                .unwrap()
                .insert("api_base".into(), model.base.clone().into());
        }
        table(&mut t, "policy").insert("enforcement".into(), "open".into());
        table(&mut t, "policy")
            .entry("tools")
            .or_insert_with(|| toml::Value::Table(Default::default()))
            .as_table_mut()
            .unwrap()
            .insert("fs.write".into(), "approve".into());
        table(&mut t, "tools").insert("proc_sync_secs".into(), 1.into());
        std::fs::write(path("config.toml"), toml::to_string(&t).unwrap()).unwrap();
        Self { dir, _model: model }
    }

    fn ask(&self, sid: &str, prompt: &str) -> Value {
        self.call(
            "turn.submit",
            json!({"session_id": sid, "input": prompt, "author": "test", "attachments": []}),
        )
        .unwrap()
    }

    fn open(&self) -> String {
        // The owner's own terminal: an agent's work is in its drawer, and not in what the CLI shows (issue 165).
        let sock = self.dir.path().join("sock");
        common::rpc::call_at_a_terminal(&sock, "session.open", json!({})).unwrap()["session_id"]
            .as_str()
            .unwrap()
            .to_string()
    }

    fn execution(&self, sid: &str) -> Value {
        self.call("execution.list", Value::Null).unwrap()["executions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["session_id"] == sid)
            .cloned()
            .unwrap()
    }

    fn until_ready(&self, sid: &str, turns: u64) {
        self.wait(&format!("{sid} ready after {turns} turns"), || {
            let e = self.execution(sid);
            (e["state"] == "waiting"
                && e["wake"]["on"] == "input"
                && e["turns"].as_u64() >= Some(turns))
            .then_some(())
        })
    }

    /// The real `theseus` binary beside the daemon's, on this daemon.
    fn cli(&self, args: &[&str]) -> Option<std::process::Output> {
        let bin = common::cli_bin();
        bin.exists().then(|| {
            std::process::Command::new(bin)
                .arg("--socket")
                .arg(self.path("sock"))
                .args(args)
                .env_remove("THESEUS_SESSION")
                // A wide screen: `tasks` gives the activity column up first when the width is short.
                .env("COLUMNS", "200")
                .output()
                .expect("running theseus")
        })
    }
}

/// A connection with `work.watch` on it: every line the daemon sends it, kept
/// by a reader thread.
struct Watcher {
    _sock: UnixStream,
    lines: Arc<Mutex<Vec<Value>>>,
}

impl Watcher {
    fn start(rig: &Rig) -> Self {
        let sock = UnixStream::connect(rig.path("sock")).unwrap();
        let req = json!({"jsonrpc": "2.0", "id": 1, "method": "work.watch",
                         "params": {"interactive": true, "limit": 100}});
        (&sock).write_all(format!("{req}\n").as_bytes()).unwrap();
        let lines: Arc<Mutex<Vec<Value>>> = Arc::default();
        let into = lines.clone();
        let read = sock.try_clone().unwrap();
        std::thread::spawn(move || {
            for line in BufReader::new(read).lines() {
                let Ok(line) = line else { break };
                if let Ok(v) = serde_json::from_str::<Value>(&line) {
                    into.lock().unwrap().push(v);
                }
            }
        });
        let w = Self { _sock: sock, lines };
        rig.wait("the snapshot", || w.snapshot());
        w
    }

    fn snapshot(&self) -> Option<Value> {
        self.lines
            .lock()
            .unwrap()
            .iter()
            .find(|v| v["id"] == 1)
            .map(|v| v["result"].clone())
    }

    fn notes(&self, method: &str) -> Vec<Value> {
        self.lines
            .lock()
            .unwrap()
            .iter()
            .filter(|v| v["method"] == method)
            .map(|v| v["params"].clone())
            .collect()
    }

    /// What a client holds by the position rule: each view with the greatest
    /// position, from the snapshot or an event, less what left.
    fn held(&self) -> std::collections::BTreeMap<String, Value> {
        let mut out: std::collections::BTreeMap<String, Value> = Default::default();
        fn apply(out: &mut std::collections::BTreeMap<String, Value>, v: &Value) {
            let id = v["id"].as_str().unwrap().to_string();
            if out
                .get(&id)
                .is_none_or(|o| v["position"].as_u64() > o["position"].as_u64())
            {
                out.insert(id, v.clone());
            }
        }
        for v in self.snapshot().unwrap()["views"].as_array().unwrap() {
            apply(&mut out, v);
        }
        for c in self.notes("work.changed") {
            for v in c["views"].as_array().unwrap() {
                apply(&mut out, v);
            }
            for g in c["gone"].as_array().unwrap_or(&vec![]) {
                out.remove(g.as_str().unwrap());
            }
        }
        out
    }
}

/// `theseus status` counts what the board shows needs you and works, and
/// `theseus tasks` draws the tree (`theseus work` is its watching alias and does not exit).
fn cli_says_the_same(r: &Rig, held: &std::collections::BTreeMap<String, Value>, _corr: &str) {
    if let Some(out) = r.cli(&["--json", "status"]) {
        let status: Value = serde_json::from_slice(&out.stdout).unwrap();
        let count = |level: &str| {
            held.values()
                .filter(|v| matches!(v["kind"].as_str(), Some("conversation" | "task")))
                .filter(|v| v["attention"]["level"] == level)
                .count() as u64
        };
        assert_eq!(
            status["summary"]["needs_you"].as_u64(),
            Some(count("needs_you")),
            "{status}"
        );
        assert_eq!(
            status["summary"]["working"].as_u64(),
            Some(count("working")),
            "{status}"
        );
        // And `theseus tasks` draws the tree.
        let tree = r.cli(&["tasks"]).unwrap();
        let text = String::from_utf8_lossy(&tree.stdout).into_owned();
        assert!(text.contains("sleep 30"), "{text}");
        assert!(text.contains("confirm fs.write"), "{text}");
        assert!(
            text.contains("1 needs you · 1 working"),
            "the counts are drawn: {text}"
        );
        eprintln!("theseus tasks:\n{text}");
    } else {
        eprintln!("no theseus binary beside theseusd: the CLI half is skipped");
    }
}

/// A fresh client's snapshot is what this one holds, by the position rule;
/// and the watcher that goes is no longer counted.
fn a_fresh_snapshot_and_the_watchers_end(r: &Rig, w: Watcher) {
    // A fresh client's snapshot is what this one holds, by the position rule.
    let again = r.call("work.watch", json!({"limit": 100})).unwrap();
    let fresh: std::collections::BTreeMap<String, u64> = again["views"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| {
            (
                v["id"].as_str().unwrap().to_string(),
                v["position"].as_u64().unwrap(),
            )
        })
        .collect();
    // The daemon may have published a change that the fresh snapshot already holds and the watcher's reader
    // thread has not yet received (the job's end, in the window of this test's 30 s job: the read took the
    // position first in 4 of 300 runs beside 64 busy loops, theseus-20): wait until it holds what the snapshot
    // does, then assert it as before.
    let caught_up = |held: &std::collections::BTreeMap<String, Value>| {
        fresh.iter().all(|(id, position)| {
            held.get(id)
                .is_some_and(|v| v["position"].as_u64() >= Some(*position))
        })
    };
    r.wait("the watcher holds what a fresh snapshot holds", || {
        caught_up(&w.held()).then_some(())
    });
    let held = w.held();
    for (id, position) in &fresh {
        assert!(
            held.get(id)
                .is_some_and(|v| v["position"].as_u64() >= Some(*position)),
            "{id} at {position} is in what the watcher holds"
        );
    }

    // The watcher goes: the count goes with it.
    // The reader thread holds a copy of the socket: shut it down.
    w._sock.shutdown(std::net::Shutdown::Both).unwrap();
    drop(w);
    r.wait("no watcher", || {
        let h = r.call("health", Value::Null).ok()?;
        (h["push"]["work_watchers"] == json!(0)).then_some(())
    });
}

/// The board against a real daemon and the real CLI.
#[test]
fn the_work_board_and_the_cli_say_one_thing() {
    let r = Rig::new();
    let _d = r.spawn();
    let health = r.call("health", Value::Null).unwrap();
    assert_eq!(health["push"]["work_watchers"], json!(0));
    let w = Watcher::start(&r);
    assert!(w.snapshot().unwrap()["views"]
        .as_array()
        .unwrap()
        .is_empty());
    let health = r.call("health", Value::Null).unwrap();
    assert_eq!(
        (
            health["push"]["work_watchers"].as_u64(),
            health["push"]["interactive"].as_u64()
        ),
        (Some(1), Some(1)),
        "{}",
        health["push"]
    );

    // A conversation with a job that goes on, and a slow task that holds one.
    let c = r.open();
    r.ask(&c, "Please hold a long job.");
    r.ask(&c, "Please start a slow task.");
    // A conversation whose task ends, and whose wake fires.
    let b = r.open();
    r.ask(&b, "Please start a small task.");
    r.ask(&b, "Please set a timer.");
    r.until_ready(&b, 3);
    // A conversation with a question.
    let a = r.open();
    let asked = r.ask(&a, "Now write the note.");
    let corr = asked["awaiting_confirm"].as_str().unwrap().to_string();

    // The board: three roots, a job under each of C's executions, a question.
    r.wait("the board holds it all", || {
        let held = w.held();
        let of = |k: &str| held.values().filter(|v| v["kind"] == k).count();
        // And the attention the CLI is about to be compared with has settled: a task or a wake that is still
        // changing the counts when the board is read on one connection and the CLI asks on another is the
        // difference between them on a loaded machine (theseus-20).
        let at = |level: &str| {
            held.values()
                .filter(|v| matches!(v["kind"].as_str(), Some("conversation" | "task")))
                .filter(|v| v["attention"]["level"] == level)
                .count()
        };
        (of("conversation") == 3
            && of("task") == 2
            && of("job") >= 2
            && of("question") == 1
            && of("wake") == 1
            && (at("needs_you"), at("working")) == (1, 1))
            .then_some(())
    });
    let held = w.held();
    for v in held.values().filter(|v| v["kind"] != "conversation") {
        assert!(
            held.contains_key(v["parent"].as_str().unwrap()),
            "{} hangs from a view the board holds",
            v["title"]
        );
    }
    let question = held.values().find(|v| v["kind"] == "question").unwrap();
    assert_eq!(
        question["id"],
        json!(corr),
        "a question's id is its confirm's"
    );
    let titles: Vec<&str> = held.values().filter_map(|v| v["title"].as_str()).collect();
    assert!(
        titles.contains(&"sleep 30"),
        "a job is titled by its command: {titles:?}"
    );

    cli_says_the_same(&r, &w.held(), &corr);

    // The answer ends the question; the events and the snapshot agree.
    r.call(
        "action.confirm",
        json!({"correlation_id": corr, "approve": true, "author": "test"}),
    )
    .unwrap();
    r.wait("the question ends", || {
        w.held()
            .get(&corr)
            .is_some_and(|v| v["state"] == "done" || v["state"] == "cancelled")
            .then_some(())
    });
    // The frame's notice is its own line after the `work.changed` that ended the question (`publish_work`
    // sends the change, then each notice), so a client that has seen the view end has not yet seen the
    // notice: wait for it, then read (a read taken at the view's end missed it in one whole run of four
    // beside 64 busy loops, theseus-20).
    let retracted = || {
        w.notes("work.notice")
            .iter()
            .any(|n| n["why"] == "answered" && n["retracts"] == json!(corr))
    };
    r.wait("the answer retracts the ping", || retracted().then_some(()));
    let retracted = retracted();
    assert!(
        retracted,
        "the answer retracts the ping: {:?}",
        w.notes("work.notice")
    );

    a_fresh_snapshot_and_the_watchers_end(&r, w);
}
