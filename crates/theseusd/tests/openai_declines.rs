//! A request that OpenAI's policy declines, through the real CLI and the real `theseusd --stdio` it spawns, on a config with
//! no vault, a stand-in for the Responses API, and the one for the Messages API (`common::model`). A decline comes inside a
//! 200 stream, as a failure does. It was read as a stream that broke, so a turn sent the same request three times.

mod common;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use common::model::FakeModel;
use common::table;
use serde_json::{json, Value};

/// Every secret's value: an invented one, from the daemon's environment.
const KEY_VAR: &str = "THESEUS_DECLINES_TEST_KEY";
/// A made-up reason whose words alone say what it is, for an error with no code.
const FLAGGED: &str = "The harbour gate was flagged: cybersecurity.";
/// A made-up reason that does not say it is a policy's: only its code does.
const NO: &str = "No answers about harbour gates.";

/// A stand-in for the Responses API that streams the same events to every request, and keeps each request's model.
struct Responses {
    base: String,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Responses {
    fn start(events: &[Value]) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        let asked: Arc<Mutex<Vec<String>>> = Arc::default();
        let mut answer = String::from(
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n",
        );
        for e in events {
            answer.push_str(&format!("data: {e}\n\n"));
        }
        let kept = asked.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let _ = serve(stream, &answer, &kept);
            }
        });
        Self { base, asked }
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

/// One request read whole and answered. A warm-up (a `HEAD`) is no request.
fn serve(stream: TcpStream, answer: &str, asked: &Mutex<Vec<String>>) -> std::io::Result<()> {
    let mut to = stream.try_clone()?;
    let mut from = BufReader::new(stream);
    let mut head = Vec::new();
    loop {
        let mut line = String::new();
        if from.read_line(&mut line)? == 0 || line.trim().is_empty() {
            break;
        }
        head.push(line.to_ascii_lowercase());
    }
    if !head.first().is_some_and(|l| l.starts_with("post ")) {
        return to.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
    }
    let len = head
        .iter()
        .find_map(|l| l.strip_prefix("content-length:"))
        .map_or(0, |n| n.trim().parse().unwrap());
    let mut body = vec![0u8; len];
    from.read_exact(&mut body)?;
    let body: Value = serde_json::from_slice(&body).unwrap();
    let model = body["model"].as_str().unwrap_or_default().to_string();
    asked.lock().unwrap().push(model);
    to.write_all(answer.as_bytes())
}

/// A temp dir with `projects/` and a `config.toml` that has an `astra` profile on `openai`, and Claude's at `claude`.
fn rig(claude: &FakeModel, openai: &Responses) -> tempfile::TempDir {
    let theseusd = PathBuf::from(env!("CARGO_BIN_EXE_theseusd"));
    let dir = tempfile::tempdir().unwrap();
    let projects = dir.path().join("projects");
    std::fs::create_dir_all(&projects).unwrap();
    let mut t: toml::Table = common::safe_note(&theseusd, &projects, 100.0)
        .parse()
        .unwrap();
    table(&mut t, "model").insert("api_base".into(), claude.base.clone().into());
    let provider = json!({"api_base": openai.base, "api_key_secret": "openai_api_key", "kind": "openai_responses"});
    let profile = json!({"provider": "openai", "model": "gpt-6.3-astra"});
    for (at, name, of) in [
        ("providers", "openai", provider),
        ("profiles", "astra", profile),
    ] {
        table(&mut t, at).insert(name.into(), toml::Value::try_from(of).unwrap());
    }
    let secrets = table(&mut t, "secrets");
    secrets.insert("openai_api_key".into(), "".into());
    for (_, from) in secrets.iter_mut() {
        *from = format!("env:{KEY_VAR}").into();
    }
    std::fs::write(dir.path().join("config.toml"), toml::to_string(&t).unwrap()).unwrap();
    dir
}

struct Run {
    code: Option<i32>,
    turn: Value,
    stderr: String,
}

/// `theseus --spawn <theseusd> --json ask ARGS…` in `dir`, run to its end.
fn ask(dir: &Path, args: &[&str]) -> Run {
    let out = Command::new(common::cli_bin())
        .current_dir(dir.join("projects"))
        .arg("--spawn")
        .arg(env!("CARGO_BIN_EXE_theseusd"))
        .args(["--json", "ask"])
        .args(args)
        .env("THESEUS_CONFIG", dir.join("config.toml"))
        .env("THESEUS_STATE_DIR", dir.join("state"))
        .env("XDG_STATE_HOME", dir.join("xdg-state"))
        .env(KEY_VAR, "tv-declines-2c81d0")
        .env_remove("OP_SERVICE_ACCOUNT_TOKEN")
        .env_remove("THESEUS_OP_TOKEN_FILE")
        .env_remove("THESEUS_SOCKET")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    Run {
        code: out.status.code(),
        turn: serde_json::from_str(stdout.trim()).unwrap_or(Value::Null),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

/// A failed response, as the Responses API's stream ends with one.
fn failed(error: Value, usage: Value) -> Value {
    json!({"type": "response.failed",
           "response": {"id": "resp_1", "status": "failed", "usage": usage, "error": error}})
}

/// A turn whose request is declined sends it once and ends as a refusal (7), and its reply says that the provider declined it
/// and why. Told in either of the API's two failure events, by its words or by its code, which say its category; and as none
/// of these says what the call used, its cost is an estimate that says so, and is not nothing.
#[test]
fn a_declined_turn_is_sent_once_and_says_why() {
    let event = json!({"type": "error", "code": "bio_policy", "message": NO, "param": null, "sequence_number": 3});
    let coded = |code: &str| failed(json!({"code": code, "message": NO}), Value::Null);
    for (event, category, why) in [
        (
            failed(json!({"message": FLAGGED}), Value::Null),
            "cyber",
            FLAGGED,
        ),
        (event, "bio", NO),
        (coded("misalignment_policy_violation"), "misalignment", NO),
        (coded("image_content_policy_violation"), "general_harms", NO),
    ] {
        let (claude, openai) = (FakeModel::start(|_| vec![]), Responses::start(&[event]));
        let dir = rig(&claude, &openai);
        let run = ask(dir.path(), &["-P", "astra", "is the harbour gate locked?"]);
        let turn = &run.turn;
        assert_eq!(openai.asked(), ["gpt-6.3-astra"], "{turn}\n{}", run.stderr);
        assert_eq!(run.code, Some(7), "{turn}\n{}", run.stderr);
        assert_eq!(turn["stop_reason"], "refusal", "{turn}");
        assert_eq!(turn["stop_details"]["category"], category, "{turn}");
        let said = turn["output"].as_str().unwrap();
        assert!(said.contains("The provider declined"), "{said}");
        assert!(said.contains(why), "{said}");
        assert_eq!(turn["stop_details"]["usage_estimated"], true, "{turn}");
        assert!(turn["cost_usd"].as_f64().unwrap() > 0.0, "{turn}");
    }
}

/// A request declined after the model began: what it wrote is kept, above the provider's words, the call it made is not run,
/// and what the provider says the call used is what is booked.
#[test]
fn a_decline_midway_keeps_the_text_and_runs_nothing() {
    let item = |item: Value| json!({"type": "response.output_item.done", "item": item});
    let args = json!({"path": "gate.txt", "content": "open"}).to_string();
    let events = [
        item(
            json!({"type": "message", "content": [{"type": "output_text", "text": "Trying the gate."}]}),
        ),
        item(
            json!({"type": "function_call", "call_id": "c1", "name": "fs_write", "arguments": args}),
        ),
        failed(
            json!({"code": "cyber_policy", "message": NO}),
            json!({"input_tokens": 90, "output_tokens": 7}),
        ),
    ];
    let (claude, openai) = (FakeModel::start(|_| vec![]), Responses::start(&events));
    let dir = rig(&claude, &openai);
    let run = ask(dir.path(), &["-P", "astra", "is the harbour gate locked?"]);
    let turn = &run.turn;
    assert_eq!(openai.asked().len(), 1, "{turn}\n{}", run.stderr);
    let said = turn["output"].as_str().unwrap();
    let (wrote, why) = said.split_once("\n\n").expect(said);
    assert_eq!(wrote, "Trying the gate.");
    assert!(why.contains(NO), "{said}");
    assert_eq!(turn["stop_details"]["category"], "cyber", "{turn}");
    assert_eq!(turn["tool_calls"], 0, "{turn}");
    assert!(!dir.path().join("projects/gate.txt").exists());
    let used = (
        &turn["usage"]["input_tokens"],
        &turn["usage"]["output_tokens"],
    );
    assert_eq!(used, (&json!(90), &json!(7)), "{turn}");
    assert!(turn["stop_details"]["usage_estimated"].is_null(), "{turn}");
}

/// A question put to a profile (`profile.ask`) that the provider declines has no answer: the model that asked reads that it
/// was declined, and not the provider's words as the other model's own.
#[test]
fn a_declined_question_is_not_answered_in_the_providers_words() {
    let claude = FakeModel::start(|prompt| match prompt.contains("ask astra") {
        true => vec![(
            "profile_ask",
            json!({"profile": "astra", "question": "Is the gate locked?"}),
        )],
        false => vec![],
    });
    let declined = failed(json!({"code": "cyber_policy", "message": NO}), Value::Null);
    let openai = Responses::start(&[declined]);
    let dir = rig(&claude, &openai);
    let run = ask(
        dir.path(),
        &["ask astra whether the harbour gate is locked"],
    );
    assert_eq!(openai.asked().len(), 1, "{}\n{}", run.turn, run.stderr);
    let read = json!(claude.requests()).to_string();
    assert!(read.contains("astra could not answer (declined)"), "{read}");
    assert!(read.contains(NO), "{read}");
    assert!(!read.contains("That is astra's answer"), "{read}");
}
