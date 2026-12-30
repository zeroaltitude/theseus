//! No tool call holds the conversation (build 314), with the real `theseusd`: a DM place on the stand-in for Discord's REST
//! API, a stand-in model, and the real fake MCP server (`theseus-sim fake-mcp`), whose `sleep` is a call of the daemon's
//! own process that takes as long as it is told.
//! - a message sent while the call runs is answered in seconds, in the DM; the call goes on, and its result arrives once,
//!   in a later turn of its own;
//! - `kill -9` while the call goes on: the restarted daemon says so in the conversation, once, and does not make it again;
//! - a stop reaches a call that goes on after its turn has ended.

mod common;

use common::{sim_bin, table, Fixture, FAKE_OP};

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::model::FakeModel;
use common::Daemon;
use serde_json::{json, Value};
use theseus_sim::fake_discord::FakeDiscord;

const USER: u64 = 271_828_182_845_904_523;
/// The fake's DM channel with `USER`.
const DM: u64 = USER + 1;
const LONG: &str = "Measure the tide";
const ASIDE: &str = "Which pier is it";
const ANSWER: &str = "Pier four, and the tide is still being measured.";
const TOLD: &str = "the call's end was read";

struct Rig {
    dir: tempfile::TempDir,
    fake: Arc<FakeDiscord>,
    model: FakeModel,
}

impl Fixture for Rig {
    fn dir(&self) -> &std::path::Path {
        self.dir.path()
    }
}

impl Rig {
    /// A daemon whose model makes one `sleep` of `ms` when it is asked to measure.
    fn new(ms: u64) -> Self {
        let model = FakeModel::start(move |prompt| match prompt.contains(LONG) {
            true => vec![("mcp__fake__sleep", json!({ "ms": ms }))],
            false => vec![],
        });
        model.say(ASIDE, ANSWER);
        model.say("Background result for your earlier", TOLD);
        let fake = FakeDiscord::start();
        let dir = tempfile::tempdir().unwrap();
        let path = |p: &str| dir.path().join(p);
        for d in ["bin", "projects", "state"] {
            std::fs::create_dir_all(path(d)).unwrap();
        }
        std::fs::write(path("bin/op"), FAKE_OP).unwrap();
        std::fs::set_permissions(path("bin/op"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let theseusd = PathBuf::from(env!("CARGO_BIN_EXE_theseusd"));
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
        // The bound of a call nobody interrupts, far off: what lets go here is the message.
        table(&mut t, "tools").insert("proc_sync_secs".into(), 60.into());
        let discord = table(&mut t, "discord");
        discord.insert("enabled".into(), true.into());
        discord.insert("rest_proxy".into(), fake.addr.clone().into());
        discord.insert("gateway_proxy".into(), "ws://127.0.0.1:9".into());
        let server = table(table(table(&mut t, "mcp"), "servers"), "fake");
        let command = vec![sim_bin().display().to_string(), "fake-mcp".into()];
        server.insert("command".into(), command.into());
        server.insert("call_timeout_secs".into(), 90.into());
        std::fs::write(path("config.toml"), toml::to_string(&t).unwrap()).unwrap();
        std::fs::write(
            path("state/bindings.toml"),
            format!(
                "guild_id = \"314159265358979323\"\n[[dm]]\nuser = \"{USER}\"\nname = \"zeroaltitude\"\nsteps = \"open\"\n"
            ),
        )
        .unwrap();
        Self { dir, fake, model }
    }

    fn spawn(&self) -> Daemon {
        let log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.path("theseusd.log"))
            .unwrap();
        let path = std::env::var("PATH").unwrap_or_default();
        let d = Daemon::spawn(
            std::process::Command::new(env!("CARGO_BIN_EXE_theseusd"))
                .arg("--config")
                .arg(self.path("config.toml"))
                .arg("--state-dir")
                .arg(self.path("state"))
                .arg("--socket")
                .arg(self.path("sock"))
                .env("PATH", format!("{}:{path}", self.path("bin").display()))
                .env("OP_SERVICE_ACCOUNT_TOKEN", "test-not-a-token")
                .env("THESEUS_TEST_OPEN_AT_BIND", "1")
                .env_remove("THESEUS_OP_TOKEN_FILE")
                .env_remove("THESEUS_CONFIG")
                .env_remove("THESEUS_STATE_DIR")
                .env_remove("THESEUS_SOCKET")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(log),
        );
        self.wait("the socket", || self.call("health", Value::Null).ok());
        self.wait("the MCP server", || {
            let h = self.call("health", Value::Null).ok()?;
            (h["mcp"][0]["state"] == "ready").then_some(())
        });
        d
    }

    /// The DM place's session, once the binding has bound it.
    fn session(&self) -> String {
        self.wait("the DM place bound", || {
            let h = self.call("health", Value::Null).ok()?;
            h["bindings"][0]["places"][0]["session_id"]
                .as_str()
                .map(str::to_string)
        })
    }

    /// Say `text` in the DM, on a thread of its own: the request ends with its turn.
    fn say(&self, sid: &str, text: &str) -> std::thread::JoinHandle<Result<Value, Value>> {
        let (sock, sid, text) = (self.sock(), sid.to_string(), text.to_string());
        std::thread::spawn(move || {
            common::rpc::call(
                &sock,
                "turn.submit",
                json!({"session_id": sid, "input": text, "author": "test", "attachments": []}),
            )
        })
    }

    fn rows(&self, kind: &str) -> Vec<Value> {
        let t = self.call("ledger.tail", json!({"n": 3000})).unwrap();
        (t["rows"].as_array().unwrap().iter())
            .filter(|r| r["kind"] == kind)
            .cloned()
            .collect()
    }

    /// How many `sleep`s were ever sent to the server.
    fn sent(&self) -> usize {
        (self.rows("action.dispatched").iter())
            .filter(|r| r.to_string().contains("mcp:fake/sleep"))
            .count()
    }

    /// The DM's messages that hold `text`.
    fn posted(&self, text: &str) -> usize {
        (self.fake.messages(DM).iter())
            .filter(|m| m.content.contains(text))
            .count()
    }

    fn behind(&self) -> u64 {
        self.call("health", Value::Null).unwrap()["kernel"]["calls_behind"]
            .as_u64()
            .unwrap_or(0)
    }

    /// The call has been sent.
    fn started(&self) {
        self.wait("the call to start", || (self.sent() == 1).then_some(()));
    }

    /// The bodies of the model's requests that hold `text`.
    fn asked_with(&self, text: &str) -> usize {
        (self.model.requests().iter())
            .filter(|r| r["messages"].to_string().contains(text))
            .count()
    }
}

/// KEY. The owner's DM while a call of the daemon's own process runs: his message is answered in seconds, the call is not
/// cancelled, and what it came to is read once, in a turn it wakes.
#[test]
fn a_message_is_answered_while_a_long_call_runs_and_its_result_arrives_once() {
    let r = Rig::new(25_000);
    let _daemon = r.spawn();
    let sid = r.session();
    let t0 = Instant::now();
    let first = r.say(&sid, LONG);
    r.started();
    let asked = Instant::now();
    let second = r.say(&sid, ASIDE);
    r.wait("the answer in the DM", || {
        (r.posted(ANSWER) > 0).then_some(())
    });
    let answered = asked.elapsed();
    assert!(
        t0.elapsed() < Duration::from_secs(20) && r.behind() == 1,
        "answered {answered:?} after it was asked, while the call still ran ({} behind)",
        r.behind()
    );
    assert!(first.join().unwrap().is_ok() && second.join().unwrap().is_ok());
    // The turn is over, and the place is free: another message has a turn of its own.
    let again = r.say(&sid, "And the tide table?").join().unwrap();
    assert!(again.is_ok(), "{again:?}");
    assert_eq!(r.behind(), 1, "and the call goes on");
    // Its end, by itself.
    r.wait("the late result's turn", || {
        (r.posted(TOLD) > 0).then_some(())
    });
    assert_eq!(r.rows("tool.late_result").len(), 1);
    assert_eq!((r.sent(), r.behind()), (1, 0), "sent once, and over");
    assert!(r.asked_with("slept 25000 ms") > 0, "with what it said");
    assert_eq!(r.posted(ANSWER), 1);
    assert_eq!(r.posted(TOLD), 1, "told once");
}

/// A daemon that dies under a call that goes on: the next one says in the conversation that nobody knows how far it came,
/// at its start and not at the call's deadline, and never makes the call again.
#[test]
fn a_restart_says_what_became_of_a_call_that_went_on() {
    let r = Rig::new(60_000);
    let daemon = r.spawn();
    let sid = r.session();
    let first = r.say(&sid, LONG);
    r.started();
    let second = r.say(&sid, ASIDE);
    r.wait("the answer in the DM", || {
        (r.posted(ANSWER) > 0).then_some(())
    });
    assert!(first.join().unwrap().is_ok() && second.join().unwrap().is_ok());
    // `kill -9`, and reaped.
    drop(daemon);
    let _daemon = r.spawn();
    let t0 = Instant::now();
    r.wait("the late result's turn", || {
        (r.posted(TOLD) > 0).then_some(())
    });
    assert!(t0.elapsed() < Duration::from_secs(30), "{:?}", t0.elapsed());
    assert!(r.asked_with("The harness restarted while this call was running") > 0);
    assert_eq!(r.rows("tool.late_result").len(), 1);
    assert_eq!((r.sent(), r.behind()), (1, 0), "never made again");
}

/// A stop after the turn has ended: it reaches the call that goes on, and the next turn reads that it was stopped.
#[test]
fn a_stop_ends_a_call_that_went_on() {
    let r = Rig::new(60_000);
    let _daemon = r.spawn();
    let sid = r.session();
    let first = r.say(&sid, LONG);
    r.started();
    let second = r.say(&sid, ASIDE);
    r.wait("the answer in the DM", || {
        (r.posted(ANSWER) > 0).then_some(())
    });
    assert!(first.join().unwrap().is_ok() && second.join().unwrap().is_ok());
    assert_eq!(r.behind(), 1);
    let row = (r.rows("action.dispatched").into_iter())
        .find(|r| r.to_string().contains("mcp:fake/sleep"));
    let exec = row.unwrap()["data"]["execution_id"].clone();
    let ask = json!({"execution_id": exec, "author": "test"});
    let stopped = r.call("execution.stop", ask).unwrap();
    assert!(stopped.to_string().contains("sleep"), "{stopped}");
    r.wait("the call's end", || (r.behind() == 0).then_some(()));
    let next = r.say(&sid, "What came of it?").join().unwrap();
    assert!(next.is_ok(), "{next:?}");
    assert!(r.asked_with("stopped by") > 0);
    assert_eq!(r.rows("tool.late_result").len(), 1);
}
