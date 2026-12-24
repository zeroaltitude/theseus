//! `theseusd init` (issue 121), which `theseus init` runs: a guided first setup, from nothing to a config and a bindings
//! file that load, with the owner bound by a one-time code instead of ids copied by hand.
//!
//! 1. **Where.** `--dir` (default `~/.theseus`, where the daemon looks first). An existing config or bindings file is
//!    never overwritten without saying so: the setup stops and names it, unless the person says yes (`--force`, or
//!    yes at the question), and then the old file is kept beside it as `<file>.bak-<ms>` first, and said. At the
//!    default place, a config already at `/etc/theseus/theseus.toml` stops it too: a new one would be read instead.
//! 2. **The bot's token**, as a reference the config names, never a value in it: `env:NAME`, `file:PATH` or an
//!    `op://` reference (1Password is optional). A token pasted at the question is written to `<dir>/secrets/
//!    discord-bot-token`, mode 600, and named by `file:`.
//! 3. **Who you are, once**: the name Theseus calls you. Pairing gives your Discord id and DM; the name and the id fill
//!    every place that names you (`[places] owner`, the DM's `[[dm]]` binding).
//! 4. **Pairing** (`theseus_discord::pair`): the bot connects, the terminal shows a one-time code, and whoever sends the
//!    bot that code in a direct message is bound as the owner. Nobody else can be.
//! 5. **The model's key**, a reference as the token's (`env:ANTHROPIC_API_KEY` when none is given: the check then says
//!    it is not set and how to set it).
//! 6. **Written, then checked**: the config is loaded as a start loads it (`Config::parse`), the bindings file as the
//!    binding does, and every `env:` or `file:` secret is read; what is missing is said with how to fix it. Then the
//!    user service is offered (`theseusd install --user --apply`, which writes the unit and starts nothing), installed
//!    only on a yes (`--install`, or yes at the question). Before it, self-improvement is offered in one sentence
//!    (issue 160): `theseus self setup` does the rest.
//! 7. **Language servers** are offered in one sentence (issue 161): `theseus lsp setup` does the rest.

use std::io::{BufRead as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{bail, Context as _, Result};

/// The secret names the written config uses.
const TOKEN_SECRET: &str = "discord_bot_token";
const MODEL_SECRET: &str = "anthropic_api_key";
/// The system's config, which a config in `~/.theseus` would take the place of.
const SYSTEM_CONFIG: &str = "/etc/theseus/theseus.toml";
/// The model key's reference when none is given.
const MODEL_DEFAULT: &str = "env:ANTHROPIC_API_KEY";

#[derive(clap::Args, Debug, Default, Clone)]
pub struct InitArgs {
    /// Where the config and bindings files go (default ~/.theseus, where the daemon looks first).
    #[arg(long)]
    pub dir: Option<PathBuf>,
    /// The bot token's reference: env:NAME, file:PATH or op://<vault>/<item>/<field>. Asked when absent.
    #[arg(long)]
    pub token: Option<String>,
    /// The Anthropic key's reference, as the token's (default env:ANTHROPIC_API_KEY). Asked when absent.
    #[arg(long)]
    pub model_key: Option<String>,
    /// What Theseus calls you. Asked when absent.
    #[arg(long)]
    pub name: Option<String>,
    /// Replace an existing config or bindings file (each kept as <file>.bak-<ms> first).
    #[arg(long)]
    pub force: bool,
    /// Ask nothing: every answer comes from the flags, and a missing one stops the setup.
    #[arg(long, short)]
    pub yes: bool,
    /// Install and start the user service at the end, without asking.
    #[arg(long)]
    pub install: bool,
    /// How long to wait for the code in a direct message, in seconds.
    #[arg(long, default_value_t = 600)]
    pub pair_secs: u64,
    /// A local stand-in for Discord's gateway and REST (tests).
    #[arg(long, hide = true)]
    pub gateway_proxy: Option<String>,
    #[arg(long, hide = true)]
    pub rest_proxy: Option<String>,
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
                "The terminal's echo could not be turned off, so the token is not asked for here: give it as \
                 --token env:NAME, file:PATH or op://<vault>/<item>/<field>."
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

/// Everything the files are written from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answers {
    pub dir: PathBuf,
    /// Whether `dir` is the daemon's own default, where it finds the config by itself.
    pub default_dir: bool,
    pub token: String,
    pub model_key: String,
    pub name: String,
    pub user: u64,
}

/// The config: only what differs from the defaults, every secret a reference.
pub fn config_text(a: &Answers, written: &str) -> String {
    let mut s = format!(
        "# Theseus's settings, written by `theseus init` ({written}). Only what differs from the defaults is here:\n\
         # `theseusd example-config` prints every setting with its default. Secrets are references, never values.\n\n"
    );
    if !a.default_dir {
        let d = a.dir.display();
        s.push_str(&format!(
            "[server]\nstate_dir = \"{d}\"\nsocket = \"{d}/theseus.sock\"\n\n"
        ));
    }
    s.push_str(&format!(
        "[secrets]\n{TOKEN_SECRET} = {}\n{MODEL_SECRET} = {}\n\n",
        toml_str(&a.token),
        toml_str(&a.model_key)
    ));
    s.push_str(&format!(
        "[places]\nowner = [\"discord:{}\"]   # {}, paired by the one-time code\n",
        a.user,
        one_line(&a.name)
    ));
    s.push_str(SERVER_CHANNELS);
    s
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
pub fn bindings_text(a: &Answers, written: &str) -> String {
    format!(
        "# Where Theseus answers on Discord, written by `theseus init` ({written}): your direct messages with the bot.\n\
         # `theseusd example-bindings` prints every key, a server channel's included.\n\n\
         [[dm]]\nuser = \"{}\"\nname = {}\n",
        a.user,
        toml_str(&a.name)
    )
}

fn toml_str(s: &str) -> String {
    toml::Value::String(s.to_string()).to_string()
}

fn one_line(s: &str) -> String {
    s.lines().next().unwrap_or_default().to_string()
}

/// Whether `s` is a reference the config can name (and not a value).
fn is_reference(s: &str) -> bool {
    s.starts_with("env:") || s.starts_with("file:") || s.starts_with("op://")
}

/// A reference's value, for the pairing's connection and the check: env and file read here, op:// by `op read`.
fn value_of(reference: &str) -> Result<String> {
    if let Some(r) = theseus_core::secrets::local_value(reference) {
        return r
            .map(|s| s.expose().to_string())
            .map_err(anyhow::Error::msg);
    }
    let out = std::process::Command::new("op")
        .args(["read", "--no-newline", reference])
        .output()
        .with_context(|| format!("{reference}: 1Password's `op` is not on this machine"))?;
    if !out.status.success() {
        bail!(
            "{reference}: `op read` failed ({}); sign in, or set OP_SERVICE_ACCOUNT_TOKEN",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// The token's reference: a flag's, an answer's, or a pasted value written to a file of the owner's alone.
fn token_reference(args: &InitArgs, dir: &Path, ask: &mut dyn Ask) -> Result<String> {
    let given = match &args.token {
        Some(t) => t.trim().to_string(),
        None => match ask.secret(
            "Your Discord bot's token (from the Developer Portal's Bot page). Paste it, and it is kept in a file only \
             you can read; or give env:NAME, file:PATH or op://<vault>/<item>/<field>:",
        )? {
            Some(t) if !t.is_empty() => t,
            _ => bail!("no bot token: give --token env:NAME, file:PATH or op://<vault>/<item>/<field>"),
        },
    };
    if is_reference(&given) {
        if !given.starts_with("op://") {
            theseus_core::secrets::check_local(&given)?;
        }
        return Ok(given);
    }
    if args.token.is_some() {
        bail!("--token takes a reference (env:NAME, file:PATH, op://…), never the token itself");
    }
    let secrets = dir.join("secrets");
    std::fs::create_dir_all(&secrets)?;
    set_mode(&secrets, 0o700)?;
    let path = secrets.join("discord-bot-token");
    write_private(&path, &given)?;
    ask.say(&format!(
        "The token is in {} (mode 600); the config names it, never holds it.",
        path.display()
    ));
    Ok(format!("file:{}", path.display()))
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

/// The files that exist already, and whether they may be replaced: never without saying so.
fn may_replace(files: &[&Path], args: &InitArgs, ask: &mut dyn Ask) -> Result<bool> {
    let there: Vec<String> = files
        .iter()
        .filter(|p| p.exists())
        .map(|p| p.display().to_string())
        .collect();
    if there.is_empty() {
        return Ok(true);
    }
    if args.force {
        return Ok(true);
    }
    let q = format!(
        "{} already exist{}. Replace {} (each is kept as <file>.bak-<time> first)? [y/N]",
        there.join(" and "),
        if there.len() == 1 { "s" } else { "" },
        if there.len() == 1 { "it" } else { "them" }
    );
    match ask.line(&q)? {
        Some(a) if a.eq_ignore_ascii_case("y") || a.eq_ignore_ascii_case("yes") => Ok(true),
        Some(_) => Ok(false),
        None => {
            ask.say(&format!(
                "{} already exist{}: nothing was written. Run `theseus init --force` to replace (a copy of each is kept), \
                 or `--dir` for another place.",
                there.join(" and "),
                if there.len() == 1 { "s" } else { "" }
            ));
            Ok(false)
        }
    }
}

/// Keep an existing file beside itself, then write the new one: said, never silent.
fn replace(path: &Path, text: &str, ms: u64, ask: &mut dyn Ask) -> Result<()> {
    if path.exists() {
        let kept = PathBuf::from(format!("{}.bak-{ms}", path.display()));
        std::fs::copy(path, &kept)?;
        ask.say(&format!(
            "Kept the old {} as {}.",
            path.display(),
            kept.display()
        ));
    }
    write_private(path, text)
}

/// What the check found: lines of what is set, and lines of what is missing with how to fix each.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Checked {
    pub ok: Vec<String>,
    pub missing: Vec<String>,
}

/// Load what was written as a start would, and read every local secret.
pub fn check(config: &Path, bindings: &Path) -> Checked {
    let mut c = Checked::default();
    let text = std::fs::read_to_string(config).unwrap_or_default();
    match theseus_core::Config::parse(&text) {
        Ok((cfg, _)) => {
            c.ok.push(format!("{} loads.", config.display()));
            for (name, reference) in &cfg.secrets {
                if reference.starts_with("op://") {
                    c.ok.push(format!(
                        "{name} is a 1Password reference: the daemon reads it at start with a service-account token \
                         (`--op-token-file`)."
                    ));
                    continue;
                }
                match theseus_core::secrets::local_value(reference) {
                    Some(Ok(_)) => c.ok.push(format!("{name} ({reference}) is set.")),
                    Some(Err(why)) => c.missing.push(match name.as_str() {
                        MODEL_SECRET => format!(
                            "{name}: {why}. Theseus needs it to answer: put the key in that variable for the service \
                             (`systemctl --user edit theseusd`, Environment=), or name a file or op:// reference in \
                             [secrets]."
                        ),
                        _ => format!("{name}: {why}."),
                    }),
                    None => {}
                }
            }
            if !cfg.secrets.contains_key("jev_api_key") {
                c.missing.push(
                    "jev_api_key (optional): without it the judge, which routes each message to a model, is off. \
                     Add `jev_api_key = \"env:…\"` under [secrets] to turn it on."
                        .into(),
                );
            }
        }
        Err(e) => c
            .missing
            .push(format!("{} does not load: {e:#}", config.display())),
    }
    match theseus_discord::bindings::Bindings::load(bindings) {
        Ok(b) => c.ok.push(format!(
            "{} binds {} direct message{}.",
            bindings.display(),
            b.dm.len(),
            if b.dm.len() == 1 { "" } else { "s" }
        )),
        Err(e) => c.missing.push(format!("{e:#}")),
    }
    c
}

/// The pairing: the token read for this connection alone, the code shown once the bot is ready, and whoever sends it.
fn pair_owner(args: &InitArgs, token: &str) -> Result<theseus_discord::pair::Paired> {
    let secret = value_of(token).context("reading the bot token for the pairing")?;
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
pub fn main(args: &InitArgs) -> ! {
    use std::io::IsTerminal as _;
    let mut ask = Terminal {
        asks: !args.yes && std::io::stdin().is_terminal(),
    };
    match run(args, &mut ask) {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("theseusd init: {e:#}");
            std::process::exit(1)
        }
    }
}

/// Offer the service, and install it on a yes. `theseusd install --user --apply` names a 1Password token file when
/// the config has an op:// secret; with none, the unit needs no token (review r1), and an `env:` secret's variable is
/// the service's own to set (a drop-in). Returns false when an install was asked for and did not happen.
fn offer_service(
    args: &InitArgs,
    ask: &mut dyn Ask,
    config: &Path,
    default_dir: bool,
) -> Result<bool> {
    let start = match default_dir {
        true => "theseusd".to_string(),
        false => format!("theseusd --config {}", config.display()),
    };
    let install = args.install
        || ask
            .line("Install Theseus as your user service now (`theseusd install --user --apply`)? [y/N]")?
            .is_some_and(|a| a.eq_ignore_ascii_case("y") || a.eq_ignore_ascii_case("yes"));
    if !install {
        ask.say(&format!(
            "Not installed. To run it: `{start}`, or install the service with `{start} install --user --apply`."
        ));
        return Ok(true);
    }
    let text = std::fs::read_to_string(config).unwrap_or_default();
    let vault = text.contains("\"op://");
    let token_file = std::env::var("THESEUS_OP_TOKEN_FILE")
        .ok()
        .filter(|t| !t.is_empty());
    let me = std::env::current_exe()?;
    let mut cmd = std::process::Command::new(me);
    if !default_dir {
        cmd.arg("--config").arg(config);
    }
    cmd.args(["install", "--user", "--apply"]);
    match (vault, token_file) {
        (true, Some(t)) => {
            cmd.arg("--op-token-file").arg(t);
        }
        (true, None) => {
            ask.say(&format!(
                "Not installed: the config names a 1Password secret, and the service needs the service account's \
                 token file. Run `{start} install --user --apply --op-token-file <file>`."
            ));
            return Ok(false);
        }
        // No vault: the unit names no token file. An env: secret's variable comes from a drop-in.
        (false, _) => {
            cmd.arg("--token-from-drop-in");
        }
    }
    let status = cmd.status()?;
    if !status.success() {
        ask.say(&format!(
            "The service was NOT installed ({status}); its own lines above say why. Run `{start} install --user \
             --apply` again once that is fixed."
        ));
        return Ok(false);
    }
    ask.say(
        "Installed. An env: secret's variable is the service's to set: `systemctl --user edit theseusd`, then \
         `Environment=NAME=…` under [Service]. Start it with `systemctl --user enable --now theseusd`.",
    );
    Ok(true)
}

/// Offer the language servers in one sentence (issue 161): on a yes `theseus-lspd setup`, beside this program, asks the rest
/// itself. What comes of it is its own to say, and changes nothing of this setup.
fn offer_language_servers(ask: &mut dyn Ask, dir: &Path) -> Result<()> {
    let program = std::env::current_exe()?.with_file_name("theseus-lspd");
    let yes = program.is_file()
        && ask
            .line("Code questions are better with language servers. Set them up now (`theseus lsp setup`)? [y/N]")?
            .is_some_and(|a| a.eq_ignore_ascii_case("y") || a.eq_ignore_ascii_case("yes"));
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

/// The whole setup. Returns the exit status: 0 written and checked, 2 stopped before writing.
pub fn run(args: &InitArgs, ask: &mut dyn Ask) -> Result<i32> {
    let home = theseus_core::config::expand_home("~/.theseus");
    let dir = args.dir.clone().unwrap_or_else(|| home.clone());
    let dir = if dir.is_absolute() {
        dir
    } else {
        std::env::current_dir()?.join(dir)
    };
    let default_dir = dir == home;
    std::fs::create_dir_all(&dir).with_context(|| format!("making {}", dir.display()))?;
    let (config, bindings) = (dir.join("theseus.toml"), dir.join("bindings.toml"));
    if !may_replace(&[&config, &bindings], args, ask)? {
        return Ok(2);
    }
    // The daemon reads ~/.theseus/theseus.toml before /etc/theseus/theseus.toml: a new one would silently take the
    // place of a config already there.
    let system = Path::new(SYSTEM_CONFIG);
    if default_dir && system.exists() && !args.force {
        ask.say(&format!(
            "A config is already at {SYSTEM_CONFIG}, and a new {} would be read in its place: nothing was written. \
             Use --dir for a setup of its own, or --force to write it anyway.",
            config.display()
        ));
        return Ok(2);
    }
    let token = token_reference(args, &dir, ask)?;
    let name = match &args.name {
        Some(n) => n.trim().to_string(),
        None => ask
            .line("What should Theseus call you?")?
            .filter(|n| !n.is_empty())
            .or_else(|| std::env::var("USER").ok())
            .unwrap_or_else(|| "owner".into()),
    };
    let model_key = match &args.model_key {
        Some(k) => k.trim().to_string(),
        None => ask
            .line(&format!(
                "Your Anthropic API key's reference (env:NAME, file:PATH or op://…; Enter for {MODEL_DEFAULT}):"
            ))?
            .filter(|k| !k.is_empty())
            .unwrap_or_else(|| MODEL_DEFAULT.into()),
    };
    if !is_reference(&model_key) {
        bail!("the model key is named by a reference (env:NAME, file:PATH, op://…), never given itself");
    }
    if !model_key.starts_with("op://") {
        theseus_core::secrets::check_local(&model_key)?;
    }
    let paired = pair_owner(args, &token)?;
    ask.say(&format!("Paired with {} ({}).", paired.name, paired.user));
    let a = Answers {
        dir: dir.clone(),
        default_dir,
        token,
        model_key,
        name,
        user: paired.user,
    };
    let ms = theseus_protocol::now_unix_ms();
    let written = theseus_core::arrangement::utc(ms);
    replace(&config, &config_text(&a, &written), ms, ask)?;
    replace(&bindings, &bindings_text(&a, &written), ms, ask)?;
    ask.say(&format!(
        "Wrote {} and {}.",
        config.display(),
        bindings.display()
    ));
    let c = check(&config, &bindings);
    for l in &c.ok {
        ask.say(&format!("  ok: {l}"));
    }
    for l in &c.missing {
        ask.say(&format!("  missing: {l}"));
    }
    // Before the service, which is made for the settings as they end up (issue 160).
    offer_self_improvement(ask, &config)?;
    let installed = offer_service(args, ask, &config, default_dir)?;
    offer_language_servers(ask, &dir)?;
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
        .is_some_and(|a| a.eq_ignore_ascii_case("y") || a.eq_ignore_ascii_case("yes"));
    if !yes {
        ask.say("Self-improvement is off. `theseus self setup` sets it up, whenever you like.");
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
