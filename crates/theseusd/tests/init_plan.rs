//! `theseus init` for the agent a person already has (issue 168), end to end: `--plan` looks and changes nothing, what is the
//! person's is said and refused, and `--apply ID` starts the real daemon through a stand-in for systemd, asks it one question of a
//! stand-in model, and asks nobody. Never the machine's own systemd, its accounts, or any daemon but this test's.
//!
//! The service's program refuses root, so these tests are skipped there.

mod common;

use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use common::model::FakeModel;
use theseus_protocol::setup::{Plan, Setup, State, Step};

/// The other three things Theseus needs, as `[secrets]` lines.
const OTHERS: [&str; 3] = ["brave_api_key", "jev_api_key", "discord_bot_token"];
/// A maker who is down: somebody is there, and hangs up. An address where nobody listens is not refused on every machine: WSL with
/// its host's network drops what is sent there, and whoever asks waits.
fn down() -> &'static str {
    static AT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    AT.get_or_init(|| {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = l.local_addr().unwrap().to_string();
        std::thread::spawn(move || l.incoming().for_each(drop));
        at
    })
}

/// `systemctl --user` and `loginctl` over one daemon, started by the unit's own command line, its process number in a file.
const SYSTEMD: &str = r#"#!/bin/bash
d=${FAKE:?}; unit=$HOME/.config/systemd/user/theseusd.service
echo "${0##*/} $*" >>"$d/calls"
up() { [ -f "$d/pid" ] && kill -0 "$(cat "$d/pid")" 2>/dev/null; }
case "${0##*/} $*" in
"systemctl --user is-system-running") echo running ;;
"systemctl --user show --property=ExecStart --value theseusd.service")
  line=$(sed -n 's/^ExecStart=//p' "$unit" 2>/dev/null | tail -n 1 | tr -d '"')
  [ -z "$line" ] || echo "{ path=${line%% *} ; argv[]=$line ; ignore_errors=no }" ;;
"systemctl --user is-active theseusd.service") [ ! -f "$d/mute" ] || exit 124; up && { echo active; exit 0; }; echo inactive; exit 3 ;;
"systemctl --user restart theseusd.service")
  up && { kill "$(cat "$d/pid")"; while up; do sleep 0.05; done; }
  line=$(sed -n 's/^ExecStart=//p' "$unit" | tail -n 1)
  while read -r v; do export "${v//\"/}"; done < <(sed -n 's/^Environment=//p' "$unit")
  eval "setsid ${line//%/%} </dev/null >>'$d/log' 2>&1 & echo \$! >'$d/pid'" ;;
"systemctl --user show --property=Environment --value theseusd.service")
  sed -n 's/^Environment=//p' "$unit" 2>/dev/null | tr '\n' ' ' ;;
"systemctl --user show --property=DropInPaths --value theseusd.service") cat "$d/dropins" 2>/dev/null ;;
"loginctl show-user"*) cat "$d/linger" ;;
"loginctl enable-linger"*) exit 1 ;;
esac
"#;

struct Rig {
    dir: tempfile::TempDir,
    model: FakeModel,
    /// Where the other three makers are.
    down: String,
}

impl Rig {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let model = FakeModel::start(|_| vec![]);
        model.say("Are you awake?", "I am awake.");
        let down = down().to_string();
        let r = Self { dir, model, down };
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
        let down = &self.down;
        let key = self.at("home/.theseus/secrets/anthropic-api-key");
        std::fs::write(&key, "test-secret-value-0000").unwrap();
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
        let mut text = format!(
            "[model]\napi_base = \"{}\"\n\n[web]\nenabled = false\n\n[index]\nenabled = false\n\n\
             [judge]\napi_base = \"http://{down}\"\n\n\
             [discord]\nrest_proxy = \"{down}\"\ngateway_proxy = \"ws://{down}\"\n\n\
             [tools.defer]\nenabled = false\n\n[secrets]\nanthropic_api_key = \"file:{}\"\n",
            self.model.base,
            key.display()
        );
        for name in OTHERS {
            if !more.contains(name) {
                text.push_str(&format!("{name} = \"file:{}\"\n", key.display()));
            }
        }
        std::fs::write(self.config(), text + more).unwrap();
        self.bound("home/.theseus");
    }

    /// The bot knows its person: the bindings in `dir`.
    fn bound(&self, dir: &str) {
        std::fs::create_dir_all(self.at(dir)).unwrap();
        let bindings = "[[dm]]\nuser = \"900000000000000101\"\nname = \"Ana Quill\"\n";
        std::fs::write(self.at(dir).join("bindings.toml"), bindings).unwrap();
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
            // Never the machine's own settings, which would be found where this test has none.
            .env("THESEUS_TEST_SYSTEM_CONFIG", self.at("etc/theseus.toml"))
            .arg("init")
            .args(args)
            .args(["--search-base", &format!("http://{}", self.down)])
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
    if root() {
        eprintln!("skipped: it is never set up as root");
        return;
    }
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
    let mut vault = "[secrets]\nanthropic_api_key = \"op://Work/Model/key\"\n".to_string();
    std::fs::write(r.config(), &vault).unwrap();
    let keys = r.plan();
    let keys = &step(&keys, "keys").does;
    assert!(
        keys.starts_with("missing: Web search (there is no brave_api_key")
            && keys.contains("There: Claude"),
        "{keys}"
    );
    for name in OTHERS {
        vault.push_str(&format!("{name} = \"op://Work/{name}/key\"\n"));
    }
    std::fs::write(r.config(), &vault).unwrap();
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
    // What the person has to hear is at its end, read off these settings.
    for part in ["Tell your person", "sandbox", "waits for your yes"] {
        assert!(said.contains(part), "{part}: {said}");
    }
    // It runs, and what is left is linger, which takes their password here.
    assert_eq!(code, 3, "{said}");
    assert!(said.contains("sudo loginctl enable-linger"), "{said}");
    std::fs::write(r.at("fake/linger"), "yes\n").unwrap();
    let after = r.plan();
    assert!(!after.has_to_do(), "{after:?}");
    assert_eq!(step(&after, "service").state, State::Done);
    // Where systemd does not say in time whether it runs, nothing is said of it, and nothing is to be stopped.
    std::fs::write(r.at("fake/mute"), "").unwrap();
    let (code, said) = r.init(&["--plan"]);
    assert!(code == 1 && said.contains("did not say in time"), "{said}");
    assert!(!said.contains("shutdown"), "{said}");
    std::fs::remove_file(r.at("fake/mute")).unwrap();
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

/// A network that drops what it is sent, three makers behind it: one look waits a few seconds, and not twenty for each of them.
#[test]
fn a_look_waits_for_no_network() {
    if root() {
        eprintln!("skipped: it is never set up as root");
        return;
    }
    // One that listens and takes nobody up: with its queue full, a connection is neither made nor refused.
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = l.local_addr().unwrap();
    let brief = std::time::Duration::from_millis(300);
    let mut waiting = Vec::new();
    let full = loop {
        match TcpStream::connect_timeout(&at, brief) {
            Ok(s) => waiting.push(s),
            Err(e) => break e,
        }
        assert!(waiting.len() < 900, "the queue has no end");
    };
    assert_eq!(full.kind(), std::io::ErrorKind::TimedOut, "{full}");
    let mut r = Rig::new();
    common::cli_bin();
    r.down = at.to_string();
    r.settings("");
    let since = std::time::Instant::now();
    let p = r.plan();
    let took = since.elapsed().as_secs();
    let keys = step(&p, "keys");
    assert_eq!(keys.state, State::Done, "{keys:?}");
    assert_eq!(keys.does.matches("did not answer").count(), 3, "{keys:?}");
    assert!((4..15).contains(&took), "{took} s");
}

/// A key that is a variable of the service: what this shell has says nothing of it. Where the running Theseus has none it is the
/// person's; once their service is given it, only a start again is needed.
#[test]
fn a_key_in_the_services_environment_is_the_services_to_say() {
    if root() {
        eprintln!("skipped: the service refuses root");
        return;
    }
    let r = Rig::new();
    common::cli_bin();
    r.settings("");
    let text = std::fs::read_to_string(r.config()).unwrap();
    let key = r.at("home/.theseus/secrets/anthropic-api-key");
    let env = text.replace(&format!("file:{}", key.display()), "env:MADE_UP_KEY");
    std::fs::write(r.config(), env).unwrap();
    let p = r.plan();
    assert_eq!(step(&p, "keys").state, State::Done, "not known yet: {p:?}");
    let (code, said) = r.init(&["--apply", &p.id]);
    assert_eq!(code, 1, "it has no key to answer with: {said}");
    let p = r.plan();
    assert_eq!(step(&p, "keys").state, State::Yours, "{p:?}");
    // As `systemctl --user edit` would give it; nothing is started again by that.
    let unit = r.at("home/.config/systemd/user/theseusd.service");
    let given = std::fs::read_to_string(&unit).unwrap()
        + "\nEnvironment=\"MADE_UP_KEY=test-secret-value-0000\"\n";
    std::fs::write(&unit, &given).unwrap();
    let p = r.plan();
    assert_eq!(
        (step(&p, "keys").state, step(&p, "service").state),
        (State::Done, State::ToDo),
        "{p:?}"
    );
    let (_, said) = r.init(&["--apply", &p.id]);
    assert!(said.contains("it says: I am awake."), "{said}\n{}", log(&r));
    assert_eq!(std::fs::read_to_string(&unit).unwrap(), given);
}

/// Keys in 1Password need the token's file, also where the service runs already without one: that is said, and it is not started
/// onto keys it can't read. A drop-in may be what gives it the token.
#[test]
fn keys_that_come_to_be_in_1password_need_the_tokens_file_first() {
    if root() {
        eprintln!("skipped: it is never set up as root");
        return;
    }
    let r = Rig::new();
    common::cli_bin();
    r.settings("discord_bot_token = \"op://Work/Bot/token\"\n");
    let unit = r.at("home/.config/systemd/user/theseusd.service");
    std::fs::create_dir_all(unit.parent().unwrap()).unwrap();
    let (program, config) = (env!("CARGO_BIN_EXE_theseusd"), r.config());
    let text = format!(
        "[Service]\nExecStart=\"{program}\" --config \"{}\"",
        config.display()
    );
    std::fs::write(&unit, format!("{text}\n")).unwrap();
    let p = r.plan();
    let service = step(&p, "service");
    assert_eq!(service.state, State::Yours, "{p:?}");
    let run = service.run.as_ref().unwrap();
    assert!(
        run.contains("--op-token-file") && run.contains(&r.config().display().to_string()),
        "of these settings, and no others: {run}"
    );
    std::fs::write(&unit, format!("{text} --op-token-file \"/home/ana/op\"\n")).unwrap();
    assert_eq!(step(&r.plan(), "service").state, State::ToDo);
    std::fs::write(&unit, format!("{text}\n")).unwrap();
    std::fs::write(
        r.at("fake/dropins"),
        "/home/ana/.config/systemd/user/theseusd.service.d/op.conf\n",
    )
    .unwrap();
    assert_eq!(step(&r.plan(), "service").state, State::ToDo);
}

/// A second setup beside a service takes nothing over: `--dir` with other settings is said to be another Theseus's.
#[test]
fn another_setup_never_takes_the_service_over() {
    if root() {
        eprintln!("skipped: it is never set up as root");
        return;
    }
    let r = Rig::new();
    common::cli_bin();
    r.settings("");
    let unit = r.at("home/.config/systemd/user/theseusd.service");
    std::fs::create_dir_all(unit.parent().unwrap()).unwrap();
    let text = format!(
        "[Service]\nExecStart=\"{}\" --config \"{}\"\n",
        env!("CARGO_BIN_EXE_theseusd"),
        r.config().display()
    );
    std::fs::write(&unit, &text).unwrap();
    let dir = r.at("second");
    let dir = dir.to_str().unwrap();
    r.bound("second");
    let mut args = vec!["--dir", dir, "--yes", "--install"];
    for flag in ["--model-key", "--search-key", "--jev-key", "--token"] {
        args.extend([flag, "env:MADE_UP_KEY"]);
    }
    let (code, said) = r.init(&args);
    assert_eq!(code, 3, "{said}");
    assert!(said.contains("a service here already"), "{said}");
    let (_, said) = r.init(&["--dir", dir, "--plan"]);
    assert!(
        said.contains("another Theseus") && !said.contains("To do it"),
        "{said}"
    );
    assert_eq!(std::fs::read_to_string(&unit).unwrap(), text);
    assert!(r.pid().is_none() && !r.calls().contains("restart"));
}

/// A service that is there is gone on with: its unit is not written again, whatever program and token file it names, and settings
/// that are a note in 1Password are said and not replaced.
#[test]
fn a_service_that_is_there_keeps_its_program_and_its_settings() {
    if root() {
        eprintln!("skipped: the service refuses root");
        return;
    }
    let r = Rig::new();
    common::cli_bin();
    r.settings("");
    // Another folder's program, as the administrator's would be: here a second name for the same build.
    let kept = r.at("kept/theseusd");
    std::fs::create_dir_all(kept.parent().unwrap()).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_theseusd"), &kept).unwrap();
    let unit = r.at("home/.config/systemd/user/theseusd.service");
    std::fs::create_dir_all(unit.parent().unwrap()).unwrap();
    let text = format!(
        "[Service]\nExecStart=\"{}\" --config \"{}\"\n",
        kept.display(),
        r.config().display()
    );
    std::fs::write(&unit, &text).unwrap();
    let p = r.plan();
    let does = &step(&p, "service").does;
    assert!(
        does.contains("program stays") && does.contains("kept/theseusd"),
        "{does}"
    );
    let (_, said) = r.init(&["--apply", &p.id]);
    assert!(said.contains("it says: I am awake."), "{said}\n{}", log(&r));
    assert_eq!(std::fs::read_to_string(&unit).unwrap(), text);
    // A note in 1Password is not a machine without settings.
    std::fs::remove_file(r.config()).unwrap();
    let note = text.replace(&r.config().display().to_string(), "op://Work/Theseus/note");
    std::fs::write(&unit, note).unwrap();
    let (code, said) = r.init(&["--plan", "--json"]);
    assert_eq!(code, 1, "{said}");
    assert!(said.contains("a note in 1Password"), "{said}");
}

fn log(r: &Rig) -> String {
    let all = std::fs::read_to_string(r.at("fake/log")).unwrap_or_default();
    common::tail(&all, 4000)
}
