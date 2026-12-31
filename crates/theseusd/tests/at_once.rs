//! An answer at once (build 314), with the real `theseusd`, a DM place on the stand-in for Discord's REST API and a stand-in
//! model that thinks for as long as it is told:
//! - a message sent while the turn thinks is answered in the DM within seconds, as a reply to it, long before the thought
//!   ends; the turn goes on, and does not answer it again;
//! - a turn that ends without having read the message leaves it to a turn of its own, which knows the answer and, with
//!   nothing to add, posts nothing;
//! - each such answer has a footer of its own, once, and the turn's reply keeps its;
//! - an answer on its way outlives the turn, and a question that waits behind another one's turn is answered beside that;
//! - a question that comes in while a report's turn runs is answered for itself.

mod common;

use common::{table, Fixture, FAKE_OP};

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
    fn new(
        calls: impl Fn(&str) -> Vec<(&'static str, Value)> + Send + Sync + 'static,
    ) -> (Self, Daemon) {
        let model = FakeModel::start(calls);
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
        table(&mut t, "cockpit").insert("public_url".into(), "http://reef.example:7433".into());
        let discord = table(&mut t, "discord");
        discord.insert("enabled".into(), true.into());
        discord.insert("rest_proxy".into(), fake.addr.clone().into());
        discord.insert("gateway_proxy".into(), "ws://127.0.0.1:9".into());
        std::fs::write(path("config.toml"), toml::to_string(&t).unwrap()).unwrap();
        std::fs::write(
            path("state/bindings.toml"),
            format!(
                "guild_id = \"314159265358979323\"\n[[dm]]\nuser = \"{USER}\"\nname = \"zeroaltitude\"\nsteps = \"open\"\n"
            ),
        )
        .unwrap();
        let r = Self { dir, fake, model };
        let daemon = r.spawn();
        (r, daemon)
    }

    fn spawn(&self) -> Daemon {
        let log = std::fs::File::create(self.path("theseusd.log")).unwrap();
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
        d
    }

    fn session(&self) -> String {
        self.wait("the DM place bound", || {
            let h = self.call("health", Value::Null).ok()?;
            h["bindings"][0]["places"][0]["session_id"]
                .as_str()
                .map(str::to_string)
        })
    }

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

    fn posted(&self, text: &str) -> usize {
        (self.fake.messages(DM).iter())
            .filter(|m| m.content.contains(text))
            .count()
    }

    fn asked(&self, n: usize) {
        self.wait("the model's call", || {
            (self.model.requests().len() >= n).then_some(())
        });
    }

    fn rows(&self, kind: &str) -> Vec<Value> {
        let t = self.call("ledger.tail", json!({"n": 3000})).unwrap();
        (t["rows"].as_array().unwrap().iter())
            .filter(|r| r["kind"] == kind)
            .cloned()
            .collect()
    }

    /// Write `text` and wait for `answer` in the DM: how long it took.
    fn answered(&self, sid: &str, text: &str, answer: &str) -> Duration {
        let t0 = Instant::now();
        let said = self.say(sid, text);
        self.wait("the answer", || (self.posted(answer) > 0).then_some(()));
        let took = t0.elapsed();
        drop(said);
        took
    }
}

/// KEY. The turn thinks for 20 s with a call to make after it. His question is answered in the DM within seconds; the turn
/// takes it in at its boundary with that answer beneath it, and its own reply comes once.
#[test]
fn a_question_during_a_long_thought_is_answered_in_seconds() {
    let (r, _daemon) = Rig::new(|p| match p.contains("Chart the reef") {
        true => vec![("proc_run", json!({"argv": ["true"]}))],
        false => vec![],
    });
    r.model.think("Chart the reef", 20_000);
    r.model
        .answer_beside("Which boat", "DONE\nThe small one, with the red keel.");
    r.model.say("has read the answer", "The reef is charted.");
    let sid = r.session();
    let first = r.say(&sid, "Chart the reef");
    r.asked(1);
    let took = r.answered(&sid, "Which boat is it", "with the red keel");
    assert!(took < Duration::from_secs(10), "{took:?}");
    assert_eq!(r.model.requests().len(), 1, "while the turn still thinks");
    // Every surface that reads history has it too, under his message.
    let h = r
        .call("session.history", json!({"session_id": sid, "n": 5}))
        .unwrap();
    let last = h["nodes"].as_array().unwrap();
    let last: Vec<String> = last.iter().rev().take(2).map(Value::to_string).collect();
    assert!(last[0].contains("with the red keel"), "{h}");
    assert!(last[1].contains("Which boat is it"), "{h}");
    assert!(first.join().unwrap().is_ok());
    r.wait("the turn's own reply", || {
        (r.posted("The reef is charted.") > 0).then_some(())
    });
    let last = r.model.requests().last().unwrap()["messages"].to_string();
    assert!(
        last.contains("with the red keel"),
        "the turn reads what he read: {last}"
    );
    assert_eq!(r.posted("with the red keel"), 1);
    assert_eq!(r.rows("turn.answered_beside").len(), 1);
}

/// The answer ends with one small line that says what wrote it, that the turn still works, and where to look. The turn's
/// reply has the footer it always had.
#[test]
fn an_answer_beside_a_turn_has_a_footer_and_the_turns_reply_keeps_its_own() {
    let (r, _daemon) = Rig::new(|_| vec![]);
    r.model.think("Chart the reef", 6_000);
    r.model
        .answer_beside("Which boat", "DONE\nThe small one, with the red keel.");
    r.model
        .say("write only: Nothing to add.", "Nothing to add.");
    r.model.say("Chart the reef", "The reef is charted.");
    let sid = r.session();
    let first = r.say(&sid, "Chart the reef");
    r.asked(1);
    r.answered(&sid, "Which boat is it", "with the red keel");
    assert!(first.join().unwrap().is_ok());
    r.wait("the turn's own reply, settled", || {
        (r.posted("1 loop") > 0).then_some(())
    });
    let all = r.fake.messages(DM);
    let of = |t: &str| {
        let m = all.iter().find(|m| m.content.contains(t)).unwrap();
        m.content.lines().map(str::to_string).collect::<Vec<_>>()
    };
    let answer = of("with the red keel");
    assert_eq!(answer.len(), 2, "{answer:?}");
    let row = &r.rows("turn.answered_beside")[0]["data"];
    let (model, cost) = (row["model"].as_str().unwrap(), row["cost_usd"].as_f64());
    let cost = format!("${:.4}", cost.unwrap());
    let bits: Vec<&str> = answer[1].split(" · ").collect();
    assert!(bits[0].starts_with("-# "), "{answer:?}");
    assert_eq!(bits[1..3], [model, &cost], "{answer:?}");
    assert!(
        bits[3].starts_with("still working, ") && bits[3].ends_with("s so far"),
        "{answer:?}"
    );
    assert!(
        bits[4].starts_with("[inspect](<http://reef.example:7433/"),
        "{answer:?}"
    );
    assert_eq!(r.posted("still working"), 1);
    let reply = of("The reef is charted.");
    let own = reply.last().unwrap();
    assert!(
        own.starts_with("-# ") && own.contains("1 loop"),
        "{reply:?}"
    );
}

/// The turn's last call: it ends without having read his question. The question has a turn of its own that knows the answer
/// and has nothing to add: he gets one answer, and no empty reply after it.
#[test]
fn a_turn_of_its_own_with_nothing_to_add_posts_nothing() {
    let (r, _daemon) = Rig::new(|_| vec![]);
    r.model.think("Chart the reef", 9_000);
    r.model
        .answer_beside("Which boat", "DONE\nThe small one, with the red keel.");
    r.model
        .say("write only: Nothing to add.", "Nothing to add.");
    r.model.say("Chart the reef", "It is charted.");
    let sid = r.session();
    let first = r.say(&sid, "Chart the reef");
    r.asked(1);
    let second = r.say(&sid, "Which boat is it");
    r.wait("the answer", || {
        (r.posted("with the red keel") > 0).then_some(())
    });
    assert!(first.join().unwrap().is_ok());
    let own = second.join().unwrap().unwrap();
    assert_eq!(own["output"], "", "{own}");
    r.wait("the outbox empty", || {
        let h = r.call("health", Value::Null).ok()?;
        (h["bindings"][0]["outbox"]["pending"] == 0).then_some(())
    });
    assert_eq!(
        (r.posted("with the red keel"), r.posted("Nothing to add")),
        (1, 0)
    );
    assert_eq!(r.posted("It is charted."), 1);
    let last = r.fake.messages(DM).last().unwrap().content.clone();
    assert!(!last.starts_with("-#"), "no footer alone: {last}");
}

/// The turn ends while his question is being answered: the answer still comes, once, and his question's own turn knows it.
#[test]
fn an_answer_on_its_way_outlives_the_turn() {
    let (r, _daemon) = Rig::new(|_| vec![]);
    r.model.think("Chart the reef", 2_000);
    r.model.think("beside Which boat", 4_000);
    r.model
        .answer_beside("Which boat", "DONE\nThe small one, with the red keel.");
    r.model
        .say("write only: Nothing to add.", "Nothing to add.");
    let sid = r.session();
    let first = r.say(&sid, "Chart the reef");
    r.asked(1);
    let second = r.say(&sid, "Which boat is it");
    assert!(first.join().unwrap().is_ok());
    assert_eq!(r.posted("with the red keel"), 0, "the turn ended first");
    let own = second.join().unwrap().unwrap();
    assert_eq!(own["output"], "", "{own}");
    r.wait("the answer", || {
        (r.posted("with the red keel") > 0).then_some(())
    });
    assert_eq!(r.posted("with the red keel"), 1);
    assert_eq!(r.posted("still working"), 0, "the turn had ended by then");
    assert_eq!((r.model.besides().len(), r.model.requests().len()), (1, 2));
}

/// Two questions, and the turn ends with neither answered: one has a turn of its own, which thinks for long, and the other,
/// which waits for that turn, is answered beside it.
#[test]
fn a_question_behind_another_questions_turn_is_answered_beside_that_one() {
    let (r, _daemon) = Rig::new(|_| vec![]);
    r.model.think("Chart the reef", 3_000);
    let sid = r.session();
    let _first = r.say(&sid, "Chart the reef");
    r.asked(1);
    let _questions = [
        r.say(&sid, "Which boat is it"),
        r.say(&sid, "Why is there a standing order"),
    ];
    // With no words from the calls beside it, both are left to a turn.
    r.wait("the calls beside it", || {
        (r.model.besides().len() == 2).then_some(())
    });
    for of in ["Which boat", "standing order"] {
        r.model.think(of, 25_000);
        r.model.answer_beside(of, "DONE\nIt is for the night pump.");
    }
    r.asked(2);
    let t0 = Instant::now();
    r.wait("the answer", || {
        (r.posted("for the night pump") > 0).then_some(())
    });
    assert!(t0.elapsed() < Duration::from_secs(10), "{:?}", t0.elapsed());
    assert_eq!(r.model.requests().len(), 2, "while that turn still thinks");
}

/// His question comes in while the turn reads what a job came to: the answer is for the question.
#[test]
fn a_question_that_comes_with_a_report_is_answered_for_itself() {
    let (r, _daemon) = Rig::new(|p| match p.contains("Start the pump") {
        true => vec![(
            "proc_run",
            json!({"argv": ["sleep", "4"], "background": true}),
        )],
        false => vec![],
    });
    r.model.think("Background result for your earlier", 12_000);
    r.model
        .say("Background result for your earlier", "The pump has run.");
    r.model.answer_beside(
        "standing order",
        "DONE\nThe standing order is for the night pump.",
    );
    let sid = r.session();
    assert!(r.say(&sid, "Start the pump").join().unwrap().is_ok());
    r.wait("the report's turn", || {
        let q = r.model.requests();
        q.last()?["messages"]
            .to_string()
            .contains("Background result")
            .then_some(())
    });
    let took = r.answered(&sid, "Why is there a standing order", "for the night pump");
    assert!(took < Duration::from_secs(9), "{took:?}");
    assert_eq!(
        r.posted("The pump has run."),
        0,
        "before the report's words"
    );
}
