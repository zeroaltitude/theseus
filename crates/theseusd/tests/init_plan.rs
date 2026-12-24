//! `theseus init` for the agent a person already has (issue 168), end to end: `--plan` looks and changes nothing, what is the
//! person's is said and refused, and `--apply ID` starts the real daemon through a stand-in for systemd, asks it one question of a
//! stand-in model, and asks nobody. Never the machine's own systemd, its accounts, or any daemon but this test's.
//!
//! The service's program refuses root, so these tests are skipped there.

mod common;

use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use common::model::FakeModel;
use theseus_protocol::setup::{Plan, Setup, State, Step};

/// `systemctl --user` and `loginctl` over one daemon, started by the unit's own command line, its process number in a file.
const SYSTEMD: &str = r#"#!/bin/bash
d=${FAKE:?}; unit=$HOME/.config/systemd/user/theseusd.service
echo "${0##*/} $*" >>"$d/calls"
up() { [ -f "$d/pid" ] && kill -0 "$(cat "$d/pid")" 2>/dev/null; }
case "${0##*/} $*" in
"systemctl --user is-system-running") echo running ;;
"systemctl --user is-active theseusd.service") up && { echo active; exit 0; }; echo inactive; exit 3 ;;
"systemctl --user restart theseusd.service")
  up && { kill "$(cat "$d/pid")"; while up; do sleep 0.05; done; }
  line=$(sed -n 's/^ExecStart=//p' "$unit" | tail -n 1)
  eval "setsid ${line//%/%} </dev/null >>'$d/log' 2>&1 & echo \$! >'$d/pid'" ;;
"loginctl show-user"*) cat "$d/linger" ;;
"loginctl enable-linger"*) exit 1 ;;
esac
"#;

struct Rig {
    dir: tempfile::TempDir,
    model: FakeModel,
}

impl Rig {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let model = FakeModel::start(|_| vec![]);
        model.say("Are you awake?", "I am awake.");
        let r = Self { dir, model };
        for d in ["home/.theseus/secrets", "bin", "fake"] {
            std::fs::create_dir_all(r.at(d)).unwrap();
        }
        for t in ["systemctl", "loginctl"] {
            let at = r.at("bin").join(t);
            std::fs::write(&at, SYSTEMD).unwrap();
            std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        std::fs::write(r.at("fake/linger"), "no\n").unwrap();
        r
    }

    fn at(&self, p: &str) -> PathBuf {
        self.dir.path().join(p)
    }

    fn config(&self) -> PathBuf {
        self.at("home/.theseus/theseus.toml")
    }

    /// Settings as the person's part leaves them, but for what a test must not reach.
    fn settings(&self, more: &str) {
        let key = self.at("home/.theseus/secrets/anthropic-api-key");
        std::fs::write(&key, "test-secret-value-0000").unwrap();
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
        let text = format!(
            "[model]\napi_base = \"{}\"\n\n[web]\nenabled = false\n\n[index]\nenabled = false\n\n[judge]\nenabled = false\n\n\
             [discord]\nenabled = false\n\n[tools.defer]\nenabled = false\n\n[secrets]\nanthropic_api_key = \"file:{}\"\n{more}",
            self.model.base,
            key.display()
        );
        std::fs::write(self.config(), text).unwrap();
    }

    /// `theseusd init ARGS` with nobody at a terminal: its exit status and all it said.
    fn init(&self, args: &[&str]) -> (i32, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_theseusd"))
            .env_clear()
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.at("bin").display()),
            )
            .env("HOME", self.at("home"))
            .env("USER", "ana")
            .env("FAKE", self.at("fake"))
            .arg("init")
            .args(args)
            .current_dir(self.dir.path())
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let said = [out.stdout, out.stderr].concat();
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&said).into_owned(),
        )
    }

    fn plan(&self) -> Plan {
        let (code, said) = self.init(&["--plan", "--json"]);
        assert_eq!(code, 0, "{said}");
        let p: Plan = serde_json::from_str(&said).unwrap_or_else(|e| panic!("{e}: {said}"));
        let of = Setup::of(&p.command).unwrap();
        for s in &p.steps {
            assert!(of.has(&s.name, s.state), "SETUPS does not list {s:?}");
        }
        assert!(!said.contains("test-secret-value-0000"), "{said}");
        p
    }

    fn calls(&self) -> String {
        std::fs::read_to_string(self.at("fake/calls")).unwrap_or_default()
    }

    fn pid(&self) -> Option<String> {
        let pid = std::fs::read_to_string(self.at("fake/pid")).ok()?;
        Some(pid.trim().to_string())
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        if let Some(pid) = self.pid() {
            let _ = Command::new("kill").args(["-9", &pid]).status();
        }
    }
}

fn step<'p>(p: &'p Plan, name: &str) -> &'p Step {
    (p.steps.iter().find(|s| s.name == name)).unwrap_or_else(|| panic!("no step {name}: {p:?}"))
}

fn root() -> bool {
    use std::os::unix::fs::MetadataExt as _;
    std::fs::metadata("/proc/self").unwrap().uid() == 0
}

#[test]
fn an_agent_is_given_what_is_its_persons_and_starts_nothing_before_that() {
    let r = Rig::new();
    common::cli_bin();
    // With no terminal and nothing named, nobody is asked anything: the one command is their person's.
    let (code, said) = r.init(&[]);
    assert_eq!(code, 3, "{said}");
    assert!(
        said.contains("Ask them to run it in their own terminal") && said.contains("init --keys"),
        "{said}"
    );
    assert!(!r.config().exists());
    let p = r.plan();
    let keys = step(&p, "keys");
    assert_eq!(keys.state, State::Yours);
    assert!(
        keys.run.as_ref().unwrap().ends_with("theseus init --keys"),
        "{keys:?}"
    );
    assert_eq!(step(&p, "service").state, State::ToDo);
    let (code, said) = r.init(&["--apply", &p.id]);
    assert_eq!(code, 3, "{said}");
    assert!(
        said.contains("Yours: ") && said.contains("init --keys"),
        "{said}"
    );
    // A key that is not there, and one the provider does not take, are theirs too.
    r.settings("");
    std::fs::remove_file(r.at("home/.theseus/secrets/anthropic-api-key")).unwrap();
    assert_eq!(step(&r.plan(), "keys").state, State::Yours);
    let (_, said) = r.init(&["--apply", &p.id]);
    assert!(
        said.contains("not the plan any more"),
        "the settings are part of the plan: {said}"
    );
    // One that is in 1Password needs the token's file, which is theirs to name.
    std::fs::write(
        r.config(),
        "[secrets]\nanthropic_api_key = \"op://Work/Model/key\"\n",
    )
    .unwrap();
    let p = r.plan();
    assert_eq!(
        (step(&p, "keys").state, step(&p, "service").state),
        (State::Done, State::Yours)
    );
    assert!(
        r.pid().is_none() && !r.calls().contains("restart"),
        "{}",
        r.calls()
    );
}

#[test]
fn a_plan_that_is_applied_starts_theseus_and_asks_it_one_question() {
    if root() {
        eprintln!("skipped: the service refuses root");
        return;
    }
    let r = Rig::new();
    common::cli_bin();
    r.settings("");
    let p = r.plan();
    assert_eq!(step(&p, "service").state, State::ToDo, "{p:?}");
    assert!(!r.calls().contains("restart"), "looking started something");
    let (code, said) = r.init(&["--apply", &p.id]);
    assert!(said.contains("it says: I am awake."), "{said}\n{}", log(&r));
    assert!(
        said.contains("theseus ask \"Hello! What can you do?\""),
        "{said}"
    );
    // It runs, and what is left is linger, which takes their password here.
    assert_eq!(code, 3, "{said}");
    assert!(said.contains("sudo loginctl enable-linger"), "{said}");
    std::fs::write(r.at("fake/linger"), "yes\n").unwrap();
    let after = r.plan();
    assert!(!after.has_to_do(), "{after:?}");
    assert_eq!(step(&after, "service").state, State::Done);
    // Applied again it does nothing: the same process goes on.
    let pid = r.pid();
    let (code, said) = r.init(&["--apply", &after.id]);
    assert_eq!((code, r.pid()), (0, pid.clone()), "{said}");
    // Settings that changed since it started: started again, once.
    std::thread::sleep(std::time::Duration::from_millis(20));
    r.settings("\n[tasks]\nstart = \"auto\"\n");
    let p = r.plan();
    assert!(
        step(&p, "service").does.contains("start Theseus again"),
        "{p:?}"
    );
    let (code, said) = r.init(&["--apply", &p.id]);
    assert_eq!(code, 0, "{said}");
    assert!(r.pid() != pid && r.pid().is_some());
}

fn log(r: &Rig) -> String {
    let all = std::fs::read_to_string(r.at("fake/log")).unwrap_or_default();
    common::tail(&all, 4000)
}
