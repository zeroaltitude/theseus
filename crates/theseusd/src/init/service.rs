//! Theseus as the person's user service (issues 121, 168): its unit written by `theseusd install --user --apply`, started, left
//! on, and seen to answer. A step that fails says why, in its own words.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use anyhow::{bail, Context as _, Result};
use theseus_core::Config;

use super::Ask;
use crate::self_setup::Named;

pub(super) const UNIT: &str = "theseusd.service";
/// How long a new service has to answer.
const UP: Duration = Duration::from_secs(60);
/// What it is asked once, to see that it answers.
const QUESTION: &str = "Are you awake? Answer in one short sentence.";

fn run(cmd: &mut Command) -> Result<Output> {
    let name = cmd.get_program().to_string_lossy().into_owned();
    cmd.stdin(Stdio::null())
        .output()
        .with_context(|| format!("{name} did not run"))
}

/// The last words of a program that failed.
fn why(o: &Output) -> String {
    let all = [o.stdout.as_slice(), o.stderr.as_slice()].concat();
    let text = String::from_utf8_lossy(&all);
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(8)..].join("\n  ")
}

fn must(cmd: &mut Command, what: &str) -> Result<()> {
    let o = run(cmd)?;
    match o.status.success() {
        true => Ok(()),
        false => bail!("{what} failed:\n  {}", why(&o)),
    }
}

fn systemctl(args: &[&str]) -> Command {
    let mut c = Command::new("systemctl");
    c.arg("--user").args(args);
    c
}

/// What the installed unit starts, as systemd reads it: its program and what that is given. All empty where there is none.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Unit {
    pub program: Option<PathBuf>,
    pub config: Option<String>,
    pub token_file: Option<String>,
    pub state_dir: Option<PathBuf>,
    pub socket: Option<PathBuf>,
}

impl Unit {
    pub fn installed() -> Self {
        let show = ["show", "--property=ExecStart", "--value", UNIT];
        let said = run(&mut systemctl(&show)).map(|o| o.stdout);
        Self::read(&String::from_utf8_lossy(&said.unwrap_or_default()))
    }

    /// `{ path=/a/b ; argv[]=/a/b --config /c --socket /d ; ... }`. A flag's value ends where the next one begins, so a path
    /// with a space in it is read whole.
    pub fn read(shown: &str) -> Self {
        let part = |lead: &str| {
            let rest = shown.split_once(lead)?.1;
            Some(rest.split_once(" ;").map_or(rest, |(it, _)| it).trim())
        };
        let argv = part("argv[]=").unwrap_or_default();
        let of = |flag: &str| {
            let rest = argv.split_once(&format!(" {flag} "))?.1;
            let value = rest.split_once(" --").map_or(rest, |(it, _)| it).trim();
            (!value.is_empty()).then(|| value.to_string())
        };
        Self {
            program: part("path=").filter(|p| p.starts_with('/')).map(Into::into),
            config: of("--config"),
            token_file: of("--op-token-file"),
            state_dir: of("--state-dir").map(Into::into),
            socket: of("--socket").map(Into::into),
        }
    }

    /// `named`, and what of it is left open as the unit has it: the settings, the store and the socket of the Theseus that runs
    /// here. Nothing of the unit where another config is named: that one is another Theseus's.
    pub fn over<'a>(&'a self, named: &Named<'a>) -> Named<'a> {
        let real = |c: &str| theseus_core::config::expand(c);
        if let (Some(a), Some(b)) = (named.config, self.config.as_deref()) {
            if real(a) != real(b) {
                return *named;
            }
        }
        Named {
            config: named.config.or(self.config.as_deref()),
            token_file: named.token_file.or(self.token_file.as_deref()),
            state_dir: named.state_dir.or(self.state_dir.as_deref()),
            socket: named.socket.or(self.socket.as_deref()),
        }
    }

    /// Whether it starts Theseus with the settings in `config`; so it does where there is no unit yet.
    pub fn starts(&self, config: &Path) -> bool {
        let of = |c: &str| theseus_core::config::expand(c) == config;
        self.program.is_none() || self.config.as_deref().is_none_or(of)
    }

    /// Whether its program is another one than this: a build in a folder of the administrator's, say.
    pub fn another_program(&self) -> bool {
        let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let me = std::env::current_exe().unwrap_or_default();
        self.program.as_ref().is_some_and(|p| real(p) != real(&me))
    }
}

/// Whether the service runs.
pub(super) fn active() -> bool {
    run(&mut systemctl(&["is-active", UNIT])).is_ok_and(|o| o.status.success())
}

/// Whether the person's services go on when they log out; not known is yes, so that nobody is asked for nothing.
pub(super) fn lingers() -> bool {
    let me = std::env::var("USER").unwrap_or_default();
    let o = run(Command::new("loginctl").args(["show-user", &me, "--property=Linger", "--value"]));
    !o.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "no")
}

/// The unit for `config`, or why it was not written. One that starts just this already is left as it is, with whatever program it
/// names. `token_file` is for a config that names something in 1Password.
pub(super) fn write_unit(unit: &Unit, config: &Path, named: &Named<'_>) -> Result<()> {
    let same = unit.program.is_some() && unit.starts(config);
    if same
        && named
            .token_file
            .is_none_or(|t| unit.token_file.as_deref() == Some(t))
    {
        return Ok(());
    }
    // Another unit's program stays the one that is started: it writes its own.
    let program = match &unit.program {
        Some(p) => p.clone(),
        None => std::env::current_exe()?,
    };
    let mut c = Command::new(program);
    c.arg("--config").arg(config);
    if let Some(d) = named.state_dir {
        c.arg("--state-dir").arg(d);
    }
    if let Some(s) = named.socket {
        c.arg("--socket").arg(s);
    }
    c.args(["install", "--user", "--apply"]);
    if let Some(t) = named.token_file {
        c.arg("--op-token-file").arg(t);
    }
    must(&mut c, "writing its unit")
}

/// The service with the settings as they are now, started or started again, and at every login; it answers when this returns.
pub(super) fn start(cfg: &Config) -> Result<()> {
    must(
        &mut systemctl(&["daemon-reload"]),
        "systemd's look at the unit",
    )?;
    must(&mut systemctl(&["enable", UNIT]), "leaving it on")?;
    must(&mut systemctl(&["restart", UNIT]), "starting it")?;
    // Best effort: where it takes root, the plan has it as the person's own step.
    let _ = run(Command::new("loginctl").arg("enable-linger"));
    let since = Instant::now();
    while crate::self_setup::theseus(cfg, &["health"]).is_none() {
        if since.elapsed() > UP {
            bail!(
                "it was started and does not answer after {} seconds. Its log: journalctl --user -u {UNIT} -n 40 --no-pager",
                UP.as_secs()
            );
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    Ok(())
}

/// One question asked of it, and what it answered.
pub(super) fn answers(cfg: &Config, ask: &mut dyn Ask) -> Result<()> {
    let theseus = std::env::current_exe()?.with_file_name("theseus");
    let o = run(Command::new("timeout")
        .arg("180")
        .arg(theseus)
        .arg("--socket")
        .arg(cfg.socket_path())
        .args(["ask", "--plain", QUESTION]))?;
    if !o.status.success() {
        bail!(
            "Theseus runs, and did not answer a question:\n  {}",
            why(&o)
        );
    }
    let said = String::from_utf8_lossy(&o.stdout);
    let said: String = said.trim().chars().take(300).collect();
    ask.say(&format!("Asked \"{QUESTION}\", it says: {said}"));
    Ok(())
}
