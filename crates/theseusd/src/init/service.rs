//! Theseus as the person's user service (issues 121, 168): its unit written by `theseusd install --user --apply`, started, left
//! on, and seen to answer. A step that fails says why, in its own words.

use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use anyhow::{bail, Context as _, Result};
use theseus_core::Config;

use super::Ask;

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

/// The unit written for `config`, or why it was not. `token_file` is for a config that names something in 1Password.
pub(super) fn write_unit(config: Option<&Path>, token_file: Option<&str>) -> Result<()> {
    let mut c = Command::new(std::env::current_exe()?);
    if let Some(f) = config {
        c.arg("--config").arg(f);
    }
    c.args(["install", "--user", "--apply"]);
    if let Some(t) = token_file {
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
