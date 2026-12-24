//! `theseus-lspd setup`, `--remove` and `update` (issue 161) on a home of the test's own, with a stand-in for the user's service
//! manager that runs what it is told to start: from nothing to an answered question, run again, changed by hand, and taken away.
//! Nothing here reaches this machine's own services: every program that could is the stand-in's.

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const LSPD: &str = env!("CARGO_BIN_EXE_theseus-lspd");

/// The user's service manager: `systemctl --user` as far as the setup asks it, and `systemd-run`. A unit is on when its pid file
/// names a live process. `$FAKE/refuse` names a verb it fails at.
const SYSTEMCTL: &str = r#"#!/bin/bash
shift; verb=$1; shift
echo "$verb $*" >> "$FAKE/calls"
[ "$(cat "$FAKE/refuse" 2>/dev/null)" = "$verb" ] && { echo "refused by the test" >&2; exit 1; }
unit=${!#}; units=$XDG_CONFIG_HOME/systemd/user
file() { if [ -f "$units/$1" ]; then echo "$units/$1"; else echo "$units/${1%%@*}@.${1##*.}"; fi; }
on() { [ -f "$FAKE/$1.pid" ] && kill -0 "$(cat "$FAKE/$1.pid")" 2>/dev/null; }
start() {
  on "$1" && return 0
  local of=${1#*@}
  read -ra words <<< "$(sed -n "s|^ExecStart=||p" "$(file "$1")")"
  words=("${words[@]//%h/$HOME}"); words=("${words[@]//%i/${of%.*}}")
  grep -q "^Type=oneshot" "$(file "$1")" && { "${words[@]}" < /dev/null >> "$FAKE/$1.log" 2>&1; return; }
  [ -n "${words[0]}" ] || words=(sleep 600)
  setsid "${words[@]}" < /dev/null > /dev/null 2>> "$FAKE/$1.log" & echo $! > "$FAKE/$1.pid"
}
stop() { on "$1" && kill "$(cat "$FAKE/$1.pid")"; while on "$1"; do sleep 0.02; done; rm -f "$FAKE/$1.pid"; }
case $verb in
show)
  case "$*" in *Version*) echo Version=255; exit 0 ;; esac
  on "$unit" && echo ActiveState=active || echo ActiveState=inactive
  [ -f "$FAKE/$unit.enabled" ] && echo UnitFileState=enabled || echo UnitFileState=disabled
  [ -f "$(file "$unit")" ] && echo "FragmentPath=$(file "$unit")" || echo FragmentPath=
  echo "DropInPaths=$(ls "$units/$unit.d"/*.conf 2>/dev/null | tr '\n' ' ')" ;;
list-units) for p in "$FAKE"/*.pid; do n=$(basename "$p" .pid); [[ $n == $unit ]] && echo "$n loaded active running"; done; true ;;
list-unit-files) exit 1 ;;
enable) : > "$FAKE/$unit.enabled"; case "$*" in *--now*) start "$unit" ;; esac ;;
disable) rm -f "$FAKE/$unit.enabled"; case "$*" in *--now*) stop "$unit" ;; esac ;;
start) start "$unit" ;;
restart) stop "$unit"; start "$unit" ;;
stop) [[ $unit == *.service || $unit == *.timer ]] || unit=$unit.service; stop "$unit" ;;
esac
"#;

const SYSTEMD_RUN: &str = r#"#!/bin/bash
while [ $# -gt 0 ]; do case $1 in --unit) unit=$2; shift 2 ;; -*) shift ;; *) break ;; esac; done
setsid "$@" < /dev/null > /dev/null 2>> "$FAKE/$unit.log" & echo $! > "$FAKE/$unit.service.pid"
"#;

/// What the stand-ins, the clone's script and git run.
const TOOLS: [&str; 18] = [
    "bash", "sh", "env", "sed", "cat", "ls", "tr", "grep", "basename", "sleep", "setsid", "touch",
    "git", "script", "rm", "mkdir", "uname", "dirname",
];

struct Rig {
    dir: tempfile::TempDir,
}

impl Drop for Rig {
    fn drop(&mut self) {
        for e in std::fs::read_dir(self.at("fake"))
            .into_iter()
            .flatten()
            .flatten()
        {
            if e.path().extension().is_some_and(|x| x == "pid") {
                let pid = std::fs::read_to_string(e.path()).unwrap_or_default();
                let _ = Command::new("kill")
                    .arg(pid.trim())
                    .stderr(Stdio::null())
                    .status();
            }
        }
    }
}

impl Rig {
    fn new() -> Self {
        let r = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        for d in ["home", "fake", "run"] {
            std::fs::create_dir_all(r.at(d)).unwrap();
        }
        r.program("bin/systemctl", SYSTEMCTL);
        r.program("bin/systemd-run", SYSTEMD_RUN);
        r.program("bin/journalctl", "#!/bin/sh\necho 'its last words'\n");
        std::fs::create_dir(r.at("tools")).unwrap();
        for t in TOOLS {
            let mut at = ["/usr/bin", "/bin"]
                .map(|d| Path::new(d).join(t))
                .into_iter();
            let at = at.find(|p| p.exists()).unwrap_or_else(|| panic!("no {t}"));
            std::os::unix::fs::symlink(at, r.at("tools").join(t)).unwrap();
        }
        r
    }

    /// Its own `PATH`: the stand-ins, and the few tools they and git need. What else the machine has, a Node or a server of its own, is not
    /// the test's.
    fn path(&self) -> String {
        format!(
            "{}:{}",
            self.at("bin").display(),
            self.at("tools").display()
        )
    }

    /// With a Python server, which is the fake one of `theseus-lsp`, and a project for it.
    fn with_python() -> Self {
        let r = Self::new();
        let fake = Path::new(LSPD).with_file_name("theseus-lsp-fake");
        assert!(fake.is_file(), "build the workspace: no {}", fake.display());
        r.program(
            "home/.local/bin/ty",
            &format!("#!/bin/sh\nexec {}\n", fake.display()),
        );
        r.file("home/projects/one/pyproject.toml", "");
        r.file(
            "home/projects/one/m.py",
            "def total\nlet x = total\nlet y = total\n",
        );
        r
    }

    fn at(&self, p: &str) -> PathBuf {
        self.dir.path().canonicalize().unwrap().join(p)
    }

    fn file(&self, p: &str, text: &str) {
        let p = self.at(p);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn program(&self, p: &str, text: &str) {
        self.file(p, text);
        std::fs::set_permissions(self.at(p), std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn read(&self, p: &str) -> String {
        std::fs::read_to_string(self.at(p)).unwrap_or_default()
    }

    fn run_as(&self, program: &Path, args: &[&str], env: &[(&str, &str)]) -> (i32, String) {
        let mut c = Command::new(program);
        c.args(args)
            .env_clear()
            .env("HOME", self.at("home"))
            .env("PATH", self.path())
            .env("XDG_RUNTIME_DIR", self.at("run"))
            .env("XDG_CONFIG_HOME", self.at("home/.config"))
            .env("FAKE", self.at("fake"))
            .env("THESEUS_TEST_SYSTEM_CONFIG", self.at("etc/theseus.toml"))
            .stdin(Stdio::null());
        for (k, v) in env {
            c.env(k, v);
        }
        let out = c.output().unwrap();
        let text = [out.stdout, out.stderr].concat();
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&text).into_owned(),
        )
    }

    /// At a terminal, where a person answers each question with a line of `answers`.
    fn typed(&self, args: &[&str], answers: &str) -> String {
        use std::io::Write;
        let mut c = Command::new("script");
        c.args(["-qec", &format!("{LSPD} {}", args.join(" ")), "/dev/null"])
            .env_clear()
            .env("HOME", self.at("home"))
            .env("PATH", self.path())
            .env("XDG_RUNTIME_DIR", self.at("run"))
            .env("XDG_CONFIG_HOME", self.at("home/.config"))
            .env("FAKE", self.at("fake"))
            .env("THESEUS_TEST_SYSTEM_CONFIG", self.at("etc/theseus.toml"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        let mut child = c.spawn().unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(answers.as_bytes())
            .unwrap();
        String::from_utf8_lossy(&child.wait_with_output().unwrap().stdout).replace('\r', "")
    }

    fn run(&self, args: &[&str]) -> (i32, String) {
        self.run_as(Path::new(LSPD), args, &[])
    }

    /// The plan of `args`, as a program reads it.
    fn plan(&self, args: &[&str]) -> serde_json::Value {
        let (code, said) = self.run(&[args, &["--plan", "--json"]].concat());
        assert_eq!(code, 0, "{said}");
        serde_json::from_str(&said).unwrap_or_else(|e| panic!("{e}: {said}"))
    }

    /// The plan of `args` shown, then done as it was shown.
    fn apply(&self, args: &[&str]) -> (i32, String) {
        let id = self.plan(args)["id"].as_str().unwrap().to_string();
        self.run(&[args, &["--apply", &id]].concat())
    }

    /// Every file under the home and its bytes, links as where they lead.
    fn home(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        fn walk(d: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
                let (p, t) = (e.path(), e.file_type().unwrap());
                // The clone is moved by its own script.
                if p.ends_with("theseus-lsp/served") {
                    continue;
                }
                if t.is_dir() {
                    out.insert(p.clone(), Vec::new());
                    walk(&p, out);
                } else if t.is_file() {
                    out.insert(p.clone(), std::fs::read(&p).unwrap());
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(&self.at("home"), &mut out);
        out
    }

    fn runs(&self, unit: &str) -> bool {
        let pid = self.read(&format!("fake/{unit}.pid"));
        !pid.is_empty() && Path::new("/proc").join(pid.trim()).exists()
    }
}

const HUB: &str = "home/.config/theseus-lsp/hub.toml";
const UNIT: &str = "theseus-lsp-hub.service";
const THESEUS: &str = "theseusd.service";
const BROKER: &str = "home/.local/lib/theseus-lsp/theseus-lspd";

/// From nothing to an answered question, again with nothing to do, and away again with the home as it was.
#[test]
fn a_person_sets_it_up_with_one_command_and_takes_it_away_with_another() {
    let r = Rig::with_python();
    let before = r.home();
    let (code, said) = r.run(&["setup", "--plan"]);
    assert_eq!(code, 0, "{said}");
    assert!(
        said.contains("ty") && said.contains("rustup component add rust-analyzer"),
        "{said}"
    );
    assert!(said.contains("~/.config/theseus-lsp/hub.toml"), "{said}");
    assert!(before == r.home(), "a plan writes nothing");
    let (code, _) = r.run(&["setup"]);
    assert_eq!(
        (code, before == r.home()),
        (3, true),
        "nor does one that nobody can answer"
    );

    let (code, said) = r.apply(&["setup"]);
    assert_eq!(code, 0, "{said}");
    assert!(
        said.contains("ty answered: m.py has `total`, and where it is used was found"),
        "{said}"
    );
    assert!(r.runs(UNIT));
    let lsp = r.read("home/.theseus/lsp/lsp.toml");
    let hub = r.at("run/theseus-lsp/hub.sock");
    assert!(
        lsp.contains(&format!("hub = \"{}\"", hub.display())),
        "{lsp}"
    );
    for p in [
        HUB,
        "home/.theseus/lsp/lsp.toml",
        "home/.theseus/lsp/setup.sums",
    ] {
        let mode = std::fs::metadata(r.at(p)).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "{p}");
    }
    nothing_to_do_again(&r);
    taken_away(&r, &before);
}

/// Run again with nothing to change: it only looks.
fn nothing_to_do_again(r: &Rig) {
    let set_up = r.home();
    let calls = r.read("fake/calls").lines().count();
    let (code, said) = r.apply(&["setup"]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("nothing to change"), "{said}");
    let p = r.plan(&["setup"]);
    let left = |s: &&serde_json::Value| s["state"] == "to_do";
    assert_eq!(p["steps"].as_array().unwrap().iter().find(left), None);
    assert!(set_up == r.home());
    let more: Vec<String> = r
        .read("fake/calls")
        .lines()
        .skip(calls)
        .map(String::from)
        .collect();
    assert!(
        more.iter().all(|c| c.starts_with("show")),
        "it only asked: {more:?}"
    );
}

/// Taken away again: not without a yes, and then the home is as it was.
fn taken_away(r: &Rig, before: &BTreeMap<PathBuf, Vec<u8>>) {
    let set_up = r.home();
    let (code, said) = r.run(&["setup", "--remove"]);
    assert_eq!(code, 3, "{said}");
    assert!(set_up == r.home(), "not without a yes");
    let (code, said) = r.apply(&["setup", "--remove"]);
    assert_eq!(code, 0, "{said}");
    assert!(!r.runs(UNIT));
    let mut after = r.home();
    // Folders every home has sooner or later stay, empty.
    after.retain(|p, _| !(p.is_dir() && !before.contains_key(p)));
    let left: Vec<_> = after.keys().filter(|p| !before.contains_key(*p)).collect();
    assert!(
        before.keys().all(|p| after.contains_key(p)) && left.is_empty(),
        "{left:?}"
    );
    for gone in [
        "home/.config/theseus-lsp",
        "home/.local/lib/theseus-lsp",
        "home/.theseus/lsp",
    ] {
        assert!(!r.at(gone).join("hub.toml").exists());
    }
    let (code, said) = r.run(&["setup", "--remove"]);
    assert_eq!(code, 0);
    assert!(said.contains("nothing to take away"), "{said}");
}

/// The hub's settings as the setup writes them (issues 144, 161): read as the hub reads them; its rust-analyzer runs no build script and no macro; it serves
/// the projects folder and never the keys or Theseus's state.
#[test]
fn the_hub_example_is_read_and_runs_no_build_script() {
    let r = Rig::with_python();
    let ra = "home/.rustup/toolchains/stable-aarch64-unknown-linux-gnu/bin/rust-analyzer";
    r.program(ra, "#!/bin/sh\n");
    r.program(
        "home/.nvm/versions/node/v24.18.0/bin/node",
        "#!/bin/sh\necho v24.18.0\n",
    );
    let ts = "home/.local/share/theseus-lsp/typescript/node_modules";
    r.program(&format!("{ts}/typescript/bin/tsc"), "#!/bin/sh\n");
    r.file(
        &format!("{ts}/typescript/package.json"),
        r#"{"name":"typescript","version":"7.1.2"}"#,
    );
    std::fs::create_dir_all(r.at(&format!("{ts}/.bin"))).unwrap();
    std::os::unix::fs::symlink("../typescript/bin/tsc", r.at(&format!("{ts}/.bin/tsc"))).unwrap();
    let (code, said) = r.apply(&["setup"]);
    assert_eq!(code, 0, "{said}");
    let h = r.at("home");
    for p in ["projects/game", ".theseus", ".ssh"] {
        std::fs::create_dir_all(h.join(p)).unwrap();
    }
    let var = |name: &str| match name {
        "HOME" => Some(h.display().to_string()),
        "XDG_RUNTIME_DIR" => Some("/run/user/1000".to_string()),
        _ => None,
    };
    let c = theseus_lspd::hub::HubConfig::load(&r.at(HUB), &var).unwrap();
    assert_eq!(
        c.socket,
        PathBuf::from("/run/user/1000/theseus-lsp/hub.sock")
    );
    assert_eq!(c.serves, [h.join("projects")]);
    assert_eq!(c.launch, theseus_lspd::hub::Launch::Systemd);
    let langs: Vec<&String> = c.languages.keys().collect();
    assert_eq!(langs, ["python", "rust", "typescript"]);
    let most = c.languages.values().map(|l| l.memory_max_mib).max();
    assert!(most <= Some(c.memory_budget_mib), "each fits the budget");
    assert!(c.refuses("rust", &h.join("projects/game")).is_none());
    for p in [".theseus", ".ssh"] {
        assert!(c.refuses("rust", &h.join(p)).is_some(), "{p}");
    }
    let unit = std::fs::read_to_string(r.at("home/.config/systemd/user").join(UNIT)).unwrap();
    assert!(
        unit.contains("--hub --config %h/.config/theseus-lsp/hub.toml"),
        "{unit}"
    );
    // Its walls are enforced: a user manager skips InaccessiblePaths without a user namespace (issue 145).
    assert!(
        unit.lines().any(|l| l.trim() == "PrivateUsers=yes") && unit.contains("InaccessiblePaths="),
        "{unit}"
    );
    // Each broker sees the binary the example names, and never the keys.
    let hidden = c.hidden_for("rust");
    assert!(!hidden.iter().any(|h| c.lspd.starts_with(h)), "{hidden:?}");
    assert!(hidden.iter().any(|h| h.ends_with(".ssh")), "{hidden:?}");
}

/// Nothing to set up with, no manager to run it, root's or a job's shell: said, and nothing written.
#[test]
fn where_it_cannot_be_set_up_it_says_why_and_writes_nothing() {
    let r = Rig::new();
    let (code, said) = r.apply(&["setup"]);
    assert_eq!(code, 3, "{said}");
    assert!(
        said.contains("yours  server-rust") && said.contains("rustup"),
        "{said}"
    );
    let job = [("THESEUS_SESSION", "ses_1")];
    for what in ["setup", "update"] {
        let (code, said) = r.run_as(Path::new(LSPD), &[what], &job);
        assert_eq!(code, 1);
        assert!(
            said.contains("in their own terminal: theseus lsp setup"),
            "{said}"
        );
    }
    r.program("home/.local/bin/ty", "#!/bin/sh\n");
    let (code, said) = r.apply(&["setup"]);
    assert_eq!(code, 3, "{said}");
    assert!(said.contains("--folder DIR"), "no folder is there: {said}");
    let (code, said) = r.run(&["setup", "--plan", "--folder", "~"]);
    assert_eq!(code, 1, "{said}");
    assert!(said.contains("too much"), "{said}");
    r.program("bin/systemctl", "#!/bin/sh\necho 'no bus' >&2\nexit 1\n");
    let (code, said) = r.run(&["setup", "--plan"]);
    assert_eq!(code, 1, "{said}");
    assert!(
        said.contains("does not answer") && said.contains("WSL"),
        "{said}"
    );
    assert!(!r.at("home/.config").exists() && !r.at("home/.theseus").exists());
    assert_eq!(r.run(&["setup", "--what"]).0, 2);
}

/// For the agent a person already has (issue 168): each step says whose it is, only the plan that was shown is done, and what
/// is the person's own is said and left.
#[test]
fn an_agent_does_the_plan_it_was_shown_and_leaves_the_persons_own() {
    let r = Rig::with_python();
    // Theseus runs here: a process of the test's own, which the rig ends.
    let mut theseus = Command::new("sleep").arg("600").spawn().unwrap();
    r.file(&format!("fake/{THESEUS}.pid"), &theseus.id().to_string());
    let before = r.home();
    let p = r.plan(&["setup"]);
    let steps = p["steps"].as_array().unwrap();
    let state = |name: &str| {
        let s = steps.iter().find(|s| s["name"] == name);
        s.map(|s| s["state"].as_str().unwrap()).unwrap_or("none")
    };
    assert_eq!(
        (state("server-python"), state("server-rust")),
        ("done", "yours")
    );
    for s in ["program", "settings", "unit", "theseus", "service"] {
        assert_eq!(state(s), "to_do", "{s}: {p:#}");
    }
    assert_eq!(state("restart"), "yours");
    for s in steps.iter().filter(|s| s["state"] == "yours") {
        // What needs more than one command says how, and names none: here there is neither rustup nor a Node.
        let run = s["run"].as_str();
        assert_eq!(
            run.is_none(),
            s["name"].as_str().unwrap().starts_with("server-"),
            "{s}"
        );
        for part in ["say", "check"] {
            assert!(
                s[part].as_str().is_some_and(|t| !t.is_empty()),
                "{part} of {s}"
            );
        }
    }
    let id = p["id"].as_str().unwrap();
    assert_eq!(
        r.plan(&["setup"])["id"],
        id,
        "the same machine, the same plan"
    );
    // Something changed since: another plan, so nothing is done.
    r.program(
        "home/.rustup/toolchains/stable-x/bin/rust-analyzer",
        "#!/bin/sh\n",
    );
    let (code, said) = r.run(&["setup", "--apply", id]);
    assert_eq!(code, 1, "{said}");
    assert!(
        said.contains("not the plan any more") && said.contains("--plan"),
        "{said}"
    );
    std::fs::remove_dir_all(r.at("home/.rustup")).unwrap();
    assert!(before == r.home());
    let (code, said) = r.run(&["setup", "--apply", id]);
    assert_eq!(code, 0, "{said}");
    let calls = r.read("fake/calls");
    assert!(
        !calls.contains(&format!("restart {THESEUS}")),
        "that is the person's: {calls}"
    );
    assert!(
        said.contains(&format!("systemctl --user restart {THESEUS}")),
        "{said}"
    );
    for both in [
        &["setup", "--json"][..],
        &["setup", "--plan", "--apply", "x"],
        &["setup", "--apply"],
    ] {
        assert_eq!(r.run(both).0, 2, "{both:?}");
    }
    drop(r);
    theseus.wait().unwrap();
}

/// A service that does not start leaves the home as it was, and so does one that is changed and does not come up again.
#[test]
fn a_setup_that_fails_puts_everything_back() {
    let r = Rig::with_python();
    let before = r.home();
    for verb in ["enable", "start"] {
        r.file("fake/refuse", verb);
        let (code, said) = r.apply(&["setup"]);
        assert_eq!(code, 1, "{said}");
        assert!(
            said.contains("as it was before") && said.contains("its last words"),
            "{said}"
        );
        assert!(before == r.home(), "after a failed {verb}: {said}");
        assert!(!r.runs(UNIT) && !r.at(&format!("fake/{UNIT}.enabled")).exists());
    }
}

/// What a person made or changed is theirs: a hub made by hand is recognised and nothing is offered, whatever is found.
#[test]
fn a_hub_made_by_hand_is_recognised_and_left_alone() {
    let r = Rig::with_python();
    let program = r.at("home/.local/bin/ty");
    let hub = "# mine\nserves = [\"~/projects\"]\nmemory_budget_mib = 10240\n[languages.python]\ncommand = [\"~/.local/bin/ty\", \"server\"]\nmemory_max_mib = 1024\n";
    r.file(HUB, hub);
    r.file(
        "home/.config/systemd/user/theseus-lsp-hub.service",
        "# mine\n",
    );
    r.file(
        "etc/theseus.toml",
        &format!(
            "[lsp]\nenabled = true\nhub = \"{}\"\n",
            r.at("run/theseus-lsp/hub.sock").display()
        ),
    );
    let before = r.home();
    for more in [
        &["setup"][..],
        &["setup", "--plan"],
        &["setup", "--plan", "--json"],
        &["setup", "--folder", "~/other"],
        &["setup", "--remove"],
        &["update"],
    ] {
        let (code, said) = r.run(more);
        assert_eq!(code, 0, "{more:?}: {said}");
        assert!(before == r.home(), "{more:?}");
        assert!(
            !said.contains("get it") && !said.contains("[lsp]"),
            "{more:?} offers something: {said}"
        );
    }
    assert!(
        r.read("fake/calls").is_empty(),
        "the manager was not even asked"
    );
    let (_, said) = r.run(&["setup"]);
    assert!(
        said.contains("set up by hand") && said.contains("python for the projects in ~/projects"),
        "{said}"
    );
    // What is not there any more is said.
    std::fs::remove_file(program).unwrap();
    assert!(r.run(&["setup"]).1.contains("is not there"));
}

/// Run again after a change: a server found since is added while the hub goes on; a file the person changed is not written.
#[test]
fn a_server_found_later_is_added_and_a_changed_file_is_left() {
    let r = Rig::with_python();
    assert_eq!(r.apply(&["setup"]).0, 0);
    let pid = r.read(&format!("fake/{UNIT}.pid"));
    r.program(
        "home/.rustup/toolchains/stable-aarch64-unknown-linux-gnu/bin/rust-analyzer",
        "#!/bin/sh\n",
    );
    let (code, said) = r.apply(&["setup"]);
    assert_eq!(code, 0, "{said}");
    assert!(
        said.contains("+ [languages.rust]") && !said.contains("- "),
        "{said}"
    );
    assert!(r.read(HUB).contains("stable-aarch64"));
    assert!(
        said.contains("Nothing was asked, so that no server that runs is stopped"),
        "{said}"
    );
    assert_eq!(r.read(&format!("fake/{UNIT}.pid")), pid, "the same hub");
    let languages = r.read("run/theseus-lsp/hub-languages.json");
    assert!(
        languages.contains("rust") && languages.contains("python"),
        "{languages}"
    );

    // Now the person's own: it is said what it lacks, and it stays, also when all is taken away.
    let mine = format!(
        "{}\n# mine\n",
        r.read(HUB).split("[languages.rust]").next().unwrap()
    );
    r.file(HUB, &mine);
    let (code, said) = r.apply(&["setup", "--folder", "~/projects"]);
    assert_eq!(code, 0, "{said}");
    assert!(
        said.contains("You changed") && said.contains("[languages.rust]"),
        "{said}"
    );
    assert_eq!(r.read(HUB), mine);
    let (code, said) = r.apply(&["setup", "--remove"]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("stays: you changed it"), "{said}");
    assert_eq!(r.read(HUB), mine);
    assert!(!r.runs(UNIT) && !r.at(BROKER).exists());
}

/// A unit the person changed in the manager's own way is theirs: it is not stopped, and all it needs stays.
#[test]
fn a_service_the_person_changed_is_not_stopped() {
    let r = Rig::with_python();
    assert_eq!(r.apply(&["setup"]).0, 0);
    r.file(
        &format!("home/.config/systemd/user/{UNIT}.d/override.conf"),
        "[Service]\nNice=5\n",
    );
    let before = r.home();
    let (code, said) = r.apply(&["setup", "--remove"]);
    assert_eq!(code, 3, "{said}");
    assert!(said.contains("override.conf") && r.runs(UNIT), "{said}");
    assert!(before == r.home());
}

/// The program is replaced when this one's version is newer, only where the setup put it, and nothing is stopped for it.
#[test]
fn an_update_replaces_an_older_program_of_the_setups_and_nothing_else() {
    let r = Rig::with_python();
    assert_eq!(r.apply(&["setup"]).0, 0);
    let pid = r.read(&format!("fake/{UNIT}.pid"));
    let (code, said) = r.run(&["update"]);
    assert_eq!(code, 0);
    assert!(said.contains("up to date"), "{said}");
    // An older one, as an earlier Theseus's setup would have left it: on the list.
    let old = "#!/bin/sh\necho 'theseus-lspd 1.0.0'\n";
    r.program("home/older", old);
    std::fs::rename(r.at("home/older"), r.at(BROKER)).unwrap();
    let (code, said) = r.run(&["update"]);
    assert_eq!(code, 0);
    assert!(
        said.contains("nothing to update"),
        "one that is not as it was written is nobody's to replace: {said}"
    );
    let sums = r.read("home/.theseus/lsp/setup.sums");
    let sum = |p: &str| {
        let out = Command::new("sha256sum").arg(r.at(p)).output().unwrap();
        String::from_utf8_lossy(&out.stdout)
            .split(' ')
            .next()
            .unwrap()
            .to_string()
    };
    let line = |l: &str| match l.ends_with("theseus-lspd") {
        true => format!("{}  {}\n", sum(BROKER), r.at(BROKER).display()),
        false => format!("{l}\n"),
    };
    r.file(
        "home/.theseus/lsp/setup.sums",
        &sums.lines().map(line).collect::<String>(),
    );
    let (code, said) = r.run(&["update"]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("is") && said.contains("now"), "{said}");
    assert_eq!(
        std::fs::read(r.at(BROKER)).unwrap(),
        std::fs::read(LSPD).unwrap()
    );
    assert_eq!(r.read(&format!("fake/{UNIT}.pid")), pid);
    assert!(r.runs(UNIT));
}

const OWN: &str = "theseus-lsp@py-theseus.service";
const MOVER: &str = "theseus-lsp-served@theseus.timer";

/// Git in `dir`, with the test's own home.
fn git(r: &Rig, dir: &str, args: &[&str]) {
    let mut c = Command::new("git");
    c.arg("-C")
        .arg(r.at(dir))
        .args(["-c", "user.name=t", "-c", "user.email=t@example.test"]);
    let out = c
        .args(args)
        .env("HOME", r.at("home"))
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}: {out:?}");
}

/// Theseus's repository, as a folder of the test's that git takes its address for, and a checkout of it among the projects.
fn with_theseus(r: &Rig) {
    const AT: &str = "https://github.com/zeroaltitude/theseus";
    std::fs::create_dir_all(r.at("up")).unwrap();
    git(r, "up", &["init", "-q", "-b", "main"]);
    r.file("up/crates/theseusd/Cargo.toml", "");
    r.file("up/a.rs", "one");
    git(r, "up", &["add", "."]);
    git(r, "up", &["commit", "-q", "-m", "one"]);
    r.file(
        "home/.gitconfig",
        &format!("[url \"{}\"]\n\tinsteadOf = {AT}\n", r.at("up").display()),
    );
    std::fs::create_dir_all(r.at("home/.local/share/theseus-lsp/served")).unwrap();
    git(r, "home/projects", &["clone", "-q", AT, "theseus"]);
}

const CLONE: &str = "home/.local/share/theseus-lsp/served/theseus";

/// The always-on servers for Theseus's own code: only the person says yes to them, at their terminal; a later run adds and revives none;
/// and they go with the rest, but for the clone.
#[test]
fn the_servers_for_theseuss_own_code_are_the_persons_yes_alone() {
    let r = Rig::with_python();
    with_theseus(&r);
    let (code, said) = r.apply(&["setup"]);
    assert_eq!(code, 0, "{said}");
    let offered = |r: &Rig| {
        let p = r.plan(&["setup"]);
        let all = p["steps"].as_array().unwrap();
        let s = all.iter().find(|s| s["name"] == "theseus-code");
        s.map(|s| (s["state"].clone(), s["does"].as_str().unwrap().to_string()))
    };
    let (state, does) = offered(&r).unwrap();
    assert!(
        state == "yours" && does.contains("1 GB for Python"),
        "{does}"
    );
    assert!(!r.runs(OWN) && !r.at("home/.config/theseus-lsp/py-theseus.toml").exists());

    let said = r.typed(&["setup"], "y\ny\n");
    assert!(
        said.contains("Set those up too?") && said.contains("ready in a minute"),
        "{said}"
    );
    let on = (r.runs(OWN), r.runs(MOVER), r.runs(UNIT));
    let log = r.read(&format!("fake/{OWN}.log"));
    assert_eq!(on, (true, true, true), "{said}{log}");
    let lsp = r.read("home/.theseus/lsp/lsp.toml");
    assert!(lsp.contains("[lsp.servers.py-theseus]"), "{lsp}");
    assert_eq!(offered(&r), None);

    // They stop it. Another server is found later: neither is it started again, nor does the new one get an always-on server.
    let stop = ["--user", "disable", "--now", OWN];
    r.run_as(&r.at("bin/systemctl"), &stop, &[]);
    assert!(!r.runs(OWN));
    let p = r.plan(&["setup"]);
    let off = |s: &&serde_json::Value| s["name"] == "not-running";
    let run = p["steps"].as_array().unwrap().iter().find(off).unwrap()["run"].clone();
    assert_eq!(
        run,
        format!("systemctl --user enable --now {OWN}"),
        "starting it is theirs"
    );
    r.program(
        "home/.rustup/toolchains/stable-x/bin/rust-analyzer",
        "#!/bin/sh\n",
    );
    assert!(offered(&r).unwrap().1.contains("for Rust"));
    let (code, said) = r.apply(&["setup"]);
    assert_eq!(code, 0, "{said}");
    assert!(!r.runs(OWN) && !r.at("home/.config/theseus-lsp/rust-theseus.toml").exists());
    assert!(r.read(HUB).contains("[languages.rust]"));

    a_copy_of_the_state_takes_nothing(&r);

    // One made by hand from the same template: what it runs from stays.
    r.file("home/.config/theseus-lsp/mine.toml", "# mine\n");
    let (code, said) = r.apply(&["setup", "--remove"]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("mine.toml is yours and may use it"), "{said}");
    assert!(
        said.contains("rm -rf ~/.local/share/theseus-lsp/served/theseus"),
        "{said}"
    );
    assert!(!r.runs(UNIT) && !r.runs(MOVER));
    for (p, stays) in [
        (BROKER, true),
        ("home/.config/systemd/user/theseus-lsp@.service", true),
        ("home/.config/theseus-lsp/mine.toml", true),
        ("home/.local/share/theseus-lsp/served/theseus/a.rs", true),
        ("home/.config/theseus-lsp/py-theseus.toml", false),
        ("home/.config/systemd/user/theseus-lsp-hub.service", false),
        ("home/.theseus/lsp/setup.sums", false),
        (HUB, false),
    ] {
        assert_eq!(r.at(p).exists(), stays, "{p}");
    }
}

/// A copy of the state folder has the same list, and nothing here is its own to take.
fn a_copy_of_the_state_takes_nothing(r: &Rig) {
    let other = r.at("home/other");
    let mut cp = Command::new("cp");
    let copied = cp.arg("-r").arg(r.at("home/.theseus")).arg(&other).status();
    assert!(copied.unwrap().success());
    let copy = [("THESEUS_STATE_DIR", other.to_str().unwrap())];
    for what in [&["setup", "--remove"][..], &["setup"], &["update"]] {
        let (code, said) = r.run_as(Path::new(LSPD), what, &copy);
        assert!(code == 1 && said.contains("is a copy"), "{what:?}: {said}");
    }
    assert!(r.runs(UNIT));
}

/// Run again from another shell, which does not find a server that is in use: it stays in the settings, and warm.
#[test]
fn a_server_this_shell_does_not_find_stays() {
    let r = Rig::with_python();
    std::fs::create_dir_all(r.at("home/venv/bin")).unwrap();
    std::fs::rename(r.at("home/.local/bin/ty"), r.at("home/venv/bin/ty")).unwrap();
    let path = format!("{}:{}", r.at("home/venv/bin").display(), r.path());
    let active = [("PATH", path.as_str())];
    let (_, said) = r.run_as(Path::new(LSPD), &["setup", "--plan", "--json"], &active);
    let p: serde_json::Value = serde_json::from_str(&said).unwrap();
    let (code, said) = r.run_as(
        Path::new(LSPD),
        &["setup", "--apply", p["id"].as_str().unwrap()],
        &active,
    );
    assert_eq!(code, 0, "{said}");
    let warm = || {
        let all = std::fs::read_dir(r.at("fake")).unwrap().flatten();
        let mut names: Vec<String> = all
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        names.retain(|n| n.starts_with("theseus-lsp-hub-python") && n.ends_with(".pid"));
        names
            .into_iter()
            .map(|n| {
                (
                    r.runs(n.trim_end_matches(".pid")),
                    r.read(&format!("fake/{n}")),
                )
            })
            .collect::<Vec<_>>()
    };
    let was = warm();
    assert!(was.len() == 1 && was[0].0, "{was:?}");
    r.program(
        "home/.rustup/toolchains/stable-x/bin/rust-analyzer",
        "#!/bin/sh\n",
    );
    let (code, said) = r.apply(&["setup"]);
    assert_eq!(code, 0, "{said}");
    let hub = r.read(HUB);
    assert!(
        hub.contains("venv/bin/ty") && hub.contains("[languages.rust]"),
        "{hub}"
    );
    assert_eq!(warm(), was, "the same server");
}

/// What would move the clone is the person's own now: it is not run.
#[test]
fn a_mover_of_the_persons_own_is_not_run() {
    let r = Rig::with_python();
    assert_eq!(r.apply(&["setup"]).0, 0);
    with_theseus(&r);
    let script = "home/.local/lib/theseus-lsp/served-checkout.sh";
    r.program(
        script,
        &format!("#!/bin/sh\ntouch {}\n", r.at("ran").display()),
    );
    let said = r.typed(&["setup"], "y\ny\n");
    assert!(
        said.contains("served-checkout.sh is not as this command writes it"),
        "{said}"
    );
    assert!(
        !r.at("ran").exists() && !r.runs(OWN) && !r.runs(MOVER) && r.runs(UNIT),
        "{said}"
    );
    assert!(r.read(script).contains("touch"));
    // And Rust needs the toolchain the checkout names.
    r.file(
        "home/projects/theseus/rust-toolchain.toml",
        "[toolchain]\nchannel = \"1.98.1\"\n",
    );
    r.program(
        "home/.rustup/toolchains/stable-x/bin/rust-analyzer",
        "#!/bin/sh\n",
    );
    let p = r.plan(&["setup"]);
    let all = p["steps"].as_array().unwrap();
    let of = |n: &str| all.iter().find(|s| s["name"] == n).unwrap().clone();
    let get = of("theseus-code-rust")["run"].as_str().unwrap().to_string();
    assert!(
        get.contains("projects/theseus && rustup toolchain install"),
        "{get}"
    );
    assert!(!of("theseus-code")["does"]
        .as_str()
        .unwrap()
        .contains("for Rust"));
}

/// A program put by hand where the setup's goes, with no hub: it is not run, and what to do about it is said.
#[test]
fn a_program_from_before_is_not_started() {
    let r = Rig::with_python();
    r.program(
        BROKER,
        &format!("#!/bin/sh\ntouch {}\n", r.at("ran").display()),
    );
    let before = r.home();
    let (code, said) = r.apply(&["setup"]);
    assert_eq!(code, 3, "{said}");
    assert!(
        said.contains("is not this command's") && said.contains("theseus-lspd.before"),
        "{said}"
    );
    let said = r.typed(&["setup"], "\n");
    assert!(said.contains("Nothing was written"), "{said}");
    assert!(before == r.home() && !r.at("ran").exists() && !r.runs(UNIT));
    std::fs::rename(r.at(BROKER), r.at(&format!("{BROKER}.before"))).unwrap();
    assert_eq!(r.apply(&["setup"]).0, 0);
    assert!(r.runs(UNIT) && !r.at("ran").exists());
}

/// Theseus's settings moved to another folder, with a link where they were: the servers are not to see them there either, and what a
/// unit may see is fixed at its start, so one that runs is started again, and one the person stopped is not.
#[test]
fn a_server_that_runs_is_started_again_where_more_is_hidden() {
    let r = Rig::with_python();
    with_theseus(&r);
    let said = r.typed(&["setup"], "\ny\ny\n");
    assert!(r.runs(OWN), "{said}");
    let pid = || r.read(&format!("fake/{OWN}.pid"));
    let was = pid();
    let link = r.at("home/.theseus/theseus.toml");
    r.file("home/dots/theseus.toml", "[tools]\n");
    std::os::unix::fs::symlink(r.at("home/dots/theseus.toml"), &link).unwrap();
    let (code, said) = r.apply(&["setup"]);
    assert_eq!(code, 0, "{said}");
    let limit = r.read(&format!("home/.config/systemd/user/{OWN}.d/memory.conf"));
    assert!(limit.contains("dots/theseus.toml"), "{limit}");
    assert!(r.runs(OWN) && pid() != was, "started again: {said}");
    assert!(r.read(HUB).contains("never = [\"~/dots/theseus.toml\"]"));
    r.run_as(
        &r.at("bin/systemctl"),
        &["--user", "disable", "--now", OWN],
        &[],
    );
    std::fs::rename(r.at("home/dots"), r.at("home/dots2")).unwrap();
    std::fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink(r.at("home/dots2/theseus.toml"), &link).unwrap();
    assert_eq!(r.apply(&["setup"]).0, 0);
    assert!(!r.runs(OWN), "one that was stopped stays so");
}

/// The clone stays when the servers go. With an edit in it, it is not what the yes was for: nothing is started on it, and it is left.
#[test]
fn a_clone_with_an_edit_in_it_is_not_served() {
    let r = Rig::with_python();
    with_theseus(&r);
    let said = r.typed(&["setup"], "\ny\ny\n");
    assert!(said.contains("Cloned to") && r.runs(OWN), "{said}");
    assert_eq!(r.apply(&["setup", "--remove"]).0, 0);
    assert!(!r.runs(OWN));
    let before = r.home();
    for mine in ["a.rs", "build.rs"] {
        r.file(&format!("{CLONE}/{mine}"), "mine");
        let said = r.typed(&["setup"], "\ny\ny\n");
        assert!(
            said.contains("could not be brought to its main")
                && said.contains("everything is as it was before"),
            "{said}"
        );
        assert!(
            before == r.home() && !r.runs(OWN) && !r.runs(UNIT),
            "{said}"
        );
        assert_eq!(r.read(&format!("{CLONE}/{mine}")), "mine");
        git(&r, CLONE, &["stash", "-q", "-u"]);
    }
}

/// A person's own drop-in is there before the always-on server is: that is said, nothing is started, and all is as it was.
#[test]
fn a_drop_in_that_was_there_before_stops_the_yes() {
    let r = Rig::with_python();
    assert_eq!(r.apply(&["setup"]).0, 0);
    with_theseus(&r);
    let mine = format!("home/.config/systemd/user/{OWN}.d/mine.conf");
    r.file(&mine, "[Service]\nNice=5\n");
    let before = r.home();
    let said = r.typed(&["setup"], "y\ny\n");
    assert!(
        said.contains("mine.conf") && said.contains("everything is as it was before"),
        "{said}"
    );
    assert!(
        before == r.home() && !r.runs(OWN) && !r.runs(MOVER) && r.runs(UNIT),
        "{said}"
    );
}

/// A server that does not start takes back what was started before it, and nothing that ran is stopped for it.
#[test]
fn a_later_step_that_fails_leaves_the_hub_as_it_ran() {
    let r = Rig::with_python();
    assert_eq!(r.apply(&["setup"]).0, 0);
    with_theseus(&r);
    let (before, pid) = (r.home(), r.read(&format!("fake/{UNIT}.pid")));
    r.file("fake/refuse", "restart");
    let said = r.typed(&["setup"], "y\ny\n");
    assert!(said.contains("everything is as it was before"), "{said}");
    assert!(before == r.home(), "{said}");
    assert!(!r.runs(OWN) && !r.runs(MOVER));
    assert!(!r.at(&format!("fake/{MOVER}.enabled")).exists());
    assert_eq!(r.read(&format!("fake/{UNIT}.pid")), pid, "the same hub");
    // And so does a removal.
    r.file("fake/refuse", "daemon-reload");
    let (code, said) = r.apply(&["setup", "--remove"]);
    assert_eq!(code, 1, "{said}");
    assert!(before == r.home() && r.runs(UNIT), "{said}");
}

/// The hub's service changed by the person while it is stopped: a later run writes the settings and starts nothing.
#[test]
fn a_changed_service_is_not_started_either() {
    let r = Rig::with_python();
    assert_eq!(r.apply(&["setup"]).0, 0);
    let stop = ["--user", "disable", "--now", UNIT];
    r.run_as(&r.at("bin/systemctl"), &stop, &[]);
    r.file(
        &format!("home/.config/systemd/user/{UNIT}.d/override.conf"),
        "[Service]\nNice=5\n",
    );
    r.program(
        "home/.rustup/toolchains/stable-x/bin/rust-analyzer",
        "#!/bin/sh\n",
    );
    let (code, said) = r.apply(&["setup"]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("yours to start again"), "{said}");
    assert!(!r.runs(UNIT) && !r.at(&format!("fake/{UNIT}.enabled")).exists());
    assert!(r.read(HUB).contains("[languages.rust]"));
    // A plan to remove that was shown before something changed is not done after.
    std::fs::remove_dir_all(r.at(&format!("home/.config/systemd/user/{UNIT}.d"))).unwrap();
    let id = r.plan(&["setup", "--remove"])["id"]
        .as_str()
        .unwrap()
        .to_string();
    r.program(
        "home/.local/share/theseus-lsp/typescript/node_modules/typescript/bin/tsc",
        "#!/bin/sh\n",
    );
    std::fs::remove_dir_all(r.at("home/.rustup")).unwrap();
    assert_eq!(r.apply(&["setup"]).0, 0);
    let (code, said) = r.run(&["setup", "--remove", "--apply", &id]);
    assert_eq!(code, 1, "{said}");
    assert!(said.contains("not the plan any more"), "{said}");
}

/// Folders no server may be given: the home and what is above it, a system folder, a folder of keys, and links to them. One whose name has
/// a `$` is served as it is. What is wrong in a settings file is said without its words.
#[test]
fn a_folder_that_is_too_much_is_refused_and_an_odd_one_is_served() {
    let r = Rig::with_python();
    std::os::unix::fs::symlink(r.at("home"), r.at("home/projects/all")).unwrap();
    std::fs::create_dir_all(r.at("home/.ssh")).unwrap();
    for f in [
        "/",
        "/usr/share",
        "~/projects/..",
        "~/projects/all",
        "~/.ssh",
    ] {
        let (code, said) = r.run(&["setup", "--plan", "--folder", f]);
        assert_eq!(code, 1, "{f}: {said}");
    }
    std::fs::rename(r.at("home/projects/one"), r.at("home/code$2026")).unwrap();
    r.file("home/code$2026/one/pyproject.toml", "");
    r.file(
        "home/code$2026/one/m.py",
        "def total\nlet x = total\nlet y = total\n",
    );
    let (code, said) = r.apply(&["setup", "--folder", "~/code$2026"]);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("where it is used was found"), "{said}");
    r.file("etc/theseus.toml", "[model]\nkey = sk-made-up\n");
    let (code, said) = r.run(&["setup", "--plan"]);
    assert_eq!(code, 1);
    assert!(
        said.contains("line 2") && !said.contains("made-up"),
        "{said}"
    );
    for more in [&["update", "--plan"][..], &["update", "x"]] {
        assert_eq!(r.run(more).0, 2);
    }
}
