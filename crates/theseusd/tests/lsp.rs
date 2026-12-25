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
    // The service comes up: within the minute this daemon answers from memory, and says since when it knows.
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

// ---------------------------------------------------------------------------------------------------------------------
// Issue 144: every checkout of a served repository, edited files included; and the hub.

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.test",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A daemon on the template, its model the stand-in at `base`, with `lsp` as its `[lsp]` table and `projects` as its
/// projects folder.
fn daemon_with(dir: &Path, base: &str, projects: &Path, lsp: &str) -> Served {
    let key = dir.join("key");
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
            let root = projects.display().to_string();
            table(t, "tools").insert("projects_dir".into(), root.into());
            let lsp: toml::Table = toml::from_str(lsp).unwrap();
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

/// One turn with `input`, in a session of its own, and the tool results the model was given in it.
fn ask_with(s: &Served, model: &FakeModel, input: &str) -> String {
    let before = model.requests().len();
    let label = format!("lsp {before} {}", input.len());
    let session = s.call("session.open", json!({"label": label})).unwrap();
    let r = s
        .call(
            "turn.submit",
            json!({"session_id": session["session_id"], "input": input, "author": "test", "attachments": []}),
        )
        .unwrap();
    assert_eq!(r["stop_reason"], "no_tool_calls", "{r}\n{}", s.log());
    // Only this turn's own result: the newest tool result of its last request (recall may carry an earlier session's
    // results into the request too).
    let reqs = model.requests();
    let last = reqs[before..].last().cloned().unwrap_or_default();
    last["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|m| m["content"].as_array().cloned().unwrap_or_default())
        .filter(|b| b["type"] == "tool_result")
        .map(|b| b["content"].to_string())
        .next_back()
        .unwrap_or_default()
}

/// `projects/served`, a git repository served by the real broker before the fake, and its worktrees `lane` (`b` uses
/// `total` twice, `c` is new) and `other` (`d` is new), which no config names: the projects folder, the served root, the
/// broker's socket, and its service.
fn served_with_lanes(base: &Path) -> (PathBuf, PathBuf, PathBuf, Service) {
    let w = base.join("projects");
    let served = w.join("served");
    std::fs::create_dir_all(&served).unwrap();
    std::fs::write(served.join("a.fake"), "def total\nlet x = total\n").unwrap();
    std::fs::write(served.join("b.fake"), "use total here\n").unwrap();
    git(&served, &["init", "-q"]);
    git(&served, &["add", "."]);
    git(&served, &["commit", "-q", "-m", "first"]);
    for name in ["lane", "other"] {
        git(
            &served,
            &[
                "worktree",
                "add",
                "-q",
                w.join(name).to_str().unwrap(),
                "-b",
                name,
            ],
        );
    }
    std::fs::write(w.join("lane/b.fake"), "use total here, and total there\n").unwrap();
    std::fs::write(w.join("lane/c.fake"), "total in lane\n").unwrap();
    std::fs::write(w.join("other/d.fake"), "total in other\n").unwrap();
    let socket = base.join("run/served.sock");
    let config = base.join("served.toml");
    std::fs::write(
        &config,
        format!(
            "command = [{:?}]\nroot = {:?}\nsocket = {:?}\nlanguages = [\"fake\"]\nstop_grace_secs = 2\n",
            beside("theseus-lsp-fake").display().to_string(),
            served.display().to_string(),
            socket.display().to_string()
        ),
    )
    .unwrap();
    let child = Command::new(beside("theseus-lspd"))
        .arg("--config")
        .arg(&config)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let service = Service(child);
    let deadline = Instant::now() + Duration::from_secs(20);
    while !socket.exists() {
        assert!(Instant::now() < deadline, "no socket in 20 s");
        std::thread::sleep(Duration::from_millis(5));
    }
    (w, served, socket, service)
}

/// The real broker before the fake on a git repository, and two worktrees no config names. Each lane's question sees its
/// own changed and new files, at its own paths, and none of the other's; the served checkout's sees main; an edit in a
/// lane gets the errors of its own text.
#[test]
fn every_checkout_of_a_served_repository_is_answered_with_its_own_files() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let (w, served, socket, _service) = served_with_lanes(&base);
    let (lane, other) = (w.join("lane"), w.join("other"));
    let (l2, o2, s2, edited) = (lane.clone(), other, served.clone(), lane.join("a.fake"));
    let model = FakeModel::start(move |prompt| {
        let at = |p: &Path| {
            vec![(
                "lsp_references",
                json!({"path": p.join("a.fake"), "line": 1, "symbol": "total"}),
            )]
        };
        if prompt.contains("uses in the lane") {
            at(&l2)
        } else if prompt.contains("uses in the other") {
            at(&o2)
        } else if prompt.contains("uses on main") {
            at(&s2)
        } else if prompt.contains("break the lane") {
            vec![(
                "fs_edit",
                json!({"path": edited, "old_string": "let x = total", "new_string": "let x = total\nERROR now"}),
            )]
        } else {
            vec![]
        }
    });
    let lsp = format!(
        // `rs` too: a checkout is laid over a Rust server alone (review r1, S1).
        "enabled = true\n[servers.served]\nextensions = [\"fake\", \"rs\"]\nroot = {:?}\nconnect = {:?}\n",
        served.display().to_string(),
        socket.display().to_string()
    );
    let s = daemon_with(&base, &model.base, &w, &lsp);
    let got = ask_with(&s, &model, "the uses in the lane");
    for want in ["lane/b.fake", "lane/c.fake", "laid over it"] {
        assert!(got.contains(want), "{want}: {got}");
    }
    assert!(
        !got.contains("d.fake") && !got.contains("/served/"),
        "{got}"
    );
    let got = ask_with(&s, &model, "the uses in the other");
    assert!(got.contains("other/d.fake"), "{got}");
    assert!(!got.contains("c.fake") && !got.contains("/lane/"), "{got}");
    let got = ask_with(&s, &model, "the uses on main");
    for not in ["c.fake", "d.fake", "/lane/", "/other/", "there"] {
        assert!(!got.contains(not), "{not}: {got}");
    }
    let got = ask_with(&s, &model, "break the lane");
    assert!(
        got.contains("Errors after this edit") && got.contains("planted error"),
        "{got}\n{}",
        s.log()
    );
    assert!(!got.contains("no error reports"), "{got}");
    // Nothing of a lane was written in the served checkout.
    assert_eq!(
        std::fs::read_to_string(served.join("b.fake")).unwrap(),
        "use total here\n"
    );
    assert!(!served.join("c.fake").exists());
}

/// The hub, as its service runs it, serving `w`, with the fake as its Rust server: its service, socket and file.
fn hub_up(base: &Path, w: &Path) -> (Service, PathBuf, PathBuf) {
    let hub_socket = base.join("run/hub.sock");
    let hub_cfg = base.join("hub.toml");
    std::fs::write(
        &hub_cfg,
        format!(
            "socket = {:?}\nserves = [{:?}]\nmemory_budget_mib = 1000\nidle_secs = 2\nlook_secs = 1\n\
             launch = \"direct\"\nlspd = {:?}\n[languages.rust]\ncommand = [{:?}]\nmemory_max_mib = 100\n\
             [languages.rust.settings.rust-analyzer]\ncargo.buildScripts.enable = false\nprocMacro.enable = false\n\
             checkOnSave = false\nfiles.watcher = \"client\"\n",
            hub_socket.display().to_string(),
            w.display().to_string(),
            beside("theseus-lspd").display().to_string(),
            beside("theseus-lsp-fake").display().to_string(),
        ),
    )
    .unwrap();
    let child = Command::new(beside("theseus-lspd"))
        .args(["--hub", "--config"])
        .arg(&hub_cfg)
        .env("HOME", base)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let hub = Service(child);
    let deadline = Instant::now() + Duration::from_secs(20);
    while !hub_socket.exists() {
        assert!(Instant::now() < deadline, "no hub socket in 20 s");
        std::thread::sleep(Duration::from_millis(5));
    }
    (hub, hub_socket, hub_cfg)
}

/// The hub's word of itself, by its own program.
fn hub_status_of(cfg: &Path, home: &Path) -> Value {
    let out = Command::new(beside("theseus-lspd"))
        .args(["--hub", "--status", "--config"])
        .arg(cfg)
        .env("HOME", home)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    serde_json::from_slice(&out.stdout).unwrap()
}

/// The hub, as its service runs it: a file no entry covers gets a server for its workspace at the first question, started
/// by the hub (never by the daemon), listed by health; one idle past the hub's limit is stopped, and the next question
/// starts it again; a folder the hub does not serve is refused once and remembered.
#[test]
fn the_hub_starts_a_server_for_a_workspace_and_stops_it_when_it_idles() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let (w, out) = (base.join("projects"), base.join("elsewhere"));
    let game = w.join("game");
    std::fs::create_dir_all(game.join("src")).unwrap();
    std::fs::create_dir_all(out.join("src")).unwrap();
    std::fs::write(game.join("Cargo.toml"), "[workspace]\n").unwrap();
    std::fs::write(game.join("src/a.rs"), "def total\nlet x = total\n").unwrap();
    std::fs::write(out.join("Cargo.toml"), "[package]\nname = \"o\"\n").unwrap();
    std::fs::write(out.join("src/o.rs"), "def total\n").unwrap();
    let (hub, hub_socket, hub_cfg) = hub_up(&base, &w);
    let hub_status = || hub_status_of(&hub_cfg, &base);
    assert_eq!(
        hub_status()["brokers"],
        json!([]),
        "nothing started before a question"
    );
    let (a, o) = (game.join("src/a.rs"), out.join("src/o.rs"));
    let model = FakeModel::start(move |prompt| {
        if prompt.contains("where is total in the game") {
            vec![(
                "lsp_definition",
                json!({"path": a, "line": 2, "symbol": "total"}),
            )]
        } else if prompt.contains("where is total elsewhere") {
            vec![(
                "lsp_definition",
                json!({"path": o, "line": 1, "symbol": "total"}),
            )]
        } else {
            vec![]
        }
    });
    let lsp = format!(
        "enabled = true\nhub = {:?}\n",
        hub_socket.display().to_string()
    );
    let s = daemon_with(&base, &model.base, &base, &lsp);
    let h = s.call("health", Value::Null).unwrap();
    assert!(h["lsp"].to_string().contains("\"hub\""), "{}", h["lsp"]);
    let got = ask_with(&s, &model, "where is total in the game");
    assert!(
        got.contains("a.rs:1:5") && got.contains("def total"),
        "{got}\n{}",
        s.log()
    );
    let st = hub_status();
    let brokers = st["brokers"].as_array().unwrap().clone();
    assert_eq!(brokers.len(), 1, "{st}");
    assert_eq!(brokers[0]["root"], json!(game), "{st}");
    let pid = brokers[0]["socket"].clone();
    let h = s.call("health", Value::Null).unwrap();
    let servers = h["lsp"].to_string();
    assert!(
        servers.contains(&format!("hub:rust:{}", game.display())) && servers.contains("reachable"),
        "{servers}"
    );
    // None of it is the daemon's: the hub started the broker, and the broker the server.
    assert!(
        common::descendants(s.daemon.id())
            .iter()
            .all(|(_, cmd)| !cmd.contains("theseus-lsp")),
        "the daemon started no server"
    );
    // Idle past the limit: stopped by the hub. The next question starts it again.
    let deadline = Instant::now() + Duration::from_secs(20);
    while !hub_status()["brokers"].as_array().unwrap().is_empty() {
        assert!(Instant::now() < deadline, "the idle broker is stopped");
        std::thread::sleep(Duration::from_millis(100));
    }
    let got = ask_with(&s, &model, "where is total in the game");
    assert!(
        got.contains("def total"),
        "started again: {got}\n{}",
        s.log()
    );
    assert_eq!(hub_status()["brokers"][0]["socket"], pid);
    // A folder the hub does not serve: refused, and remembered.
    let got = ask_with(&s, &model, "where is total elsewhere");
    assert!(got.contains("not a folder this hub serves"), "{got}");
    let again = ask_with(&s, &model, "where is total elsewhere");
    assert!(
        again.contains("asks the hub for it again when the hub's settings have changed"),
        "{again}"
    );
    assert_eq!(hub_status()["brokers"].as_array().unwrap().len(), 1);
    // The hub's own stop takes its brokers with it.
    drop(s);
    let socket = PathBuf::from(pid.as_str().unwrap());
    assert!(hub.stop().success());
    assert!(!socket.exists(), "its broker is gone with it");
}

// ---------------------------------------------------------------------------------------------------------------------
// Issue 145: the hub as deployed. Its brokers started as units from the documented place, under the hidden list; a
// broker that cannot start said at once.

/// A hub serving `w` from the scratch home `base`, as the operator's page lays it out: its broker binary at
/// `~/.local/lib/theseus-lsp/theseus-lspd` (a copy of this build's), the fake as its Rust server under
/// `~/.local/share/theseus-lsp` (both folders it never serves), and a Python server that is not there. `launch` and
/// `more` are lines of its file; `env` the hub's environment beyond `HOME`.
fn hub_deployed(
    base: &Path,
    w: &Path,
    more: &str,
    env: &[(&str, &str)],
) -> (Service, PathBuf, PathBuf) {
    let lib = base.join(".local/lib/theseus-lsp");
    let share = base.join(".local/share/theseus-lsp/fake");
    for d in [&lib, &share, &base.join(".aws")] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::copy(beside("theseus-lspd"), lib.join("theseus-lspd")).unwrap();
    std::fs::write(lib.join("served-checkout.sh"), "#!/bin/sh\n").unwrap();
    std::fs::copy(beside("theseus-lsp-fake"), share.join("theseus-lsp-fake")).unwrap();
    std::fs::write(base.join(".aws/credentials"), "not a key\n").unwrap();
    let hub_socket = base.join("run/hub.sock");
    let hub_cfg = base.join("hub.toml");
    std::fs::write(
        &hub_cfg,
        format!(
            "socket = {:?}\nserves = [{:?}]\nmemory_budget_mib = 1000\nidle_secs = 30\nlook_secs = 1\n\
             lspd = \"~/.local/lib/theseus-lsp/theseus-lspd\"\n{more}\n\
             [languages.rust]\ncommand = [\"~/.local/share/theseus-lsp/fake/theseus-lsp-fake\"]\nmemory_max_mib = 100\n\
             [languages.rust.settings.rust-analyzer]\ncargo.buildScripts.enable = false\nprocMacro.enable = false\n\
             checkOnSave = false\nfiles.watcher = \"client\"\n\
             [languages.python]\ncommand = [\"/nowhere/bin/ty\", \"server\"]\nmemory_max_mib = 100\n",
            hub_socket.display().to_string(),
            w.display().to_string(),
        ),
    )
    .unwrap();
    let mut c = Command::new(lib.join("theseus-lspd"));
    c.args(["--hub", "--config"])
        .arg(&hub_cfg)
        .env("HOME", base)
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    for (k, v) in env {
        c.env(k, v);
    }
    let hub = Service(c.spawn().unwrap());
    let deadline = Instant::now() + Duration::from_secs(20);
    while !hub_socket.exists() {
        assert!(Instant::now() < deadline, "no hub socket in 20 s");
        std::thread::sleep(Duration::from_millis(5));
    }
    (hub, hub_socket, hub_cfg)
}

/// A workspace for each language under `w`: a Cargo project and a Python one.
fn two_workspaces(w: &Path) -> (PathBuf, PathBuf) {
    let (game, py) = (w.join("game"), w.join("py"));
    std::fs::create_dir_all(game.join("src")).unwrap();
    std::fs::create_dir_all(&py).unwrap();
    std::fs::write(game.join("Cargo.toml"), "[workspace]\n").unwrap();
    std::fs::write(game.join("src/a.rs"), "def total\nlet x = total\n").unwrap();
    std::fs::write(py.join("pyproject.toml"), "").unwrap();
    std::fs::write(py.join("m.py"), "def total\n").unwrap();
    (game.join("src/a.rs"), py.join("m.py"))
}

/// The model's two questions: the Rust workspace's and the Python one's.
fn two_questions(a: PathBuf, m: PathBuf) -> FakeModel {
    FakeModel::start(move |prompt| {
        let at = |p: &PathBuf, line: u32| {
            vec![(
                "lsp_definition",
                json!({"path": p, "line": line, "symbol": "total"}),
            )]
        };
        if prompt.contains("where is total in the game") {
            at(&a, 2)
        } else if prompt.contains("where is total in the py") {
            at(&m, 1)
        } else {
            vec![]
        }
    })
}

/// A broker whose server cannot start (issue 145): the call gets how it ended at once, not \"the hub is not there\" after
/// the client's bound; health shows that workspace failed and the hub reachable; the hub forgets it; another
/// workspace's broker is untouched.
#[test]
fn a_hubs_broker_that_cannot_start_is_said_at_once_and_is_that_workspaces_alone() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let w = base.join("projects");
    let (a, m) = two_workspaces(&w);
    let (hub, hub_socket, hub_cfg) = hub_deployed(&base, &w, "launch = \"direct\"", &[]);
    let model = two_questions(a, m);
    let lsp = format!(
        "enabled = true\nhub = {:?}\n",
        hub_socket.display().to_string()
    );
    let s = daemon_with(&base, &model.base, &base, &lsp);
    let got = ask_with(&s, &model, "where is total in the game");
    assert!(got.contains("def total"), "{got}\n{}", s.log());
    let t = Instant::now();
    let got = ask_with(&s, &model, "where is total in the py");
    assert!(t.elapsed() < Duration::from_secs(20), "{:?}", t.elapsed());
    for want in [
        "did not start",
        "exited with status",
        "/nowhere/bin/ty",
        "asks the hub for it again",
    ] {
        assert!(got.contains(want), "{want}: {got}");
    }
    assert!(!got.contains("is not there"), "{got}");
    let h = s.call("health", Value::Null).unwrap();
    let servers = h["lsp"].as_array().cloned().unwrap_or_default();
    let state = |name: &str| {
        servers
            .iter()
            .find(|x| x["server"].as_str().is_some_and(|n| n.starts_with(name)))
            .map(|x| x["state"].clone())
            .unwrap_or_default()
    };
    assert_eq!(state("hub:python:"), json!("failed"), "{servers:?}");
    assert_eq!(state("hub"), json!("reachable"), "{servers:?}");
    let st = hub_status_of(&hub_cfg, &base);
    let brokers = st["brokers"].as_array().unwrap();
    assert_eq!(brokers.len(), 1, "the failed one is forgotten: {st}");
    assert_eq!(brokers[0]["language"], "rust", "{st}");
    drop(s);
    assert!(hub.stop().success());
}

/// The hub as deployed (issue 145): its brokers are transient units of the user's service manager, started from the
/// documented place, in a user namespace of their own and seeing nothing the hub hides but what each must read; one
/// that cannot start is said at once with its unit's end. Needs a user service manager, so it is run by hand with
/// `THESEUS_TEST_USER_RUNTIME=/run/user/<uid>` (and `THESEUS_TEST_UNIT_PREFIX`, for the units' names):
/// `scripts/routine-test.sh -p theseusd --run-ignored only -E 'test(=the_hub_starts_its_brokers_as_units_from_the_documented_place)'`.
#[test]
#[ignore = "needs a user service manager: THESEUS_TEST_USER_RUNTIME, run by hand"]
fn the_hub_starts_its_brokers_as_units_from_the_documented_place() {
    let run = std::env::var("THESEUS_TEST_USER_RUNTIME")
        .expect("THESEUS_TEST_USER_RUNTIME=/run/user/<uid>");
    let prefix =
        std::env::var("THESEUS_TEST_UNIT_PREFIX").unwrap_or_else(|_| "theseus-test-hub-".into());
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let w = base.join("projects");
    let (a, m) = two_workspaces(&w);
    let more = format!("launch = \"systemd\"\nunit_prefix = {prefix:?}");
    let (hub, hub_socket, hub_cfg) = hub_deployed(&base, &w, &more, &[("XDG_RUNTIME_DIR", &run)]);
    let model = two_questions(a, m);
    let lsp = format!(
        "enabled = true\nhub = {:?}\n",
        hub_socket.display().to_string()
    );
    let s = daemon_with(&base, &model.base, &base, &lsp);
    let got = ask_with(&s, &model, "where is total in the game");
    assert!(
        got.contains("def total"),
        "the unit's broker answers: {got}\n{}",
        s.log()
    );
    let st = hub_status_of(&hub_cfg, &base);
    let name = st["brokers"][0]["name"].as_str().unwrap().to_string();
    let unit = format!("{prefix}{name}.service");
    let show = Command::new("systemctl")
        .args([
            "--user",
            "show",
            "-p",
            "PrivateUsers,InaccessiblePaths,ActiveState",
            &unit,
        ])
        .env("XDG_RUNTIME_DIR", &run)
        .output()
        .unwrap();
    let props = String::from_utf8_lossy(&show.stdout).to_string();
    assert!(
        props.contains("PrivateUsers=yes") && props.contains("ActiveState=active"),
        "{props}"
    );
    for hidden in [".aws", ".local/lib/theseus-lsp/served-checkout.sh"] {
        assert!(
            props.contains(&base.join(hidden).display().to_string()),
            "{hidden}: {props}"
        );
    }
    // Nothing on its list is the broker's binary or its server, or a folder that holds either.
    let listed: Vec<PathBuf> = props
        .lines()
        .filter_map(|l| l.strip_prefix("InaccessiblePaths="))
        .flat_map(str::split_whitespace)
        .map(|t| PathBuf::from(t.trim_start_matches('-')))
        .collect();
    for seen in [
        ".local/lib/theseus-lsp/theseus-lspd",
        ".local/share/theseus-lsp/fake/theseus-lsp-fake",
    ] {
        let p = base.join(seen);
        assert!(!listed.iter().any(|x| p.starts_with(x)), "{seen}: {props}");
    }
    let t = Instant::now();
    let got = ask_with(&s, &model, "where is total in the py");
    assert!(t.elapsed() < Duration::from_secs(20), "{:?}", t.elapsed());
    for want in ["did not start", "its unit", "/nowhere/bin/ty"] {
        assert!(got.contains(want), "{want}: {got}");
    }
    drop(s);
    assert!(hub.stop().success());
    let left = Command::new("systemctl")
        .args([
            "--user",
            "list-units",
            "--all",
            "--no-legend",
            &format!("{prefix}*"),
        ])
        .env("XDG_RUNTIME_DIR", &run)
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&left.stdout).trim().is_empty(),
        "the hub's stop takes its units: {left:?}"
    );
}
