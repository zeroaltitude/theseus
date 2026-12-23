//! `theseusd self-setup` (issue 160), which `theseus self setup` runs: what a person needs before Theseus can fix its
//! own code and offer the fixes to the shared Theseus. It is a program of the person's own, run as them, not a power
//! of the daemon's.
//!
//! It looks first ([`look`]), shows what is there and what it would do, and does nothing before a yes. It looks again
//! on every run, so one that stopped goes on where it stopped, and a run on a finished machine changes nothing. The
//! one thing it keeps is the list of what it made ([`Made`], no secret), so that `--remove` takes away that and no more.
//!
//! The plan, its steps and the flags are [`theseus_protocol::setup`]'s, as every setup of Theseus prints them, so that
//! the agent a person already has can carry it: `--plan [--json]` looks, `--do DIGEST` does that plan with no question,
//! and what is the person's own (the key, a system package, the cost, starting it) is said and never done.
//!
//! What it never does: run anything as root, write a key to a file, push, open a pull request, or start
//! self-improvement (the owner's `theseus self resume` does).

use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Context as _, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use theseus_core::config_change::{edit, write};
use theseus_core::rsi::join::contribute::github::{self, Account, GitHub, SCOPE};
use theseus_core::rsi::join::git::NO_MAIN_KEY;
use theseus_core::secrets::{self, OpReader, Secret, SecretRef};
use theseus_core::Config;
use theseus_protocol::setup::{SetupPlan, SetupStep, StepState, Yours};

use crate::init::{Ask, Terminal};

mod machine;
mod steps;
#[cfg(test)]
mod tests;

use machine::{Machine, DISK_GB, MEMORY_GB};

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
    /// Do the plan of this digest with no question. A plan that is another one by now is refused, and what is yours is
    /// left for you.
    #[arg(long = "do", value_name = "DIGEST", conflicts_with = "plan")]
    pub do_plan: Option<String>,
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
    /// With --do: only the clone, Rust and the proof (what the chat's card starts: it makes no fork and changes no setting).
    #[arg(long, hide = true, requires = "do_plan")]
    pub long_only: bool,
    /// Stand-ins for GitHub on this machine (tests): its API, and where git finds a repository.
    #[arg(long, hide = true)]
    pub endpoint: Option<String>,
    #[arg(long, hide = true)]
    pub git_base: Option<String>,
}

/// What this setup made, beside the state: read for `--remove` and to go on after a stop. No secret.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Made {
    /// The key's reference, and whether this setup made the 1Password item it names.
    pub key: Option<String>,
    pub key_item: bool,
    pub fork: Option<String>,
    pub clone: Option<PathBuf>,
    /// Each setting it wrote: its path, what stood there before, what it wrote.
    pub settings: Vec<Wrote>,
    pub proof: Option<Proof>,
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

    fn read(state: &Path) -> Self {
        std::fs::read_to_string(Self::path(state))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    fn write(&self, state: &Path) -> Result<()> {
        let to = Self::path(state);
        write::atomic(&to, &serde_json::to_string_pretty(self)?, Some(0o600))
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
    steps: Vec<SetupStep>,
    todo: Vec<Part>,
    key: Option<(String, Secret)>,
    who: Option<Account>,
    /// The switch was released before: self-improvement would start by itself with the settings.
    released: bool,
}

impl Found {
    fn done(&mut self, id: &str, does: impl Into<String>) {
        self.steps.push(SetupStep::new(id, StepState::Done, does));
    }

    fn part(&mut self, p: Part, id: &str, does: impl Into<String>) {
        self.todo.push(p);
        self.steps.push(SetupStep::new(id, StepState::ToDo, does));
    }

    /// The person's own to settle, before anything else can be done.
    fn in_the_way(&mut self, id: &str, does: impl Into<String>, run: Option<&str>) {
        let does = does.into();
        self.steps.push(SetupStep::yours(
            id,
            does.clone(),
            Yours {
                say: does,
                run: run.map(str::to_string),
                check: PLAN_AGAIN.into(),
                first: true,
            },
        ));
    }

    fn plan(&self) -> SetupPlan {
        SetupPlan::new("self", self.steps.clone())
    }
}

/// How an agent sees that a step of the person's own is done.
const PLAN_AGAIN: &str =
    "`theseus self setup --plan --json` has this step as done, or no longer has it";

/// The program: its exit status is 0 done (or nothing to do), 2 stopped, 3 something is the person's to do.
pub fn main(args: &SelfSetupArgs, named: &Named<'_>) -> ! {
    use std::io::IsTerminal as _;
    let mut ask = Terminal {
        asks: args.do_plan.is_none() && !args.plan && std::io::stdin().is_terminal(),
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
        return steps::remove(&mut s, ask).await;
    }
    let at = Machine::read(&s.dir);
    let mut only_report = args.only_report || s.cfg.contribute.only_report;
    // An install that joins its fixes to the root itself has nothing to set up here.
    let of_the_root = s.cfg.self_improve.repo.is_some()
        && s.cfg.contribute.is_default()
        && s.made == Made::default();
    let small = !of_the_root && !only_report && at.small() && !s.cloned();
    let asks = !args.plan && args.do_plan.is_none();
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
    if let Some(d) = &args.do_plan {
        if !same(ask, &plan, d, "theseus self setup --plan") {
            return Ok(2);
        }
        return match plan.blocked() {
            true => left(ask, &plan),
            false => s.go(ask, found, only_report).await,
        };
    }
    ask.say(&format!(
        "Self-improvement lets Theseus fix faults in its own code. For each fix it asks you three things: keep it on\n\
         your GitHub, use it here, and propose it to the shared Theseus, github.com/{}. Nothing below happens\n\
         before you say yes.\n",
        s.root
    ));
    for l in plan.words() {
        ask.say(&l);
    }
    if plan.blocked() {
        ask.say("\nWhat is marked `yours` comes first: nothing was changed. Then run `theseus self setup` again.");
        return Ok(3);
    }
    if found.todo.is_empty() {
        ask.say("\nNothing to do: it is set up.");
        return left(ask, &plan);
    }
    if !yes(ask, "\nGo on? [y/N]")? {
        ask.say(&format!(
            "Nothing was changed. (With no question asked: theseus self setup --do {})",
            plan.digest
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

/// `--plan`: the plan, and nothing else done.
fn shown(ask: &mut dyn Ask, plan: &SetupPlan, as_json: bool) -> Result<i32> {
    if as_json {
        ask.say(&serde_json::to_string_pretty(plan)?);
    } else {
        for l in plan.words() {
            ask.say(&l);
        }
        ask.say(&format!(
            "\nTo do this plan with no question: --do {}",
            plan.digest
        ));
    }
    Ok(0)
}

/// Whether `plan` is still the one of `digest`; where it is not, that is said.
fn same(ask: &mut dyn Ask, plan: &SetupPlan, digest: &str, look: &str) -> bool {
    if plan.digest == digest.trim() {
        return true;
    }
    ask.say(&format!(
        "The plan is another one now than {digest}, so nothing was changed. Look at it again: {look}"
    ));
    false
}

/// What is the person's own of `plan`, with the words for them. The exit status: 0 with nothing left, else 3.
fn left(ask: &mut dyn Ask, plan: &SetupPlan) -> Result<i32> {
    let mut any = 0;
    for s in plan.in_state(StepState::Yours) {
        let Some(y) = &s.yours else { continue };
        ask.say(&format!("\nYours: {}", y.say));
        if let Some(run) = &y.run {
            ask.say(&format!("  {run}"));
        }
        any = 3;
    }
    Ok(any)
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
        let made = Made::read(&state);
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
                "This install joins its fixes to the root itself (it has a checkout, and no fork is named).\nkeep it on \
                 GitHub: goes with the join\nuse it here: [self] install = {install}\npropose it: joined to main, after \
                 your one card"
            ),
        );
        look_at_tools(&mut f);
        f
    }

    /// Whether the clone this setup makes is there and whole.
    fn cloned(&self) -> bool {
        let get = |k: &str| steps::git_says(&self.dir, &["config", "--get", k]);
        get(NO_MAIN_KEY).as_deref() == Some("never")
            && get("remote.origin.url") == Some(github::git_url(self.git_base(), &self.root))
            && steps::git_says(&self.dir, &["rev-parse", "--verify", "origin/main"]).is_some()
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
            f.steps.push(
                SetupStep::new("machine", StepState::Done, "this machine is large enough").found(
                    format!(
                        "{} cores, {} GB memory, {} GB free{guess}",
                        at.cores, at.memory_gb, at.free_gb
                    ),
                ),
            );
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
        f.released = steps::released(&self.cfg);
        let config = self.config.display();
        if f.key.is_none() || !differ.is_empty() {
            let mut lines: Vec<String> = (differ.iter())
                .map(|w| format!("{} = {}", w.path, w.after))
                .collect();
            if f.key.is_none() {
                lines.push("the key's reference and the fork, once the key is there".into());
            }
            let halts = match f.released {
                true => "\nthe switch was released before, so it is halted first: nothing starts until you say so",
                false => "",
            };
            f.part(
                Part::Settings,
                "settings",
                format!(
                    "Settings in {config}, the old file kept beside it:\n{}{halts}",
                    lines.join("\n")
                ),
            );
            return;
        }
        f.done("settings", format!("settings in {config}"));
        if let Some(y) = self.service() {
            f.steps.push(SetupStep::yours(
                "service",
                "Theseus's next start, for the settings to count",
                y,
            ));
        }
        let b = &self.cfg.self_improve.budget;
        match f.released {
            true => f.done("start", "self-improvement is on"),
            false => f.steps.push(SetupStep::yours(
                "start",
                "Starting it",
                Yours {
                    say: format!(
                        "Self-improvement is set up and off until you start it. A fix may cost up to ${}, and all of it up \
                         to ${} a day ([self.budget]). Start it with:",
                        b.branch_usd, b.day_usd
                    ),
                    run: Some("theseus self resume".into()),
                    check: "`theseus self log` no longer says it is halted".into(),
                    first: false,
                },
            )),
        }
    }

    /// What the running service still needs before it can use the key; none when it can.
    fn service(&self) -> Option<Yours> {
        let install = "theseusd install --user --apply --op-token-file FILE";
        let (say, run) = match steps::service_reads(&self.cfg) {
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
            steps::Reads::NotAsked => (
                "The settings count from Theseus's next start:".into(),
                "systemctl --user restart theseusd",
            ),
        };
        Some(Yours {
            say,
            run: Some(run.into()),
            check: PLAN_AGAIN.into(),
            first: false,
        })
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
            f.steps.push(self.key_step(
                "GitHub: no key yet. It takes a GitHub account, and a page that makes the key",
            ));
            if !only_report {
                f.part(
                    Part::Fork,
                    "fork",
                    format!(
                        "Fork: {} into your account, once the key is there",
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
            format!("GitHub: signed in as {}{}", who.login, kind_of(&who)),
        );
        f.key = Some((reference, key));
        if !only_report {
            self.look_at_fork(f, &hub, &who).await;
        }
        f.who = Some(who);
        Ok(())
    }

    /// The key as the person's own step: the words to pass on, and how it is given.
    fn key_step(&self, does: &str) -> SetupStep {
        SetupStep::yours(
            "key",
            does,
            Yours {
                say: format!(
                    "Theseus needs a GitHub key of yours. No agent makes, sees or passes it on. At your own terminal, this \
                     shows the page that makes it, says what it can do, and takes it with nothing shown (without 1Password: \
                     put it in a file only you can read, and give --key file:PATH):\n  {}",
                    github::key_page("Theseus")
                ),
                run: Some("theseus self setup".into()),
                check: PLAN_AGAIN.into(),
                first: false,
            },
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
                format!("Fork: {} into your account, as {slug}", self.root),
            ),
            Ok(Some(r))
                if (r.parent.as_deref()).is_some_and(|p| p.eq_ignore_ascii_case(&self.root)) =>
            {
                f.done("fork", format!("fork: {}", r.full_name));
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
            (true, _) => f.done("clone", format!("clone: {}", self.dir.display())),
            (false, true) => f.part(
                Part::Clone,
                "clone",
                format!(
                    "Clone: {} (about 0.3 GB; builds beside it need about {DISK_GB} GB)",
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
                    "Rust {}: {}\n(rustup from static.rust-lang.org, checked against its published sum; the tools from \
                     crates.io)",
                    channel(),
                    lacks.join(", ")
                ),
            ),
        }
        match self.made.proof.as_ref().filter(|_| cloned) {
            Some(p) => f.done(
                "proof",
                format!(
                    "proof: built in {}, {} tests passed",
                    minutes(p.secs),
                    p.tests
                ),
            ),
            None => f.part(
                Part::Proof,
                "proof",
                "Proof: one build and the short tests, with nothing changed. It calls no model",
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
        let mut todo = f.todo.clone();
        todo.sort_unstable();
        for part in todo {
            // Without a key there is no fork and nothing to put in the settings: the long parts are still done.
            let after_the_key = matches!(part, Part::Fork | Part::Settings);
            if after_the_key && (f.key.is_none() || self.args.long_only) {
                continue;
            }
            match part {
                // Never by `--do`: a key is the person's to give.
                Part::Key if self.args.do_plan.is_some() => {}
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
                    if f.released {
                        steps::halt(&self.cfg)?;
                        ask.say("Halted self-improvement, until you start it again.");
                    }
                    self.settings(ask, &f, only_report)?;
                }
            }
        }
        // What is left, as a look sees it now.
        let at = Machine::read(&self.dir);
        let now = self.look(only_report, &at).await?.plan();
        ask.say(match now.in_state(StepState::ToDo).next() {
            Some(_) => "\nDone, as far as this goes.",
            None => "\nDone. To take it all away: theseus self setup --remove",
        });
        left(ask, &now)
    }
}

/// What the build needs of the system's own packages: what is there, and each thing that is not, as the person's own.
fn look_at_tools(f: &mut Found) {
    let (there, missing) = machine::needs();
    f.steps.push(
        SetupStep::new("tools", StepState::Done, "the system's own tools").found(there.join(", ")),
    );
    for (program, why, package) in missing {
        f.steps.push(SetupStep::yours(
            &format!("tools-{program}"),
            why.clone(),
            Yours {
                say: format!("{why}. It is your system's own package, which this setup does not install. On Debian or Ubuntu:"),
                run: Some(format!("sudo apt install {package}")),
                check: format!("`{program} --version` answers"),
                first: true,
            },
        ));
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
