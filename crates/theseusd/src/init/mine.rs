//! The person's own part of the setup (issue 168): the model's key, the Discord bot's token, their name, the code only they can
//! send, and whether Theseus may start its tasks by itself. It is asked at their own terminal, by `theseus init` and, alone, by
//! `theseus init --keys`, which the agent that sets Theseus up asks them to run.
//!
//! A key is typed with nothing shown and goes into a file only they can read, or is named by a reference. Run again
//! ([`again`]), it changes what is answered and nothing else of the settings: Enter keeps what is there.

use std::path::Path;

use anyhow::{anyhow, bail, Context as _, Result};
use serde_json::json;
use theseus_core::config_change::{edit, write};
use theseus_core::provider::key::{takes, Takes};
use theseus_core::secrets::{check_local, local_value, Secret};
use theseus_core::Config;

use super::{
    bindings_text, is_reference, pair_owner, replace, set_mode, value_of, write_private, yes,
    Answers, Ask, InitArgs, Place, MODEL_DEFAULT, MODEL_SECRET,
};

/// The files a pasted key goes into, under `<dir>/secrets/`.
const MODEL_FILE: &str = "anthropic-api-key";
const TOKEN_FILE: &str = "discord-bot-token";
/// How often a key that is not one is asked for again.
const TRIES: usize = 3;

/// `value` in a file of the person's alone, and the reference that names it.
fn keep(dir: &Path, file: &str, value: &str) -> Result<String> {
    let secrets = dir.join("secrets");
    std::fs::create_dir_all(&secrets)?;
    set_mode(&secrets, 0o700)?;
    let path = secrets.join(file);
    write_private(&path, value)?;
    Ok(format!("file:{}", path.display()))
}

/// What the provider at `base` says of the key `reference` names; not known where it does not read here.
pub(super) fn asked(base: &str, reference: &str) -> Takes {
    let value = match value_of(reference) {
        Ok(v) => Secret::new(v),
        Err(e) => return Takes::NotKnown(format!("{e:#}")),
    };
    says(base, &value)
}

fn says(base: &str, key: &Secret) -> Takes {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    match rt {
        Ok(rt) => rt.block_on(takes(base, key)),
        Err(e) => Takes::NotKnown(e.to_string()),
    }
}

/// Whether `reference` names no key at all: none is given, or the template's own words for one still stand there.
pub(super) fn placeholder(reference: &str) -> bool {
    reference.is_empty() || reference.contains(['<', '>'])
}

/// The model's key as a reference, asked for until the provider takes one. `None`: nobody can answer, or Enter where `may_skip`.
fn model_key(dir: &Path, base: &str, may_skip: bool, ask: &mut dyn Ask) -> Result<Option<String>> {
    let question = match may_skip {
        true => "Paste another Anthropic API key to put in its place, or press Enter to keep it:",
        false => {
            "Your Anthropic API key (from console.anthropic.com, under API keys). Paste it: nothing is shown, and it is kept in \
             a file only you can read. Or give env:NAME, file:PATH or op://<vault>/<item>/<field>:"
        }
    };
    for _ in 0..TRIES {
        let Some(given) = ask.secret(question)? else {
            return Ok(None);
        };
        if given.is_empty() {
            if may_skip {
                return Ok(None);
            }
            ask.say("Theseus can't answer without a key.");
            continue;
        }
        let named = is_reference(&given);
        if named && !given.starts_with("op://") {
            check_local(&given)?;
        }
        let said = match named {
            true => asked(base, &given),
            false => says(base, &Secret::new(given.clone())),
        };
        match said {
            Takes::No => {
                ask.say("Anthropic does not take that key. Copy it again, whole.");
                continue;
            }
            Takes::Yes => ask.say("Anthropic takes the key."),
            Takes::NotKnown(why) => ask.say(&format!(
                "The key was not tried: {why}. It is kept as you gave it."
            )),
        }
        return match named {
            true => Ok(Some(given)),
            false => keep(dir, MODEL_FILE, &given).map(Some),
        };
    }
    bail!("no key that works: nothing was written")
}

/// `--model-key`, an answer, or the default where nobody can answer.
pub(super) fn model_reference(
    args: &InitArgs,
    dir: &Path,
    base: &str,
    ask: &mut dyn Ask,
) -> Result<String> {
    let Some(k) = &args.model_key else {
        return match model_key(dir, base, false, ask)? {
            Some(k) => Ok(k),
            None if args.yes => Ok(MODEL_DEFAULT.into()),
            None => bail!("no key for the model: name where it is with --model-key env:NAME, file:PATH or op://<vault>/<item>/<field>"),
        };
    };
    let k = k.trim().to_string();
    if !is_reference(&k) {
        bail!("--model-key names the key by a reference (env:NAME, file:PATH, op://…), and is never given itself");
    }
    if !k.starts_with("op://") {
        check_local(&k)?;
    }
    Ok(k)
}

/// The bot's token as a reference: a flag's, an answer's, or a pasted one kept in a file. `None` is Enter: no Discord for now.
pub(super) fn token_reference(
    args: &InitArgs,
    dir: &Path,
    ask: &mut dyn Ask,
) -> Result<Option<String>> {
    let given = match &args.token {
        Some(t) => t.trim().to_string(),
        None => match ask.secret(
            "Your Discord bot's token (from the Developer Portal's Bot page), to talk to Theseus on Discord. Paste it: nothing is \
             shown, and it is kept in a file only you can read. Or give env:NAME, file:PATH or op://<vault>/<item>/<field>. \
             Enter alone: no Discord for now:",
        )? {
            Some(t) if t.is_empty() => return Ok(None),
            Some(t) => t,
            None => return Ok(None),
        },
    };
    if is_reference(&given) {
        if !given.starts_with("op://") {
            check_local(&given)?;
        }
        return Ok(Some(given));
    }
    if args.token.is_some() {
        bail!("--token takes a reference (env:NAME, file:PATH, op://…), never the token itself");
    }
    keep(dir, TOKEN_FILE, &given).map(Some)
}

fn name_of(args: &InitArgs, ask: &mut dyn Ask) -> Result<String> {
    if let Some(n) = &args.name {
        return Ok(n.trim().to_string());
    }
    Ok(ask
        .line("What should Theseus call you?")?
        .filter(|n| !n.is_empty())
        .or_else(|| std::env::var("USER").ok())
        .unwrap_or_else(|| "owner".into()))
}

/// Whether a task that is Theseus's to do starts by itself; none where nobody can answer, and then it asks each time.
fn starts_by_itself(ask: &mut dyn Ask) -> Result<Option<bool>> {
    let q = "When you give Theseus a task, may it start by itself? Without a yes it asks you each time, and you can change \
             that later. [y/N]";
    Ok(ask.line(q)?.map(|a| yes(&a)))
}

/// The bot's token and who sent it the code: the person on Discord. Where a pairing fails at a terminal, that is said and the token
/// is asked for again; Enter goes on without Discord.
fn discord(
    args: &InitArgs,
    dir: &Path,
    ask: &mut dyn Ask,
) -> Result<Option<(String, String, u64)>> {
    let mut name = None;
    for _ in 0..TRIES {
        let Some(token) = token_reference(args, dir, ask)? else {
            return Ok(None);
        };
        let called = match name.take() {
            Some(n) => n,
            None => name_of(args, ask)?,
        };
        match pair_owner(args, &token) {
            Ok(p) => {
                ask.say(&format!("Paired with {} ({}).", p.name, p.user));
                return Ok(Some((token, called, p.user)));
            }
            Err(e) if args.token.is_some() => return Err(e),
            Err(e) => ask.say(&format!("That did not work: {e:#}")),
        }
        name = Some(called);
    }
    ask.say("Going on without Discord. `theseus init --keys` adds it whenever you like.");
    Ok(None)
}

/// Every answer of a new setup.
pub(super) fn all(args: &InitArgs, at: &Place, base: &str, ask: &mut dyn Ask) -> Result<Answers> {
    let model_key = model_reference(args, &at.dir, base, ask)?;
    let auto = starts_by_itself(ask)?;
    let (token, name, user) = match discord(args, &at.dir, ask)? {
        Some((t, n, u)) => (Some(t), n, Some(u)),
        None => (None, String::new(), None),
    };
    Ok(Answers {
        dir: at.dir.clone(),
        default_dir: at.default_dir,
        token,
        model_key,
        name,
        user,
        auto,
    })
}

/// The model's key again: another reference for it, or none where it stays.
fn key_again(dir: &Path, cfg: &Config, ask: &mut dyn Ask) -> Result<Option<String>> {
    let there = (cfg.secrets.get(&cfg.model.api_key_secret))
        .cloned()
        .unwrap_or_default();
    let base = &cfg.model.api_base;
    // Without one there is nothing to keep with Enter; one that could not be tried is kept.
    let gone = placeholder(&there)
        || there.starts_with("file:") && matches!(local_value(&there), Some(Err(_)));
    if !gone && there.starts_with("op://") {
        ask.say(&format!(
            "The model's key is read from 1Password ({there}): change it there."
        ));
        return Ok(None);
    }
    // Of another provider's key nothing is known here but where it is.
    if cfg.model.api_key_secret != MODEL_SECRET {
        ask.say(&match gone {
            _ if there.is_empty() => format!(
                "The settings name no key for the model: `{}` is missing under [secrets].",
                cfg.model.api_key_secret
            ),
            true => format!("The model's key can't be read at {there}. Put it there yourself, in a file only you can read."),
            false => format!("The model's key is at {there}: change it there."),
        });
        return Ok(None);
    }
    // A variable is the service's own, and what this terminal has under its name says nothing of it.
    let works = match there.strip_prefix("env:") {
        _ if gone => Takes::No,
        Some(_) => Takes::NotKnown("only Theseus's service has it".into()),
        None => asked(base, &there),
    };
    ask.say(&match &works {
        _ if gone => "There is no key for the model yet.".to_string(),
        Takes::Yes => format!("The model's key is there ({there}), and Anthropic takes it."),
        Takes::No => format!("The model's key is there ({there}), and Anthropic does not take it."),
        Takes::NotKnown(why) => format!("The model's key ({there}) was not tried: {why}."),
    });
    Ok(model_key(dir, base, works != Takes::No, ask)?.filter(|new| *new != there))
}

/// Another token of the same bot, for one that was made anew: a reference for it, or none where it stays.
fn token_again(dir: &Path, there: &str, ask: &mut dyn Ask) -> Result<Option<String>> {
    if there.starts_with("op://") {
        return Ok(None);
    }
    let q = "Theseus is on Discord. Paste another token of its bot to put in the old one's place, or press Enter to keep it:";
    match ask.secret(q)?.filter(|t| !t.is_empty()) {
        Some(t) if is_reference(&t) => {
            if !t.starts_with("op://") {
                check_local(&t)?;
            }
            Ok(Some(t))
        }
        Some(t) => keep(dir, TOKEN_FILE, &t).map(Some),
        None => Ok(None),
    }
}

/// The person's part once more, on settings that are there: only what is answered is changed.
pub(super) fn again(args: &InitArgs, at: &Place, ask: &mut dyn Ask) -> Result<i32> {
    let (text, cfg) = super::loaded(&at.config)?;
    // Said before anything is asked: settings of root's, say.
    std::fs::OpenOptions::new()
        .append(true)
        .open(&at.config)
        .with_context(|| format!("{} is not yours to change", at.config.display()))?;
    ask.say(&format!(
        "Theseus's settings are in {}. What you answer here is changed, and nothing else.",
        at.config.display()
    ));
    let mut set: Vec<(&[&str], serde_json::Value)> = Vec::new();
    let key_path = ["secrets", cfg.model.api_key_secret.as_str()];
    let token_path = ["secrets", cfg.discord.token_secret.as_str()];
    if let Some(new) = key_again(&at.dir, &cfg, ask)? {
        set.push((&key_path, json!(new)));
    }
    let mut dm = None;
    if at.on_discord(&cfg) {
        let there = cfg.secrets[&cfg.discord.token_secret].as_str();
        if let Some(t) = token_again(&at.dir, there, ask)?.filter(|t| t != there) {
            set.push((&token_path, json!(t)));
        }
    } else if let Some((t, name, user)) = discord(args, &at.dir, ask)? {
        set.push((&token_path, json!(t)));
        if cfg.places.owner.is_none() {
            set.push((&["places", "owner"], json!([format!("discord:{user}")])));
        }
        dm = Some((user, name));
    }
    if !text.parse::<toml::Table>()?.contains_key("tasks") {
        if let Some(auto) = starts_by_itself(ask)? {
            set.push((
                &["tasks", "start"],
                json!(if auto { "auto" } else { "ask" }),
            ));
        }
    }
    let changes: Vec<edit::Change> = (set.into_iter())
        .map(|(p, v)| edit::Change::Set(p.iter().map(|s| s.to_string()).collect(), v))
        .collect();
    let ms = theseus_protocol::now_unix_ms();
    if !changes.is_empty() {
        let new = edit::apply(&text, &changes).map_err(|e| anyhow!(e))?;
        Config::parse(&new).context("the settings would not load so, and were not changed")?;
        super::keep_old(&at.config, ms, ask)?;
        write::write_config(&at.config, &new)
            .with_context(|| format!("writing {}", at.config.display()))?;
        ask.say(&format!("{} is changed.", at.config.display()));
    }
    if let Some((user, name)) = dm {
        let old = std::fs::read_to_string(&at.bindings).unwrap_or_default();
        // Bound already, by a setup that ended before the settings were written: once is enough.
        if !old.contains(&format!("user = \"{user}\"")) {
            let new = bindings_text(user, &name, &theseus_core::arrangement::utc(ms));
            replace(&at.bindings, &format!("{old}{new}"), ms, ask)?;
        }
    }
    ask.say(super::YOUR_PART);
    Ok(0)
}
