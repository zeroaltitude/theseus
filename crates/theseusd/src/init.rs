//! `theseusd init` (issue 121), which `theseus init` runs: a guided first setup, from nothing to a config and a bindings
//! file that load, with the owner bound by a one-time code instead of ids copied by hand.
//!
//! 1. **Where.** The settings the installed service names, else those a start would find, else `~/.theseus/theseus.toml`; or
//!    `--dir`. Settings that are there are gone on with: only what is answered is changed, and the file as it was is kept beside
//!    it as `<file>.bak-<ms>` first.
//! 2. **The person's own part** ([`mine`], issue 177): the four things Theseus needs and only they can get, each tried with its maker
//!    and written before the next is asked for; and whether its tasks start by themselves. A key is a reference the settings name,
//!    never a value in them: `env:NAME`, `file:PATH` or an `op://` reference (1Password is optional). One that is pasted is written
//!    to a file in `<dir>/secrets/`, mode 600, and named by `file:`.
//! 3. **Pairing** (`theseus_discord::pair`): the bot connects, the terminal shows a one-time code, and whoever sends the
//!    bot that code in a direct message is bound as the owner. Nobody else can be. Their id and name fill every place that names
//!    them (`[places] owner`, the DM's `[[dm]]` binding).
//! 4. **New settings** are the template for this machine (`theseusd example-config --for-this-host`), cut to what differs from the
//!    defaults ([`new_settings`]).
//! 5. **The start**, once nothing is missing: self-improvement is offered in one sentence (issue 160; `theseus self setup` does the
//!    rest), then the user service, set up and started only on a yes (`--install`, or yes at the question; [`service`]).
//! 6. **Language servers** are offered in one sentence (issue 161): `theseus lsp setup` does the rest.
//!
//! **For the agent a person already has** (issue 168): `--keys` is the person's part alone, at their own terminal;
//! `--plan [--json]` says what is done, to do, or theirs, and `--apply ID` starts the service with no question ([`plan`]).

use std::io::{BufRead as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{bail, Context as _, Result};
use theseus_core::config_change::edit::{apply, Change};
use theseus_core::Config;
use theseus_protocol::setup;

use crate::self_setup::Named;

mod mine;
mod plan;
mod service;
mod tell;

/// The model's key, as the template names it: what new settings hold in its place until it is given.
const MODEL_SECRET: &str = "anthropic_api_key";
const NO_KEY: &str = "op://<vault>/<item>/<field>";
/// The end of the person's part.
const YOUR_PART: &str =
    "\nThat was your part, and all four are there. If an agent sets Theseus up for you, tell it that you are done; if not, \
     `theseus init --plan` says what is left. A Theseus that runs already takes a change up when it starts again: \
     `systemctl --user restart theseusd`.";

/// An address on this machine, for a stand-in.
fn here(at: &str) -> Result<String, String> {
    let host = at.split_once("://").map_or(at, |(_, rest)| rest);
    match host.starts_with("127.0.0.1:") && !host.contains('@') {
        true => Ok(at.to_string()),
        false => Err("a stand-in is at 127.0.0.1".into()),
    }
}

#[derive(clap::Args, Debug, Default, Clone)]
pub struct InitArgs {
    /// Where the config and bindings files go (default ~/.theseus, where the daemon looks first).
    #[arg(long)]
    pub dir: Option<PathBuf>,
    /// The bot token's reference: env:NAME, file:PATH or op://<vault>/<item>/<field>. Asked when absent.
    #[arg(long)]
    pub token: Option<String>,
    /// The Anthropic key's reference, as the token's. Asked when absent.
    #[arg(long)]
    pub model_key: Option<String>,
    /// The Brave Search key's reference, as the token's. Asked when absent.
    #[arg(long)]
    pub search_key: Option<String>,
    /// The reference of the key for Jev, as the token's. Asked when absent.
    #[arg(long)]
    pub jev_key: Option<String>,
    /// What Theseus calls you. Asked when absent.
    #[arg(long)]
    pub name: Option<String>,
    /// Only your own part: the four things Theseus needs, your name, the code you send the bot. The agent that sets Theseus up does
    /// the rest. Run again, it goes on where you left, and changes what you answer and nothing else.
    #[arg(long, conflicts_with_all = ["install", "plan", "apply"])]
    pub keys: bool,
    /// Only look, and print the plan: every step as done, to do, or yours.
    #[arg(long, conflicts_with_all = ["yes", "install"])]
    pub plan: bool,
    /// With --plan: the plan as JSON, for the agent that sets Theseus up for you.
    #[arg(long, requires = "plan")]
    pub json: bool,
    /// Do the plan of this id with no question. A plan that is another one by now is refused, and what is yours is left for you.
    #[arg(long, value_name = "ID", conflicts_with_all = ["plan", "yes", "install"])]
    pub apply: Option<String>,
    /// Ask nothing: every answer comes from the flags, and a missing one stops the setup.
    #[arg(long, short)]
    pub yes: bool,
    /// Install and start the user service at the end, without asking.
    #[arg(long)]
    pub install: bool,
    /// How long to wait for the code in a direct message, in seconds.
    #[arg(long, default_value_t = 600)]
    pub pair_secs: u64,
    /// A local stand-in for Discord's gateway and REST (tests): on this machine alone, for a key goes there.
    #[arg(long, hide = true, value_parser = here)]
    pub gateway_proxy: Option<String>,
    #[arg(long, hide = true, value_parser = here)]
    pub rest_proxy: Option<String>,
    /// A local stand-in for Brave's search (tests).
    #[arg(long, hide = true, value_parser = here)]
    pub search_base: Option<String>,
    /// The file with 1Password's token that the service, or a flag, names.
    #[arg(skip)]
    pub op_token_file: Option<String>,
}

/// Where the settings are, or go.
pub(crate) struct Place {
    pub dir: PathBuf,
    /// Whether `dir` is the daemon's own default, where it finds the config by itself.
    pub default_dir: bool,
    pub config: PathBuf,
    pub bindings: PathBuf,
}

impl Place {
    fn at(dir: PathBuf, default_dir: bool) -> Self {
        Self {
            config: dir.join("theseus.toml"),
            bindings: dir.join("bindings.toml"),
            dir,
            default_dir,
        }
    }

    /// `--dir`, else the settings that are named, else the service's, else those Theseus would start with now, else its default
    /// place. Where there are settings, they say where the bindings are, and what else Theseus keeps.
    fn of(args: &InitArgs, flags: &Named<'_>, unit: &service::Unit) -> Result<Self> {
        let home = theseus_core::config::expand_home("~/.theseus");
        let named = flags.config.or(unit.config.as_deref());
        let config = match &args.dir {
            Some(d) => std::env::current_dir()?.join(d).join("theseus.toml"),
            None => match theseus_core::config::find_config(named).source() {
                None => home.join("theseus.toml"),
                Some(note) if note.starts_with("op://") => {
                    bail!(
                        "these settings are a note in 1Password ({note}), which this setup neither reads nor changes. What Theseus \
                         needs goes into the note's [secrets], as op:// references: anthropic_api_key, brave_api_key, jev_api_key and \
                         discord_bot_token"
                    )
                }
                Some(file) => std::path::absolute(theseus_core::config::expand(file))?,
            },
        };
        let at = Self::at(
            config.parent().unwrap_or(&home).to_path_buf(),
            config == home.join("theseus.toml"),
        );
        let at = Self { config, ..at };
        if !at.config.exists() {
            return Ok(at);
        }
        let cfg = (unit.named(&at.named(), flags)).over(loaded(&at.config)?.1);
        let dir = cfg.state_dir();
        Ok(Self {
            bindings: cfg.discord.bindings_path(&dir),
            dir,
            ..at
        })
    }

    /// The settings' file, as a flag names it.
    fn named(&self) -> String {
        self.config.display().to_string()
    }
}

/// The settings at `config`: the file's text, and what it says. Without a line for Claude's key they do not load, and that key is what a
/// setup is there to ask for: then the text has the template's words in its place, under the name the settings give it.
fn loaded(config: &Path) -> Result<(String, Config)> {
    let text =
        std::fs::read_to_string(config).with_context(|| format!("reading {}", config.display()))?;
    let mut whole = text.clone();
    if let Ok(doc) = text.parse::<toml::Table>() {
        let at = |t: &[&str]| {
            let table = t.iter().try_fold(&doc, |d, k| d.get(*k)?.as_table());
            table.and_then(|t| t.get("api_key_secret")?.as_str())
        };
        let own = at(&["model"]).unwrap_or(MODEL_SECRET);
        for name in [own, at(&["providers", "anthropic"]).unwrap_or(own)] {
            let set = Change::Set(vec!["secrets".into(), name.into()], NO_KEY.into());
            let there = (doc.get("secrets").and_then(|s| s.as_table()))
                .is_some_and(|s| s.contains_key(name));
            if let (false, Ok(with)) = (there, apply(&whole, &[set])) {
                whole = with;
            }
        }
    }
    // Not in the loader's words, which quote what stands there: a key, where somebody wrote one.
    let (cfg, _) = Config::parse(&whole).map_err(|_| {
        anyhow::anyhow!(
            "{0} does not load: `theseusd --config {0} config` says why, in your own terminal. A key is named there by env:NAME, \
             file:PATH or op://<vault>/<item>/<field>, and never written itself",
            config.display()
        )
    })?;
    Ok((whole, cfg))
}

/// How a Theseus with the settings at `source` that lacks something is given it: the command, with what `flags` name beside them.
pub(crate) fn mend(source: &str, flags: &Named<'_>) -> String {
    if source.starts_with("op://") {
        return "Put what is missing into that note, as op:// references.".into();
    }
    let own = theseus_core::config::expand_home("~/.theseus/theseus.toml");
    let path = |p: &Path| p.display().to_string();
    let named = [
        (
            "--config",
            Some(source.to_string()).filter(|s| theseus_core::config::expand(s) != own),
        ),
        ("--state-dir", flags.state_dir.map(path)),
        ("--op-token-file", flags.token_file.map(str::to_string)),
    ];
    let named: String = (named.into_iter())
        .filter_map(|(flag, v)| Some(format!(" {flag} {}", plan::quoted(&v?))))
        .collect();
    let command = match named.is_empty() {
        true => plan::program(),
        false => format!("{}d{named}", plan::program()),
    };
    format!("This asks for what is missing and tries it, in your own terminal:\n  {command} init --keys")
}

/// What the settings that `flags` name lack before Theseus can work with them, and how that is mended: one of the four, or a bot that
/// does not know its person. No secret is read, and of a note in 1Password nothing is said.
pub(crate) fn lacks(flags: &Named<'_>) -> Option<String> {
    let found = theseus_core::config::find_config(flags.config);
    let source = found.source().filter(|s| !s.starts_with("op://"))?;
    let cfg = match loaded(&theseus_core::config::expand(source)) {
        Ok((_, cfg)) => flags.over(cfg),
        Err(e) => return Some(format!("Its settings do not load: {e:#}\n")),
    };
    let mend = mend(source, flags);
    let unknown = !mine::knows_its_person(&cfg.discord.bindings_path(&cfg.state_dir()));
    theseus_core::config::needs::refusal(&cfg, source, &mend)
        .or_else(|| {
            unknown.then(|| format!("Its Discord bot does not know its person yet.\n{mend}"))
        })
        .map(|w| w + "\n")
}

/// Where the questions go: a terminal's, or none (every answer from a flag).
pub trait Ask {
    /// One line of answer, or `None` where nobody can answer.
    fn line(&mut self, question: &str) -> Result<Option<String>>;
    /// One line that may be a secret: not echoed where a terminal can hide it (review r1).
    fn secret(&mut self, question: &str) -> Result<Option<String>> {
        self.line(question)
    }
    fn say(&mut self, words: &str);
}

/// The terminal: questions on stderr, answers from stdin. Without a terminal, or with `--yes`, nothing is asked.
pub struct Terminal {
    pub asks: bool,
}

impl Ask for Terminal {
    fn line(&mut self, question: &str) -> Result<Option<String>> {
        if !self.asks {
            return Ok(None);
        }
        eprint!("{question} ");
        let _ = std::io::stderr().flush();
        let mut s = String::new();
        std::io::stdin().lock().read_line(&mut s)?;
        Ok(Some(s.trim().to_string()))
    }

    fn secret(&mut self, question: &str) -> Result<Option<String>> {
        if !self.asks {
            return Ok(None);
        }
        // The terminal's echo off while the line is read, and back on whatever happened.
        let stty = |arg: &str| {
            std::process::Command::new("stty")
                .arg(arg)
                .stdin(std::process::Stdio::inherit())
                .status()
                .is_ok_and(|s| s.success())
        };
        // Never read a secret with the echo on (review r2): where it cannot be turned off, nothing is asked, and the
        // setup says to name the token by reference instead.
        if !stty("-echo") {
            eprintln!(
                "The terminal's echo could not be turned off, so a key is not asked for here: name where it is, with \
                 --model-key, --search-key, --jev-key or --token, as env:NAME, file:PATH or op://<vault>/<item>/<field>."
            );
            return Ok(None);
        }
        let answer = self.line(question);
        stty("echo");
        eprintln!();
        answer
    }

    fn say(&mut self, words: &str) {
        println!("{words}");
        let _ = std::io::stdout().flush();
    }
}

/// A new setup's settings for `at`: `template` (the bundled one, as this machine can run it) with none of its keys, cut to what
/// differs from the defaults. It lacks all four things Theseus needs, and the setup asks for them.
pub fn new_settings(at: &Place, written: &str, template: &str) -> Result<String> {
    let mut doc: toml::Table = template.parse().context("the bundled template")?;
    let text = |s: &str| toml::Value::String(s.to_string());
    let mut secrets = toml::Table::new();
    secrets.insert(MODEL_SECRET.into(), text(NO_KEY));
    doc.insert("secrets".into(), secrets.into());
    // The template's other providers are for keys nobody gave, and their models with them.
    let others = doc.remove("providers").unwrap_or(toml::Table::new().into());
    if let Some(all) = doc.get_mut("profiles").and_then(|p| p.as_table_mut()) {
        all.retain(|_, p| {
            (p.get("provider").and_then(|n| n.as_str())).is_none_or(|n| others.get(n).is_none())
        });
    }
    let mut set = |table: &str, key: &str, value: toml::Value| {
        let t = doc
            .entry(table.to_string())
            .or_insert_with(|| toml::Table::new().into());
        if let Some(t) = t.as_table_mut() {
            t.insert(key.into(), value);
        }
    };
    set("tools", "projects_dir", text("~/projects"));
    if !at.default_dir {
        let d = at.dir.display();
        set("server", "state_dir", text(&d.to_string()));
        set("server", "socket", text(&format!("{d}/theseus.sock")));
    }
    let note = theseus_core::config::sparse_note(&toml::to_string(&doc)?)?;
    let body = note
        .strip_prefix(theseus_core::config::SPARSE_HEADER)
        .unwrap_or(&note);
    Ok(format!(
        "# Theseus's settings, written by `theseus init` ({written}). Only what differs from the defaults is here:\n\
         # `theseusd example-config` prints every setting with its default. Secrets are references, never values.\n\n\
         {body}{SERVER_CHANNELS}"
    ))
}

/// The three channels Theseus makes by itself in a server the bindings trust (issue 122), named beside each
/// other, commented: the defaults stand until one is changed.
const SERVER_CHANNELS: &str = "\n\
# A server of yours, bound in the bindings file with `private = true`, gets three channels only you and the bot\n\
# can view, found or made by Theseus there: each a name or a channel's id, and \"\" turns one off.\n\
# [discord]\n\
# forum_channel = \"theseus\"           # the task forum: a post for every task\n\
# task_home = \"theseus-tasks\"         # the task home: the live board and every report\n\
# notify_channel = \"theseus-notify\"   # the announcements: the morning note, the digests, notes that ask nothing\n";

/// The bindings: the owner's direct messages with the bot.
pub fn bindings_text(user: u64, name: &str, written: &str) -> String {
    format!(
        "# Where Theseus answers on Discord, written by `theseus init` ({written}): your direct messages with the bot.\n\
         # `theseusd example-bindings` prints every key, a server channel's included.\n\n\
         [[dm]]\nuser = \"{user}\"\nname = {}\n",
        toml::Value::String(name.to_string())
    )
}

/// A yes at a question.
fn yes(a: &str) -> bool {
    a.eq_ignore_ascii_case("y") || a.eq_ignore_ascii_case("yes")
}

/// Whether `s` is a reference the config can name (and not a value).
fn is_reference(s: &str) -> bool {
    s.starts_with("env:") || s.starts_with("file:") || s.starts_with("op://")
}

/// A reference's value, for the pairing's connection and the check: env and file read here, op:// by `op read`. What went wrong is said in
/// words of ours alone.
fn value_of(reference: &str, token_file: Option<&str>) -> Result<String> {
    if let Some(r) = theseus_core::secrets::local_value(reference) {
        return (r.map(|s| s.expose().to_string()))
            .map_err(|_| anyhow::anyhow!("it can't be read where the settings say it is"));
    }
    let at = theseus_core::secrets::SecretRef::parse(reference)
        .map_err(|_| anyhow::anyhow!("it is not where a key can be"))?;
    // The service's own way where its token is at hand, else whoever is signed in here.
    let no = || {
        anyhow::anyhow!("1Password does not give it here: sign in with `op`, or name the token's file with --op-token-file")
    };
    if let Ok(op) = theseus_core::secrets::OpReader::from_env(token_file) {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let read = rt.block_on(op.read(&at)).map_err(|_| no())?;
        return Ok(read.expose().to_string());
    }
    let out = std::process::Command::new("op")
        .args(["read", "--no-newline", at.op_ref()])
        .output()
        .map_err(|_| no())?;
    if !out.status.success() {
        return Err(no());
    }
    at.select(String::from_utf8_lossy(&out.stdout).into_owned())
        .map_err(|_| anyhow::anyhow!("its item in 1Password has no such line"))
}

#[cfg(unix)]
fn set_mode(p: &Path, mode: u32) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode))?;
    Ok(())
}

/// A file only its owner can read, written whole: created 600 before a byte goes in.
fn write_private(path: &Path, text: &str) -> Result<()> {
    use std::os::unix::fs::OpenOptionsExt as _;
    let tmp = path.with_extension("tmp");
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)?;
    f.write_all(text.as_bytes())?;
    f.sync_all()?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Keep an existing file beside itself.
fn keep_old(path: &Path, ms: u64, ask: &mut dyn Ask) -> Result<()> {
    if path.exists() {
        let kept = PathBuf::from(format!("{}.bak-{ms}", path.display()));
        std::fs::copy(path, &kept)?;
        ask.say(&format!(
            "Kept the old {} as {}.",
            path.display(),
            kept.display()
        ));
    }
    Ok(())
}

/// The pairing: the token read for this connection alone, the code shown once the bot is ready, and whoever sends it.
fn pair_owner(args: &InitArgs, token: &str) -> Result<theseus_discord::pair::Paired> {
    let secret = value_of(token, args.op_token_file.as_deref())
        .context("reading the bot token for the pairing")?;
    let code = theseus_discord::pair::new_code()?;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let mut shown = |b: &theseus_discord::pair::Bot| {
        println!(
            "\nThe bot {} is online. From your own Discord account, send it a direct message with this code:\n\n    {code}\n\n\
             Only whoever sends that code is bound as Theseus's owner. If you share no server with the bot yet, invite \
             it to one of yours first: {}\nWaiting {} minutes for the code...",
            b.name,
            b.invite_url(),
            args.pair_secs.div_ceil(60)
        );
        let _ = std::io::stdout().flush();
    };
    rt.block_on(theseus_discord::pair::pair(
        theseus_discord::pair::Pairing {
            token: &secret,
            code: &code,
            wait: Duration::from_secs(args.pair_secs),
            gateway_proxy: args.gateway_proxy.as_deref(),
            rest_proxy: args.rest_proxy.as_deref(),
            ready: &mut shown,
        },
    ))
}

/// `theseusd init` from the command line: the terminal asks unless `--yes` or no terminal; the exit status is the
/// setup's.
pub fn main(args: &InitArgs, named: &Named<'_>) -> ! {
    use std::io::IsTerminal as _;
    // SAFETY: geteuid reads this process's own id and cannot fail.
    if unsafe { libc::geteuid() } == 0 {
        eprintln!("theseusd init: Theseus is set up as the person who uses it, never as root");
        std::process::exit(1);
    }
    let looks = args.plan || args.apply.is_some();
    let mut ask = Terminal {
        asks: !args.yes && !looks && std::io::stdin().is_terminal(),
    };
    let done = match looks {
        true => plan::run(args, named, &mut ask),
        // The person's own part, and nobody here to give it: an agent's shell has no terminal.
        false if !ask.asks && !args.yes => {
            println!(
                "{}\nIt asks for their keys, which you never see. What else there is to do: {} init --plan",
                setup::theirs(&format!("{} --keys", plan::command(args, &plan::program()))),
                plan::program()
            );
            Ok(3)
        }
        false => run(args, named, &mut ask),
    };
    match done {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("theseusd init: {e:#}");
            std::process::exit(1)
        }
    }
}

/// How Theseus is run where no service was made.
fn not_installed(at: &Place) -> String {
    let start = format!("theseusd --config {}", at.named());
    format!("Not installed. To run it: `{start}`, or install the service with `{start} install --user --apply`.")
}

/// Offer the service, and set it up and start it on a yes; the look at it is the plan's own. Returns false when a start was asked
/// for and did not happen.
fn offer_service(
    args: &InitArgs,
    ask: &mut dyn Ask,
    at: &Place,
    flags: &Named<'_>,
    unit: &service::Unit,
) -> Result<bool> {
    let config = at.named();
    let named = unit.named(&config, flags);
    let cfg = named.over(loaded(&at.config)?.1);
    let daemon = plan::Daemon::asked(at, &cfg, unit)?;
    let steps = plan::service_steps(args, at, &cfg, &named, unit, &daemon);
    if let Some(stop) = steps.iter().find(|s| s.first) {
        let words = stop.step.say.as_ref().unwrap_or(&stop.step.does);
        let run = stop.step.run.as_ref().map(|r| format!("\n  {r}"));
        ask.say(&format!(
            "Theseus is not started now. {words}{}",
            run.unwrap_or_default()
        ));
        return Ok(!args.install);
    }
    let install = args.install
        || ask
            .line("Start Theseus now, as a service of yours that goes on at every login? [y/N]")?
            .is_some_and(|a| yes(&a));
    if !install {
        ask.say(&not_installed(at));
        return Ok(true);
    }
    match service::write_unit(unit, &named).and_then(|()| service::start(&cfg)) {
        Ok(()) => ask.say(&format!("Theseus runs. {}", plan::talk(&cfg))),
        Err(e) => {
            ask.say(&format!("The service does NOT run: {e:#}"));
            return Ok(false);
        }
    }
    Ok(true)
}

/// Offer the language servers in one sentence (issue 161): on a yes `theseus-lspd setup`, beside this program, asks the rest
/// itself. What comes of it is its own to say, and changes nothing of this setup.
fn offer_language_servers(ask: &mut dyn Ask, dir: &Path) -> Result<()> {
    let program = std::env::current_exe()?.with_file_name("theseus-lspd");
    let yes = program.is_file()
        && ask
            .line("Code questions are better with language servers. Set them up now (`theseus lsp setup`)? [y/N]")?
            .is_some_and(|a| yes(&a));
    if !yes {
        ask.say("Code questions are better with language servers: `theseus lsp setup` sets them up, whenever you like.");
        return Ok(());
    }
    let done = std::process::Command::new(&program)
        .arg("setup")
        .env("THESEUS_STATE_DIR", dir)
        .env("THESEUS_CONFIG", dir.join("theseus.toml"))
        .status();
    if let Err(e) = done {
        ask.say(&format!("{} did not run: {e}", program.display()));
    }
    Ok(())
}

/// The whole setup, or with `--keys` the person's part of it. Returns the exit status: 0 done, 3 something of theirs is still
/// missing, or the service does not run.
pub fn run(args: &InitArgs, flags: &Named<'_>, ask: &mut dyn Ask) -> Result<i32> {
    // Settings can be made where no systemd answers; only a service can't, and that is said when it comes to it.
    let (unit, unknown) = match service::Unit::installed() {
        Ok(unit) => (unit, None),
        Err(e) => (service::Unit::default(), Some(e)),
    };
    let at = Place::of(args, flags, &unit)?;
    let config = at.named();
    let token_file = unit.named(&config, flags).token_file;
    let args = &InitArgs {
        op_token_file: token_file.map(str::to_string),
        ..args.clone()
    };
    let mut template = String::new();
    if !at.config.exists() {
        let written = theseus_core::arrangement::utc(theseus_protocol::now_unix_ms());
        let (whole, sandbox) = theseus_core::sandbox::new_install::this_host();
        ask.say(&format!(
            "New settings go into {}. {sandbox}\n",
            at.config.display()
        ));
        template = new_settings(&at, &written, &whole)?;
    }
    let missing = mine::asks(args, &at, &template, ask)?;
    if !missing.is_empty() {
        ask.say(&format!(
            "\nStill missing: {}. Theseus needs all four. What you gave is kept, and the same command goes on from here.",
            missing.join(", ")
        ));
        return Ok(3);
    }
    if args.keys {
        ask.say(YOUR_PART);
        return Ok(0);
    }
    // Before the service, which is made for the settings as they end up (issue 160).
    offer_self_improvement(ask, &at.config)?;
    let installed = match unknown {
        Some(e) => {
            ask.say(&format!(
                "Theseus is not started now: {e:#}\n{}",
                not_installed(&at)
            ));
            !args.install
        }
        None => offer_service(args, ask, &at, flags, &unit)?,
    };
    offer_language_servers(ask, &at.dir)?;
    Ok(if installed { 0 } else { 3 })
}

/// Offer self-improvement in one sentence (issue 160): on a yes `theseusd self-setup` asks the rest itself. What comes
/// of it is its own to say, and changes nothing of this setup.
fn offer_self_improvement(ask: &mut dyn Ask, config: &Path) -> Result<()> {
    let yes = ask
        .line(
            "Theseus can fix faults in its own code and offer you each fix, to use and to share. Set that up now \
             (`theseus self setup`)? [y/N]",
        )?
        .is_some_and(|a| yes(&a));
    if !yes {
        ask.say("`theseus self setup` sets it up, whenever you like.");
        return Ok(());
    }
    let me = std::env::current_exe()?;
    let done = std::process::Command::new(me)
        .arg("--config")
        .arg(config)
        .arg("self-setup")
        .status();
    if let Err(e) = done {
        ask.say(&format!("The setup did not run: {e}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
