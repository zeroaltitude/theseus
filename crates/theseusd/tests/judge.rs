//! The judge in a real daemon (M5 23a): `loop.v3` at a turn's stop, with the real
//! `theseusd`, a stand-in for the Messages API, and the fake Jev.
//! - a start with the judge enabled and Jev out of reach answers health at
//!   once, and builds nothing of the judge before a judgment;
//! - a turn is judged once, at its stop, and recorded with its cost, which
//!   health's judge block counts; the model's request is the same bytes with
//!   the judge on and off;
//! - a `kill -9` while a judgment is out leaves today's block reserved past
//!   what was settled: the next start books that rest at its first
//!   judgment, never before.

mod common;

use common::{table, Fixture, FAKE_OP};

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::model::FakeModel;
use common::Daemon;
use serde_json::{json, Value};
use theseus_judge::fake::{FakeJev, FakeMode};

struct Rig {
    dir: tempfile::TempDir,
    model: FakeModel,
}

impl Fixture for Rig {
    fn dir(&self) -> &std::path::Path {
        self.dir.path()
    }
}

impl Rig {
    /// The template on the stand-in model, the judge on (at `jev`, or off).
    fn new(jev: Option<&str>) -> Self {
        let model = FakeModel::start(|_| vec![]);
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
        if let Some(base) = jev {
            // These tests count Jev's calls: recall (on by default,
            // theseus-is8t) brings its own judgments.
            table(&mut t, "memory").insert("mode".into(), "off".into());
            let j = table(&mut t, "judge");
            j.insert("enabled".into(), true.into());
            j.insert("api_base".into(), base.into());
            j.insert("connect_secs".into(), 1.into());
            j.insert("total_secs".into(), 5.into());
            // loop.v3 alone: the inbound point's packs (25a, 25e's route.v1)
            // are judged in theseus-core's tests_inbound and tests_route, and
            // content.v3 in its tests_content (theseus-9ymz0). These tests count
            // the calls Jev is made, so a pack that asks about every item
            // entering a session would be counting its own.
            let packs = table(j, "packs");
            for p in [
                "classify.v6",
                "split.v1",
                "route.v24",
                "directive.v3",
                "onto.v2",
                "content.v5",
            ] {
                let mut off = toml::Table::new();
                off.insert("rung".into(), "off".into());
                packs.insert(p.into(), off.into());
            }
        }
        std::fs::write(path("config.toml"), toml::to_string(&t).unwrap()).unwrap();
        Self { dir, model }
    }

    fn wait<T>(&self, what: &str, mut f: impl FnMut() -> Option<T>) -> T {
        let t0 = Instant::now();
        loop {
            if let Some(v) = f() {
                return v;
            }
            assert!(
                t0.elapsed() < Duration::from_secs(40),
                "no {what} in 40 s; the daemon's log ends:\n{}",
                self.log()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn rows(&self, kind: &str) -> Vec<Value> {
        self.call("ledger.tail", json!({"n": 500, "kind": kind}))
            .unwrap()["rows"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    }

    fn judge(&self) -> Value {
        self.call("health", Value::Null).unwrap()["judge"].clone()
    }

    /// Wait for the ladder's first read, after serving: until it, nothing is asked (issue 176).
    fn ladder_read(&self) {
        self.wait("the ladder's first read", || {
            let packs = self.judge()["packs"].to_string();
            (!packs.contains("until the ladder is read")).then_some(())
        });
    }

    fn ask(&self, prompt: &str) -> Value {
        self.call(
            "turn.submit",
            json!({"input": prompt, "author": "test", "attachments": []}),
        )
        .unwrap()
    }

    fn stop(&self, mut d: Daemon) {
        let _ = self.call("shutdown", Value::Null);
        self.wait("the daemon's exit", || d.try_wait());
    }
}

/// Enabled, with Jev out of reach: nothing of the judge is built on the
/// start path. After serving, its client is built to warm Jev's connections
/// (theseus-ddbi; `judge/warm.rs`), and a warm-up that reaches nothing
/// moves no breaker and makes no call. The ladder's first read, after
/// serving, adopts the three packs the owner put live, once (26a), and
/// health then says so.
#[test]
fn a_start_with_the_judge_on_builds_nothing_of_it() {
    let rig = Rig::new(Some("http://127.0.0.1:9"));
    let d = rig.spawn();
    let j = rig.wait("the ladder's first read and the warm-up's client", || {
        let j = rig.judge();
        (j["packs"]
            .to_string()
            .contains("(owner: decision of 2026-10-04)")
            && j["breaker"] != "idle")
            .then_some(j)
    });
    assert_eq!(j["enabled"], true, "{j}");
    assert_eq!(j["breaker"], "closed", "{j}");
    assert_eq!(
        j["packs"],
        json!([
            // Live at a turn's stop (theseus-fh0u; issue 174).
            "loop.v3: live",
            "security.v6: live (owner: decision of 2026-12-12 08:46 (issue 105): concealed reworded and told only at a higher bar, and only with risky at its confirm line, after every concealed notice of the 30 days before was labelled wrong; a new compiled version goes live on landing (docs/development.md))",
            "classify.v6: off",
            "split.v1: off",
            "route.v24: off (by the config; on the ladder: live (owner: decision of 2026-12-21 20:30 (issue 149): the selection rules name the frontier models, sonnet and opus on Sonnet 5.6 and Opus 5.6, and an astra option on GPT-6.3 Astra, usually not chosen (20:44); route.v23's words are otherwise kept; measured before landing on the route and mark cases, five runs of each pack: 57 to 59 of 79 right against 59 to 60, the musts the same, astra never picked; a new compiled version goes live on landing (docs/development.md)))",
            "effort.v3: live",
            "work.v1: live",
            "focus.v1: live",
            "directive.v3: off (by the config; on the ladder: live (owner: decision of 2026-12-11 (issue 101): a question is never a standing record, and a record is kept only at 0.75 and up, asked below; a new compiled version goes live on landing (docs/development.md)))",
            "onto.v2: off",
            // The sweep's merge and split packs, live from their landing (theseus-nzzz4).
            "same_thing.v1: live",
            "two_things.v1: live",
            "same_kind.v1: live",
            "name_it.v1: live",
            "rerank.v1: live (owner: decision of 2026-10-04)",
            "families.v1: live",
            // Which tools a message needs (issue 137).
            "tools.v1: live",
            "heard.v1: live",
            "people.v2: live",
            "people_seen.v1: live",
            // Off in this rig: these tests count the calls Jev is made, and a
            // pack that asks about every item entering a session would be
            // counting its own (theseus-9ymz0).
            "content.v5: off",
            // Live: one reconsideration point for every delay (theseus-5x8ry).
            "delay.v1: live",
            // Live from theseus-p5kln: `[judge] reversibility` is on by
            // default, the owner's own word of 2026-11-12.
            "undo.v4: live",
            // DEFCON's judge (issue 87): it notifies only, under the floor.
            "defcon.v1: live",
            // What a program call does beyond this machine (issue 98): a steering line and the owner's groups.
            "call_kind.v1: live",
            // Whether his words allow a call that waits for him, and what they ask of a task (issue 176).
            "allow_said.v1: live",
            "task_words.v1: live",
            "stuck.v1: live",
            "filing.v1: live",
            "same_fault.v1: live",
            "same_report.v1: live",
            "private.v1: live",
            "todo.v1: live",
            "help.v1: live",
            "keep.v1: live",
            "about_owner.v1: live",
        ])
    );
    assert_eq!(rig.rows("pack.mode").len(), 4, "one adoption row each");
    assert!(rig.rows("judge.call").is_empty());
    rig.stop(d);
}

/// `text` with the time a turn's prompt leads with (`[Terminal · Wed
/// 2026-10-21 07:13 -07:00] …`, written by `surface::lead`) replaced by
/// `<now>`: two turns a minute apart are otherwise the same request.
fn unstamped(text: &str) -> String {
    const HEAD: &str = "[Terminal · ";
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find(HEAD) {
        let (head, tail) = rest.split_at(i + HEAD.len());
        out.push_str(head);
        match tail.find(']') {
            Some(j) => {
                out.push_str("<now>");
                rest = &tail[j..];
            }
            None => {
                rest = tail;
                break;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The stamp is all `unstamped` takes out: a minute or a day apart compares
/// equal, one other byte does not.
#[test]
fn the_time_a_prompt_leads_with_is_named_and_nothing_else() {
    let at = |s: &str| format!(r#"{{"text":"[Terminal · {s}] Say done."}}"#);
    let (a, b) = (
        at("Wed 2026-10-21 07:13 -07:00"),
        at("Wed 2026-10-21 07:14 -07:00"),
    );
    assert_eq!(unstamped(&a), unstamped(&b));
    let (late, early) = (
        at("Wed 2026-10-21 23:59 -07:00"),
        at("Thu 2026-10-22 00:00 -07:00"),
    );
    assert_eq!(unstamped(&late), unstamped(&early));
    assert_ne!(unstamped(&a), unstamped(&a.replace("Say done", "Say dune")));
    assert_ne!(unstamped(&a), unstamped(&a.replace("Terminal", "Termina1")));
}

/// One turn is judged once, at its stop, with its cost in health's block; the
/// model was asked the same bytes as with the judge off.
#[test]
fn a_turn_is_judged_at_its_stop_and_asks_the_model_the_same_bytes() {
    let jev = FakeJev::start().unwrap();
    let on = Rig::new(Some(&jev.base()));
    let d = on.spawn();
    on.ladder_read();
    let res = on.ask("Say done.");
    assert_eq!(res["stop_reason"], "no_tool_calls", "{res}");
    let rows = on.wait("the judgment", || {
        let r = on.rows("judge.call");
        (!r.is_empty()).then_some(r)
    });
    assert_eq!(rows.len(), 1);
    let d0 = &rows[0]["data"];
    assert_eq!(d0["pack"], "loop.v3");
    assert_eq!(d0["outcome"]["outcome"], "answered", "{d0}");
    assert_eq!(rows[0]["session_id"], res["session_id"]);
    let cost = d0["cost_micros"].as_u64().unwrap();
    assert!(cost > 0);
    let j = on.wait("health's count", || {
        let j = on.judge();
        (j["calls_today"] == 1).then_some(j)
    });
    assert_eq!(
        j["spend_today_usd"].as_f64(),
        Some(cost as f64 / 1e6),
        "{j}"
    );
    assert_eq!(jev.seen().len(), 1);
    on.stop(d);

    let off = Rig::new(None);
    let d = off.spawn();
    off.ask("Say done.");
    assert_eq!(off.judge()["enabled"], false);
    off.stop(d);
    // Each rig's own temp dir and its turn's minute are all that differ, and are named.
    let bytes = |r: &Rig| {
        let raw = r.model.raw_requests();
        assert_eq!(raw.len(), 1);
        let text = String::from_utf8_lossy(&raw[0]);
        unstamped(&text.replace(&r.dir.path().display().to_string(), "<dir>"))
    };
    assert_eq!(
        bytes(&on),
        bytes(&off),
        "the model's request, with the judge on and off"
    );
}

/// A `kill -9` while a judgment is out: the next start reads today's block
/// (health shows what was settled) and books its rest at its first
/// judgment, with one `judge.block_booked` row, never before.
#[test]
fn a_kill_mid_block_books_the_rest_at_the_next_starts_first_judgment() {
    let jev = FakeJev::start().unwrap();
    jev.set_mode(FakeMode::Slow(Duration::from_secs(4)));
    let rig = Rig::new(Some(&jev.base()));
    let d = rig.spawn();
    rig.ladder_read();
    rig.ask("Say done.");
    rig.wait("the call to Jev", || (jev.connections() == 1).then_some(()));
    drop(d); // SIGKILL, then reaped
    jev.set_mode(FakeMode::Up);
    let d = rig.spawn();
    let j = rig.judge();
    assert_eq!(
        j["spend_today_usd"], 0.0,
        "nothing settled before the kill: {j}"
    );
    assert!(
        rig.rows("judge.block_booked").is_empty(),
        "nothing booked before a judgment"
    );
    rig.ladder_read();
    rig.ask("Say done again.");
    let booked = rig.wait("the booked rest", || {
        let r = rig.rows("judge.block_booked");
        (!r.is_empty()).then_some(r)
    });
    assert_eq!(booked.len(), 1);
    assert_eq!(booked[0]["data"]["booked_micros"], 10_000, "{booked:?}");
    rig.wait("the second judgment", || {
        (rig.rows("judge.call").len() == 1).then_some(())
    });
    let spent = rig.judge()["spend_today_usd"].as_f64().unwrap();
    assert!(spent > 0.01, "the block's rest, then the call: {spent}");
    rig.stop(d);
}

/// The ladder (M5 26a) on a real daemon, over its socket as the CLI sends:
/// the owner's forced canary is a row and health's line; a security
/// promotion is a card listed with every question, whose approval writes
/// the mode; and after a restart under an old file's `max_mode = "shadow"`,
/// which reads as the judge off now (issue 176), health shows every pack off
/// and the restart wrote no row.
#[test]
fn the_ladder_moves_over_the_socket_and_an_old_max_mode_turns_it_off_after_a_restart() {
    let rig = Rig::new(Some("http://127.0.0.1:9"));
    let d = rig.spawn();
    let r = rig
        .call(
            "pack.promote",
            json!({"pack": "loop.v3", "to": "canary", "share": 1.0}),
        )
        .unwrap();
    assert_eq!(r["row"]["forced"], true, "{r}");
    let line = |rig: &Rig, pack: &str| -> String {
        rig.judge()["packs"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .find(|l| l.starts_with(pack))
            .unwrap()
            .to_string()
    };
    assert_eq!(
        line(&rig, "loop.v3"),
        "loop.v3: canary 1.0 (owner: forced by the owner)"
    );
    let card = rig
        .call("pack.promote", json!({"pack": "security.v3", "to": "live"}))
        .unwrap();
    let q = card["question"].as_str().unwrap().to_string();
    let listed = rig.call("confirm.list", Value::Null).unwrap();
    assert!(listed.to_string().contains(&q), "{listed}");
    // A security pack's promotion is the owner's card. `security.v3` also has
    // its adoption row, written whenever the ladder warms (security.v1, which
    // this used to promote, is retired from the binary, issue 44): the card's
    // rows are its others.
    let moved = |rig: &Rig| {
        rig.rows("pack.mode")
            .iter()
            .filter(|r| r.to_string().contains("security.v3"))
            .filter(|r| !r.to_string().contains("\"via\":\"adoption\""))
            .count()
    };
    assert_eq!(moved(&rig), 0, "no mode yet");
    rig.call(
        "action.confirm",
        json!({"correlation_id": q, "approve": true}),
    )
    .unwrap();
    assert_eq!(moved(&rig), 1, "the approved card wrote its mode");
    let rows = rig.rows("pack.mode").len();
    assert_eq!(
        rows, 6,
        "the four live packs' adoptions, the canary, and the approved card"
    );
    rig.stop(d);
    let path = rig.path("config.toml");
    let mut t: toml::Table = std::fs::read_to_string(&path).unwrap().parse().unwrap();
    t["judge"]
        .as_table_mut()
        .unwrap()
        .insert("max_mode".into(), "shadow".into());
    std::fs::write(&path, toml::to_string(&t).unwrap()).unwrap();
    let d = rig.spawn();
    let j = rig.judge();
    assert_eq!(j["enabled"], false, "{j}");
    for l in j["packs"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
    {
        assert!(l.ends_with(": off"), "{l}");
    }
    assert_eq!(rig.rows("pack.mode").len(), rows, "a restart writes none");
    rig.stop(d);
}
