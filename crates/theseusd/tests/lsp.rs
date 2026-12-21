//! Language servers as an outside resource (issue 143), end to end: the real `theseus-lspd` before the real
//! `theseus-lsp-fake`, started here as a service manager starts it, and the real `theseusd`, driven by a stand-in for
//! the Messages API. The daemon connects at the model's first need and starts nothing; its end leaves the server warm,
//! and the next daemon reaches the same one; and with no service there the call fails once, is remembered, and health
//! says so.

mod common;

use common::table;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use common::model::FakeModel;
use common::Served;
use serde_json::{json, Value};

/// A program of the workspace's build, beside the daemon's.
fn beside(name: &str) -> PathBuf {
    let p = Path::new(env!("CARGO_BIN_EXE_theseusd")).with_file_name(name);
    assert!(
        p.is_file(),
        "no {name} at {}: build the workspace (`cargo nextest run --workspace` builds it)",
        p.display()
    );
    p
}

/// A project, and a broker's config that serves it with the fake.
struct Project {
    dir: tempfile::TempDir,
}

impl Project {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let p = Self { dir };
        std::fs::create_dir_all(p.root()).unwrap();
        std::fs::write(p.root().join("a.fake"), "def total\nlet x = total\n").unwrap();
        let config = format!(
            "command = [{:?}]\nroot = {:?}\nsocket = {:?}\nlanguages = [\"fake\"]\nstop_grace_secs = 2\n",
            beside("theseus-lsp-fake").display().to_string(),
            p.root().display().to_string(),
            p.socket().display().to_string(),
        );
        std::fs::write(p.config(), config).unwrap();
        p
    }

    fn root(&self) -> PathBuf {
        self.dir.path().canonicalize().unwrap().join("ledger")
    }

    fn socket(&self) -> PathBuf {
        self.dir.path().canonicalize().unwrap().join("run/a.sock")
    }

    fn config(&self) -> PathBuf {
        self.dir.path().join("ledger.toml")
    }

    /// The service, as its manager runs it, once its socket is there.
    fn service(&self) -> Service {
        let child = Command::new(beside("theseus-lspd"))
            .arg("--config")
            .arg(self.config())
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let s = Service(child);
        let deadline = Instant::now() + Duration::from_secs(20);
        while !self.socket().exists() {
            assert!(Instant::now() < deadline, "no socket in 20 s");
            std::thread::sleep(Duration::from_millis(5));
        }
        s
    }

    /// The broker's word of itself, by its own program, beside whoever is connected.
    fn status(&self) -> Value {
        let out = Command::new(beside("theseus-lspd"))
            .arg("--config")
            .arg(self.config())
            .arg("--status")
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    }

    /// A daemon on the template, its model the stand-in at `base`, every secret from a file, and `[lsp]` on with this
    /// project's service.
    fn daemon(&self, base: &str) -> Served {
        let key = self.dir.path().join("key");
        std::fs::write(&key, "test-not-a-key").unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        let s = Served::start(
            |_| {},
            |t| {
                table(t, "model").insert("api_base".into(), base.into());
                for (_, p) in table(t, "providers").iter_mut() {
                    p.as_table_mut()
                        .unwrap()
                        .insert("api_base".into(), base.into());
                }
                for (_, v) in table(t, "secrets").iter_mut() {
                    *v = format!("file:{}", key.display()).into();
                }
                let root = self.root().display().to_string();
                table(t, "tools").insert("projects_dir".into(), root.clone().into());
                let lsp: toml::Table = toml::from_str(&format!(
                    "enabled = true\n[servers.ledger]\nextensions = [\"fake\"]\nroot = {root:?}\nconnect = {:?}\n",
                    self.socket().display().to_string()
                ))
                .unwrap();
                t.insert("lsp".into(), lsp.into());
            },
        );
        until(&s, "the model's key", |h| {
            h["secrets"]["state"]
                .as_str()
                .is_some_and(|x| x != "resolving")
        });
        s
    }
}

/// The broker's process, ended with the test.
struct Service(Child);

impl Service {
    /// SIGTERM, and how it ended.
    fn stop(mut self) -> std::process::ExitStatus {
        signal(self.0.id(), libc::SIGTERM);
        self.0.wait().unwrap()
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn signal(pid: u32, s: i32) {
    // SAFETY: plain integers: a process this test started and has not reaped.
    unsafe {
        libc::kill(pid as libc::pid_t, s);
    }
}

/// The daemon ended by the signal `how`.
fn end(s: Served, how: i32) {
    signal(s.daemon.id(), how);
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ended(s.daemon.id()) {
        assert!(Instant::now() < deadline, "the daemon ends");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Whether the process has ended (a zombie has).
fn ended(pid: u32) -> bool {
    let s = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok();
    let state = s.and_then(|s| s[s.rfind(')')? + 2..].chars().next());
    matches!(state, None | Some('Z') | Some('X'))
}

fn until(s: &Served, what: &str, ok: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let h = s.call("health", Value::Null).unwrap();
        if ok(&h) {
            return h;
        }
        assert!(
            Instant::now() < deadline,
            "no {what} in 20 s: {h}\n{}",
            s.log()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A model that asks where `total` is defined whenever it is told to look.
fn model() -> FakeModel {
    FakeModel::start(|prompt| {
        if prompt.contains("where is total defined") {
            vec![(
                "lsp_definition",
                json!({"path": "a.fake", "line": 2, "symbol": "total"}),
            )]
        } else {
            vec![]
        }
    })
}

/// One turn that asks it, and the results the model was given in it.
fn ask(s: &Served, model: &FakeModel) -> String {
    let before = model.requests().len();
    let session = s.call("session.open", json!({"label": "lsp"})).unwrap();
    let r = s
        .call(
            "turn.submit",
            json!({"session_id": session["session_id"], "input": "where is total defined?",
                "author": "test", "attachments": []}),
        )
        .unwrap();
    assert_eq!(r["stop_reason"], "no_tool_calls", "{r}\n{}", s.log());
    model.requests()[before..]
        .iter()
        .flat_map(|q| q["messages"].as_array().cloned().unwrap_or_default())
        .flat_map(|m| m["content"].as_array().cloned().unwrap_or_default())
        .filter(|b| b["type"] == "tool_result")
        .map(|b| b["content"].to_string())
        .collect()
}

#[test]
fn a_daemon_reaches_the_warm_server_and_so_does_the_next_one() {
    let project = Project::new();
    let service = project.service();
    let model = model();
    let s = project.daemon(&model.base);
    let h = s.call("health", Value::Null).unwrap();
    assert_eq!(h["lsp"][0]["state"], "not asked", "{}", h["lsp"]);
    assert_eq!(
        project.status()["requests"],
        0,
        "nothing asked at the start"
    );
    let got = ask(&s, &model);
    assert!(
        got.contains("a.fake:1:5") && got.contains("def total"),
        "{got}"
    );
    let h = s.call("health", Value::Null).unwrap();
    let server = &h["lsp"][0];
    assert_eq!(
        (&server["server"], &server["state"]),
        (&json!("ledger"), &json!("ready")),
        "{server}"
    );
    let first = project.status();
    assert_eq!(first["pid"], server["pid"], "{first}");
    assert!(first["requests"].as_u64() >= Some(1), "{first}");
    let pid = first["pid"].as_u64().unwrap() as u32;
    assert!(
        common::descendants(s.daemon.id())
            .iter()
            .all(|(p, _)| *p != pid),
        "the server is none of the daemon's"
    );

    // The daemon's end, by its stop and by a kill, leaves the server as it was; the next daemon reaches it warm.
    end(s, libc::SIGTERM);
    for how in [libc::SIGKILL, libc::SIGTERM] {
        let s = project.daemon(&model.base);
        let t0 = Instant::now();
        let got = ask(&s, &model);
        assert!(got.contains("def total"), "{got}");
        assert!(t0.elapsed() < Duration::from_secs(10), "no cold start");
        end(s, how);
    }
    let last = project.status();
    assert_eq!(last["pid"], first["pid"], "the same server throughout");
    assert_eq!(last["startedAtMs"], first["startedAtMs"]);
    assert!(!ended(pid));

    // The service's own stop is clean, and takes the server and the socket with it.
    assert!(service.stop().success());
    assert!(ended(pid) && !project.socket().exists());
}

#[test]
fn a_service_that_is_not_there_is_said_once_and_remembered() {
    let project = Project::new();
    let model = model();
    let s = project.daemon(&model.base);
    let address = project.socket().display().to_string();
    let got = ask(&s, &model);
    assert!(
        got.contains("the language server ledger is not there") && got.contains(&address),
        "{got}"
    );
    // The service comes up: this daemon does not ask again, and says since when it knows.
    let _service = project.service();
    let again = ask(&s, &model);
    assert!(again.contains("is not there"), "from memory: {again}");
    assert_eq!(project.status()["requests"], 0);
    let h = s.call("health", Value::Null).unwrap();
    let server = &h["lsp"][0];
    assert_eq!(server["state"], "absent", "{server}");
    assert!(server["since_ms"].as_u64() > Some(0), "{server}");
    let rows = s
        .call("ledger.tail", json!({"kind": "lsp.failed"}))
        .unwrap();
    assert_eq!(
        rows.to_string().matches("no such socket").count(),
        1,
        "{rows}"
    );
    // The next daemon finds it.
    drop(s);
    let s = project.daemon(&model.base);
    assert!(ask(&s, &model).contains("def total"));
}
