//! The steps of a setup as a plan: how they are shown, agreed to and told, and how the setup asks the installed `theseus`.

use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::Result;
use serde_json::Value;
use theseus_core::Config;
use theseus_protocol::setup::{Plan, Step};

use super::Ask;

/// What theseusd's own flags name, as every command of its takes them.
#[derive(Debug, Default, Clone, Copy)]
pub struct Named<'a> {
    pub config: Option<&'a str>,
    pub token_file: Option<&'a str>,
    pub state_dir: Option<&'a Path>,
    pub socket: Option<&'a Path>,
}

impl Named<'_> {
    /// The config as this daemon would hold it: the flags over the file.
    pub(crate) fn over(&self, mut cfg: Config) -> Config {
        if let Some(d) = self.state_dir {
            cfg.server.state_dir = d.display().to_string();
        }
        if let Some(s) = self.socket {
            cfg.server.socket = s.display().to_string();
        }
        cfg
    }
}

/// A step, and what of it is this look's own.
#[derive(Debug, Clone)]
pub(crate) struct Seen {
    pub step: Step,
    /// The person's own to settle before anything else can be done.
    pub first: bool,
    /// It says what may be different a minute later (the free space), so it is no part of the plan's id.
    pub passing: bool,
}

impl From<Step> for Seen {
    fn from(step: Step) -> Self {
        Self {
            step,
            first: false,
            passing: false,
        }
    }
}

/// The plan of `steps`: its id is of all of them but what was only seen in passing.
pub(crate) fn plan_of(command: &str, steps: &[Seen]) -> Plan {
    let fixed: Vec<&Step> = (steps.iter())
        .filter(|s| !s.passing)
        .map(|s| &s.step)
        .collect();
    let text = serde_json::to_string(&fixed).unwrap_or_default();
    let id = &theseus_core::config_copy::sha256(&text)[..12];
    Plan::new(command, id, steps.iter().map(|s| s.step.clone()).collect())
}

/// Whether something of the person's own comes before anything can be done.
pub(crate) fn blocked(steps: &[Seen]) -> bool {
    steps.iter().any(|s| s.first)
}

/// `--plan`: the plan, and nothing else done.
pub(crate) fn shown(ask: &mut dyn Ask, plan: &Plan, as_json: bool) -> Result<i32> {
    ask.say(plan.shown(as_json).trim_end());
    Ok(0)
}

/// Whether `plan` is still the one of `id`; where it is not, that is said.
pub(crate) fn same(ask: &mut dyn Ask, plan: &Plan, id: &str) -> bool {
    let why = plan.refuses(id);
    if let Some(why) = &why {
        ask.say(why);
    }
    why.is_none()
}

/// What is the person's own of `plan`, with the words for them. The exit status: 0 with nothing left, else 3.
pub(crate) fn left(ask: &mut dyn Ask, plan: &Plan) -> i32 {
    let words = plan.left();
    if words.is_empty() {
        return 0;
    }
    ask.say(words.trim_end());
    3
}

/// `program`, given up on after `secs` seconds; its exit status is 124 then.
pub(crate) fn within(secs: u32, program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut c = Command::new("timeout");
    // In the foreground, so that it may ask at the terminal for what takes a password.
    c.args(["--foreground", "--kill-after=5", &secs.to_string()])
        .arg(program);
    c
}

/// What the installed `theseus`, beside this program, answers.
pub(crate) fn theseus(cfg: &Config, args: &[&str]) -> Option<Value> {
    let beside = std::env::current_exe().ok()?.with_file_name("theseus");
    let o = within(20, beside)
        .arg("--socket")
        .arg(cfg.socket_path())
        .arg("--json")
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    serde_json::from_slice(&o.stdout).ok()
}

/// When the running daemon started last, in Unix ms, by the row each start writes, a start in the same process included.
/// Its uptime would not do: that clock stands still while a machine sleeps.
pub(crate) fn started_ms(cfg: &Config) -> Option<u64> {
    let rows = theseus(cfg, &["ledger", "--kind", "server.started", "-n", "1"])?;
    rows["rows"][0]["at_unix_ms"].as_u64()
}
