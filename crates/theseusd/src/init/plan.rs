//! `theseus init` for the agent a person already has (issue 168): `--plan` looks and changes nothing, `--apply ID` starts Theseus
//! as it was planned and asks nothing. What is the person's own is said and never done: their part is `theseus init --keys`.

use std::path::Path;

use anyhow::{Context as _, Result};
use theseus_core::provider::key::Takes;
use theseus_core::Config;
use theseus_protocol::setup::{Plan, State, Step};

use super::{mine, service, Ask, InitArgs, Place, MODEL_SECRET};
use crate::self_setup::{self, blocked, plan_of, Named, Seen};

const COMMAND: &str = "theseus init";

/// This program's `theseus`, as a person types it.
pub(super) fn program() -> String {
    let at = std::env::current_exe()
        .map(|p| p.with_file_name("theseus"))
        .unwrap_or_else(|_| "theseus".into());
    let home = theseus_core::config::expand_home("~");
    match at.strip_prefix(&home) {
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => at.display().to_string(),
    }
}

fn first(step: Step) -> Seen {
    Seen {
        first: true,
        ..step.into()
    }
}

/// The person's part, as a step: `does` says what stands in the way.
fn keys_step(does: String) -> Seen {
    let run = format!("{} init --keys", program());
    let check = format!("{} init --plan --json has `keys` as done", program());
    first(Step::yours(
        "keys",
        does,
        "One command in your own terminal. It asks for your Anthropic API key, for your Discord bot's token if you want Discord, and \
         what to call you, and it shows no key. I never see them.",
        &run,
        &check,
    ))
}

/// What a look found: the steps, and the settings where there are any.
struct Found {
    steps: Vec<Seen>,
    /// The settings, as their file has them and as they are read.
    text: String,
    cfg: Option<Config>,
}

impl Found {
    /// Named by its steps and by the settings it starts with.
    fn plan(&self) -> Plan {
        let p = plan_of(COMMAND, &self.steps);
        let id = theseus_core::config_copy::sha256(&format!("{}\n{}", p.id, self.text));
        Plan::new(COMMAND, &id[..12], p.steps)
    }
}

/// The step of the model's key.
fn look_at_key(cfg: &Config) -> Seen {
    let name = &cfg.model.api_key_secret;
    let there = cfg.secrets.get(name).cloned().unwrap_or_default();
    if there.starts_with("op://") {
        return Step::new(
            "keys",
            "the model's key is read from 1Password",
            State::Done,
        )
        .into();
    }
    if let Some(Err(why)) = theseus_core::secrets::local_value(&there) {
        return keys_step(format!("the model's key is not there: {why}"));
    }
    if name != MODEL_SECRET {
        return Step::new(
            "keys",
            format!("the model's key is there ({there})"),
            State::Done,
        )
        .into();
    }
    let said = match mine::asked(&cfg.model.api_base, &there) {
        Takes::Yes => "Anthropic takes it".to_string(),
        Takes::No => {
            return keys_step(format!(
                "the model's key is there ({there}), and Anthropic does not take it"
            ))
        }
        Takes::NotKnown(why) => format!("it was not tried: {why}"),
    };
    // Whether the provider was reached is of this minute, and no part of the plan.
    Seen {
        passing: true,
        ..Step::new(
            "keys",
            format!("the model's key is there ({there}); {said}"),
            State::Done,
        )
        .into()
    }
}

/// Whether the daemon that answers was started after every change of its settings, and is this program.
fn up_to_date(at: &Place, cfg: &Config) -> bool {
    let changed = |f: &Path| {
        let t = std::fs::metadata(f).and_then(|m| m.modified()).ok()?;
        let ms = t.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis();
        u64::try_from(ms).ok()
    };
    let keys = (cfg.secrets.values())
        .filter_map(|r| r.strip_prefix("file:"))
        .map(theseus_core::config::expand);
    let last = (keys.chain([at.config.clone(), at.bindings.clone()]))
        .filter_map(|f| changed(&f))
        .max()
        .unwrap_or(0);
    let same = self_setup::theseus(cfg, &["health"])
        .is_some_and(|h| h["build"]["commit"].as_str() == theseus_core::build().commit.as_deref());
    same && self_setup::started_ms(cfg).is_some_and(|at| at > last)
}

fn look(at: &Place, named: &Named<'_>) -> Result<Found> {
    if !at.config.exists() {
        let does =
            "the model's key and, for Discord, a bot's token: Theseus has no settings yet".into();
        let start = Step::new(
            "service",
            "once the keys are there: start Theseus as a service of this user, now and at every login",
            State::ToDo,
        );
        return Ok(Found {
            steps: vec![keys_step(does), start.into()],
            text: String::new(),
            cfg: None,
        });
    }
    let text = std::fs::read_to_string(&at.config)
        .with_context(|| format!("reading {}", at.config.display()))?;
    let (cfg, _) =
        Config::parse(&text).with_context(|| format!("loading {}", at.config.display()))?;
    let cfg = named.over(cfg);
    let mut steps = vec![look_at_key(&cfg)];
    let discord = at.bindings.exists() && cfg.secrets.contains_key(&cfg.discord.token_secret);
    let does = match discord {
        true => "it answers on Discord, where its bindings say".to_string(),
        false => format!(
            "not on Discord; the person adds it whenever they like, with `{} init --keys`",
            program()
        ),
    };
    steps.push(Step::new("discord", does, State::Done).into());
    let (active, answers) = (
        service::active(),
        self_setup::theseus(&cfg, &["health"]).is_some(),
    );
    let vault = cfg.secrets.values().any(|r| r.starts_with("op://"));
    if active && answers && up_to_date(at, &cfg) {
        let does = format!("Theseus runs, with {}", at.config.display());
        steps.push(Step::new("service", does, State::Done).into());
        if !service::lingers() {
            steps.push(
                Step::yours(
                    "linger",
                    "Theseus stops when its person logs out",
                    "Theseus runs, and stops when you log out. This lets it go on; it asks for your password.",
                    "sudo loginctl enable-linger \"$USER\"",
                    "`theseus init --plan --json` no longer has this step",
                )
                .into(),
            );
        }
    } else if !active && answers {
        steps.push(first(Step::yours(
            "service",
            "a Theseus that was started by hand runs, and a service can't start beside it",
            "A Theseus that you started by hand is running. Stop it, and it can run as a service.",
            &format!("{} shutdown", program()),
            "`theseus init --plan --json` has this step as to do",
        )));
    } else if vault && named.token_file.is_none() {
        steps.push(first(Step::yours(
            "service",
            format!("{} names keys in 1Password, and the service needs the file with its token", at.config.display()),
            "Theseus reads its keys from 1Password with a service account's token, in a file only you can read. Start it once \
             with that file's name, from Theseus's checkout.",
            "scripts/setup.sh --op-token-file FILE",
            "`theseus init --plan --json` has this step as done",
        )));
    } else {
        let does = match active {
            true => "start Theseus again: its settings, its keys or its programs changed since it started",
            false => "start Theseus as a service of this user, now and at every login",
        };
        steps.push(Step::new("service", does, State::ToDo).into());
        let does = "ask it one question and see that it answers (about a cent)";
        steps.push(Step::new("question", does, State::ToDo).into());
    }
    Ok(Found {
        steps,
        text,
        cfg: Some(cfg),
    })
}

/// `--plan` and `--apply ID`. The exit status: 0 done, 2 another plan by now, 3 something is the person's to do.
pub(super) fn run(args: &InitArgs, named: &Named<'_>, ask: &mut dyn Ask) -> Result<i32> {
    let at = Place::of(args, named)?;
    let found = look(&at, named)?;
    let plan = found.plan();
    let Some(id) = &args.apply else {
        return self_setup::shown(ask, &plan, args.json);
    };
    if !self_setup::same(ask, &plan, id) {
        return Ok(2);
    }
    let (Some(cfg), false) = (&found.cfg, blocked(&found.steps)) else {
        return Ok(self_setup::left(ask, &plan));
    };
    if plan.has_to_do() {
        let config = (!at.default_dir).then_some(at.config.as_path());
        service::write_unit(config, named.token_file)?;
        service::start(cfg)?;
        ask.say(&format!("Theseus runs, with {}.", at.config.display()));
        service::answers(cfg, ask)?;
        ask.say(&talk(cfg));
    }
    // What is left is looked at again: a start may have settled it, or not.
    Ok(self_setup::left(ask, &look(&at, named)?.plan()))
}

/// How a person talks to it now.
pub(super) fn talk(cfg: &Config) -> String {
    let web = match cfg.web.enabled {
        true => format!(", http://127.0.0.1:{}/ in a browser", cfg.web.port),
        false => String::new(),
    };
    format!(
        "Talk to it: `{0} ask \"Hello! What can you do?\"`, `{0} tui`{web}.",
        program()
    )
}
