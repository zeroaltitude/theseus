//! `theseusd self-setup` (issue 160), which `theseus self setup` runs: what a person needs before Theseus can fix its
//! own code and offer the fixes to the shared Theseus. It is a program of the person's own, run as them, not a power
//! of the daemon's.
//!
//! It looks first ([`look`]), shows what is there and what it would do, and does nothing before a yes. It looks again
//! on every run, so one that stopped goes on where it stopped, and a run on a finished machine changes nothing. The
//! one thing it keeps is the list of what it made ([`Made`], no secret), so that `--remove` takes away that and no more.
//!
//! The plan, its steps and the flags are [`theseus_protocol::setup`]'s, as every setup of Theseus prints them, so that
//! the agent a person already has can carry it: `--plan [--json]` looks, `--apply ID` does that plan with no question,
//! and what is the person's own (the key, a system package, the cost, starting it) is said and never done.
//!
//! What it never does: run anything as root, write a key to a file, push, open a pull request, or start
//! self-improvement (the owner's `theseus self resume` does).

use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Context as _, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use theseus_core::config::contribute;
use theseus_core::config_change::{edit, write};
use theseus_core::rsi::join::contribute::github::{self, Account, GitHub, SCOPE};
use theseus_core::rsi::join::git::NO_MAIN_KEY;
use theseus_core::secrets::{self, OpReader, Secret, SecretRef};
use theseus_core::Config;
use theseus_protocol::setup::{Plan, State, Step};

use crate::init::{Ask, Terminal};

mod machine;
mod reviewer;
mod steps;
#[cfg(test)]
mod tests;

use machine::{Machine, DISK_GB, MEMORY_GB};
use reviewer::Reviewer;

/// The Rust the shared Theseus is built with, as this build knows it.
const TOOLCHAIN: &str = include_str!("../../../../rust-toolchain.toml");
/// The 1Password item the key is kept in, and its field.
const ITEM: &str = "Theseus GitHub";
const FIELD: &str = "credential";

#[derive(clap::Args, Debug, Default, Clone)]
pub struct SelfSetupArgs {
    /// Only look, and print the plan: every step as done, to do, or yours.
    #[arg(long)]
    pub plan: bool,
    /// With --plan: the plan as JSON, for the agent that sets Theseus up for you.
    #[arg(long, requires = "plan")]
    pub json: bool,
    /// Do the plan of this id with no question. A plan that is another one by now is refused, and what is yours is left
    /// for you.
    #[arg(long, value_name = "ID", conflicts_with = "plan")]
    pub apply: Option<String>,
    /// Take away what this setup made. It is shown and asked first, or planned and done by the flags above.
    #[arg(long)]
    pub remove: bool,
    /// The GitHub key's reference: op://<vault>/<item>/<field>, or file:PATH. Asked for when there is none.
    #[arg(long, value_name = "REF")]
    pub key: Option<String>,
    /// The shared Theseus, owner/name (default: the repository this build comes from).
    #[arg(long, value_name = "OWNER/NAME")]
    pub root: Option<String>,
    /// Where the clone goes (default: self/source in Theseus's state directory).
    #[arg(long, value_name = "DIR")]
    pub dir: Option<PathBuf>,
    /// Build nothing here: only report faults, each after you have read it.
    #[arg(long)]
    pub only_report: bool,
    /// With --apply: only the clone, Rust and the proof (what the chat's card starts: it makes no fork and changes no setting).
    #[arg(long, hide = true, requires = "apply")]
    pub long_only: bool,
    /// Stand-ins for GitHub on this machine (tests): its API, and where git finds a repository.
    #[arg(long, hide = true)]
    pub endpoint: Option<String>,
    #[arg(long, hide = true)]
    pub git_base: Option<String>,
}

/// What this setup made, beside the state: read for `--remove` and to go on after a stop. No secret.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Made {
    /// What this file is: [`LIST`]. A file that does not say so is not this setup's.
    pub list_of: String,
    /// The key's reference, and whether this setup made the 1Password item it names.
    pub key: Option<String>,
    pub key_item: bool,
    pub fork: Option<String>,
    pub clone: Option<PathBuf>,
    /// Each setting it wrote: its path, what stood there before, what it wrote.
    pub settings: Vec<Wrote>,
    /// When it last wrote them, in Unix ms.
    #[serde(default)]
    pub settings_ms: u64,
    pub proof: Option<Proof>,
    /// Folders of a step under way: a run that was cut left them, and the next one takes them away.
    pub scratch: Vec<Scratch>,
}

/// What [`Made`]'s file says it is.
const LIST: &str = "what theseus self setup made";

/// A folder of a step under way, and which one it is: another folder that came to its name is not it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scratch {
    pub at: PathBuf,
    pub inode: u64,
    pub device: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wrote {
    pub path: String,
    pub before: Option<Value>,
    pub after: Value,
}

/// The build and the short tests, done once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proof {
    pub commit: String,
    pub secs: u64,
    pub tests: u64,
}

impl Made {
    fn path(state: &Path) -> PathBuf {
        state.join("self").join("setup.json")
    }

    /// None made is no list. One that does not read is an error: what this setup made is then not known, and nothing is
    /// put in its place.
    fn read(state: &Path) -> Result<Self> {
        let at = Self::path(state);
        let text = match std::fs::read_to_string(&at) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e).with_context(|| format!("reading {}", at.display())),
        };
        serde_json::from_str::<Self>(&text)
            .map_err(anyhow::Error::from)
            .and_then(|m| match m.list_of == LIST {
                true => Ok(m),
                false => bail!("it says it is something else"),
            })
            .with_context(|| {
                format!(
                    "{} is this setup's list of what it made, and does not read",
                    at.display()
                )
            })
    }

    fn write(&self, state: &Path) -> Result<()> {
        let to = Self::path(state);
        let list = Self {
            list_of: LIST.into(),
            ..self.clone()
        };
        write::atomic(&to, &serde_json::to_string_pretty(&list)?, Some(0o600))
            .with_context(|| format!("writing {}", to.display()))
    }
}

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
    fn over(&self, mut cfg: Config) -> Config {
        if let Some(d) = self.state_dir {
            cfg.server.state_dir = d.display().to_string();
        }
        if let Some(s) = self.socket {
            cfg.server.socket = s.display().to_string();
        }
        cfg
    }
}

/// Everything a run works from.
struct Setup<'a> {
    args: &'a SelfSetupArgs,
    named: Named<'a>,
    config: PathBuf,
    text: String,
    cfg: Config,
    state: PathBuf,
    root: String,
    /// Where the clone is, or goes.
    dir: PathBuf,
    made: Made,
    op: OpReader,
}

/// The parts of the setup that do something, in their order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    Key,
    Fork,
    Clone,
    Rust,
    Proof,
    Settings,
}

/// What a look found.
#[derive(Default)]
struct Found {
    steps: Vec<Seen>,
    todo: Vec<Part>,
    key: Option<(String, Secret)>,
    who: Option<Account>,
    /// How the kill switch stands: released, self-improvement would start by itself with the settings.
    switch: steps::Switch,
}

/// A step, and what of it is this look's own.
#[derive(Debug, Clone)]
struct Seen {
    step: Step,
    /// The person's own to settle before anything else can be done.
    first: bool,
    /// It says what may be different a minute later (the free space), so it is no part of the plan's id.
    passing: bool,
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
fn plan_of(command: &str, steps: &[Seen]) -> Plan {
    let fixed: Vec<&Step> = (steps.iter())
        .filter(|s| !s.passing)
        .map(|s| &s.step)
        .collect();
    let text = serde_json::to_string(&fixed).unwrap_or_default();
    Plan {
        command: command.into(),
        id: theseus_core::config_copy::sha256(&text)[..12].to_string(),
        steps: steps.iter().map(|s| s.step.clone()).collect(),
    }
}

/// Whether something of the person's own comes before anything can be done.
fn blocked(steps: &[Seen]) -> bool {
    steps.iter().any(|s| s.first)
}

/// A step of the person's own, with the command they run where there is one.
fn yours(
    name: &str,
    does: impl Into<String>,
    say: impl Into<String>,
    run: Option<&str>,
    check: &str,
) -> Step {
    let say = say.into();
    Step {
        run: run.map(str::to_string),
        ..Step::yours(name, does, &say, "", check)
    }
}

impl Found {
    fn done(&mut self, name: &str, does: impl Into<String>) {
        self.steps.push(Step::new(name, does, State::Done).into());
    }

    fn part(&mut self, p: Part, name: &str, does: impl Into<String>) {
        self.todo.push(p);
        self.steps.push(Step::new(name, does, State::ToDo).into());
    }

    fn in_the_way(&mut self, name: &str, does: impl Into<String>, run: Option<&str>) {
        let does = does.into();
        self.steps.push(Seen {
            first: true,
            ..yours(name, does.clone(), does, run, PLAN_AGAIN).into()
        });
    }

    fn plan(&self) -> Plan {
        plan_of("theseus self setup", &self.steps)
    }
}

/// How an agent sees that a step of the person's own is done.
const PLAN_AGAIN: &str =
    "`theseus self setup --plan --json` has this step as done, or no longer has it";

/// The program: its exit status is 0 done (or nothing to do), 2 stopped, 3 something is the person's to do.
pub fn main(args: &SelfSetupArgs, named: &Named<'_>) -> ! {
    use std::io::IsTerminal as _;
    let mut ask = Terminal {
        asks: args.apply.is_none() && !args.plan && std::io::stdin().is_terminal(),
    };
    let done = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(anyhow::Error::from)
        .and_then(|rt| rt.block_on(run(args, named, &mut ask)));
    match done {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("theseus self setup: {e:#}");
            std::process::exit(1)
        }
    }
}

/// The whole setup.
pub async fn run(args: &SelfSetupArgs, named: &Named<'_>, ask: &mut dyn Ask) -> Result<i32> {
    let mut s = Setup::open(args, *named)?;
    if args.remove {
        return steps::remove(&mut s, ask);
    }
    let at = Machine::read(&s.dir);
    let mut only_report = args.only_report || s.cfg.contribute.only_report;
    // An install that joins its fixes to the root itself has nothing to set up here.
    let of_the_root = s.cfg.self_improve.repo.is_some()
        && s.cfg.contribute.is_default()
        && s.made == Made::default();
    let small = !of_the_root && !only_report && at.small() && !s.cloned();
    let asks = !args.plan && args.apply.is_none();
    if small && asks {
        ask.say(&too_small(&at));
        if !yes(ask, "Do that instead? [y/N]")? {
            ask.say(
                "Nothing was changed. `theseus self setup --only-report` sets up reports alone.",
            );
            return Ok(2);
        }
        only_report = true;
    }
    let found = match (of_the_root, small && !asks) {
        (true, _) => s.of_the_root(),
        (_, true) => {
            let mut f = Found::default();
            f.in_the_way(
                "machine",
                too_small(&at),
                Some("theseus self setup --only-report"),
            );
            f
        }
        _ => s.look(only_report, &at).await?,
    };
    let plan = found.plan();
    if args.plan {
        return shown(ask, &plan, args.json);
    }
    let stands = blocked(&found.steps);
    if let Some(d) = &args.apply {
        if !same(ask, &plan, d) {
            return Ok(2);
        }
        return match stands {
            true => Ok(left(ask, &plan)),
            false => s.go(ask, found, only_report).await,
        };
    }
    ask.say(&format!(
        "Self-improvement lets Theseus fix faults in its own code. For each fix it asks you three things: keep it on\n\
         your GitHub, use it here, and propose it to the shared Theseus, github.com/{}. Nothing below happens\n\
         before you say yes.\n",
        s.root
    ));
    ask.say(&words(&plan));
    if stands {
        ask.say("\nWhat is marked `yours` comes first: nothing was changed. Then run `theseus self setup` again.");
        return Ok(3);
    }
    if found.todo.is_empty() {
        let unread = |s: &Step| s.name == "reviewer" && s.state == State::Yours;
        ask.say(match plan.steps.iter().any(unread) {
            true => "\nNothing to do here. It is not whole yet: what is left is yours.",
            false => "\nNothing to do: it is set up.",
        });
        return Ok(left(ask, &plan));
    }
    if !yes(ask, "\nGo on? [y/N]")? {
        ask.say(&format!(
            "Nothing was changed. (With no question asked: theseus self setup --apply {})",
            plan.id
        ));
        return Ok(2);
    }
    s.go(ask, found, only_report).await
}

fn too_small(at: &Machine) -> String {
    format!(
        "This machine has {} GB of memory and {} GB free. Building Theseus takes about {MEMORY_GB} and {DISK_GB}, so it \
         can't build fixes here. It can still report the faults it finds, each one after you have read it.",
        at.memory_gb, at.free_gb
    )
}

/// The plan at a terminal, one step a line: a person is not told how an agent would go on.
fn words(plan: &Plan) -> String {
    let line = |s: &Step| {
        let does = wrapped(&s.does, 9);
        format!("  {:<6} {does}", s.state.words())
    };
    plan.steps.iter().map(line).collect::<Vec<_>>().join("\n")
}

/// `text` in lines of a terminal's width, each after the first set in by `by`.
fn wrapped(text: &str, by: usize) -> String {
    const WIDE: usize = 110;
    let (mut out, mut at) = (String::new(), 0);
    for w in text.split(' ') {
        let n = w.chars().count();
        if at > 0 && at + 1 + n > WIDE {
            out.push('\n');
            out.push_str(&" ".repeat(by));
            at = 0;
        } else if at > 0 {
            out.push(' ');
            at += 1;
        }
        out.push_str(w);
        at += n;
    }
    out
}

/// `--plan`: the plan, and nothing else done.
fn shown(ask: &mut dyn Ask, plan: &Plan, as_json: bool) -> Result<i32> {
    ask.say(
        match as_json {
            true => serde_json::to_string_pretty(plan)?,
            false => plan.text(),
        }
        .trim_end(),
    );
    Ok(0)
}

/// Whether `plan` is still the one of `id`; where it is not, that is said.
fn same(ask: &mut dyn Ask, plan: &Plan, id: &str) -> bool {
    if plan.id == id.trim() {
        return true;
    }
    ask.say(&format!(
        "The plan is another one now than {id}, so nothing was changed. Look at it again: {} --plan",
        plan.command
    ));
    false
}

/// What is the person's own of `plan`, with the words for them. The exit status: 0 with nothing left, else 3.
fn left(ask: &mut dyn Ask, plan: &Plan) -> i32 {
    let mut any = 0;
    for s in plan.steps.iter().filter(|s| s.state == State::Yours) {
        ask.say(&format!("\nYours: {}", s.say.as_deref().unwrap_or(&s.does)));
        if let Some(run) = &s.run {
            ask.say(&format!("  {run}"));
        }
        any = 3;
    }
    any
}

/// A yes at the terminal; none where nobody can answer.
fn yes(ask: &mut dyn Ask, question: &str) -> Result<bool> {
    let a = ask.line(question)?;
    Ok(a.is_some_and(|a| a.eq_ignore_ascii_case("y") || a.eq_ignore_ascii_case("yes")))
}

/// The pinned release's name.
fn channel() -> &'static str {
    TOOLCHAIN
        .lines()
        .find_map(|l| l.strip_prefix("channel = \"")?.strip_suffix('"'))
        .unwrap_or("stable")
}

/// The first vault a config's secrets are read from: where the key goes when nobody says otherwise.
fn vault_of(cfg: &Config) -> Option<String> {
    cfg.secrets.values().find_map(|r| {
        r.strip_prefix("op://")?
            .split('/')
            .next()
            .map(str::to_string)
    })
}

impl<'a> Setup<'a> {
    fn open(args: &'a SelfSetupArgs, flags: Named<'a>) -> Result<Self> {
        let found = theseus_core::config::find_config(flags.config);
        let named = found
            .source()
            .context("Theseus has no config yet: run `theseus init` first")?;
        if named.starts_with("op://") {
            bail!(
                "this config is a note in 1Password, which this setup does not write: add the lines of \
                 docs/self-improvement.md to it by hand"
            );
        }
        let config = theseus_core::config::expand(named);
        let text = std::fs::read_to_string(&config)
            .with_context(|| format!("reading {}", config.display()))?;
        let (cfg, _) =
            Config::parse(&text).with_context(|| format!("loading {}", config.display()))?;
        let cfg = flags.over(cfg);
        let state = cfg.state_dir();
        let made = Made::read(&state)?;
        contribute::stand_ins_ok(args.endpoint.as_deref(), args.git_base.as_deref())?;
        let root = args
            .root
            .clone()
            .or_else(|| cfg.contribute.root())
            .context("the shared Theseus is not named: give --root OWNER/NAME")?;
        if !theseus_core::config::github_acts::repo_ok(&root) {
            bail!("--root {root:?} is not owner/name");
        }
        let dir = args
            .dir
            .clone()
            .or_else(|| made.clone.clone())
            // One that was set up by hand is the one it goes on with.
            .or_else(|| {
                let repo = cfg.self_improve.repo.as_deref()?;
                (!cfg.contribute.is_default()).then(|| theseus_core::config::expand(repo))
            })
            .unwrap_or_else(|| state.join("self").join("source"));
        let dir = match dir.is_absolute() {
            true => dir,
            false => std::env::current_dir()?.join(dir),
        };
        let token = flags
            .token_file
            .map(str::to_string)
            .or_else(|| std::env::var("THESEUS_OP_TOKEN_FILE").ok());
        let op = OpReader::from_env(token.as_deref())
            .unwrap_or_else(|e| OpReader::absent(format!("{e:#}")));
        Ok(Self {
            args,
            named: flags,
            config,
            text,
            cfg,
            state,
            root,
            dir,
            made,
            op,
        })
    }

    fn endpoint(&self) -> Option<&str> {
        let c = self.cfg.contribute.endpoint.as_deref();
        self.args.endpoint.as_deref().or(c)
    }

    fn git_base(&self) -> Option<&str> {
        let c = self.cfg.contribute.git_base.as_deref();
        self.args.git_base.as_deref().or(c)
    }

    /// The maintainer's install: what the three questions are there, and the machine. Nothing is to do.
    fn of_the_root(&self) -> Found {
        let install = serde_json::to_value(self.cfg.self_improve.install).unwrap_or_default();
        let mut f = Found::default();
        f.done(
            "joined",
            format!(
                "This install joins its fixes to the root itself (it has a checkout, and no fork is named): keep it on \
                 GitHub: goes with the join; use it here: [self] install = {install}; propose it: joined to main, after \
                 your one card"
            ),
        );
        look_at_tools(&mut f);
        f
    }

    /// How the switch of the store this config names stands. The word of a daemon that has another store open is not taken.
    fn switch(&self) -> steps::Switch {
        match steps::serves(&self.cfg, &self.state) {
            steps::Serves::This => steps::switch(&self.cfg),
            // Nothing was ever released in a store that is not there.
            _ if !self.state.join("store").exists() => steps::Switch::Halted,
            steps::Serves::Nothing => steps::Switch::Unknown,
            steps::Serves::Another => steps::Switch::Elsewhere,
        }
    }

    /// Whether the clone this setup makes is there and whole.
    fn cloned(&self) -> bool {
        self.is_the_clone(&self.dir)
    }

    fn is_the_clone(&self, dir: &Path) -> bool {
        let get = |k: &str| steps::git_says(dir, &["config", "--get", k]);
        get(NO_MAIN_KEY).as_deref() == Some("never")
            && get("remote.origin.url") == Some(github::git_url(self.git_base(), &self.root))
            && steps::git_says(dir, &["rev-parse", "--verify", "origin/main"]).is_some()
    }

    /// Everything there is, and everything there is to do.
    async fn look(&self, only_report: bool, at: &Machine) -> Result<Found> {
        let mut f = Found::default();
        let builds = !only_report;
        if builds {
            look_at_tools(&mut f);
            let guess = match &self.made.proof {
                Some(_) => String::new(),
                None => format!(
                    ". A first build takes about {} minutes: a guess from the cores, which the proof measures",
                    at.minutes()
                ),
            };
            let seen = format!(
                "this machine is large enough: {} cores, {} GB memory, {} GB free{guess}",
                at.cores, at.memory_gb, at.free_gb
            );
            f.steps.push(Seen {
                passing: true,
                ..Step::new("machine", seen, State::Done).into()
            });
        }
        self.look_at_github(&mut f, only_report).await?;
        if builds {
            self.look_at_builds(&mut f);
        }
        self.look_at_settings(&mut f, only_report);
        Ok(f)
    }

    /// The settings, the service that reads them, and the start, which is always the person's.
    fn look_at_settings(&self, f: &mut Found, only_report: bool) {
        let key = f.key.as_ref().map(|k| k.0.clone());
        let differ = self.differ(&self.wants(only_report, key.as_deref(), f.who.as_ref()));
        f.switch = self.switch();
        let config = self.config.display();
        let todo = f.key.is_none() || !differ.is_empty();
        let (does, run) = match f.switch {
            steps::Switch::Unknown => (
                "the settings, once Theseus answers: it is not running, so whether self-improvement was let loose before is \
                 not known, and it would start by itself with them"
                    .to_string(),
                Some("systemctl --user start theseusd"),
            ),
            steps::Switch::Elsewhere => (
                format!(
                    "the settings, once this config's own Theseus answers: the one at {} has another store open than {}. \
                     Look at `[server]` in {config}, and at THESEUS_SOCKET and THESEUS_STATE_DIR",
                    self.cfg.socket_path().display(),
                    self.state.display()
                ),
                None,
            ),
            _ => (String::new(), None),
        };
        if todo && !does.is_empty() {
            f.steps
                .push(yours("settings", does.clone(), does, run, PLAN_AGAIN).into());
            return;
        }
        if todo {
            let mut lines: Vec<String> = (differ.iter())
                .map(|w| format!("{} = {}", w.path, w.after))
                .collect();
            if f.key.is_none() {
                lines.push("the key's reference and the fork, once the key is there".into());
            }
            let halts = match f.switch == steps::Switch::Released {
                true => "; the switch was released before, so it is halted first, and nothing starts until you say so",
                false => "",
            };
            f.part(
                Part::Settings,
                "settings",
                format!(
                    "write these settings in {config}, the old file kept beside it: {}{halts}",
                    lines.join("; ")
                ),
            );
            return;
        }
        f.done("settings", format!("the settings are in {config}"));
        let reviewer = match only_report {
            true => Reviewer::There,
            false => self.reviewer(),
        };
        if let Reviewer::Elsewhere([who, at]) = &reviewer {
            f.done(
                "reviewer",
                format!(
                    "fixes are read by the profile {who}, at {at}, which is not the provider that builds them: name \
                     another as `[self] reviewer_profile` if you do not want that, and restart Theseus"
                ),
            );
        }
        let unread = reviewer == Reviewer::None;
        if unread {
            f.steps.push(
                yours(
                    "reviewer",
                    "a second model, which reads each fix before it counts",
                    "Every fix is read by another model than the one that wrote it, and your settings name no second one \
                     that this setup may use: none of the provider you use, or the reviewer you named is the model that \
                     builds. Until there is one, no fix gets through. Add a profile with another model to your settings, \
                     and name it as `[self] reviewer_profile`",
                    None,
                    PLAN_AGAIN,
                )
                .into(),
            );
        }
        f.steps.extend(self.service().map(Seen::from));
        let b = &self.cfg.self_improve.budget;
        if f.switch == steps::Switch::Released {
            f.done("start", "self-improvement is on");
            return;
        }
        // Not before a fix can get through.
        if unread {
            return;
        }
        let say = format!(
            "Self-improvement is set up and off until you start it. A fix may cost up to ${}, and all of it up to ${} a \
             day ([self.budget]). Start it with:",
            b.branch_usd, b.day_usd
        );
        f.steps.push(
            yours(
                "start",
                "start self-improvement, which costs money",
                say,
                Some("theseus self resume"),
                "`theseus self log` no longer says it is halted",
            )
            .into(),
        );
    }

    /// What the running service still needs before it can use the key; none when it can.
    fn service(&self) -> Option<Step> {
        let install = "theseusd install --user --apply --op-token-file FILE";
        let (say, run) = match steps::service_reads(&self.cfg, self.made.settings_ms) {
            steps::Reads::Yes => return None,
            steps::Reads::No(why) => (
                format!("The running Theseus can not read the key: {why}. Give its service the token file:"),
                install,
            ),
            steps::Reads::NotAsked if self.first_in_the_vault() => (
                "The settings count from Theseus's next start, and its service was made before it read anything from \
                 1Password. Give it the token file:"
                    .into(),
                install,
            ),
            steps::Reads::NotAsked | steps::Reads::Before => (
                "The settings count from Theseus's next start:".into(),
                "systemctl --user restart theseusd",
            ),
        };
        let does = "Theseus's next start, for the settings to count";
        Some(yours("service", does, say, Some(run), PLAN_AGAIN))
    }

    /// Whether the key is the first thing this config reads from 1Password.
    fn first_in_the_vault(&self) -> bool {
        let key = self.cfg.contribute.key();
        let vault = |r: &String| r.starts_with("op://");
        self.cfg.secrets.get(key).is_some_and(vault)
            && !self.cfg.secrets.iter().any(|(n, r)| n != key && vault(r))
    }

    /// The key, whose it is, and the fork.
    async fn look_at_github(&self, f: &mut Found, only_report: bool) -> Result<()> {
        let named = self.args.key.clone();
        let reference = named
            .or_else(|| self.cfg.secrets.get(self.cfg.contribute.key()).cloned())
            .or_else(|| self.made.key.clone());
        let Some(reference) = reference else {
            f.todo.push(Part::Key);
            f.steps.push(Self::key_step().into());
            if !only_report {
                f.part(
                    Part::Fork,
                    "fork",
                    format!(
                        "a fork of {} in your account, once the key is there",
                        self.root
                    ),
                );
            }
            return Ok(());
        };
        let key = match self.read_key(&reference).await {
            Ok(k) => k,
            Err(why) => {
                f.in_the_way("key", format!("GitHub's key ({reference}): {why}"), None);
                return Ok(());
            }
        };
        let hub = self.hub(&key)?;
        let who = match hub.account().await {
            Ok(w) => w,
            Err(e) if e.status == Some(401) => {
                f.in_the_way(
                    "key",
                    format!(
                        "GitHub does not know the key in {reference} any more (it ran out, or was taken back). Make a new \
                         one with only {SCOPE} ticked and put it in the same place: {}",
                        github::key_page("Theseus")
                    ),
                    None,
                );
                return Ok(());
            }
            Err(e) => {
                f.in_the_way("key", format!("GitHub: {}", e.message), None);
                return Ok(());
            }
        };
        f.done(
            "key",
            format!("signed in to GitHub as {}{}", who.login, kind_of(&who)),
        );
        f.key = Some((reference, key));
        if !only_report {
            self.look_at_fork(f, &hub, &who).await;
        }
        f.who = Some(who);
        Ok(())
    }

    /// The key as the person's own step: the words to pass on, and how it is given.
    fn key_step() -> Step {
        let say = format!(
            "Theseus needs a GitHub key of yours. No agent makes, sees or passes it on. At your own terminal, the command \
             below shows the page that makes it, says what it can do, and takes it with nothing shown (without 1Password: \
             put it in a file only you can read, and add --key file:PATH). The page: {}",
            github::key_page("Theseus")
        );
        yours(
            "key",
            "no GitHub key yet. It takes a GitHub account, and a page that makes the key",
            say,
            Some("theseus self setup"),
            PLAN_AGAIN,
        )
    }

    async fn look_at_fork(&self, f: &mut Found, hub: &GitHub, who: &Account) {
        let slug = fork_of(&self.root, &who.login);
        if slug.eq_ignore_ascii_case(&self.root) {
            f.in_the_way(
                "fork",
                format!(
                    "{} is your own repository, so there is nothing to propose to: name your checkout in [self] repo, and \
                     fixes join its main (docs/self-improvement.md)",
                    self.root
                ),
                None,
            );
            return;
        }
        match hub.repo(&slug).await {
            Err(e) => f.in_the_way("fork", format!("GitHub: {}", e.message), None),
            Ok(None) => f.part(
                Part::Fork,
                "fork",
                format!("a fork of {} in your account, as {slug}", self.root),
            ),
            Ok(Some(r))
                if (r.parent.as_deref()).is_some_and(|p| p.eq_ignore_ascii_case(&self.root)) =>
            {
                f.done("fork", format!("your fork is {}", r.full_name));
            }
            Ok(Some(r)) => f.in_the_way(
                "fork",
                format!(
                    "{} is there and is no fork of {}: rename it on GitHub, or fork by hand",
                    r.full_name, self.root
                ),
                None,
            ),
        }
    }

    /// The clone, Rust and the proof.
    fn look_at_builds(&self, f: &mut Found) {
        let cloned = self.cloned();
        let empty = std::fs::read_dir(&self.dir).map_or(true, |mut d| d.next().is_none());
        match (cloned, empty) {
            (true, _) => f.done("clone", format!("the clone is in {}", self.dir.display())),
            (false, true) => f.part(
                Part::Clone,
                "clone",
                format!(
                    "a clone of the shared Theseus in {} (about 0.3 GB; builds beside it need about {DISK_GB} GB)",
                    self.dir.display()
                ),
            ),
            (false, false) => f.in_the_way(
                "clone",
                format!(
                    "{} is there and is not this setup's clone: it is not touched. Give another folder with --dir",
                    self.dir.display()
                ),
                None,
            ),
        }
        let lacks = steps::rust_lacks();
        match lacks.is_empty() {
            true => f.done("rust", format!("Rust {} and its tools", channel())),
            false => f.part(
                Part::Rust,
                "rust",
                format!(
                    "Rust {}, of which is missing: {} (rustup from static.rust-lang.org, checked against its published sum; the tools from \
                     crates.io)",
                    channel(),
                    lacks.join(", ")
                ),
            ),
        }
        // A proof is of the commit the clone stands at.
        let at = steps::git_says(&self.dir, &["rev-parse", "HEAD"]);
        let proof = (self.made.proof.as_ref())
            .filter(|p| cloned && at.as_deref() == Some(p.commit.as_str()));
        match proof {
            Some(p) => f.done(
                "proof",
                format!(
                    "proved: built in {}, {} tests passed",
                    minutes(p.secs),
                    p.tests
                ),
            ),
            None => f.part(
                Part::Proof,
                "proof",
                "a proof: one build and the short tests, with nothing changed. It calls no model",
            ),
        }
    }

    fn hub(&self, key: &Secret) -> Result<GitHub> {
        GitHub::new(key.clone(), self.endpoint()).map_err(|e| anyhow!(e.message))
    }

    /// The key a reference names; or why not, in words that hold nothing of it.
    async fn read_key(&self, reference: &str) -> Result<Secret, String> {
        if reference.starts_with("env:") {
            return Err(
                "a variable is given to every program Theseus starts, so this key is not kept in one: name a file only \
                 you can read, or 1Password"
                    .into(),
            );
        }
        if let Some(v) = secrets::local_value(reference) {
            return v;
        }
        let r = SecretRef::parse(reference).map_err(|e| format!("{e:#}"))?;
        self.op.read(&r).await.map_err(|e| format!("{e:#}"))
    }

    /// The settings a finished setup has.
    fn wants(
        &self,
        only_report: bool,
        key: Option<&str>,
        who: Option<&Account>,
    ) -> Vec<(String, Value)> {
        let c = &self.cfg.contribute;
        let mut w = vec![("self.mode".to_string(), json!("act"))];
        if let Some(k) = key {
            w.push((format!("secrets.{}", c.key()), json!(k)));
        }
        if c.root() != Some(self.root.clone()) {
            w.push(("contribute.root".into(), json!(self.root)));
        }
        match only_report {
            true => w.push(("contribute.only_report".into(), json!(true))),
            false => {
                w.push(("self.repo".into(), json!(self.dir.display().to_string())));
                w.push(("self.remote".into(), json!("origin")));
                if let Some(who) = who {
                    w.push((
                        "contribute.fork".into(),
                        json!(fork_of(&self.root, &who.login)),
                    ));
                }
            }
        }
        if !only_report {
            w.extend(reviewer::settings(self.reviewer()));
        }
        for (k, v) in [
            ("endpoint", &self.args.endpoint),
            ("git_base", &self.args.git_base),
        ] {
            if let Some(v) = v {
                w.push((format!("contribute.{k}"), json!(v)));
            }
        }
        w
    }

    /// Those of `wants` the config does not say yet, each with what it says now.
    fn differ(&self, wants: &[(String, Value)]) -> Vec<Wrote> {
        let doc: Value = toml::from_str::<toml::Value>(&self.text)
            .ok()
            .and_then(|t| serde_json::to_value(t).ok())
            .unwrap_or_default();
        wants
            .iter()
            .filter_map(|(path, after)| {
                let before = path.split('.').try_fold(&doc, |v, k| v.get(k)).cloned();
                (before.as_ref() != Some(after)).then(|| Wrote {
                    path: path.clone(),
                    before,
                    after: after.clone(),
                })
            })
            .collect()
    }

    /// Do what is to do, in order, one line for each as it ends; what is the person's own is said at the end.
    async fn go(&mut self, ask: &mut dyn Ask, mut f: Found, only_report: bool) -> Result<i32> {
        self.sweep()?;
        let mut todo = f.todo.clone();
        todo.sort_unstable();
        for part in todo {
            // Without a key there is no fork and nothing to put in the settings: the long parts are still done.
            let after_the_key = matches!(part, Part::Fork | Part::Settings);
            if after_the_key && (f.key.is_none() || self.args.long_only) {
                continue;
            }
            match part {
                // Never by `--apply`: a key is the person's to give.
                Part::Key if self.args.apply.is_some() => {}
                Part::Key => {
                    if let Some((reference, key, who)) = self.take_key(ask).await? {
                        f.key = Some((reference, key));
                        f.who = Some(who);
                    }
                }
                Part::Fork => self.fork(ask, &f).await?,
                Part::Clone => self.clone_root(ask, f.who.as_ref())?,
                Part::Rust => steps::rust(ask).await?,
                Part::Proof => self.prove(ask)?,
                Part::Settings => {
                    // As it stands now, after what may have been a long build.
                    match self.switch() {
                        steps::Switch::Halted => {}
                        steps::Switch::Released => {
                            steps::halt(&self.cfg)?;
                            ask.say("Halted self-improvement, until you start it again.");
                        }
                        steps::Switch::Unknown | steps::Switch::Elsewhere => {
                            ask.say(
                                "The settings wait: Theseus does not answer, so whether self-improvement was let loose \
                                 before is not known.",
                            );
                            continue;
                        }
                    }
                    self.settings(ask, &f, only_report)?;
                }
            }
        }
        // What is left, as a look sees it now.
        let at = Machine::read(&self.dir);
        let now = self.look(only_report, &at).await?.plan();
        ask.say(match now.has_to_do() {
            true => "\nDone, as far as this goes.",
            false => "\nDone. To take it all away: theseus self setup --remove",
        });
        Ok(left(ask, &now))
    }
}

/// What the build needs of the system's own packages: what is there, and each thing that is not, as the person's own.
fn look_at_tools(f: &mut Found) {
    let (there, missing) = machine::needs();
    if !there.is_empty() {
        f.done("tools", there.join(", "));
    }
    for (program, why, package) in missing {
        let say = format!("{why}. It is your system's own package, which this setup does not install. On Debian or Ubuntu:");
        f.steps.push(Seen {
            first: true,
            ..yours(
                &format!("tools-{program}"),
                why,
                say,
                Some(&format!("sudo apt install {package}")),
                &format!("`{program} --version` answers"),
            )
            .into()
        });
    }
}

/// `<login>/<the root's name>`.
fn fork_of(root: &str, login: &str) -> String {
    format!("{login}/{}", root.rsplit('/').next().unwrap_or(root))
}

/// What kind of key it is, when that matters.
fn kind_of(who: &Account) -> String {
    let more = who.more_than_needed();
    match (&who.scopes, more.is_empty()) {
        (None, _) => " (a fine-grained key: it can push to your fork; the last press of a pull request will be yours)".into(),
        (Some(_), true) => format!(" (the key can do {SCOPE})"),
        (Some(_), false) => format!(" (the key can do MORE than it needs: {})", more.join(", ")),
    }
}

fn minutes(secs: u64) -> String {
    match secs {
        0..=59 => format!("{secs} s"),
        _ => format!("{} min {} s", secs / 60, secs % 60),
    }
}

/// The edits of `wrote`, for the config's own text.
fn edits(wrote: &[Wrote]) -> Result<Vec<edit::Change>> {
    wrote
        .iter()
        .map(|w| {
            let path = edit::parse_path(&w.path).map_err(|e| anyhow!(e))?;
            Ok(edit::Change::Set(path, w.after.clone()))
        })
        .collect()
}
