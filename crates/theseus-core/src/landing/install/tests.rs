//! The daemon's side of an install into the root-owned directory (issue 22): a landing on the made-up yard, with a stand-in helper,
//! unit and build. No root, no sudo, no systemd.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::Result;

use super::run::restart_script;
use super::*;
use crate::landing::tests::{yard, Yard};
use crate::test_support::{rows, until_within};

pub(super) const OLD: &str = "/usr/local/lib/theseus/aaaaaaaa/theseusd";

pub(super) fn unit_text(program: &str) -> String {
    format!("# Written by `theseusd install --user`.\n[Service]\nType=notify\nExecStart={program} --config /etc/theseus/theseus.toml\nRestart=on-failure\n")
}

#[derive(Default)]
pub(super) struct FakeHelper {
    pub(super) absent: Option<String>,
    pub(super) refuse: Option<String>,
    /// What `check_installed` says of the program the helper made, when it is not as it should be.
    pub(super) not_root: Option<String>,
    pub(super) calls: Mutex<Vec<String>>,
    pub(super) staged: Mutex<Vec<PathBuf>>,
    pub(super) installed: Mutex<Vec<String>>,
}

impl Helper for FakeHelper {
    fn presence(&self) -> Presence {
        self.calls.lock().unwrap().push("presence".into());
        self.absent
            .clone()
            .map_or(Presence::Installed, Presence::NotInstalled)
    }

    fn stage(&self, release: &Path) -> Result<()> {
        self.calls.lock().unwrap().push("stage".into());
        for b in BINARIES {
            anyhow::ensure!(release.join(b).exists(), "{b} is missing from the build");
        }
        self.staged.lock().unwrap().push(release.to_path_buf());
        Ok(())
    }

    fn unstage(&self) -> Result<()> {
        self.calls.lock().unwrap().push("unstage".into());
        Ok(())
    }

    fn check_installed(&self, program: &Path) -> Result<()> {
        self.calls.lock().unwrap().push("check_installed".into());
        if let Some(why) = &self.not_root {
            anyhow::bail!("{} {why}", program.display());
        }
        Ok(())
    }

    fn install(&self, commit: &str) -> Result<String> {
        self.calls.lock().unwrap().push("install".into());
        if let Some(why) = &self.refuse {
            anyhow::bail!("{why}");
        }
        self.installed.lock().unwrap().push(commit.into());
        Ok(format!("installed {commit}"))
    }
}

/// The user manager's unit files, on a real directory of the test's own (`UserUnit` reads and writes them, as it does a
/// machine's), with a stand-in for systemd: its answer to "what will you run" is the files composed again, or what the
/// test says it is. The restart is recorded, never run.
pub(super) struct FakeUnits {
    pub(super) root: tempfile::TempDir,
    real: UserUnit,
    pub(super) restarts: Mutex<Vec<String>>,
    fail_restart: bool,
    /// What the stand-in systemd answers instead of what the files say.
    pub(super) says: Mutex<Option<Vec<String>>>,
    pub(super) reloads: Mutex<u32>,
    /// The builds the terminal's commands were pointed at.
    commands: Mutex<Vec<String>>,
}

impl FakeUnits {
    /// The layout every older test uses: a unit file in the user's own directory, no drop-in.
    pub(super) fn new(program: &str, fail_restart: bool) -> Arc<Self> {
        Self::layout(
            &[("theseusd.service", &unit_text(program))],
            &[],
            fail_restart,
        )
    }

    /// Files by their path under the user's config directory (`own`: `systemd/user/...`) and under the administrator's
    /// (`admin`: `/etc/systemd/user/...`).
    pub(super) fn layout(
        own: &[(&str, &str)],
        admin: &[(&str, &str)],
        fail_restart: bool,
    ) -> Arc<Self> {
        let root = tempfile::tempdir().unwrap();
        let dirs = vec![
            start::Dir {
                path: root.path().join("config/systemd/user.control"),
                place: start::Place::Own,
            },
            start::Dir {
                path: root.path().join("config/systemd/user"),
                place: start::Place::Own,
            },
            start::Dir {
                path: root.path().join("etc/systemd/user"),
                place: start::Place::Admin,
            },
            start::Dir {
                path: root.path().join("data/systemd/user"),
                place: start::Place::Own,
            },
        ];
        for (base, files) in [("config/systemd/user", own), ("etc/systemd/user", admin)] {
            for (name, text) in files {
                let at = root.path().join(base).join(name);
                std::fs::create_dir_all(at.parent().unwrap()).unwrap();
                std::fs::write(at, text).unwrap();
            }
        }
        Arc::new(Self {
            root,
            real: UserUnit::in_dirs(dirs),
            restarts: Mutex::default(),
            fail_restart,
            says: Mutex::default(),
            reloads: Mutex::default(),
            commands: Mutex::default(),
        })
    }

    /// A file under the user's config directory, as it is now.
    pub(super) fn own(&self, name: &str) -> String {
        std::fs::read_to_string(self.root.path().join("config/systemd/user").join(name))
            .unwrap_or_default()
    }

    /// The text of the file that holds the start command now.
    pub(super) fn text(&self) -> String {
        self.real.read().unwrap().text
    }

    /// Every file under the root, by relative path: what a change must leave byte for byte.
    pub(super) fn files(&self) -> std::collections::BTreeMap<String, String> {
        fn walk(dir: &Path, base: &Path, out: &mut std::collections::BTreeMap<String, String>) {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, base, out);
                } else {
                    let rel = p.strip_prefix(base).unwrap().display().to_string();
                    out.insert(rel, std::fs::read_to_string(&p).unwrap_or_default());
                }
            }
        }
        let mut out = std::collections::BTreeMap::new();
        walk(self.root.path(), self.root.path(), &mut out);
        out
    }
}

impl Units for FakeUnits {
    fn read(&self) -> Result<Unit> {
        self.real.read()
    }

    fn write(&self, at: &Path, text: &str) -> Result<()> {
        self.real.write(at, text)
    }

    fn will_run(&self) -> Result<Vec<String>> {
        *self.reloads.lock().unwrap() += 1;
        if let Some(said) = self.says.lock().unwrap().clone() {
            return Ok(said);
        }
        let pieces = start::pieces(&self.real.dirs()?, SERVICE)?;
        let (_, program) = start::winner(&pieces)?;
        Ok(vec![program])
    }

    fn restart(&self, script: &str, _short: &str) -> Result<String> {
        anyhow::ensure!(!self.fail_restart, "systemd-run refused");
        self.restarts.lock().unwrap().push(script.to_string());
        Ok("theseus-root-install-test".into())
    }

    fn commands(&self, build: &str) -> Commands {
        self.commands.lock().unwrap().push(build.to_string());
        Commands {
            moved: vec!["theseus".into()],
            left: vec!["/home/ana/.local/bin/theseusd (your own)".into()],
        }
    }
}

/// The file that holds the start command, with `text`.
pub(super) fn unit_of(path: &Path, text: &str) -> Unit {
    Unit {
        path: path.into(),
        text: text.into(),
        refusal: None,
    }
}

pub(super) struct Rooted {
    pub(super) y: Yard,
    pub(super) helper: Arc<FakeHelper>,
    pub(super) units: Arc<FakeUnits>,
}

/// A yard whose landings are installed, on a machine with `helper` and `units`.
pub(super) fn rooted(helper: FakeHelper, units: Arc<FakeUnits>) -> Rooted {
    let y = yard(|c| c.landing.install = true);
    let helper = Arc::new(helper);
    y.core.landing.machine.stand_in(Machine {
        helper: helper.clone(),
        units: units.clone(),
    });
    Rooted { y, helper, units }
}

impl Rooted {
    /// One more change lands, and is installed as far as this daemon takes it: the merge, and how many landings go on.
    pub(super) async fn lands(&self, name: &str) -> (String, usize) {
        self.y.builds(name, &[(&format!("{name}.txt"), "x\n")]);
        self.y.lands().await.unwrap();
        let left = self.y.pass().await;
        (self.y.main(), left)
    }

    /// The same, which comes to the restart.
    pub(super) async fn installed(&self) -> String {
        let (merge, left) = self.lands("sails").await;
        assert_eq!(left, 1, "it waits for the new daemon: {:?}", self.y.told());
        assert_eq!(self.units.restarts.lock().unwrap().len(), 1);
        merge
    }

    pub(super) fn steps(&self) -> Vec<String> {
        let all = rows(&self.y.core, "self.root_install").into_iter();
        all.map(|r| r["step"].as_str().unwrap().to_string())
            .collect()
    }

    pub(super) fn why_of(&self, step: &str) -> String {
        let all = rows(&self.y.core, "self.root_install");
        let r = all.iter().rfind(|r| r["step"] == step);
        r.map_or(String::new(), |r| {
            r["why"].as_str().unwrap_or("").to_string()
        })
    }

    /// This daemon starts as the build `commit`.
    pub(super) fn starts_as(&self, commit: &str, socket: &Path) {
        self.y.core.install_ended_as(Some(commit), socket.into());
    }
}

/// A new build that serves gives its word once it is healthy: the restart's script finds it, the commands lead to it, its build is
/// cleared away, and the landing is live for him in one line.
#[tokio::test]
async fn a_healthy_new_build_confirms_itself() {
    let t = rooted(FakeHelper::default(), FakeUnits::new(OLD, false));
    let merge = t.installed().await;
    assert_eq!(t.steps(), ["started", "helper", "restarting"]);
    assert!(t
        .units
        .text()
        .contains(&program_of(&merge).display().to_string()));
    assert!(t.y.told().is_empty(), "nothing is said before it serves");
    let socket = t.y.place.state.join("d.sock");
    let _serves = tokio::net::UnixListener::bind(&socket).unwrap();
    t.starts_as(&merge, &socket);
    let word = signal(&t.y.core.cfg);
    until_within("word", 60, || word.exists()).await;
    let stage = || t.y.core.root_pending().unwrap().stage;
    until_within("end", 60, || {
        stage() == Stage::Confirmed && !t.y.place.target().exists()
    })
    .await;
    assert_eq!(*t.units.commands.lock().unwrap(), [short(&merge)]);
    assert!(t.steps().contains(&"verified".to_string()));
}

/// KEY: while a program is on trial nothing it holds is live, whichever landing it was installed for: it may yet go back.
#[tokio::test]
async fn nothing_is_live_while_a_program_is_on_trial() {
    use crate::landing::book::{self, Step};
    let t = rooted(FakeHelper::default(), FakeUnits::new(OLD, false));
    for name in ["sails", "oars"] {
        t.y.builds(name, &[(&format!("{name}.txt"), "x\n")]);
        t.y.lands().await.unwrap();
    }
    assert_eq!(t.y.pass().await, 2);
    let (core, newest) = (&t.y.core, t.y.main());
    let all = || book::read(&core.store).unwrap();
    core.landings_go_live(&all(), Some(&newest)).await.unwrap();
    assert!(all().iter().all(|l| l.step == Step::Merged), "{:?}", all());
    let mut p = core.root_pending().unwrap();
    p.stage = Stage::Confirmed;
    core.root_save(&p).unwrap();
    core.landings_go_live(&all(), Some(&newest)).await.unwrap();
    assert!(all().iter().all(|l| l.step == Step::Live), "{:?}", all());
}

/// A new build that does not answer healthy gives no word, and what runs after the script went back says so.
#[tokio::test]
async fn the_build_before_says_that_it_was_put_back() {
    let t = rooted(FakeHelper::default(), FakeUnits::new(OLD, false));
    t.installed().await;
    t.starts_as(&"0".repeat(40), Path::new("/nonexistent.sock"));
    assert_eq!(t.y.core.root_pending().unwrap().stage, Stage::RolledBack);
    assert_eq!(t.y.pass().await, 0);
    let told = t.y.told();
    assert!(
        told.len() == 1
            && told[0].contains("not live")
            && told[0].contains("the one before serves again"),
        "{told:?}"
    );
    assert!(!signal(&t.y.core.cfg).exists());
    // And the next change goes through, with nothing of the first in its way.
    let at = t.units.read().unwrap().path;
    t.units.write(&at, &unit_text(OLD)).unwrap();
    let (second, left) = t.lands("oars").await;
    assert_eq!((left, t.units.restarts.lock().unwrap().len()), (1, 2));
    assert_eq!(t.y.core.root_pending().unwrap().merge, second);
}

/// What does not come to a restart leaves the machine as it was, and he hears why with the landing.
#[tokio::test]
async fn what_fails_on_the_way_leaves_everything_as_it_was() {
    let no_helper = FakeHelper {
        absent: Some("it is not there".into()),
        ..Default::default()
    };
    let refuses = FakeHelper {
        refuse: Some("aaaaaaaa already exists and differs".into()),
        ..Default::default()
    };
    let not_roots = FakeHelper {
        not_root: Some("is not root's".into()),
        ..Default::default()
    };
    for (helper, fails, calls, why) in [
        (no_helper, false, &[][..], "it is not there"),
        (
            refuses,
            false,
            &["stage", "install", "unstage"],
            "already exists and differs",
        ),
        (
            not_roots,
            false,
            &["stage", "install", "unstage"],
            "is not root's",
        ),
        (
            FakeHelper::default(),
            true,
            &["stage", "install", "unstage"],
            "systemd-run refused",
        ),
    ] {
        let t = rooted(helper, FakeUnits::new(OLD, fails));
        let before = t.units.files();
        let (_, left) = t.lands("sails").await;
        assert_eq!(left, 0, "{why}");
        let told = t.y.told();
        assert!(
            told[0].contains("not live") && told[0].contains(why),
            "{told:?}"
        );
        assert_eq!(t.units.files(), before, "{why}");
        assert!(t.units.restarts.lock().unwrap().is_empty());
        let did = t.helper.calls.lock().unwrap().clone();
        let did: Vec<_> = did
            .iter()
            .filter(|c| !matches!(c.as_str(), "presence" | "check_installed"))
            .collect();
        assert_eq!(did, calls, "{why}");
    }
}

/// A landing that is called for while an install runs waits for its end: one restart at a time.
#[tokio::test]
async fn a_second_landing_waits_for_the_first_install() {
    let t = rooted(FakeHelper::default(), FakeUnits::new(OLD, false));
    t.installed().await;
    let (_, left) = t.lands("oars").await;
    assert_eq!((left, t.units.restarts.lock().unwrap().len()), (2, 1));
}

/// The restart's script, run for real with a stand-in `systemctl`: confirmed, it restarts once; not confirmed, or a
/// restart that fails, it puts the unit back and restarts once more: never more than two.
#[test]
fn the_restart_script_goes_back_unless_the_new_daemon_confirms() {
    let run = |confirm: bool, fail_first: bool| -> (Vec<String>, String) {
        let d = tempfile::tempdir().unwrap();
        let (bin, unit, signal, log) = (
            d.path().join("bin"),
            d.path().join("theseusd.service"),
            d.path().join("confirmed"),
            d.path().join("log"),
        );
        std::fs::create_dir(&bin).unwrap();
        std::fs::write(&unit, unit_text("/usr/local/lib/theseus/bbbbbbbb/theseusd")).unwrap();
        let ctl = bin.join("systemctl");
        // The stand-in logs every call and, when asked, fails its first restart (a reload is logged either way).
        let body = format!(
            "#!/bin/bash\nif [ \"$2\" = show ]; then echo 'ExecStart={{ path=/usr/local/lib/theseus/bbbbbbbb/theseusd ; argv[]=x ; ignore_errors=no }}'; exit 0; fi\necho \"$@\" >> {log}\nif [ \"$2\" = restart ] && [ {fail} = 1 ] && [ ! -e {once} ]; then : > {once}; exit 1; fi\n",
            log = log.display(),
            fail = u8::from(fail_first),
            once = d.path().join("once").display()
        );
        std::fs::write(&ctl, body).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&ctl, std::fs::Permissions::from_mode(0o755)).unwrap();
        if confirm {
            std::fs::write(&signal, "x").unwrap();
        }
        let want = "/usr/local/lib/theseus/bbbbbbbb/theseusd";
        let was = unit_of(&unit, &unit_text(OLD));
        let script = restart_script(&signal, &was, want, &"b".repeat(40), 2);
        let out = std::process::Command::new("/bin/bash")
            .args(["-c", &script])
            .env_clear()
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
            .output()
            .unwrap();
        assert!(out.status.code().is_some(), "{out:?}");
        let calls = std::fs::read_to_string(&log)
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect();
        (calls, std::fs::read_to_string(&unit).unwrap())
    };
    let new_unit = unit_text("/usr/local/lib/theseus/bbbbbbbb/theseusd");
    let (calls, unit) = run(true, false);
    assert_eq!(
        calls,
        ["--user daemon-reload", "--user restart theseusd.service"],
        "{calls:?}"
    );
    assert_eq!(unit, new_unit, "confirmed: the unit stays");
    let (calls, unit) = run(false, false);
    assert_eq!(
        calls.iter().filter(|c| c.contains("restart")).count(),
        2,
        "{calls:?}"
    );
    assert_eq!(unit, unit_text(OLD), "not confirmed: the unit is put back");
    let (calls, unit) = run(false, true);
    assert_eq!(
        calls.iter().filter(|c| c.contains("restart")).count(),
        2,
        "{calls:?}"
    );
    assert_eq!(
        unit,
        unit_text(OLD),
        "a restart that fails goes back at once"
    );
}

#[test]
fn the_restart_script_quotes_what_it_embeds() {
    let unit = unit_of(Path::new("/u"), "a'b\n[Service]\n");
    let s = restart_script(Path::new("/s/it's"), &unit, "/p/it's", &"c".repeat(40), 5);
    assert!(s.contains("signal='/s/it'\\''s'"), "{s}");
    assert!(s.contains("printf '%s' 'a'\\''b\n[Service]\n'"), "{s}");
    let ok = std::process::Command::new("bash")
        .args(["-n", "-c", &s])
        .status()
        .unwrap();
    assert!(ok.success());
}

/// The word that an install's restart looks for is inside a path the floor holds, so a tool's write there waits for the owner as the
/// store's own files do.
#[tokio::test]
async fn the_word_is_on_the_floor() {
    let y = yard(|_| {});
    let at = theseus_tools::paths::canonical_best_effort(&signal(&y.core.cfg));
    let floor = &y.core.tools.ctx.floor;
    let held = floor.iter().any(|f| theseus_tools::paths::within(&at, f));
    assert!(held, "{at:?}: {floor:?}");
}
