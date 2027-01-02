//! The identity's keys (372) with the real daemon, its CLI's protocol and ssh's own program: made at the first start, the
//! same at the next; a copy of the state elsewhere is somebody new and says so once; `ssh-keygen` reads the key and holds
//! the proof to be true; no tool of a turn and no masked command reads the file; and a scratch daemon makes none unasked.
//! Another machine, which takes a machine id of its own, is in `theseus-core`'s `identity/tests.rs`.

mod common;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use common::model::FakeModel;
use common::{table, Daemon, FAKE_OP};
use serde_json::{json, Value};

struct Rig {
    dir: tempfile::TempDir,
    _model: FakeModel,
}

impl Rig {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = |p: &str| dir.path().join(p);
        let key = path("who/key.json").display().to_string();
        let above = dir.path().display().to_string();
        let model = FakeModel::start(move |p| match p {
            p if p.contains("Read the key") => vec![("fs_read", json!({ "path": key }))],
            p if p.contains("Search for it") => {
                vec![(
                    "fs_grep",
                    json!({ "pattern": "seed", "path": above, "all": true }),
                )]
            }
            p if p.contains("Print the key") => vec![("proc_run", json!({ "argv": ["cat", key] }))],
            _ => vec![],
        });
        for d in ["bin", "projects", "state"] {
            std::fs::create_dir_all(path(d)).unwrap();
        }
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(path("bin/op"), FAKE_OP).unwrap();
        std::fs::set_permissions(path("bin/op"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let theseusd = PathBuf::from(env!("CARGO_BIN_EXE_theseusd"));
        let note = common::safe_note(&theseusd, &path("projects"), 100.0);
        let mut t: toml::Table = note.parse().unwrap();
        table(&mut t, "model").insert("api_base".into(), model.base.clone().into());
        for (_, p) in table(&mut t, "providers").iter_mut() {
            let p = p.as_table_mut().unwrap();
            p.insert("api_base".into(), model.base.clone().into());
        }
        table(&mut t, "policy").insert("enforcement".into(), "notify".into());
        std::fs::write(path("plain.toml"), toml::to_string(&t).unwrap()).unwrap();
        let who = path("who").display().to_string();
        table(&mut t, "server").insert("identity_dir".into(), who.into());
        std::fs::write(path("config.toml"), toml::to_string(&t).unwrap()).unwrap();
        Self { dir, _model: model }
    }

    fn path(&self, p: &str) -> PathBuf {
        self.dir.path().join(p)
    }

    /// A scratch daemon on `state`, once it has its secrets.
    fn start(&self, config: &str, state: &str) -> Daemon {
        let bin = self.path("bin").display().to_string();
        let old = std::env::var("PATH").unwrap_or_default();
        let _ = std::fs::remove_file(self.path("sock"));
        let d = Daemon::spawn(
            Command::new(env!("CARGO_BIN_EXE_theseusd"))
                .args(["--scratch", "--config"])
                .arg(self.path(config))
                .arg("--state-dir")
                .arg(self.path(state))
                .arg("--socket")
                .arg(self.path("sock"))
                .env("PATH", format!("{bin}:{old}"))
                .env("OP_SERVICE_ACCOUNT_TOKEN", "test-not-a-token")
                .env_remove("THESEUS_OP_TOKEN_FILE")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(std::fs::File::create(self.path("log")).unwrap()),
        );
        let t0 = Instant::now();
        while self
            .call("health", Value::Null)
            .map_or(true, |h| h["secrets"]["state"] != "ready")
        {
            assert!(t0.elapsed() < Duration::from_secs(30), "{}", self.log());
            std::thread::sleep(Duration::from_millis(20));
        }
        d
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.path("log")).unwrap_or_default()
    }

    fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        common::rpc::call_text(&self.path("sock"), method, params)
    }

    fn identity(&self) -> Value {
        self.call("identity.get", json!({})).unwrap()
    }

    fn ledger(&self, kind: &str) -> usize {
        let t = self.call("ledger.tail", json!({ "n": 500 })).unwrap();
        (t["rows"].as_array().unwrap().iter())
            .filter(|r| r["kind"] == kind)
            .count()
    }

    /// A turn on `input`, and all that its session holds then.
    fn turn(&self, input: &str) -> String {
        let s = self.call("session.open", json!({ "label": "x" })).unwrap();
        let p = json!({"session_id": s["session_id"], "input": input, "author": "test", "attachments": []});
        self.call("turn.submit", p).unwrap();
        let p = json!({"session_id": s["session_id"], "n": 50});
        self.call("session.history", p).unwrap().to_string()
    }
}

/// `ssh-keygen` with `args`, `input` on its stdin; none where this machine has no such program.
fn ssh_keygen(args: &[&str], input: &str) -> Option<(bool, String)> {
    use std::io::Write;
    let mut c = Command::new("ssh-keygen")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    c.stdin.take()?.write_all(input.as_bytes()).ok()?;
    let o = c.wait_with_output().ok()?;
    let said = [o.stdout, o.stderr].concat();
    Some((
        o.status.success(),
        String::from_utf8_lossy(&said).into_owned(),
    ))
}

fn copy(from: &Path, to: &Path) {
    let done = Command::new("cp")
        .arg("-a")
        .args([from, to])
        .status()
        .unwrap();
    assert!(done.success());
}

#[test]
fn a_server_has_one_identity_and_a_copy_of_its_state_another() {
    let r = Rig::new();
    let d = r.start("config.toml", "state");
    let first = r.identity();
    assert_eq!(
        (&first["identity"]["state"], &first["identity"]["origin"]),
        (&json!("ready"), &json!("first")),
        "{first}"
    );
    assert_eq!(r.ledger("identity.set"), 1);

    // Ssh reads the key, and holds the proof to be true, for its own word and purpose alone.
    let nonce = "b8Jq0v9Xl2RkTz4e";
    let proof = r.call("identity.prove", json!({ "nonce": nonce })).unwrap();
    std::fs::write(
        r.path("sig"),
        proof["signatures"][0]["ssh"].as_str().unwrap(),
    )
    .unwrap();
    std::fs::write(
        r.path("signers"),
        format!("theseus {}", first["keys"][0]["ssh"].as_str().unwrap()),
    )
    .unwrap();
    let (signers, sig) = (
        r.path("signers").display().to_string(),
        r.path("sig").display().to_string(),
    );
    let verify = |space: &str, word: &str| {
        ssh_keygen(
            &[
                "-Y", "verify", "-f", &signers, "-I", "theseus", "-n", space, "-s", &sig,
            ],
            word,
        )
    };
    match verify("identity-prove@theseus", nonce) {
        None => {
            eprintln!("SKIPPED in part: no ssh-keygen here to hold the key and the proof against")
        }
        Some((ok, said)) => {
            assert!(ok && said.contains("Good"), "{said}");
            assert!(
                !verify("identity-prove@theseus", "b8Jq0v9Xl2RkTz4f")
                    .unwrap()
                    .0
            );
            assert!(
                !verify("git", nonce).unwrap().0,
                "a proof passed for another use"
            );
        }
    }

    // No tool of a turn, and no command under the mask, gets at the private half.
    let file = std::fs::read_to_string(r.path("who/key.json")).unwrap();
    let kept: Value = serde_json::from_str(&file).unwrap();
    let seeds: Vec<&str> = (0..2)
        .map(|n| kept["keys"][n]["seed"].as_str().unwrap())
        .collect();
    let read = r.turn("Read the key.");
    assert!(read.contains("closed to every tool"), "{read}");
    let printed = r.turn("Print the key.");
    assert!(printed.contains("proc.run"), "{printed}");
    for said in [
        &read,
        &printed,
        &r.log(),
        &first.to_string(),
        &proof.to_string(),
    ] {
        assert!(
            seeds.iter().all(|s| !said.contains(s)),
            "the private half got out"
        );
    }
    drop(d);

    let d = r.start("config.toml", "state");
    assert_eq!(r.identity(), first, "the next start is the same one");
    assert_eq!(r.ledger("identity.set"), 1);
    drop(d);

    // What people copy is the state. Elsewhere it has no key, so it is somebody new, and knows who it was.
    copy(&r.path("state"), &r.path("copied"));
    std::fs::rename(r.path("who"), r.path("left-behind")).unwrap();
    for _ in 0..2 {
        let _d = r.start("config.toml", "copied");
        let now = r.identity();
        assert_ne!(now["sha256"], first["sha256"]);
        assert_eq!(now["identity"]["origin"], "restored");
        assert_eq!(now["identity"]["before"], first["identity"]["id"]);
        assert_eq!(r.ledger("identity.set"), 2, "said once");
    }
}

#[test]
fn a_bad_key_is_loud_and_a_scratch_daemon_makes_none_unasked() {
    use std::os::unix::fs::PermissionsExt;
    let r = Rig::new();
    drop(r.start("config.toml", "state"));
    let key = r.path("who/key.json");
    let before = std::fs::read(&key).unwrap();
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o644)).unwrap();
    let d = r.start("config.toml", "state");
    let i = r.identity();
    assert_eq!(i["identity"]["state"], "broken", "{i}");
    assert!(
        i["identity"]["why"]
            .as_str()
            .unwrap()
            .contains("others may read"),
        "{i}"
    );
    assert_eq!(i["keys"], json!([]));
    let refused = r.call("identity.prove", json!({ "nonce": "0123456789abcdef" }));
    assert!(refused.unwrap_err().contains("others may read"));
    assert!(r.log().contains("has no identity"), "{}", r.log());
    assert_eq!(std::fs::read(&key).unwrap(), before, "it was replaced");
    drop(d);

    // A search of the folder above, which no rule stops, finds the files, and no key in them: not of this one, which is used
    // again after a chmod, and not of one that was set aside, which another machine may still use.
    let text = String::from_utf8(before).unwrap();
    let seeds = |text: &str| -> Vec<String> {
        let v: Value = serde_json::from_str(text).unwrap();
        (0..2)
            .map(|n| v["keys"][n]["seed"].as_str().unwrap().to_string())
            .collect()
    };
    let (mine, mut aside) = (seeds(&text), text.clone());
    for (s, of) in mine.iter().zip(["Q", "R"]) {
        aside = aside.replace(
            s.as_str(),
            &format!("{}harbour0lamp+tide/in4=", of.repeat(20)),
        );
    }
    std::fs::write(r.path("who/set-aside-1-0.json"), &aside).unwrap();
    let d = r.start("config.toml", "state");
    let found = r.turn("Search for it.");
    assert!(found.contains("set-aside-1-0.json"), "{found}");
    assert!(found.contains("[redacted:identity-key-unused-"), "{found}");
    for s in mine.iter().chain(&seeds(&aside)) {
        assert!(!found.contains(s.as_str()), "{found}");
    }
    drop(d);
    let _d = r.start("plain.toml", "other");
    assert_eq!(r.identity()["identity"]["state"], "none");
    assert!(!r.path("other-identity").exists());
}
