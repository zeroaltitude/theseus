//! `theseus card` (theseus-slvl.6), the real CLI against a real daemon on the
//! stand-in model, over the invented archive in
//! `crates/theseus-core/tests/fixtures/card/archive.jsonl`: the dry run says
//! what a run would read and asks nothing; a run proposes three questions
//! from the labelled evidence (a partner-confidential episode is evidence as
//! any other since 2026-11-22) and the model is sent no outside text and no
//! chat that is not evidence; two are kept (one edited) and become lines
//! of the owner's own instruction file; one is declined; a second run
//! proposes nothing new and makes no call. Every name here is invented.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use common::model::FakeModel;
use common::Daemon;
use serde_json::{json, Value};

const KEY_VAR: &str = "THESEUS_CARD_TEST_KEY";

fn command(dir: &Path, args: &[&str]) -> Command {
    let mut c = Command::new(common::cli_bin());
    c.arg("--socket")
        .arg(dir.join("sock"))
        .args(args)
        .current_dir(dir)
        .env("XDG_STATE_HOME", dir.join("xdg-state"))
        .env("TZ", "UTC")
        .env_remove("THESEUS_SOCKET")
        .env_remove("THESEUS_SESSION");
    c
}

fn cli(dir: &Path, args: &[&str]) -> (String, String, i32) {
    said(command(dir, args))
}

fn said(mut c: Command) -> (String, String, i32) {
    let out = c.output().unwrap();
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.code().unwrap_or(-1),
    )
}

/// `cli` from a process with no controlling terminal, as a service's exec has.
fn no_terminal(dir: &Path, args: &[&str]) -> (String, String, i32) {
    use std::os::unix::process::CommandExt;
    let mut c = command(dir, args);
    // SAFETY: `setsid` takes nothing and is async-signal-safe.
    unsafe {
        c.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    said(c)
}

/// `cli` as the child of a pty: it has a controlling terminal, as the owner's own shell does.
fn on_a_terminal(dir: &Path, args: &[&str]) -> (String, i32) {
    let mut argv = vec![
        common::cli_bin().display().to_string(),
        "--socket".into(),
        dir.join("sock").display().to_string(),
    ];
    argv.extend(args.iter().map(|a| a.to_string()));
    let xdg = dir.join("xdg-state").display().to_string();
    let (code, out) = common::terminal::on_a_terminal(&argv, &[("XDG_STATE_HOME", &xdg)]);
    (out, code)
}

struct Rig {
    dir: tempfile::TempDir,
    _daemon: Daemon,
    model: FakeModel,
}

/// What the stand-in model states for a request: K1 (the owner's opinion
/// cluster), K2 (the gate) and K4 (one line of a gate note; K3 is the
/// partner-confidential episode's cluster, evidence since 2026-11-22).
fn cards(_prompt: &str) -> Vec<(&'static str, Value)> {
    let card = |k: &str, text: &str, kind: &str, e: &str| json!({"cluster": k, "text": text, "kind": kind, "scope": "everywhere", "episodes": [e]});
    vec![(
        "state_cards",
        json!({"cards": [
            card("K1", "wants your opinion when you have one", "preference", "E1"),
            card("K2", "wants the gate green before any commit", "preference", "E4"),
            card("K4", "reruns the gate after a rebase", "preference", "E5"),
        ]}),
    )]
}

fn rig() -> Rig {
    let model = FakeModel::start(cards);
    let theseusd = PathBuf::from(env!("CARGO_BIN_EXE_theseusd"));
    let dir = tempfile::tempdir().unwrap();
    let projects = dir.path().join("projects");
    std::fs::create_dir_all(&projects).unwrap();
    let mut t: toml::Table = common::safe_note(&theseusd, &projects, 100.0)
        .parse()
        .unwrap();
    let set = |t: &mut toml::Table, k: &str, f: &dyn Fn(&mut toml::Table)| {
        f(t.get_mut(k).and_then(toml::Value::as_table_mut).unwrap())
    };
    set(&mut t, "model", &|m| {
        m.insert("api_base".into(), model.base.clone().into());
    });
    set(&mut t, "providers", &|ps| {
        for (_, p) in ps.iter_mut() {
            p.as_table_mut()
                .unwrap()
                .insert("api_base".into(), model.base.clone().into());
        }
    });
    set(&mut t, "secrets", &|s| {
        for (_, v) in s.iter_mut() {
            *v = format!("env:{KEY_VAR}").into();
        }
    });
    std::fs::write(dir.path().join("config.toml"), toml::to_string(&t).unwrap()).unwrap();
    let log = std::fs::File::create(dir.path().join("theseusd.log")).unwrap();
    let daemon = Daemon::spawn(
        Command::new(&theseusd)
            .arg("--config")
            .arg(dir.path().join("config.toml"))
            .arg("--state-dir")
            .arg(dir.path().join("state"))
            .arg("--socket")
            .arg(dir.path().join("sock"))
            .env(KEY_VAR, "tv-card-8c1e")
            .env_remove("OP_SERVICE_ACCOUNT_TOKEN")
            .env_remove("THESEUS_OP_TOKEN_FILE")
            .env_remove("THESEUS_CONFIG")
            .env_remove("THESEUS_STATE_DIR")
            .env_remove("THESEUS_SOCKET")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(log),
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while cli(dir.path(), &["--json", "health"]).2 != 0 {
        assert!(std::time::Instant::now() < deadline, "no health in 30 s");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    Rig {
        dir,
        _daemon: daemon,
        model,
    }
}

fn archive() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../theseus-core/tests/fixtures/card/archive.jsonl")
}

/// The ids of the open questions, in the order `theseus card` lists them.
fn open_ids(r: &Rig) -> Vec<String> {
    let (out, _, code) = cli(r.dir.path(), &["--json", "card"]);
    assert_eq!(code, 0, "{out}");
    let v: Value = serde_json::from_str(out.trim()).unwrap();
    v["open"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn the_job_proposes_three_questions_and_a_rerun_proposes_nothing_new() {
    let r = rig();
    let (out, err, code) = cli(
        r.dir.path(),
        &["import", "openclaw", archive().to_str().unwrap()],
    );
    assert_eq!(code, 0, "{out}\n{err}");
    a_dry_run_asks_nothing(&r);
    let ids = the_run_proposes_three(&r);
    the_answers(&r, &ids);
    a_second_run_proposes_nothing_new(&r);
    a_jobs_shell_may_not_answer(&r);
}

/// The dry run: what it would read, and no model call.
fn a_dry_run_asks_nothing(r: &Rig) {
    let (out, err, code) = cli(r.dir.path(), &["card", "propose", "--dry-run"]);
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(
        out.contains("Read 7 evidence episodes: 6 clusters, 6 new."),
        "{out}"
    );
    assert!(out.contains("A run would make up to 1 calls"), "{out}");
    assert!(r.model.requests().is_empty(), "the dry run asks no model");
    assert!(open_ids(r).is_empty());
}

/// The run: three questions, and a model that saw only the evidence.
fn the_run_proposes_three(r: &Rig) -> Vec<String> {
    let (out, err, code) = cli(r.dir.path(), &["card", "propose"]);
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(
        out.contains("1 calls,") && out.contains("3 proposed"),
        "{out}"
    );
    assert!(
        out.contains("Add to your own instruction file: 'About the owner: wants your opinion when you have one' (from 3 sources)? [Keep] [Edit] [Not this]"),
        "{out}"
    );
    let sent: Vec<String> = r.model.requests().iter().map(|v| v.to_string()).collect();
    assert_eq!(sent.len(), 1, "one call for the six clusters");
    for leak in ["ALWAYS-ANSWER-IN-BANANAS", "pineapple"] {
        assert!(!sent[0].contains(leak), "{leak} was sent: {}", sent[0]);
    }
    let ids = open_ids(r);
    assert_eq!(ids.len(), 3);
    ids
}

/// Keep one, edit one, decline one: the kept ones are lines of his own instruction file, accepted by the answers.
fn the_answers(r: &Rig, ids: &[String]) {
    let dir = r.dir.path();
    let keep = ["card", "keep", &ids[0]];
    let (_, err, code) = no_terminal(dir, &keep);
    assert_ne!(code, 0, "his own answer alone keeps a line");
    assert!(err.contains("agent's process (no terminal)"), "{err}");
    assert!(!dir.join("state/AGENTS.md").exists());
    let (out, code) = on_a_terminal(dir, &keep);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("Kept: \"About the owner: wants"), "{out}");
    let edit = [
        "card", "edit", &ids[1], "wants", "the", "whole", "gate", "green", "before", "a", "commit",
    ];
    let (out, code) = on_a_terminal(dir, &edit);
    assert_eq!(code, 0, "{out}");
    let (out, err, code) = cli(dir, &["card", "decline", &ids[2]]);
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(out.starts_with("Not this:"), "{out}");
    let text = std::fs::read_to_string(dir.join("state/AGENTS.md")).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2, "the declined one is no line: {text}");
    assert_eq!(
        lines[1],
        "- About the owner: wants the whole gate green before a commit"
    );
    let (list, _, _) = cli(dir, &["card"]);
    assert!(
        list.contains("No proposals wait.") && list.contains("2 kept, 1 declined"),
        "{list}"
    );
}

/// A second run: nothing new, no call.
fn a_second_run_proposes_nothing_new(r: &Rig) {
    let (out, err, code) = cli(r.dir.path(), &["card", "propose"]);
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(out.contains("0 proposed"), "{out}");
    assert_eq!(r.model.requests().len(), 1, "no new call");
    assert!(open_ids(r).is_empty());
}

/// A job's shell may not answer for the owner.
fn a_jobs_shell_may_not_answer(r: &Rig) {
    let refused = Command::new(common::cli_bin())
        .arg("--socket")
        .arg(r.dir.path().join("sock"))
        .args(["card", "propose"])
        .env("THESEUS_SESSION", "ses_0000aa1b2c3")
        .current_dir(r.dir.path())
        .output()
        .unwrap();
    assert_ne!(refused.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&refused.stderr).contains("theseus card propose refused"));
}
