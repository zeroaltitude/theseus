//! `theseusd self-setup` (issue 160), which `theseus self setup` runs: what a person needs before Theseus can fix its
//! own code and offer the fixes to the shared Theseus. It is a program of the person's own, run as them, not a power
//! of the daemon's.
//!
//! It looks first ([`look`]), shows what is there and what it would do, and does nothing before a yes. It looks again
//! on every run, so one that stopped goes on where it stopped, and a run on a finished machine changes nothing. The
//! one thing it keeps is the list of what it made ([`Made`], no secret), so that `--remove` takes away that and no more.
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
    /// Only look, and show what would be done.
    #[arg(long)]
    pub check: bool,
    /// Take away what this setup made (it shows it and asks first).
    #[arg(long, conflicts_with = "check")]
    pub remove: bool,
    /// Ask nothing: yes to the plan. What only you can give stops the run.
    #[arg(long, short)]
    pub yes: bool,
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
    /// The parts that need no key and change no setting: the clone, Rust and the proof (what the chat's card starts).
    #[arg(long, hide = true)]
    pub long_parts: bool,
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

/// How a line of the plan stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    Ok,
    ToDo,
    /// The person's own to do.
    Yours,
    /// Nothing can go on past it.
    Stop,
    Note,
}

impl Mark {
    fn word(self) -> &'static str {
        match self {
            Mark::Ok => "ok",
            Mark::ToDo => "to do",
            Mark::Yours => "yours",
            Mark::Stop => "stop",
            Mark::Note => "note",
        }
    }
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
    lines: Vec<(Mark, String)>,
    todo: Vec<Part>,
    key: Option<(String, Secret)>,
    who: Option<Account>,
    /// The switch was released before: self-improvement would start by itself with the settings.
    released: bool,
}

impl Found {
    fn say(&mut self, m: Mark, text: impl Into<String>) {
        self.lines.push((m, text.into()));
    }

    fn part(&mut self, p: Part, text: impl Into<String>) {
        self.todo.push(p);
        self.say(Mark::ToDo, text);
    }

    fn stopped(&self) -> bool {
        self.lines.iter().any(|(m, _)| *m == Mark::Stop)
    }

    fn missing(&self) -> bool {
        self.lines.iter().any(|(m, _)| *m == Mark::Yours)
    }
}

/// The program: its exit status is 0 done (or nothing to do), 2 stopped, 3 something is the person's to do.
pub fn main(args: &SelfSetupArgs, named: &Named<'_>) -> ! {
    use std::io::IsTerminal as _;
    let mut ask = Terminal {
        asks: !args.yes && !args.long_parts && std::io::stdin().is_terminal(),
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
    // An install that joins its fixes to the root itself has nothing to set up here.
    if s.cfg.self_improve.repo.is_some()
        && s.cfg.contribute.is_default()
        && s.made == Made::default()
    {
        return Ok(s.of_the_root(ask));
    }
    ask.say(&format!(
        "Self-improvement lets Theseus fix faults in its own code. For each fix it asks you three things: keep it on\n\
         your GitHub, use it here, and propose it to the shared Theseus, github.com/{}. Nothing below happens\n\
         before you say yes.\n",
        s.root
    ));
    let mut only_report = args.only_report || s.cfg.contribute.only_report;
    let at = Machine::read(&s.dir);
    if !only_report && at.small() && !s.cloned() {
        let why = format!(
            "This machine has {} GB of memory and {} GB free. Building Theseus takes about {MEMORY_GB} and {DISK_GB}, so \
             it can't build fixes here. It can still report the faults it finds, each one after you have read it.",
            at.memory_gb, at.free_gb
        );
        ask.say(&why);
        if args.long_parts || !yes(ask, "Do that instead? [y/N]")? {
            ask.say(
                "Nothing was changed. `theseus self setup --only-report` sets up reports alone.",
            );
            return Ok(2);
        }
        only_report = true;
    }
    let found = s.look(only_report, &at).await?;
    show(ask, &found);
    if found.stopped() {
        ask.say("\nNothing was changed. Run `theseus self setup` again once that is settled.");
        return Ok(2);
    }
    if found.todo.is_empty() && !found.missing() {
        ask.say("\nNothing to do: self-improvement is set up.");
        s.after(ask, &found);
        return Ok(0);
    }
    if args.check {
        return Ok(if found.missing() { 3 } else { 0 });
    }
    if !(args.yes || args.long_parts || yes(ask, "\nGo on? [y/N]")?) {
        ask.say("Nothing was changed.");
        return Ok(2);
    }
    s.go(ask, found, only_report).await
}

/// A yes at the terminal; none where nobody can answer.
fn yes(ask: &mut dyn Ask, question: &str) -> Result<bool> {
    let a = ask.line(question)?;
    Ok(a.is_some_and(|a| a.eq_ignore_ascii_case("y") || a.eq_ignore_ascii_case("yes")))
}

fn show(ask: &mut dyn Ask, f: &Found) {
    for (m, text) in &f.lines {
        ask.say(&format!(
            "  {:<7} {}",
            m.word(),
            text.replace('\n', "\n          ")
        ));
    }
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

    /// The maintainer's install: what the three questions are there, and the machine; nothing is changed.
    fn of_the_root(&self, ask: &mut dyn Ask) -> i32 {
        let install = serde_json::to_value(self.cfg.self_improve.install).unwrap_or_default();
        ask.say(&format!(
            "This install joins its fixes to the root itself (it has a checkout, and no fork is named), so there is \
             nothing to set up.\n\n  keep it on GitHub    goes with the join\n  use it here          [self] install = {install}\n  \
             propose it           joined to main, after your one card"
        ));
        let (there, missing) = machine::needs();
        ask.say(&format!("\n  ok      {}", there.join(", ")));
        for m in &missing {
            ask.say(&format!("  yours   {m}"));
        }
        if missing.is_empty() {
            0
        } else {
            3
        }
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
            let (there, missing) = machine::needs();
            if !there.is_empty() {
                f.say(Mark::Ok, there.join(", "));
            }
            for m in missing {
                f.say(Mark::Yours, m);
            }
            f.say(
                Mark::Ok,
                format!(
                    "this machine: {} cores, {} GB memory, {} GB free{}",
                    at.cores,
                    at.memory_gb,
                    at.free_gb,
                    match &self.made.proof {
                        Some(_) => String::new(),
                        None => format!(
                            ". A first build takes about {} minutes\n(a guess from the cores; the proof measures it)",
                            at.minutes()
                        ),
                    }
                ),
            );
        }
        if !self.args.long_parts {
            self.look_at_github(&mut f, only_report).await?;
        }
        if builds {
            self.look_at_builds(&mut f);
        }
        if !self.args.long_parts {
            let key = f.key.as_ref().map(|k| k.0.clone());
            let wants = self.wants(only_report, key.as_deref(), f.who.as_ref());
            let differ = self.differ(&wants);
            if !differ.is_empty() || f.todo.contains(&Part::Key) {
                f.part(
                    Part::Settings,
                    format!(
                        "Settings: in {}, the old file kept beside it",
                        self.config.display()
                    ),
                );
            } else {
                f.say(Mark::Ok, format!("settings in {}", self.config.display()));
            }
            f.released = steps::released(&self.cfg);
            if f.released && !f.todo.is_empty() {
                f.say(
                    Mark::Note,
                    "The switch was released before, so self-improvement would start with these settings:\nthe setup halts \
                     it first, and nothing starts until you say so",
                );
            }
        }
        if builds {
            let b = &self.cfg.self_improve.budget;
            f.say(
                Mark::Note,
                format!(
                    "A fix may cost up to ${}, and all of it up to ${} a day ([self.budget]). The setup itself calls no model",
                    b.branch_usd, b.day_usd
                ),
            );
        }
        Ok(f)
    }

    /// The key, whose it is, and the fork.
    async fn look_at_github(&self, f: &mut Found, only_report: bool) -> Result<()> {
        let named = self.args.key.clone();
        let reference = named
            .or_else(|| self.cfg.secrets.get(self.cfg.contribute.key()).cloned())
            .or_else(|| self.made.key.clone());
        let Some(reference) = reference else {
            f.todo.push(Part::Key);
            f.say(
                Mark::Yours,
                "GitHub: no key yet. You need a GitHub account. I will show you a page that makes the key",
            );
            if !only_report {
                f.part(Part::Fork, format!("Fork: {} into your account", self.root));
            }
            return Ok(());
        };
        let key = match self.read_key(&reference).await {
            Ok(k) => k,
            Err(why) => {
                f.say(Mark::Stop, format!("GitHub's key ({reference}): {why}"));
                return Ok(());
            }
        };
        let hub = self.hub(&key)?;
        let who = match hub.account().await {
            Ok(w) => w,
            Err(e) if e.status == Some(401) => {
                f.todo.push(Part::Key);
                f.say(
                    Mark::Yours,
                    "GitHub does not know the key any more (it ran out, or was taken back): a new one is needed",
                );
                return Ok(());
            }
            Err(e) => {
                f.say(Mark::Stop, format!("GitHub: {}", e.message));
                return Ok(());
            }
        };
        f.say(
            Mark::Ok,
            format!("GitHub: signed in as {}{}", who.login, kind_of(&who)),
        );
        f.key = Some((reference, key));
        if !only_report {
            self.look_at_fork(f, &hub, &who).await;
        }
        f.who = Some(who);
        Ok(())
    }

    async fn look_at_fork(&self, f: &mut Found, hub: &GitHub, who: &Account) {
        let slug = fork_of(&self.root, &who.login);
        if slug.eq_ignore_ascii_case(&self.root) {
            f.say(
                Mark::Stop,
                format!(
                    "{} is your own repository, so there is nothing to propose to: name your checkout in [self] repo, and \
                     fixes join its main (docs/self-improvement.md)",
                    self.root
                ),
            );
            return;
        }
        match hub.repo(&slug).await {
            Err(e) => f.say(Mark::Stop, format!("GitHub: {}", e.message)),
            Ok(None) => f.part(Part::Fork, format!("Fork: {} into your account, as {slug}", self.root)),
            Ok(Some(r)) if r.parent.as_deref().is_some_and(|p| p.eq_ignore_ascii_case(&self.root)) => {
                f.say(Mark::Ok, format!("fork: {}", r.full_name));
            }
            Ok(Some(r)) => f.say(
                Mark::Stop,
                format!(
                    "{} is there and is no fork of {}: rename it on GitHub, or fork by hand and run this again",
                    r.full_name, self.root
                ),
            ),
        }
    }

    /// The clone, Rust and the proof.
    fn look_at_builds(&self, f: &mut Found) {
        let cloned = self.cloned();
        let empty = std::fs::read_dir(&self.dir).map_or(true, |mut d| d.next().is_none());
        match (cloned, empty) {
            (true, _) => f.say(Mark::Ok, format!("clone: {}", self.dir.display())),
            (false, true) => f.part(
                Part::Clone,
                format!(
                    "Clone: {} (about 0.3 GB; builds beside it need about {DISK_GB} GB)",
                    self.dir.display()
                ),
            ),
            (false, false) => f.say(
                Mark::Stop,
                format!(
                    "{} is there and is not this setup's clone: it is not touched. Give another folder with --dir",
                    self.dir.display()
                ),
            ),
        }
        let lacks = steps::rust_lacks();
        match lacks.is_empty() {
            true => f.say(Mark::Ok, format!("Rust {} and its tools", channel())),
            false => f.part(
                Part::Rust,
                format!(
                    "Rust {}: {}\n(rustup from static.rust-lang.org, checked against its published sum; the tools from \
                     crates.io)",
                    channel(),
                    lacks.join(", ")
                ),
            ),
        }
        match self.made.proof.as_ref().filter(|_| cloned) {
            Some(p) => f.say(
                Mark::Ok,
                format!(
                    "proof: built in {}, {} tests passed",
                    minutes(p.secs),
                    p.tests
                ),
            ),
            None => f.part(
                Part::Proof,
                "Proof: one build and the short tests, with nothing changed",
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

    /// Do what is to do, in order, one line for each as it ends.
    async fn go(&mut self, ask: &mut dyn Ask, mut f: Found, only_report: bool) -> Result<i32> {
        if f.released && !self.args.long_parts && !f.todo.is_empty() {
            steps::halt(&self.cfg)?;
            ask.say("Halted self-improvement, until you resume it.");
        }
        if f.missing() && !f.todo.contains(&Part::Key) {
            ask.say("\nWhat is marked `yours` comes first: nothing was done. Then run `theseus self setup` again.");
            return Ok(3);
        }
        let mut todo = f.todo.clone();
        todo.sort_unstable();
        for part in todo {
            match part {
                Part::Key => {
                    let (reference, key, who) = match self.take_key(ask).await? {
                        Some(k) => k,
                        None => return Ok(3),
                    };
                    f.key = Some((reference, key));
                    f.who = Some(who);
                }
                Part::Fork => self.fork(ask, &f).await?,
                Part::Clone => self.clone_root(ask, f.who.as_ref())?,
                Part::Rust => steps::rust(ask).await?,
                Part::Proof => self.prove(ask)?,
                Part::Settings => self.settings(ask, &f, only_report)?,
            }
        }
        if self.args.long_parts {
            ask.say("The long parts are done. The key and the settings are left, at a terminal: theseus self setup");
            return Ok(0);
        }
        self.after(ask, &f);
        Ok(0)
    }

    /// What is left for the person, once everything is there.
    fn after(&self, ask: &mut dyn Ask, f: &Found) {
        if let Some(p) = &self.made.proof {
            ask.say(&format!(
                "\nBuilt in {}; {} tests passed.",
                minutes(p.secs),
                p.tests
            ));
        }
        let vault = f.key.as_ref().is_some_and(|k| k.0.starts_with("op://"));
        let first = vault && vault_of(&self.cfg).is_none();
        match steps::service_reads(&self.cfg) {
            steps::Reads::Yes => {
                ask.say("The running Theseus can read the key.\nStart it with: theseus self resume");
            }
            steps::Reads::No(why) => ask.say(&format!(
                "The running Theseus can NOT read the key: {why}.\nGive its service the token file: theseusd install \
                 --user --apply --op-token-file FILE"
            )),
            steps::Reads::NotAsked => ask.say(&format!(
                "Self-improvement is set up and off by its switch.\nThe settings count from Theseus's next start: {}\nThen: \
                 theseus self setup    (it checks that the running Theseus can read the key)\n      theseus self resume   \
                 (starts it)",
                match first {
                    true => "theseusd install --user --apply --op-token-file FILE\n(its service was made before it read \
                             anything from 1Password)",
                    false => "systemctl --user restart theseusd",
                }
            )),
        }
        ask.say("To take it all away: theseus self setup --remove");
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
