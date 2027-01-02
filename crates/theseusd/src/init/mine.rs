//! The person's own part of the setup (issues 168, 177): the two things Theseus needs and only they can get
//! ([`NEEDS`]), what is worth adding ([`ADDITIONS`]), and whether Theseus may start
//! its tasks by itself. It is asked at their own terminal, by `theseus init` and, alone, by `theseus init --keys`, which the agent that
//! sets Theseus up asks them to run.
//!
//! **There is one way through it.** Whatever is there and works is said and left; what is missing or refused is asked for, tried at
//! once with its maker, and written into the settings before the next one is asked for. So it can be left at any question, and run
//! again it goes on from there. Once nothing is missing, it offers to change each: Enter keeps it.
//!
//! A key is typed with nothing shown and goes into a file only they can read, or is named by a reference.

use std::path::Path;

use anyhow::{anyhow, bail, Context as _, Result};
use serde_json::json;
use theseus_core::config::needs;
use theseus_core::config_change::edit::{self, Change};
use theseus_core::config_change::write;
use theseus_core::provider::key::{self, takes, At, Takes};
use theseus_core::secrets::{check_local, local_value, Secret, SecretRef};
use theseus_core::{server_name, Config};
use theseus_protocol::setup::{Maker, Need, ADDITIONS, NEEDS};

use super::{
    bindings_text, is_reference, keep_old, pair_owner, set_mode, value_of, write_private, yes, Ask,
    InitArgs, Place,
};

/// How often a key that its maker refuses is asked for again, and a pairing that failed.
const TRIES: usize = 3;
const INTRO: &str = "Theseus needs two things that only you can get: a key for Claude and one for Jev. Each is asked for here and tried at once. Nothing you paste is shown, and it is kept in a file only you can \
                     read. Press Enter to leave one for later: what you gave is kept, and the same command goes on from there.";

/// `value` in a new file of the person's alone, and the reference that names it. What an earlier key is in stays as it is: the settings
/// as they were name it.
fn keep(dir: &Path, need: &Need, value: &str) -> Result<String> {
    let secrets = dir.join("secrets");
    std::fs::create_dir_all(&secrets)?;
    set_mode(&secrets, 0o700)?;
    let name = match need.maker {
        Maker::Anthropic => "anthropic-api-key",
        Maker::Brave => "brave-api-key",
        Maker::TypeSafe => "jev-api-key",
        Maker::Discord => "discord-bot-token",
    };
    let mut path = secrets.join(name);
    if path.symlink_metadata().is_ok() {
        path = secrets.join(format!("{name}-{}", theseus_protocol::now_unix_ms()));
    }
    write_private(&path, value)?;
    Ok(format!("file:{}", path.display()))
}

/// What `need`'s maker says of `key`.
fn says(args: &InitArgs, cfg: &Config, need: &Need, key: &Secret) -> Takes {
    let at = At {
        search: args.search_base.clone(),
        discord: args.rest_proxy.as_ref().map(|p| format!("http://{p}")),
    };
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    match rt {
        Ok(rt) => {
            let said = rt.block_on(takes(need, cfg, &at, key));
            // A name that is still looked up is not waited for.
            rt.shutdown_background();
            said
        }
        Err(e) => Takes::NotKnown(e.to_string()),
    }
}

/// Whether the bot knows its person: the bindings load, as Theseus loads them.
pub(super) fn knows_its_person(bindings: &Path) -> bool {
    theseus_discord::bindings::Bindings::load(bindings).is_ok()
}

/// How one of them stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Stands {
    /// The settings lack it, or what they name can't be read: why.
    Missing(String),
    /// The bot's token is there and not refused, and the bot does not know its person yet.
    Unpaired,
    /// Its key is there, and this is what its maker says of it.
    Said(Takes),
}

/// How `need` stands with the settings `cfg`, whose bindings are at `bindings`: its key is read and tried.
pub(super) fn stands(args: &InitArgs, cfg: &Config, bindings: &Path, need: &Need) -> Stands {
    if let Some(why) = needs::why_not(cfg, need) {
        return Stands::Missing(why);
    }
    let there = &cfg.secrets[needs::secret(cfg, need)];
    // A variable is the service's own, and what this terminal has under its name says nothing of it.
    let said = match local_value(there) {
        _ if there.starts_with("env:") => {
            Takes::NotKnown(format!("it is for Theseus's service to read, from {there}"))
        }
        Some(Err(why)) => return Stands::Missing(why),
        Some(Ok(key)) => says(args, cfg, need, &key),
        // A look asks nothing of 1Password, which may ask the person.
        None => match (args.plan || args.apply.is_some()).then(|| anyhow!("only looked at")) {
            None => value_of(there, args.op_token_file.as_deref()),
            Some(e) => Err(e),
        }
        .map_or_else(
            |_| Takes::NotKnown(format!("it is for Theseus's service to read, from {there}")),
            |key| says(args, cfg, need, &Secret::new(key)),
        ),
    };
    match need.maker {
        Maker::Discord if !knows_its_person(bindings) && !refused(&said) => Stands::Unpaired,
        _ => Stands::Said(said),
    }
}

impl Stands {
    /// It in a few words, for a plan.
    pub fn brief(&self, need: &Need) -> String {
        let why = match self {
            Self::Missing(why) => why,
            Self::Unpaired => "its bot does not know its person yet",
            Self::Said(Takes::Yes) => return format!("{} works", need.name),
            Self::Said(Takes::No) => "the key is not taken",
            Self::Said(Takes::Unpaid) => "the key is known, and its account can't pay",
            Self::Said(Takes::Closed(switch)) => {
                return format!("{} ({switch} is off on the bot's page)", need.name)
            }
            Self::Said(Takes::NotKnown(why)) => why,
        };
        format!("{} ({why})", need.name)
    }

    /// Nothing is left to do about it. One that could not be tried is good: a maker who is down keeps nobody from starting.
    pub fn good(&self) -> bool {
        matches!(self, Self::Said(said) if !refused(said))
    }
}

fn refused(said: &Takes) -> bool {
    matches!(said, Takes::No | Takes::Unpaid | Takes::Closed(_))
}

/// What a person is told of `said`.
pub(super) fn words(need: &Need, said: &Takes) -> String {
    let name = need.name;
    match said {
        Takes::Yes => format!("{name} works."),
        Takes::No => format!("{name}: the key is not taken. Copy it again, whole."),
        Takes::Unpaid => format!(
            "{name}: the key is known, and no work is done for it, most often because its account has nothing to pay with yet. \
             Add credit there."
        ),
        Takes::Closed(switch) => format!(
            "{name}: the bot is there, and {switch} is off, without which Discord does not let Theseus in. Turn it on, on the bot's own \
             page, and save."
        ),
        Takes::NotKnown(why) => {
            format!("{name}: whether the key works could not be seen just now: {why}.")
        }
    }
}

/// The settings while they are asked for: each answer is in the file before the next question.
struct Settings<'a> {
    at: &'a Place,
    text: String,
    cfg: Config,
    /// The file as it was is kept already, or there was none.
    kept: bool,
    /// The addition to go on to, where its name is given in place of a key.
    next: Option<&'static str>,
}

impl Settings<'_> {
    fn change(&mut self, changes: &[Change], ask: &mut dyn Ask) -> Result<()> {
        if changes.is_empty() {
            return Ok(());
        }
        let file = &self.at.config;
        // Somebody may have written to it while a question stood.
        if file.exists() {
            self.text = super::loaded(file)?.0;
        }
        let new = edit::apply(&self.text, changes).map_err(|e| anyhow!(e))?;
        let (cfg, _) =
            Config::parse(&new).context("the settings would not load so, and were not changed")?;
        if file.exists() {
            if !self.kept {
                keep_old(file, theseus_protocol::now_unix_ms(), ask)?;
            }
            write::write_config(file, &new)
                .with_context(|| format!("writing {}", file.display()))?;
        } else {
            std::fs::create_dir_all(&self.at.dir)
                .with_context(|| format!("making {}", self.at.dir.display()))?;
            write_private(file, &new)?;
        }
        (self.text, self.cfg, self.kept) = (new, cfg, true);
        Ok(())
    }
}

/// The lines of `[table]` in `text` that turn it off, as they are written: `enabled = false`, and a `max_mode` of an older Theseus,
/// which reads as that (`config/on_or_off.rs`).
fn off_lines(text: &str, table: &str) -> Result<Vec<(String, toml::Value)>> {
    let all: toml::Table = text.parse()?;
    let lines = all.get(table).and_then(toml::Value::as_table);
    let off = |k: &str, v: &toml::Value| match k {
        "enabled" => v.as_bool() == Some(false),
        "max_mode" => table == "judge" && v.as_str() != Some("live"),
        _ => false,
    };
    Ok((lines.into_iter().flatten())
        .filter(|(k, v)| off(k, v))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect())
}

fn set(path: [&str; 2], value: serde_json::Value) -> Change {
    Change::Set(path.map(str::to_string).to_vec(), value)
}

/// The reference a flag names for `need`: never the key itself.
fn flag(args: &InitArgs, need: &Need) -> Result<Option<String>> {
    let (name, given) = match need.maker {
        Maker::Anthropic => ("--model-key", &args.model_key),
        Maker::Brave => ("--search-key", &args.search_key),
        Maker::TypeSafe => ("--jev-key", &args.jev_key),
        Maker::Discord => ("--token", &args.token),
    };
    let given = given.as_ref().map(|k| k.trim().to_string());
    if given.as_deref().is_some_and(|k| !is_reference(k)) {
        bail!("{name} names a key by a reference (env:NAME, file:PATH, op://...), and is never given the key itself");
    }
    Ok(given)
}

/// The key a person gave: itself, or by a reference, which names a place for one; what is neither is said, and never said back.
fn given_key(given: &str, args: &InitArgs) -> Result<Option<Secret>, &'static str> {
    const NO_PLACE: &str = "That names no place: env: takes a variable's name, file: a path from / or ~, op:// a vault, an item and a field.";
    if !is_reference(given) {
        return Ok(Some(Secret::new(given.to_string())));
    }
    let named = match given.starts_with("op://") {
        true => SecretRef::parse(given).is_ok(),
        false => check_local(given).is_ok(),
    };
    if !named || needs::placeholder(given) {
        return Err(NO_PLACE);
    }
    match value_of(given, args.op_token_file.as_deref()) {
        Ok(key) => Ok(Some(Secret::new(key))),
        Err(_) if given.starts_with("file:") => Err(
            "That file can't be read: look at its path, and see that only you may read it (chmod 600).",
        ),
        Err(_) => Ok(None),
    }
}

/// `need`'s key as a reference and what its maker says of it, asked for until it is not refused. `None`: left for later, or kept as
/// it is. One that is there and waits for something (`held`: credit, a switch on its page, the bot's person) is gone on with on Enter.
fn asked_for(
    args: &InitArgs,
    s: &mut Settings<'_>,
    need: &Need,
    keeps: bool,
    mut held: Option<(String, Takes)>,
    ask: &mut dyn Ask,
) -> Result<Option<(String, Takes)>> {
    let there = (s.cfg.secrets.get(needs::secret(&s.cfg, need))).filter(|r| !needs::placeholder(r));
    let mut flagged = flag(args, need)?;
    if flagged.is_some() {
        held = None;
    }
    let kept = |given: String| match is_reference(&given) {
        true => Ok(given),
        false => keep(&s.at.dir, need, &given),
    };
    for _ in 0..TRIES {
        let other = s.next.map(|n| {
            format!(
                "  Paste it, write {} to add that alone, or press Enter to go on without either:",
                n.to_lowercase()
            )
        });
        let question = match (&held, keeps) {
            (Some((_, said)), _) if refused(said) => {
                "  Press Enter when that is done, or paste another:"
            }
            (Some(_), _) => "  Press Enter to go on with it, or paste the token of another bot:",
            (_, true) => "  Paste another to put in its place, or press Enter to keep it:",
            _ => (other.as_deref()).unwrap_or(
                "  Paste it, or give env:NAME, file:PATH or op://<vault>/<item>/<field>:",
            ),
        };
        let by_flag = flagged.is_some();
        let given = match flagged.take() {
            Some(k) => k,
            None => match (ask.secret(question)?, held.take()) {
                (Some(k), _) if !k.is_empty() => k,
                (Some(_), Some((k, _))) => k,
                // Nobody is there to say anything.
                (None, Some((k, said))) if !keeps => return Ok(Some((kept(k)?, said))),
                _ => return Ok(None),
            },
        };
        if s.next.is_some_and(|n| n.eq_ignore_ascii_case(&given)) {
            s.next = None;
            return Ok(None);
        }
        let key = match given_key(&given, args) {
            Ok(key) => key,
            Err(why) => {
                ask.say(&format!("  {why}"));
                continue;
            }
        };
        let unread = key.is_none();
        let said = match key {
            Some(key) => says(args, &s.cfg, need, &key),
            None => Takes::NotKnown("it can't be read from this terminal".into()),
        };
        ask.say(&format!("  {}", words(need, &said)));
        match &said {
            Takes::No => continue,
            // It does not take the place of one that works; else it is kept at once, and its page can be seen to in peace.
            Takes::Unpaid | Takes::Closed(_) if keeps => {
                ask.say("  The one that is there stays. Give the new one again after that.");
                return Ok(None);
            }
            Takes::NotKnown(_) => {
                // A key that was pasted behind `env:` would stand in the settings, and in what an agent is shown.
                let slip = unread && !by_flag && given.starts_with("env:") && there != Some(&given);
                let q = "  This terminal has no variable of that name. Is it a name that Theseus's service has, and not the key itself? [y/N]";
                if slip && !ask.line(q)?.is_some_and(|a| yes(&a)) {
                    continue;
                }
                let q = "  Put it in the place of the one that is there all the same? [y/N]";
                let other = there.is_some_and(|r| *r != given);
                if other && !ask.line(q)?.is_some_and(|a| yes(&a)) {
                    return Ok(None);
                }
            }
            _ => {}
        }
        return Ok(Some((kept(given)?, said)));
    }
    Ok(None)
}

/// The bot learns who its person is, by the code only they are shown: their messages are bound to Theseus. Whether it did.
fn paired(args: &InitArgs, s: &mut Settings<'_>, ask: &mut dyn Ask) -> Result<bool> {
    let token = s.cfg.secrets[&s.cfg.discord.token_secret].clone();
    let name = match &args.name {
        Some(n) => n.trim().to_string(),
        None => (ask.line("  What should Theseus call you?")?)
            .filter(|n| !n.is_empty())
            .or_else(|| std::env::var("USER").ok())
            .unwrap_or_else(|| "owner".into()),
    };
    if let Some(dir) = s.at.bindings.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("making {}", dir.display()))?;
    }
    for _ in 0..TRIES {
        let who = match pair_owner(args, &token) {
            Ok(who) => who,
            Err(e) => {
                ask.say(&format!("  The bot was not introduced to you: {e:#}."));
                match ask.line("  Try again? [y/N]")? {
                    Some(a) if yes(&a) => continue,
                    _ => return Ok(false),
                }
            }
        };
        if s.cfg.places.owner.is_none() {
            let owner = format!("discord:{}", who.user);
            s.change(&[set(["places", "owner"], json!([owner]))], ask)?;
        }
        let written = theseus_core::arrangement::utc(theseus_protocol::now_unix_ms());
        // One that is there does not load, or this was not asked.
        keep_old(&s.at.bindings, theseus_protocol::now_unix_ms(), ask)?;
        write_private(&s.at.bindings, &bindings_text(who.user, &name, &written))?;
        ask.say(&format!("Paired with {} ({}).", who.name, who.user));
        return Ok(true);
    }
    Ok(false)
}

/// `need`, which stands as `there` and is called `title`: said, asked for where it is missing or refused, tried and written. With
/// `all_work` it is offered to be changed. How it stands then.
fn one(
    args: &InitArgs,
    s: &mut Settings<'_>,
    need: &'static Need,
    (title, there): (&str, Stands),
    all_work: bool,
    ask: &mut dyn Ask,
) -> Result<Stands> {
    ask.say(&format!("\n{title}: {}, {}.", need.name, need.is));
    let good = there.good();
    match &there {
        Stands::Said(said) => ask.say(&format!("  {}", words(need, said))),
        // One that was never given needs no word of its own.
        Stands::Missing(why) if s.cfg.secrets.contains_key(needs::secret(&s.cfg, need)) => {
            ask.say(&format!("  Not there yet: {why}."))
        }
        Stands::Missing(_) => {}
        Stands::Unpaired => ask.say("  Your bot is there, and does not know you yet."),
    }
    let flagged = flag(args, need)?.is_some();
    if good && !all_work && !flagged {
        return Ok(there);
    }
    if !good && there != Stands::Unpaired {
        ask.say(&format!(
            "  Get it at {}: {}. {}.",
            need.page, need.how, need.costs
        ));
    }
    if let Some(base) = key::elsewhere(need, &s.cfg) {
        ask.say(&format!(
            "  Your settings have it checked, and used, at {base}."
        ));
    }
    let secret = needs::secret(&s.cfg, need).to_string();
    let mut now = there;
    for _ in 0..TRIES {
        let waits = match &now {
            Stands::Said(said) if refused(said) && *said != Takes::No => Some(said.clone()),
            Stands::Unpaired => Some(Takes::Yes),
            _ => None,
        };
        let held = waits.and_then(|said| Some((s.cfg.secrets.get(&secret)?.clone(), said)));
        let Some((new, said)) = asked_for(args, s, need, good, held, ask)? else {
            return Ok(match flagged {
                true => Stands::Missing("what was given for it is not taken".into()),
                false => now,
            });
        };
        if s.cfg.secrets.get(&secret) != Some(&new) {
            s.change(&[set(["secrets", &secret], json!(new))], ask)?;
        }
        now = Stands::Said(said);
        if now.good() {
            break;
        }
    }
    if need.maker == Maker::Discord && now.good() && !knows_its_person(&s.at.bindings) {
        return Ok(match paired(args, s, ask)? {
            true => Stands::Said(Takes::Yes),
            false => Stands::Unpaired,
        });
    }
    Ok(now)
}

/// How `need` stands once it is not turned off: asked about where it is, and never turned on unasked (a second Theseus on the same bot,
/// say). None where it stays off.
fn turned_on(
    args: &InitArgs,
    s: &mut Settings<'_>,
    need: &'static Need,
    there: Stands,
    ask: &mut dyn Ask,
) -> Result<Option<Stands>> {
    let Some(table) = needs::turned_off(&s.cfg, need) else {
        return Ok(Some(there));
    };
    let off = off_lines(&s.text, table)?;
    let said: Vec<String> = off.iter().map(|(k, v)| format!("{k} = {v}")).collect();
    let needed = match NEEDS.contains(need) {
        true => "Theseus needs it: turn it on?",
        false => "Turn it on?",
    };
    let q = format!(
        "\nYour settings turn {} off ([{table}] {}). {needed} [y/N]",
        need.name,
        said.join(", ")
    );
    if !ask.line(&q)?.is_some_and(|a| yes(&a)) {
        return Ok(None);
    }
    let gone = |(k, _): &(String, _)| Change::Remove(vec![table.into(), k.clone()]);
    s.change(&off.iter().map(gone).collect::<Vec<_>>(), ask)?;
    Ok(Some(stands(args, &s.cfg, &s.at.bindings, need)))
}

/// The person's part, on the settings that are there or on `template`, a new one's. What is still missing of what Theseus needs, by name.
pub(super) fn asks(
    args: &InitArgs,
    at: &Place,
    template: &str,
    ask: &mut dyn Ask,
) -> Result<Vec<&'static str>> {
    let fresh = !at.config.exists();
    let (text, cfg) = match fresh {
        true => (template.to_string(), Config::parse(template)?.0),
        false => super::loaded(&at.config)?,
    };
    if !fresh {
        // Said before anything is asked: settings of root's, say.
        std::fs::OpenOptions::new()
            .append(true)
            .open(&at.config)
            .with_context(|| format!("{} is not yours to change", at.config.display()))?;
    }
    let mut s = Settings {
        at,
        text,
        cfg,
        kept: fresh,
        next: None,
    };
    let all: Vec<Stands> = (NEEDS.iter())
        .map(|need| stands(args, &s.cfg, &at.bindings, need))
        .collect();
    let all_work = all.iter().all(Stands::good);
    let mut left = Vec::new();
    ask.say(match all_work {
        true => "Theseus has what it needs. What you answer here is changed, and nothing else.",
        false => INTRO,
    });
    for (n, there) in all.into_iter().enumerate() {
        let (need, title) = (&NEEDS[n], format!("{} of {}", n + 1, NEEDS.len()));
        let Some(there) = turned_on(args, &mut s, need, there, ask)? else {
            left.push(need.name);
            continue;
        };
        if !one(args, &mut s, need, (&title, there), all_work, ask)?.good() {
            left.push(need.name);
        }
    }
    // One list, after what it needs, and one Enter goes on past it: nothing waits for an addition.
    let absent = |s: &Settings<'_>, a: &Need| needs::why_not(&s.cfg, a).is_some();
    let list = ADDITIONS.iter().filter(|a| absent(&s, a));
    let list: Vec<String> = list.map(|a| format!("\n  {}, {}", a.name, a.is)).collect();
    if left.is_empty() && !list.is_empty() {
        ask.say(&format!("\nWorth adding, now or later:{}", list.concat()));
    }
    for (n, need) in ADDITIONS.iter().enumerate() {
        if !left.is_empty() && flag(args, need)?.is_none() {
            continue;
        }
        let there = stands(args, &s.cfg, &at.bindings, need);
        let Some(there) = turned_on(args, &mut s, need, there, ask)? else {
            continue;
        };
        let asked = matches!(there, Stands::Missing(_)) && flag(args, need)?.is_none();
        let mut later = ADDITIONS[n + 1..].iter().filter(|a| asked && absent(&s, a));
        let later = later.next().map(|a| a.name);
        s.next = later;
        let now = one(args, &mut s, need, ("Worth adding", there), all_work, ask)?;
        let goes_to_it = later.is_some() && s.next.take().is_none();
        match now {
            _ if now.good() || goes_to_it => {}
            Stands::Missing(_) if later.is_some() => break,
            Stands::Missing(_) => {}
            _ => ask.say(&format!(
                "  {} is not there yet, and nothing waits for it: the same command goes on from here.",
                need.name
            )),
        }
    }
    if left.is_empty() && !s.text.parse::<toml::Table>()?.contains_key("tasks") {
        let q = "\nWhen you give Theseus a task, may it start by itself? Without a yes it asks you each time, and you can change \
                 that later. [y/N]";
        if let Some(a) = ask.line(q)? {
            let start = if yes(&a) { "auto" } else { "ask" };
            s.change(&[set(["tasks", "start"], json!(start))], ask)?;
        }
    }
    if left.is_empty() {
        named(args, &mut s, ask)?;
    }
    Ok(left)
}

/// What this one server is called among others (375), where it has no name yet: asked last, and Enter leaves it for later.
fn named(args: &InitArgs, s: &mut Settings<'_>, ask: &mut dyn Ask) -> Result<()> {
    if s.cfg.server.name.is_some() && args.server_name.is_none() {
        return Ok(());
    }
    let mut flagged = args.server_name.clone();
    for _ in 0..TRIES {
        let q = "\nEvery server like this one is a Theseus. What is this one called, so that others can tell it apart? You need it only \
                 to pair it with another server: Enter leaves it for later.";
        let by_flag = flagged.is_some();
        let name = match flagged.take() {
            Some(n) => n,
            None => ask.line(q)?.unwrap_or_default(),
        };
        match server_name::check(name.trim()) {
            _ if name.trim().is_empty() => return Ok(()),
            Ok(()) => return s.change(&[set(["server", "name"], json!(name.trim()))], ask),
            Err(why) if by_flag => bail!("--server-name: {why}"),
            Err(why) => ask.say(&format!("  {name:?} can't be it: {why}.")),
        }
    }
    Ok(())
}
