//! `scripts/setup.sh` in a scratch directory (theseus-00me): the real script and the real `theseusd`, with
//! `systemctl`, `loginctl`, and `op` replaced by a stand-in that logs each call, and a scratch prefix, config, and
//! target dir. Nothing here reaches the machine's systemd, its accounts, its `/etc`, or any daemon: its service step
//! (`user-service.sh install`) writes a unit into the scratch home, and [`Rig::systemd`] stands for what starts it.
//!
//! The script refuses root, and a machine without cgroup v2: these tests are skipped there.

use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use theseus_protocol::setup::{Plan, Setup, State};

/// Every stand-in: it logs its call, says the user manager runs and linger is on, and changes nothing.
const STANDIN: &str = r#"#!/bin/bash
{ printf '%s' "${0##*/}"; printf ' %s' "$@"; echo; } >>"${FAKE:?}/calls.log"
case ${0##*/} in
systemctl) [ "$*" = "--user is-system-running" ] && echo running ;;
loginctl) echo yes ;;
esac
exit 0
"#;

/// python3 as this test finds it on its own PATH: the driver runs in a cleared
/// environment whose PATH holds only the stand-ins and the system's dirs.
fn python3() -> PathBuf {
    std::env::var_os("PATH")
        .and_then(|p| {
            std::env::split_paths(&p)
                .map(|d| d.join("python3"))
                .find(|f| f.is_file())
        })
        .unwrap_or_else(|| PathBuf::from("python3"))
}

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/setup.sh")
}

/// Whether this process runs as root: the `Uid:` line's second field.
fn root() -> bool {
    std::fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .find_map(|l| l.strip_prefix("Uid:"))
        .and_then(|l| l.split_whitespace().nth(1).map(|e| e == "0"))
        .unwrap()
}

/// One entry of a scratch tree: its path, mode, mtime (seconds, nanoseconds), and a file's bytes.
type Entry = (String, u32, i64, i64, Option<Vec<u8>>);

fn write_exe(at: &Path, text: &str) {
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(at, text).unwrap();
    std::fs::set_permissions(at, PermissionsExt::from_mode(0o755)).unwrap();
}

/// A scratch dir: `bin/` the stand-ins, `fake/` their log, `home/`, and `target/release/` a build of the five
/// binaries, whose `theseusd` runs the real one and whose others are stubs.
struct Rig {
    dir: tempfile::TempDir,
}

impl Rig {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        for tool in ["systemctl", "loginctl", "op"] {
            write_exe(&d.join("bin").join(tool), STANDIN);
        }
        write_exe(&d.join("bin/curl"), "#!/bin/sh\nexit 7\n");
        std::fs::create_dir_all(d.join("fake")).unwrap();
        std::fs::create_dir_all(d.join("home")).unwrap();
        let built = d.join("target/release");
        write_exe(
            &built.join("theseusd"),
            &format!(
                "#!/bin/sh\nexec '{}' \"$@\"\n",
                env!("CARGO_BIN_EXE_theseusd")
            ),
        );
        for b in [
            "theseus",
            "theseus-tui",
            "theseus-sim",
            "theseus-index",
            "theseus-lspd",
        ] {
            write_exe(
                &built.join(b),
                &format!("#!/bin/sh\necho 'a stand-in {b}'\n"),
            );
        }
        Self { dir }
    }

    fn at(&self, p: &str) -> PathBuf {
        self.dir.path().join(p)
    }

    fn config(&self) -> PathBuf {
        self.at("etc/theseus/theseus.toml")
    }

    /// The script with a scratch prefix and config, and no inherited Theseus settings.
    fn run(&self, more: &[&str]) -> (i32, String) {
        let out = Command::new("bash")
            .arg(script())
            .arg("--no-build")
            .arg("--prefix")
            .arg(self.at("prefix"))
            .arg("--config")
            .arg(self.config())
            .args(more)
            .env_clear()
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.at("bin").display()),
            )
            .env("HOME", self.at("home"))
            .env("FAKE", self.at("fake"))
            .env("CARGO_TARGET_DIR", self.at("target"))
            .env("LANG", "C.UTF-8")
            .current_dir(self.dir.path())
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        (out.status.code().unwrap_or(-1), text)
    }

    /// The script as an agent runs it (issue 168), on a `PATH` of the stand-ins and `path`; the plan it printed, where it did.
    fn agent(&self, more: &[&str], path: &str) -> (i32, String, Option<Plan>) {
        let config = self.config();
        let mut all = vec!["--config", config.to_str().unwrap()];
        all.extend(more);
        self.agent_of_a_new_person(&all, path)
    }

    /// The same with no config named.
    fn agent_of_a_new_person(&self, more: &[&str], path: &str) -> (i32, String, Option<Plan>) {
        let out = Command::new("bash")
            .arg(script())
            .arg("--prefix")
            .arg(self.at("prefix"))
            .args(more)
            .env_clear()
            .env("PATH", format!("{}:{path}", self.at("bin").display()))
            .env("HOME", self.at("home"))
            .env("FAKE", self.at("fake"))
            .env("CARGO_TARGET_DIR", self.at("target"))
            .env("LANG", "C.UTF-8")
            .current_dir(self.dir.path())
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout).into_owned();
        let plan: Option<Plan> = serde_json::from_str(&said).ok();
        if let Some(p) = &plan {
            let of = Setup::of(&p.command).expect("a setup of the list");
            for s in &p.steps {
                assert!(of.has(&s.name, s.state), "SETUPS does not list {s:?}");
                assert_eq!(s.say.is_some(), s.state == State::Yours, "{s:?}");
            }
        }
        let text = said + &String::from_utf8_lossy(&out.stderr);
        (out.status.code().unwrap_or(-1), text, plan)
    }

    /// `run`, with the script's stdin a terminal (a pty) that types `answer` and a newline at the Jev key's
    /// question (theseus-is8t), and nothing at any other prompt. Returns the exit code and the whole output.
    fn run_on_a_terminal(&self, more: &[&str], answer: &str) -> (i32, String) {
        const DRIVER: &str = r#"
import os, pty, sys, select
answer, script, *args = sys.argv[1:]
pid, fd = pty.fork()
if pid == 0:
    os.execvp("bash", ["bash", script] + args)
out, sent = b"", 0
while True:
    r, _, _ = select.select([fd], [], [], 60)
    if not r:
        break
    try:
        d = os.read(fd, 4096)
    except OSError:
        break
    if not d:
        break
    out += d
    asked = out.count(b"empty to skip): ")
    if asked > sent:
        os.write(fd, (answer + "\n").encode())
        sent = asked
_, status = os.waitpid(pid, 0)
sys.stdout.write(out.decode(errors="replace"))
sys.exit(os.waitstatus_to_exitcode(status))
"#;
        let out = Command::new(python3())
            .args(["-I", "-c", DRIVER, answer])
            .arg(script())
            .arg("--no-build")
            .arg("--prefix")
            .arg(self.at("prefix"))
            .arg("--config")
            .arg(self.config())
            .args(more)
            .env_clear()
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.at("bin").display()),
            )
            .env("HOME", self.at("home"))
            .env("FAKE", self.at("fake"))
            .env("CARGO_TARGET_DIR", self.at("target"))
            .env("LANG", "C.UTF-8")
            .current_dir(self.dir.path())
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).replace('\r', "");
        (out.status.code().unwrap_or(-1), text)
    }

    /// Every file and dir under the scratch dir but the stand-ins' log.
    fn tree(&self) -> Vec<Entry> {
        let top = self.dir.path();
        let mut all = vec![];
        let mut stack = vec![top.to_path_buf()];
        while let Some(p) = stack.pop() {
            for e in std::fs::read_dir(&p).unwrap() {
                let e = e.unwrap();
                let rel = e.path().strip_prefix(top).unwrap().display().to_string();
                if rel.starts_with("fake") {
                    continue;
                }
                let m = std::fs::symlink_metadata(e.path()).unwrap();
                let bytes = m.is_file().then(|| std::fs::read(e.path()).unwrap());
                if m.is_dir() {
                    stack.push(e.path());
                }
                all.push((rel, m.mode() & 0o7777, m.mtime(), m.mtime_nsec(), bytes));
            }
        }
        all.sort();
        all
    }

    /// A stand-in for systemd that knows one service, started or not, and a `theseus` that answers while it is started.
    fn systemd(&self) {
        write_exe(
            &self.at("bin/systemctl"),
            r#"#!/bin/bash
echo "systemctl $*" >>"${FAKE:?}/calls.log"
case "$*" in
"--user is-system-running") echo running ;;
"--user is-active "*) [ -e "$FAKE/up" ] || { echo inactive; exit 3; }; echo active ;;
"--user enable --now "* | "--user restart "*) : >"$FAKE/up" ;;
esac
"#,
        );
        write_exe(
            &self.at("target/release/theseus"),
            "#!/bin/sh\ncase \"$*\" in *health*) [ -e \"$FAKE/up\" ] || exit 1 ;; esac\necho 'theseus, a stand-in'\n",
        );
    }

    /// The files of the model memory searches with, as a download leaves them.
    fn has_model(&self) {
        let at = self.at("home/.cache/theseus/models/nomic-embed-text-v1.5");
        std::fs::create_dir_all(&at).unwrap();
        for f in ["model.safetensors", "tokenizer.json"] {
            std::fs::write(at.join(f), "a stand-in").unwrap();
        }
    }

    /// What the service was told to do since the last look.
    fn told(&self) -> Vec<String> {
        let all = self.calls();
        std::fs::remove_file(self.at("fake/calls.log")).ok();
        let told = |c: &&String| c.contains(" enable --now ") || c.contains(" restart ");
        all.iter().filter(told).cloned().collect()
    }

    fn calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.at("fake/calls.log"))
            .unwrap_or_default()
            .lines()
            .map(String::from)
            .collect()
    }
}

/// A rig, unless this machine can't run the script: as root, or without cgroup v2 (its preflight's FAIL).
macro_rules! rig {
    () => {{
        if root() {
            eprintln!("skipped: the script refuses root");
            return;
        }
        let r = Rig::new();
        let (_, out) = r.run(&["--dry-run"]);
        if out.contains("FAIL  cgroup v2") {
            eprintln!("skipped: this machine has no cgroup v2");
            return;
        }
        r
    }};
}

#[test]
fn a_second_daemon_needs_its_own_state_dir_and_socket_and_a_bad_option_is_a_usage_error() {
    let r = rig!();
    let (code, out) = r.run(&["--unit", "theseus-scratch"]);
    assert_eq!(code, 2, "{out}");
    assert!(
        out.contains("give it its own --state-dir and --socket"),
        "{out}"
    );
    let (code, out) = r.run(&["--unit", "a/b", "--state-dir", "s", "--socket", "k"]);
    assert_eq!(code, 2, "{out}");
    assert!(out.contains("a unit's name is letters"), "{out}");
    let (code, out) = r.run(&["--no-such-option"]);
    assert_eq!(code, 2, "{out}");
    assert!(!r.at("prefix").exists() && !r.config().exists());
}

/// A dry run prints every step and changes nothing: no file is written, and the stand-ins were only asked to read.
#[test]
fn a_dry_run_prints_every_step_and_changes_nothing() {
    let r = rig!();
    std::fs::remove_file(r.at("fake/calls.log")).ok();
    let before = r.tree();
    let token = r.at("home/op-token");
    std::fs::write(&token, "SENTINEL-not-a-token\n").unwrap();
    std::fs::set_permissions(&token, PermissionsExt::from_mode(0o600)).unwrap();
    let before_token = r.tree();
    let (code, out) = r.run(&["--dry-run", "--op-token-file", token.to_str().unwrap()]);
    assert_eq!(code, 0, "{out}");
    for want in [
        "dry run: every command that would change something is printed with a leading +",
        "== 1. preflight",
        "ok    token file: ",
        "== 3. install",
        "+ install -m 0755 ",
        "== 4. config",
        "+ install -d -m 0750 ",
        "== 5. check",
        "== 6. service: theseusd.service",
        "+ systemctl --user enable --now theseusd.service",
        "== 7. health",
        "(dry run) Nothing was changed.",
    ] {
        assert!(out.contains(want), "{want:?} missing from:\n{out}");
    }
    assert!(!out.contains("SENTINEL"), "{out}");
    assert_eq!(r.tree(), before_token, "a dry run changed a file");
    assert_ne!(before, before_token);
    for c in r.calls() {
        assert!(
            c == "systemctl --user is-system-running"
                || c.starts_with("systemctl --user show ")
                || c.starts_with("loginctl show-user "),
            "a dry run asked a stand-in to {c:?}"
        );
    }
}

/// The sandbox is the default only where this host's self-test ran a job (theseus-fdxy): l1 there, and nothing set
/// (l0) with the reason in the header where it did not. The run says which, whichever host runs the test.
fn the_sandbox_default_follows_the_host(out: &str, text: &str) {
    let runs = out.contains("sandbox: L1, the sandbox, runs on this host");
    assert!(
        runs || out.contains("sandbox: L1, the sandbox, cannot run on this host"),
        "{out}"
    );
    assert_eq!(text.contains("\ndefault = \"l1\""), runs, "{text}");
    let said = if runs {
        "# L1, the sandbox, runs on this host"
    } else {
        "# L1, the sandbox, cannot run on this host"
    };
    assert!(text.contains(said), "{text}");
}

/// A first run installs the binaries and writes the config from the template: its directory 0750, the file 0640,
/// every secret an op:// placeholder, the projects dir the operator's, and a header; then it stops for the operator
/// (exit 3). A second run changes nothing and says so. Once the operator's secrets are in, the check runs and passes,
/// and the run says which keys differ from the template, never a value.
#[test]
fn a_first_run_writes_the_config_a_second_changes_nothing_and_the_check_follows_the_edit() {
    let r = rig!();
    let (code, out) = r.run(&[]);
    assert_eq!(code, 3, "{out}");
    for b in ["theseusd", "theseus", "theseus-tui", "theseus-index"] {
        assert_eq!(
            std::fs::read(r.at("prefix").join(b)).unwrap(),
            std::fs::read(r.at("target/release").join(b)).unwrap(),
            "{b}"
        );
    }
    // theseus-sim is built for the size check and the benches, never installed (theseus-rwpbg.5).
    assert!(!r.at("prefix/theseus-sim").exists());
    let cfg = r.config();
    let mode = |p: &Path| std::fs::metadata(p).unwrap().mode() & 0o777;
    assert_eq!(mode(&cfg), 0o640);
    assert_eq!(mode(cfg.parent().unwrap()), 0o750);
    let text = std::fs::read_to_string(&cfg).unwrap();
    assert!(
        text.starts_with("# Theseus's config on this machine, written by scripts/setup.sh"),
        "{text}"
    );
    assert!(text.contains("\nprojects_dir = \"~/projects\"\n"), "{text}");
    the_sandbox_default_follows_the_host(&out, &text);
    let secrets: Vec<&str> = text
        .split("\n[secrets]\n")
        .nth(1)
        .unwrap()
        .lines()
        .take_while(|l| !l.starts_with('['))
        .filter(|l| l.contains('='))
        .collect();
    assert!(secrets.len() >= 8, "{text}");
    for l in &secrets {
        let v = l.split_once('=').unwrap().1.trim();
        assert!(
            v.starts_with("\"op://<"),
            "a secret that is not a placeholder: {l}"
        );
    }
    for want in [
        "installed 4 (0 already matched)",
        "wrote ",
        "each an op:// placeholder",
        "Stopped before the check and the service: your turn.",
    ] {
        assert!(out.contains(want), "{want:?} missing from:\n{out}");
    }
    // It loads, as the daemon will read it.
    let loads = Command::new(env!("CARGO_BIN_EXE_theseusd"))
        .env_remove("OP_SERVICE_ACCOUNT_TOKEN")
        .env_remove("THESEUS_OP_TOKEN_FILE")
        .arg("--config")
        .arg(&cfg)
        .args(["config", "--sparse"])
        .output()
        .unwrap();
    assert!(
        loads.status.success(),
        "{}",
        String::from_utf8_lossy(&loads.stderr)
    );

    // The second run: nothing changes, and each step says so.
    let after_first = r.tree();
    let (code, again) = r.run(&[]);
    assert_eq!(code, 3, "{again}");
    assert_eq!(r.tree(), after_first, "a second run changed a file");
    for want in [
        "all 4 match the build: nothing to install",
        "it exists, and says what the template says: nothing to do",
    ] {
        assert!(again.contains(want), "{want:?} missing from:\n{again}");
    }

    // With every key in a file, no token is needed: the run goes to its end, and the service runs.
    let edited = operators_edit(&r, &text);
    r.systemd();
    let (code, out) = r.run(&[]);
    assert_eq!(code, 0, "{out}");
    for want in [
        "it exists: left as it is. Where it differs from the template (keys only; values are never shown):",
        "another value:         [secrets] anthropic_api_key",
        "only yours:            [discord] enabled",
        "only the template's:  [secrets] github_token",
        "ok    the config loads, and every secret resolves",
        "ok    unit: no stop hook, KillMode=process",
        "Done: theseusd runs as the user service theseusd.service",
    ] {
        assert!(out.contains(want), "{want:?} missing from:\n{out}");
    }
    assert!(
        !out.contains(&r.at("home/key").display().to_string()),
        "a value was shown:\n{out}"
    );
    assert_eq!(std::fs::read_to_string(&cfg).unwrap(), edited);
}

/// An update of a Theseus that runs, with every key in a file or in the service's own environment.
#[test]
fn an_update_starts_a_service_that_runs_again_and_a_key_of_its_own_environment_stops_nothing() {
    let r = rig!();
    r.run(&[]);
    let cfg = r.config();
    let edited = operators_edit(&r, &std::fs::read_to_string(&cfg).unwrap());
    r.systemd();
    r.told();
    let (code, out) = r.run(&[]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(r.told(), ["systemctl --user enable --now theseusd.service"]);

    // The unit is another one by now (a shell's PATH is in it), and the service runs: it is started again.
    let unit = r.at("home/.config/systemd/user/theseusd.service");
    let written = std::fs::read_to_string(&unit).unwrap();
    std::fs::write(&unit, format!("{written}# older\n")).unwrap();
    let (code, out) = r.run(&[]);
    assert_eq!(code, 0, "{out}");
    let told = r.told();
    assert_eq!(
        told.last().unwrap(),
        "systemctl --user restart theseusd.service",
        "{told:?}"
    );
    assert_eq!(std::fs::read_to_string(&unit).unwrap(), written);
    let (code, out) = r.run(&[]);
    assert_eq!((code, r.told()), (0, vec![]), "{out}");
    assert!(
        out.contains("the unit matches the plan, is active"),
        "{out}"
    );

    // A key in the service's own environment is no fault of the settings, and stops nothing.
    let env = edited.replacen(
        &format!(
            "anthropic_api_key = \"file:{}\"",
            r.at("home/key").display()
        ),
        "anthropic_api_key = \"env:MADE_UP_KEY\"",
        1,
    );
    assert_ne!(env, edited);
    std::fs::write(&cfg, env).unwrap();
    let (code, out) = r.run(&[]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("MADE_UP_KEY is not set in this shell"),
        "{out}"
    );
}

/// The operator's edit of the config the script wrote (`text`): a stand-in key from a private file in every
/// secret's place, no vault reference left, no GitHub token (`check` would ask GitHub about one), and Discord, the
/// web UI, and the index tender off. Written, and returned.
fn operators_edit(r: &Rig, text: &str) -> String {
    let key = r.at("home/key");
    std::fs::write(&key, "stand-in-not-a-key").unwrap();
    std::fs::set_permissions(&key, PermissionsExt::from_mode(0o600)).unwrap();
    let edited: String = text
        .lines()
        .filter(|l| !l.starts_with("github_token = "))
        .map(|l| match l.split_once(" = \"op://") {
            Some((name, _)) => format!("{name} = \"file:{}\"\n", key.display()),
            None => format!("{l}\n"),
        })
        .collect::<String>()
        .replace(
            "\n[tools]\n",
            "\n[discord]\nenabled = false\n\n[web]\nenabled = false\n\n[index]\nenabled = false\n\n[tools]\n",
        );
    std::fs::write(r.config(), &edited).unwrap();
    edited
}

/// The `[secrets]` entry `name` of the config the script wrote, as written.
fn secret_line(cfg: &Path, name: &str) -> Option<String> {
    let text = std::fs::read_to_string(cfg).unwrap();
    let secrets = text.split("\n[secrets]\n").nth(1)?;
    secrets
        .lines()
        .take_while(|l| !l.starts_with('['))
        .find(|l| l.starts_with(&format!("{name} = ")))
        .map(String::from)
}

/// With no terminal, or under `--yes`, the Jev key's question is never asked (theseus-is8t): the config keeps the
/// template's placeholder, the judge stays off until it is filled in, and the run says so.
#[test]
fn a_run_with_no_terminal_or_under_yes_never_asks_for_the_jev_key() {
    for more in [&[][..], &["--yes"][..]] {
        let r = rig!();
        let (code, out) = r.run(more);
        assert_eq!(code, 3, "{out}");
        assert!(out.contains("Jev: not asked"), "{out}");
        assert!(!out.contains("Jev key reference"), "asked:\n{out}");
        let line = secret_line(&r.config(), "jev_api_key").unwrap();
        assert!(line.contains("op://<"), "the placeholder stays: {line}");
    }
}

/// `--jev-key` answers the question in advance: an `op://` reference or `env:NAME` is written as given, `skip`
/// removes the entry, and a value (anything else) is refused before anything is written.
#[test]
fn jev_key_names_a_reference_or_skips_and_never_takes_a_value() {
    for (given, want) in [
        (
            "op://Work/Jev/key",
            Some("jev_api_key = \"op://Work/Jev/key\""),
        ),
        ("env:JEV_KEY", Some("jev_api_key = \"env:JEV_KEY\"")),
        ("skip", None),
    ] {
        let r = rig!();
        let (code, out) = r.run(&["--jev-key", given]);
        assert_eq!(code, 3, "{given}: {out}");
        assert_eq!(
            secret_line(&r.config(), "jev_api_key").as_deref(),
            want,
            "{given}"
        );
        assert!(
            out.contains(if want.is_some() {
                "Jev: the key is"
            } else {
                "Jev: skipped"
            }),
            "{given}: {out}"
        );
        // The rest of the config is as before: the other placeholders stay.
        assert!(secret_line(&r.config(), "anthropic_api_key")
            .unwrap()
            .contains("op://<"));
        // It loads, as the daemon will read it.
        let loads = Command::new(env!("CARGO_BIN_EXE_theseusd"))
            .env_remove("OP_SERVICE_ACCOUNT_TOKEN")
            .env_remove("THESEUS_OP_TOKEN_FILE")
            .arg("--config")
            .arg(r.config())
            .args(["config", "--sparse"])
            .output()
            .unwrap();
        assert!(
            loads.status.success(),
            "{given}: {}",
            String::from_utf8_lossy(&loads.stderr)
        );
    }
    let r = rig!();
    let key = "sk-ant-api03-0123456789abcdefghijklmnopqrstuvwxyz";
    let (code, out) = r.run(&["--jev-key", key]);
    assert_eq!(code, 2, "{out}");
    assert!(
        !out.contains(key) || out.contains("never the key itself"),
        "{out}"
    );
    assert!(!r.config().exists(), "a refused answer wrote nothing");
}

/// On a terminal the question is asked once: a reference is written, an empty answer skips it (the entry goes,
/// so the run is not stopped for it, and the judge stays off), and a typed key is refused, asked for again up to three times, and then taken as a skip.
#[test]
fn on_a_terminal_the_jev_key_is_asked_once_and_skipping_leaves_the_judge_off() {
    let have_python = Command::new(python3()).arg("-V").output().is_ok();
    if !have_python {
        eprintln!("skipped: no python3 to drive a terminal");
        return;
    }
    let r = rig!();
    let (code, out) = r.run_on_a_terminal(&[], "env:JEV_KEY");
    assert_eq!(code, 3, "{out}");
    assert!(out.contains("Jev key reference (op://"), "{out}");
    assert_eq!(out.matches("Jev key reference (op://").count(), 1, "{out}");
    assert_eq!(
        secret_line(&r.config(), "jev_api_key").as_deref(),
        Some("jev_api_key = \"env:JEV_KEY\"")
    );
    let r = rig!();
    let (code, out) = r.run_on_a_terminal(&[], "");
    assert_eq!(code, 3, "{out}");
    assert!(out.contains("Jev: skipped. The judge stays off"), "{out}");
    assert_eq!(secret_line(&r.config(), "jev_api_key"), None);
    // Under --yes, even on a terminal, it is never asked.
    let r = rig!();
    let (code, out) = r.run_on_a_terminal(&["--yes"], "env:JEV_KEY");
    assert_eq!(code, 3, "{out}");
    assert!(
        out.contains("Jev: not asked") && !out.contains("Jev key reference"),
        "{out}"
    );
    assert!(secret_line(&r.config(), "jev_api_key")
        .unwrap()
        .contains("op://<"));
    // A typed key is refused and never reaches the config.
    let r = rig!();
    let key = "sk-ant-api03-0123456789abcdefghijklmnopqrstuvwxyz";
    let (_, out) = r.run_on_a_terminal(&[], key);
    assert!(out.contains("not a reference"), "{out}");
    assert_eq!(out.matches("Jev key reference (op://").count(), 3, "{out}");
    let cfg = std::fs::read_to_string(r.config()).unwrap();
    assert!(!cfg.contains(key), "the typed key reached the config");
    assert_eq!(secret_line(&r.config(), "jev_api_key"), None, "{out}");
}

/// The one step called `name`.
fn step<'p>(p: &'p Plan, name: &str) -> &'p theseus_protocol::setup::Step {
    (p.steps.iter().find(|s| s.name == name)).unwrap_or_else(|| panic!("no step {name}: {p:?}"))
}

/// For the agent a person already has (issue 168): the plan is the shared type, looking changes nothing, another plan's id does
/// nothing, the plan's own does what it said and no more, and what is left is the person's, with the one command they run.
#[test]
fn an_agent_does_the_plan_it_was_shown_and_nothing_else() {
    let r = rig!();
    r.has_model();
    let system = "/usr/bin:/bin";
    let before = r.tree();
    let (code, out, plan) = r.agent(&["--no-build", "--plan", "--json"], system);
    let plan = plan.unwrap_or_else(|| panic!("no plan: {out}"));
    assert_eq!(code, 0, "{out}");
    assert_eq!(step(&plan, "programs").state, State::ToDo);
    let (_, text, _) = r.agent(&["--no-build", "--plan"], system);
    // The command it ends with repeats the options the id is made from.
    assert!(
        text.contains(" --no-build --apply ") && text.contains(&plan.id),
        "{text}"
    );
    let (code, out, _) = r.agent(&["--no-build", "--apply", "0123456789ab"], system);
    assert_eq!(code, 2, "{out}");
    assert!(
        out.contains("nothing was done") && out.contains(" --no-build --plan"),
        "{out}"
    );
    // Another prefix is another plan.
    let elsewhere = r.at("elsewhere");
    let other = [
        "--no-build",
        "--prefix",
        elsewhere.to_str().unwrap(),
        "--apply",
        &plan.id,
    ];
    assert_eq!(r.agent(&other, system).0, 2);
    for both in [["--plan", "--dry-run"], ["--json", "--dry-run"]] {
        assert_eq!(r.agent(&both, system).0, 2, "{both:?}");
    }
    assert_eq!(r.tree(), before, "looking, or a refusal, changed something");

    let (code, out, _) = r.agent(&["--no-build", "--apply", &plan.id, "--wait"], system);
    assert_eq!(code, 3, "the settings are the person's: {out}");
    assert!(
        r.at("prefix/theseusd").is_file() && !r.config().exists(),
        "{out}"
    );
    let (_, _, after) = r.agent(&["--no-build", "--plan", "--json"], system);
    let after = after.unwrap();
    assert_eq!(step(&after, "programs").state, State::Done);
    let settings = step(&after, "settings");
    assert_eq!(settings.state, State::Yours);
    // A config that an option names is written by the script; `theseus init` is for the person's own.
    let run = settings.run.as_ref().unwrap();
    assert!(
        run.starts_with("scripts/setup.sh ")
            && run.contains(" --config ")
            && !run.contains("--plan"),
        "{settings:?}"
    );
    if !Path::new("/etc/theseus/theseus.toml").exists() {
        let (_, out, plan) = r.agent_of_a_new_person(&["--no-build", "--plan", "--json"], system);
        let plan = plan.unwrap_or_else(|| panic!("no plan: {out}"));
        let run = step(&plan, "settings").run.clone().unwrap();
        assert!(run.ends_with("/prefix/theseus init --keys"), "{run}");
    }
    let tree = r.tree();
    let (code, out, _) = r.agent(&["--no-build", "--apply", &after.id], system);
    assert_eq!(code, 3, "what is left is the person's: {out}");
    assert!(
        out.contains("Nothing else to do here") && out.contains("Yours: "),
        "{out}"
    );
    assert_eq!(r.tree(), tree);
}

/// The work goes into the background, so that no time limit of an agent's ends it, and `--wait` ends as it did. A download that did
/// not get through stops nothing: Theseus is there, and the model memory searches with stays to do.
#[test]
fn an_apply_works_in_the_background_and_waiting_says_how_it_ended() {
    let r = rig!();
    let system = "/usr/bin:/bin";
    let ask = |a: &[&str]| r.agent(&[&["--no-build"], a].concat(), system);
    let (code, out, _) = ask(&["--wait"]);
    assert!(code == 2 && out.contains("No setup was started"), "{out}");
    let (_, _, plan) = ask(&["--plan", "--json"]);
    let (code, out, _) = ask(&["--apply", &plan.unwrap().id]);
    assert!(
        code == 0 && out.contains("in the background") && out.contains("scripts/setup.sh --wait"),
        "{out}"
    );
    let (code, out, _) = ask(&["--wait"]);
    assert_eq!(code, 3, "the settings are the person's: {out}");
    assert!(
        out.contains("It ended on ")
            && out.contains("WARN  memory's model did not come")
            && out.contains("There are no settings at "),
        "{out}"
    );
    let log = std::fs::read_to_string(r.at("home/.cache/theseus/setup/log")).unwrap();
    assert!(
        log.contains("-- it ended after ") && log.contains("memory's model did not come"),
        "{log}"
    );
    let memory = || step(&ask(&["--plan", "--json"]).2.unwrap(), "memory").state;
    assert_eq!(memory(), State::ToDo);
    r.has_model();
    assert_eq!(memory(), State::Done);
}

/// What the installed service names is part of the plan, and the work in the background finds the plan the same.
#[test]
fn an_update_of_a_service_with_a_state_dir_is_the_plan_that_was_shown() {
    let r = rig!();
    r.has_model();
    write_exe(
        &r.at("bin/systemctl"),
        &STANDIN.replace(
            "systemctl) ",
            "systemctl) [[ $* == *ExecStart* ]] && echo '{ path=/x/theseusd ; argv[]=/x/theseusd --state-dir /srv/t --socket /srv/t.sock ; }'; ",
        ),
    );
    let ask = |a: &[&str]| r.agent(&[&["--no-build"], a].concat(), "/usr/bin:/bin");
    let id = ask(&["--plan", "--json"]).2.unwrap().id;
    let (code, out, _) = ask(&["--apply", &id, "--wait"]);
    assert!(code == 3 && r.at("prefix/theseusd").is_file(), "{out}");
    let log = std::fs::read_to_string(r.at("home/.cache/theseus/setup/log")).unwrap();
    assert!(
        log.contains("  state dir: /srv/t\n") && log.contains("  socket:    /srv/t.sock\n"),
        "{log}"
    );
}

/// One setup at a time: while one works, a plan says so and a second is refused, and one that was cut off is said to be.
#[test]
fn a_setup_under_way_is_said_and_no_second_one_begins() {
    let r = rig!();
    let system = "/usr/bin:/bin";
    let ask = |a: &[&str]| r.agent(&[&["--no-build"], a].concat(), system);
    let (_, _, plan) = ask(&["--plan", "--json"]);
    let id = plan.unwrap().id;
    // A stand-in for the work: a process, its number and the moment it began.
    let mut work = Command::new("bash")
        .args(["-c", "read -r _"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let at = r.at("home/.cache/theseus/setup");
    std::fs::create_dir_all(&at).unwrap();
    let stat = std::fs::read_to_string(format!("/proc/{}/stat", work.id())).unwrap();
    let began = stat
        .rsplit(") ")
        .next()
        .unwrap()
        .split(' ')
        .nth(19)
        .unwrap();
    let checkout = std::fs::canonicalize(script()).unwrap();
    let checkout = checkout.ancestors().nth(2).unwrap().display();
    let given = format!(
        "--prefix {} --config {}",
        r.at("prefix").display(),
        r.config().display()
    );
    std::fs::write(at.join("of"), format!("{checkout} {given} --no-build")).unwrap();
    std::fs::write(at.join("pid"), format!("{} {began}\n", work.id())).unwrap();
    std::fs::write(at.join("log"), "== 2. build\n").unwrap();
    let (_, out, plan) = ask(&["--plan", "--json"]);
    let plan = plan.unwrap_or_else(|| panic!("no plan: {out}"));
    assert_eq!(plan.id, id, "the same plan, being done");
    let first = plan.steps.iter().find(|s| s.state == State::ToDo).unwrap();
    assert!(first.does.starts_with("UNDER WAY for "), "{first:?}");
    let (_, text, _) = ask(&["--plan"]);
    assert!(
        text.contains("It is being done now") && !text.contains("To do it: "),
        "{text}"
    );
    let (code, out, _) = ask(&["--apply", &id]);
    assert!(code == 2 && out.contains("nothing was started"), "{out}");
    // Another setup, of a second daemon say, is not the one under way; it has to wait all the same.
    let elsewhere = ["--no-build", "--state-dir", "/x", "--plan"];
    assert!(!r.agent(&elsewhere, system).1.contains("being done now"));
    // The number of a process that began at another moment is nobody's.
    std::fs::write(at.join("pid"), format!("{} 1\n", work.id())).unwrap();
    assert!(ask(&["--plan"]).1.contains("To do it: "));
    drop(work.stdin.take());
    work.wait().unwrap();
    let (code, out, _) = ask(&["--wait"]);
    assert!(code == 1 && out.contains("cut off before its end"), "{out}");
}

/// A machine with no compiler: that is one line with sudo, the person's own, and comes before anything is fetched or built.
#[test]
fn what_needs_root_is_asked_for_once_and_before_anything_else() {
    let r = rig!();
    let tools = r.at("tools");
    std::fs::create_dir_all(&tools).unwrap();
    for t in [
        "bash",
        "awk",
        "cat",
        "cmp",
        "cut",
        "df",
        "dirname",
        "env",
        "git",
        "grep",
        "head",
        "id",
        "mktemp",
        "nproc",
        "paste",
        "python3",
        "readlink",
        "realpath",
        "rm",
        "sed",
        "sha256sum",
        "sort",
        "stat",
        "tail",
        "timeout",
        "tr",
        "uname",
        "wc",
        "xargs",
    ] {
        let from = ["/usr/bin", "/bin"].map(|d| Path::new(d).join(t));
        if let Some(from) = from.iter().find(|f| f.exists()) {
            std::os::unix::fs::symlink(from, tools.join(t)).unwrap();
        }
    }
    write_exe(&tools.join("apt-get"), STANDIN);
    std::fs::remove_file(r.at("bin/curl")).unwrap();
    let path = tools.display().to_string();
    let (_, out, plan) = r.agent(&["--plan", "--json"], &path);
    let plan = plan.unwrap_or_else(|| panic!("no plan: {out}"));
    let system = step(&plan, "system");
    assert_eq!(system.state, State::Yours, "{plan:?}");
    let run = system.run.as_ref().unwrap();
    assert!(
        run.starts_with("sudo apt-get update") && run.contains("build-essential cmake curl"),
        "{run}"
    );
    assert!(
        system.does.ends_with("cc c++ make cmake curl"),
        "{system:?}"
    );
    assert_eq!(run.lines().count(), 1, "one line to copy: {run}");
    write_exe(&tools.join("curl"), STANDIN);
    let (_, out, plan) = r.agent(&["--plan", "--json"], &path);
    let plan = plan.unwrap_or_else(|| panic!("no plan: {out}"));
    assert!(!step(&plan, "system").does.ends_with("curl"), "{plan:?}");
    for later in ["rust", "node", "build", "programs"] {
        assert_eq!(step(&plan, later).state, State::ToDo, "{later}");
    }
    std::fs::remove_file(r.at("fake/calls.log")).ok();
    let before = r.tree();
    let (code, out, _) = r.agent(&["--apply", &plan.id], &path);
    assert_eq!(code, 3, "{out}");
    assert!(
        out.contains(run.as_str()) && out.contains("nothing was done"),
        "{out}"
    );
    assert_eq!(r.tree(), before);
    let fetched = r
        .calls()
        .iter()
        .any(|c| c.starts_with("curl") || c.starts_with("apt-get"));
    assert!(!fetched, "{:?}", r.calls());
}

/// The service that is installed is read first: one whose program only an administrator can replace stays as it is, and so does one
/// whose settings are a note in 1Password; the programs of the person's own are put in place all the same.
#[test]
fn an_installed_service_of_another_kind_stays_as_it_is() {
    let r = rig!();
    // `/usr/bin/env` stands for a program in a folder of the administrator's.
    let kinds = [
        ("/usr/bin/env", "/x.toml", "only an administrator can write"),
        (
            "/none/theseusd",
            "op://Work/Theseus/note",
            "a note in 1Password",
        ),
    ];
    for (program, config, why) in kinds {
        write_exe(
            &r.at("bin/systemctl"),
            &STANDIN.replace(
                "systemctl) ",
                &format!(
                    "systemctl) [[ $* == *ExecStart* ]] && echo '{{ path={program} ; argv[]={program} --config {config} ; }}'; "
                ),
            ),
        );
        let (_, out, plan) =
            r.agent_of_a_new_person(&["--no-build", "--plan", "--json"], "/usr/bin:/bin");
        let plan = plan.unwrap_or_else(|| panic!("no plan: {out}"));
        let service = step(&plan, "service");
        assert_eq!(service.state, State::Done, "{plan:?}");
        assert!(service.does.contains(why), "{service:?}");
        assert_eq!(step(&plan, "programs").state, State::ToDo);
    }
}
