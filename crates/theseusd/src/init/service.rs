//! Theseus as the person's user service (issues 121, 168): its unit written by `theseusd install --user --apply`, started, left
//! on, and seen to answer. A step that fails says why, in its own words.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use anyhow::{bail, Context as _, Result};
use theseus_core::Config;

use super::Ask;
use crate::self_setup::{within, Named};

pub(super) const UNIT: &str = "theseusd.service";
/// How long a new service has to answer.
const UP: Duration = Duration::from_secs(60);
/// How long its index has to start, which it does a moment after it answers; a question before that recalls nothing and counts an
/// error in health that says nothing of the setup.
const INDEXED: Duration = Duration::from_secs(20);
/// What it is asked once, to see that it answers.
const QUESTION: &str = "Are you awake? Answer in one short sentence.";

fn run(cmd: &mut Command) -> Result<Output> {
    let name = cmd.get_program().to_string_lossy().into_owned();
    cmd.stdin(Stdio::null())
        .output()
        .with_context(|| format!("{name} did not run"))
}

/// Whether [`within`]'s time was over.
fn given_up(o: &Output) -> bool {
    matches!(o.status.code(), Some(124 | 137))
}

/// The last words of a program that failed.
fn why(o: &Output) -> String {
    if given_up(o) {
        return "it did not answer in time".into();
    }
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
    // A look is answered at once; a start may take as long as systemd gives it to stop and to start.
    let secs = if args[0] == "restart" { 200 } else { 20 };
    let mut c = within(secs, "systemctl");
    c.arg("--user").args(args);
    c
}

/// What the installed unit starts, as systemd reads it: its program and what that is given. All empty where there is none.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Unit {
    pub program: Option<PathBuf>,
    /// The program it names is not there any more, so the unit starts nothing.
    pub gone: bool,
    pub config: Option<String>,
    pub token_file: Option<String>,
    pub state_dir: Option<PathBuf>,
    pub socket: Option<PathBuf>,
}

/// A path as every spelling of it has it: `~` and links followed.
fn real(p: &str) -> PathBuf {
    let p = std::path::absolute(theseus_core::config::expand(p)).unwrap_or_default();
    std::fs::canonicalize(&p).unwrap_or(p)
}

impl Unit {
    /// The person's own systemd is asked; an error where it does not answer, which is no word that there is no service.
    pub fn installed() -> Result<Self> {
        let show = ["show", "--property=ExecStart", "--value", UNIT];
        let o = run(&mut systemctl(&show))?;
        if !o.status.success() {
            bail!(
                "systemd did not say what service there is; it takes a login session of the person's own:\n  {}",
                why(&o)
            );
        }
        let unit = Self::read(&String::from_utf8_lossy(&o.stdout));
        Ok(Self {
            gone: unit.program.as_ref().is_some_and(|p| !p.exists()),
            ..unit
        })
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
            let rest = (argv.split_once(&format!(" {flag} ")))
                .or_else(|| argv.split_once(&format!(" {flag}=")))?
                .1;
            let value = rest.split_once(" --").map_or(rest, |(it, _)| it).trim();
            (!value.is_empty()).then(|| value.to_string())
        };
        Self {
            program: part("path=").filter(|p| p.starts_with('/')).map(Into::into),
            gone: false,
            config: of("--config"),
            token_file: of("--op-token-file"),
            state_dir: of("--state-dir").map(Into::into),
            socket: of("--socket").map(Into::into),
        }
    }

    /// Whether there is one, and it starts Theseus with the settings in `config`.
    pub fn starts(&self, config: &str) -> bool {
        let found;
        let own = match &self.config {
            Some(c) => c.as_str(),
            None => {
                found = theseus_core::config::find_config(None);
                found.source().unwrap_or_default()
            }
        };
        self.program.is_some() && real(own) == real(config)
    }

    /// What goes with the settings in `config`: what the unit gives them, where it starts just these; else what `flags` name, less
    /// a store and a socket that are of other settings.
    pub fn named<'a>(&'a self, config: &'a str, flags: &Named<'a>) -> Named<'a> {
        let (state_dir, socket) = match flags.config {
            Some(c) if real(c) != real(config) => (None, None),
            _ => (flags.state_dir, flags.socket),
        };
        match self.starts(config) {
            true => Named {
                config: Some(config),
                token_file: self.token_file.as_deref(),
                state_dir: self.state_dir.as_deref(),
                socket: self.socket.as_deref(),
            },
            false => Named {
                config: Some(config),
                token_file: flags.token_file,
                state_dir,
                socket,
            },
        }
    }

    /// Its program, where that is another one than this: a build in a folder of the administrator's, say.
    pub fn another_program(&self) -> Option<&Path> {
        let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let me = std::env::current_exe().unwrap_or_default();
        (self.program.as_deref()).filter(|p| !self.gone && real(p) != real(&me))
    }
}

/// What systemd says of a property of the unit; nothing where there is none.
fn property(name: &str) -> String {
    let show = ["show", &format!("--property={name}"), "--value", UNIT];
    let o = run(&mut systemctl(&show)).map(|o| o.stdout);
    String::from_utf8_lossy(&o.unwrap_or_default()).into_owned()
}

/// Whether the service may read 1Password, though its command names no file for the token: by a variable, or by a drop-in, whose own
/// matter that is.
pub(super) fn has_a_token() -> bool {
    // A distribution has drop-ins of its own, for every service.
    property("DropInPaths").contains(&format!("/{UNIT}.d/")) || gives("OP_SERVICE_ACCOUNT_TOKEN")
}

/// Whether the unit, a drop-in of the person's included, gives the service the variable `name`. Its value is not looked at.
pub(super) fn gives(name: &str) -> bool {
    let lead = format!("{name}=");
    property("Environment")
        .split_whitespace()
        .any(|v| v.trim_start_matches('"').starts_with(&lead))
}

/// Whether the service runs. Where a Theseus answers (`answers`) and systemd can't be asked, that is an error: whether it is the
/// service's is not known. Where none answers it does not run, as on a machine without systemd.
pub(super) fn active(answers: bool) -> Result<bool> {
    let o = run(&mut systemctl(&["is-active", UNIT]))?;
    if given_up(&o) {
        bail!("systemd did not say in time whether Theseus runs. Look again.");
    }
    // It names a state, whatever the state is; where it could not be asked, it names none.
    if answers && o.stdout.trim_ascii().is_empty() {
        bail!("systemd did not say whether Theseus runs: {}", why(&o));
    }
    Ok(o.status.success())
}

/// Whether the person's services go on when they log out: `yes` or `no`, where the system says.
pub(super) fn linger() -> Option<String> {
    let me = std::env::var("USER").unwrap_or_default();
    let o = run(within(20, "loginctl").args(["show-user", &me, "--property=Linger", "--value"]));
    Some(String::from_utf8_lossy(&o.ok()?.stdout).trim().to_string())
}

/// The same; not known is yes, so that nobody is asked for nothing.
pub(super) fn lingers() -> bool {
    linger().as_deref() != Some("no")
}

/// The unit for the settings `named` is of, or why it was not written. One that is there is left as it is, but where its program is
/// gone.
pub(super) fn write_unit(unit: &Unit, named: &Named<'_>) -> Result<()> {
    if unit.program.is_some() && !unit.gone {
        return Ok(());
    }
    let mut c = Command::new(std::env::current_exe()?);
    // What a flag leaves out is not to come in again by the shell's variables.
    for v in [
        "THESEUS_CONFIG",
        "THESEUS_STATE_DIR",
        "THESEUS_SOCKET",
        "THESEUS_OP_TOKEN_FILE",
    ] {
        c.env_remove(v);
    }
    c.arg("--config").arg(named.config.unwrap_or_default());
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
    let _ = run(within(120, "loginctl").arg("enable-linger"));
    let since = Instant::now();
    while crate::self_setup::theseus(cfg, &["health"]).is_none() {
        if since.elapsed() > UP {
            let vault = match cfg.names_a_vault() {
                true => " Its settings name keys in 1Password: `scripts/setup.sh --op-token-file FILE` names the file with the token.",
                false => "",
            };
            bail!(
                "it was started and does not answer after {} seconds. Its log: journalctl --user -u {UNIT} -n 40 --no-pager.{vault}",
                UP.as_secs()
            );
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    Ok(())
}

/// One question asked of it, and what it answered.
pub(super) fn answers(cfg: &Config, ask: &mut dyn Ask) -> Result<()> {
    let since = Instant::now();
    // `down` too: so it is called in the moment before its start is even planned.
    let comes = |h: serde_json::Value| {
        let state = h["index"]["state"].as_str();
        matches!(state, Some("starting" | "down" | "backfilling"))
    };
    while since.elapsed() < INDEXED
        && crate::self_setup::theseus(cfg, &["health"]).is_some_and(comes)
    {
        std::thread::sleep(Duration::from_millis(500));
    }
    let theseus = std::env::current_exe()?.with_file_name("theseus");
    let o = run(within(180, theseus)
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
