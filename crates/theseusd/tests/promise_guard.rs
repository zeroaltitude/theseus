//! The promise rule (issue 73) through a real daemon on the stand-in model,
//! modelled on `stop_nudge.rs`. A socket daemon's turn whose reply ends on "I'll
//! continue with item 2 next", with nothing set to do it, is held once: the
//! model reads the harness's line as the last thing before its second answer.
//! Repeated, the promise gets the harness's wake 15 minutes out, which
//! `wake.list` shows with the promise quoted, and the result's `promised` says
//! so. A one-run daemon (`theseus --spawn ask`), whose wakes would never fire,
//! holds nothing and sets nothing: its ask ends at its first answer.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use common::model::FakeModel;
use common::Served;
use serde_json::{json, Value};
use theseus_judge::fake::{FakeJev, Scripted as Jev};

const KEY_VAR: &str = "THESEUS_PROMISE_TEST_KEY";

/// What the stand-in says to the ask, and again to the harness's line.
const PROMISE: &str = "Item 1 of the tide card is written. I'll continue with item 2 next.";
/// The harness's line the model reads (`turn::promise_step::GUARD_TEXT`).
const GUARD: &str = "[The harness: your last message says you will do more";
const ASK: &str = "Write the tide card for the Wrenfield lane, item by item.";

fn table<'a>(t: &'a mut toml::Table, key: &str) -> &'a mut toml::Table {
    t.entry(key)
        .or_insert_with(|| toml::Value::Table(Default::default()))
        .as_table_mut()
        .unwrap()
}

/// The stand-in: it promises, and repeats itself when held.
fn model() -> FakeModel {
    let m = FakeModel::start(|_| vec![]);
    m.say(GUARD, PROMISE);
    m.say("tide card", PROMISE);
    m
}

/// `t` on the stand-in model and a stand-in judge that finds [`PROMISE`]'s promise, every secret from `KEY_VAR`; the
/// stop nudge, which would come first, off.
fn point(t: &mut toml::Table, model: &FakeModel) {
    let jev = FakeJev::start().unwrap();
    let found = Jev::Noul(0.95);
    jev.script_when(
        "I'll continue with item 2",
        None,
        "announced_unfinished",
        found,
    );
    let j = table(t, "judge");
    j.insert("enabled".into(), true.into());
    j.insert("api_base".into(), jev.base().into());
    j.insert("stop_nudge".into(), false.into());
    let packs = table(j, "packs");
    for p in ["classify.v6", "route.v24", "directive.v3"] {
        table(packs, p).insert("rung".into(), "off".into());
    }
    table(t, "model").insert("api_base".into(), model.base.clone().into());
    for (_, p) in table(t, "providers").iter_mut() {
        p.as_table_mut()
            .unwrap()
            .insert("api_base".into(), model.base.clone().into());
    }
    for (_, v) in table(t, "secrets").iter_mut() {
        *v = format!("env:{KEY_VAR}").into();
    }
}

/// A socket daemon's turn, held once and then given the harness's wake.
#[test]
fn a_promise_with_nothing_behind_it_is_held_once_and_gets_the_harnesss_wake() {
    let model = model();
    let s = Served::start_with(
        |_| {},
        |t| point(t, &model),
        |c| {
            c.env(KEY_VAR, "tv-promise-4b1d");
        },
    );
    let sid = s.call("session.open", json!({})).unwrap()["session_id"]
        .as_str()
        .unwrap()
        .to_string();
    let res = s
        .call(
            "turn.submit",
            json!({"session_id": sid, "input": ASK, "author": "test", "attachments": []}),
        )
        .unwrap_or_else(|e| panic!("{e}\n{}", s.log()));
    let reqs = model.requests();
    assert_eq!(
        reqs.len(),
        2,
        "the guard's one more call: {res}\n{}",
        s.log()
    );
    assert!(
        reqs[1]["messages"].to_string().contains(GUARD),
        "{}",
        reqs[1]["messages"]
    );
    assert!(!reqs[0]["messages"].to_string().contains(GUARD));
    let p = &res["promised"];
    assert_eq!(p["outcome"], "wake", "{res}");
    assert_eq!(p["said"], PROMISE.trim_end_matches('.'), "{res}");
    assert_eq!(p["guarded"], true);
    assert!(p["by"].as_str().unwrap().starts_with("jdg_"), "{res}");
    let wakes = s.call("wake.list", json!({"session_id": sid})).unwrap();
    let wakes = wakes["wakes"].as_array().unwrap();
    assert_eq!(wakes.len(), 1, "{wakes:?}");
    let w = &wakes[0];
    assert!(
        w["note"]
            .as_str()
            .unwrap()
            .contains("I'll continue with item 2 next"),
        "{w}"
    );
    assert_eq!(p["wake"]["wake_id"], w["wake_id"], "{res}");
    let ahead = w["due_at_ms"].as_u64().unwrap() - w["set_at_ms"].as_u64().unwrap();
    // Due 15 minutes from when the harness read the clock, a moment before the wake's own stamp.
    assert!((15 * 60_000 - 5_000..=15 * 60_000).contains(&ahead), "{w}");
}

/// `theseus --spawn <theseusd> --json ask PROMPT` in `dir`, to its end.
fn ask(dir: &Path, prompt: &str) -> (Value, String) {
    let theseusd = PathBuf::from(env!("CARGO_BIN_EXE_theseusd"));
    let out = Command::new(common::cli_bin())
        .arg("--spawn")
        .arg(&theseusd)
        .args(["--json", "ask", prompt])
        .current_dir(dir.join("projects"))
        .env("THESEUS_CONFIG", dir.join("config.toml"))
        .env("THESEUS_STATE_DIR", dir.join("state"))
        .env(KEY_VAR, "tv-promise-4b1d")
        .env_remove("OP_SERVICE_ACCOUNT_TOKEN")
        .env_remove("THESEUS_OP_TOKEN_FILE")
        .env_remove("THESEUS_SOCKET")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{stderr}");
    let v = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("stdout is not one JSON object ({e}): {stderr}"));
    (v, stderr)
}

/// A one-run daemon's ask ends at its first answer: no guard, and no wake it
/// could never fire.
#[test]
fn a_one_run_daemon_holds_nothing_and_sets_no_wake() {
    let model = model();
    let theseusd = PathBuf::from(env!("CARGO_BIN_EXE_theseusd"));
    let dir = tempfile::tempdir().unwrap();
    let projects = dir.path().join("projects");
    std::fs::create_dir_all(&projects).unwrap();
    let mut t: toml::Table = common::safe_note(&theseusd, &projects, 100.0)
        .parse()
        .unwrap();
    point(&mut t, &model);
    std::fs::write(dir.path().join("config.toml"), toml::to_string(&t).unwrap()).unwrap();
    let (v, stderr) = ask(dir.path(), ASK);
    assert_eq!(model.requests().len(), 1, "{stderr}\n{v}");
    assert!(v.get("promised").is_none(), "{v}");
    assert!(
        v["output"].as_str().unwrap().ends_with("item 2 next."),
        "{v}"
    );
}
