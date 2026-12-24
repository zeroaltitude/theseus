//! `theseus init` for the agent a person already has (issue 168): `--plan` looks and changes nothing, `--apply ID` starts Theseus
//! as it was planned and asks nothing. What is the person's own is said and never done: their part is `theseus init --keys`.

use std::path::Path;

use anyhow::Result;
use theseus_core::provider::key::Takes;
use theseus_core::Config;
use theseus_protocol::setup::{Plan, State, Step};

use super::service::{self, Unit};
use super::{mine, Ask, InitArgs, Place, MODEL_SECRET};
use crate::self_setup::{self, blocked, plan_of, Named, Seen};

/// The command as it was given, but for what looks and what does: `theseus init`, or that and `--dir DIR`.
fn command(args: &InitArgs, program: &str) -> String {
    let dir = args.dir.as_ref().map(|d| d.display().to_string());
    match dir {
        Some(d) => format!("{program} init --dir '{}'", d.replace('\'', "'\\''")),
        None => format!("{program} init"),
    }
}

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

/// `program`, with the socket where that is not the one it looks at by itself.
pub(super) fn cli(cfg: &Config) -> String {
    let at = cfg.socket_path();
    match at == theseus_core::config::expand_home("~/.theseus/theseus.sock") {
        true => program(),
        false => format!("{} --socket '{}'", program(), at.display()),
    }
}

fn first(step: Step) -> Seen {
    Seen {
        first: true,
        ..step.into()
    }
}

/// The person's part, as a step: `does` says what stands in the way.
fn keys_step(args: &InitArgs, does: String) -> Seen {
    let run = format!("{} --keys", command(args, &program()));
    let check = format!(
        "{} --plan --json has `keys` as done",
        command(args, &program())
    );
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
    command: String,
    steps: Vec<Seen>,
    /// What it starts with: the settings and the bindings as their files have them, where they are, and the build.
    with: String,
    cfg: Option<Config>,
}

impl Found {
    /// Named by its steps and by what it starts with.
    fn plan(&self) -> Plan {
        let p = plan_of(&self.command, &self.steps);
        let id = theseus_core::config_copy::sha256(&format!("{}\n{}", p.id, self.with));
        Plan::new(&self.command, &id[..12], p.steps)
    }
}

/// The step of the model's key. `current`: what the daemon that answers says of itself, where it started after every change.
fn look_at_key(args: &InitArgs, cfg: &Config, current: Option<&serde_json::Value>) -> Seen {
    let name = &cfg.model.api_key_secret;
    let there = cfg.secrets.get(name).cloned().unwrap_or_default();
    let done = |does: String| Step::new("keys", does, State::Done).into();
    if mine::placeholder(&there) {
        return keys_step(args, "there is no key for the model yet".into());
    }
    if there.starts_with("op://") {
        let failed = current.and_then(|h| h["secrets"]["failed"].as_array());
        if failed.is_some_and(|all| all.iter().any(|f| f["name"] == *name)) {
            return first(Step {
                say: Some(format!(
                    "Theseus runs, and 1Password does not give it the model's key, {there}. `theseus health` says why; look \
                     whether the item is there and whether Theseus's service account may read it."
                )),
                ..Step::new(
                    "keys",
                    "the running Theseus can't read the model's key from 1Password",
                    State::Yours,
                )
            });
        }
        return done("the model's key is read from 1Password".into());
    }
    if there.starts_with("env:") {
        // A variable is the service's own: what this shell has says nothing of it.
        return match env_key(cfg, current) {
            Some(false) => keys_step(
                args,
                format!("the running Theseus has no key for the model: its service is not given {there}"),
            ),
            Some(true) => done(format!("the running Theseus has the model's key ({there})")),
            None => done(format!("the model's key is the service's {there}, which shows when it starts")),
        };
    }
    let missing = theseus_core::secrets::local_value(&there).and_then(Result::err);
    if name != MODEL_SECRET {
        let Some(why) = missing else {
            return done(format!("the model's key is there ({there})"));
        };
        return first(Step {
            say: Some(format!("Theseus's settings take the model's key from {there}, and it can't be read there. Put it there yourself; I never see it.")),
            ..Step::new("keys", format!("the model's key is not there: {why}"), State::Yours)
        });
    }
    if let Some(why) = missing {
        return keys_step(args, format!("the model's key is not there: {why}"));
    }
    let said = match mine::asked(&cfg.model.api_base, &there) {
        Takes::Yes => "Anthropic takes it".to_string(),
        Takes::No => {
            let does =
                format!("the model's key is there ({there}), and Anthropic does not take it");
            return keys_step(args, does);
        }
        Takes::NotKnown(why) => format!("it was not tried: {why}"),
    };
    // Whether the provider was reached is of this minute, and no part of the plan.
    Seen {
        passing: true,
        ..done(format!("the model's key is there ({there}); {said}"))
    }
}

/// Whether the daemon that answers has the model's key, where that is a variable of its service. Not known where it started before a
/// change, or where the service is given the variable since.
fn env_key(cfg: &Config, current: Option<&serde_json::Value>) -> Option<bool> {
    let name = &cfg.model.api_key_secret;
    let var = cfg.secrets.get(name)?.strip_prefix("env:")?;
    let ready = current?["secrets"]["ready"].as_array()?;
    match ready.iter().any(|n| n == name) {
        true => Some(true),
        false => (!service::gives(var)).then_some(false),
    }
}

/// Whether the daemon that answers was started after every change of its settings, and is this build, where the unit starts it.
fn up_to_date(at: &Place, cfg: &Config, unit: &Unit, health: &serde_json::Value) -> bool {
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
    let same = unit.another_program().is_some()
        || health["build"]["commit"].as_str() == theseus_core::build().commit.as_deref();
    same && self_setup::started_ms(cfg).is_some_and(|at| at > last)
}

/// The service, where it starts another Theseus than the one of these settings: which of the two is meant is the person's to say.
fn another_service(at: &Place, unit: &Unit) -> Option<Seen> {
    if unit.program.is_none() || unit.starts(&at.named()) {
        return None;
    }
    let step = Step::new(
        "service",
        format!(
            "the service starts another Theseus than the one of {}",
            at.config.display()
        ),
        State::Yours,
    );
    Some(first(Step {
        say: Some(format!(
            "Theseus is a service here already, with other settings, {}. A second one beside it takes a service of its own: \
             docs/setup.md, \"A second daemon beside yours\". Do you want that, or did you mean the one that is there?",
            unit.config.as_deref().unwrap_or("its own")
        )),
        ..step
    }))
}

/// How the service stands with these settings, and what a start would be: the one look at it, for a plan and for a person at a
/// terminal. `health`: what the daemon at their socket says; `current`: whether it started after every change of them.
pub(super) fn service_steps(
    at: &Place,
    cfg: &Config,
    named: &Named<'_>,
    unit: &Unit,
    health: Option<&serde_json::Value>,
    current: bool,
) -> Vec<Seen> {
    if let Some(other) = another_service(at, unit) {
        return vec![other];
    }
    if cfg.names_a_vault() && named.token_file.is_none() && !service::has_a_token() {
        return vec![first(Step::yours(
            "service",
            format!("{} names keys in 1Password, and the service needs the file with its token", at.config.display()),
            "Theseus reads its keys from 1Password with a service account's token, in a file only you can read. Start it once \
             with that file's name, from Theseus's checkout.",
            "scripts/setup.sh --op-token-file FILE",
            "`theseus init --plan --json` has this step as done",
        ))];
    }
    let active = service::active();
    if active && current {
        let does = format!("Theseus runs, with {}", at.config.display());
        let mut steps = vec![Step::new("service", does, State::Done).into()];
        if !service::lingers() {
            let linger = Step::yours(
                "linger",
                "Theseus stops when its person logs out",
                "Theseus runs, and stops when you log out. This lets it go on; it asks for your password.",
                "sudo loginctl enable-linger \"$USER\"",
                "`theseus init --plan --json` no longer has this step",
            );
            steps.push(linger.into());
        }
        return steps;
    }
    if !active && health.is_some() {
        return vec![first(Step::yours(
            "service",
            "a Theseus that was started by hand runs, and a service can't start beside it",
            "A Theseus that you started by hand is running. Stop it, and it can run as a service.",
            &format!("{} shutdown", cli(cfg)),
            "`theseus init --plan --json` has this step as to do",
        ))];
    }
    let mut does = match active {
        true => {
            "start Theseus again: its settings, its keys or its programs changed since it started"
                .to_string()
        }
        false => "start Theseus as a service of this user, now and at every login".to_string(),
    };
    if unit.gone {
        does.push_str(". The service is written again: the program it names is gone");
    } else if let Some(p) = unit.another_program() {
        does.push_str(&format!(". The service's program stays {}", p.display()));
    }
    let asks = "ask it one question and see that it answers (about a cent)";
    vec![
        Step::new("service", does, State::ToDo).into(),
        Step::new("question", asks, State::ToDo).into(),
    ]
}

/// What the daemon at these settings' socket says of itself, and whether it started after every change of them.
pub(super) fn answering(
    at: &Place,
    cfg: &Config,
    unit: &Unit,
) -> (Option<serde_json::Value>, bool) {
    let health = self_setup::theseus(cfg, &["health"]);
    let current = (health.as_ref()).is_some_and(|h| up_to_date(at, cfg, unit, h));
    // A key its service is given since is a change too.
    let waits = current
        && cfg.secrets[&cfg.model.api_key_secret].starts_with("env:")
        && env_key(cfg, health.as_ref()).is_none();
    (health, current && !waits)
}

fn look(args: &InitArgs, at: &Place, named: &Named<'_>, unit: &Unit) -> Result<Found> {
    let command = command(args, "theseus");
    if !at.config.exists() {
        let does =
            "the model's key and, for Discord, a bot's token: Theseus has no settings yet".into();
        let start = Step::new(
            "service",
            "once the keys are there: start Theseus as a service of this user, now and at every login",
            State::ToDo,
        );
        let service = another_service(at, unit).unwrap_or_else(|| start.into());
        return Ok(Found {
            command,
            steps: vec![keys_step(args, does), service],
            with: at.config.display().to_string(),
            cfg: None,
        });
    }
    let (text, cfg) = super::loaded(&at.config)?;
    let cfg = named.over(cfg);
    let (health, current) = answering(at, &cfg, unit);
    let mut steps = vec![look_at_key(args, &cfg, health.as_ref().filter(|_| current))];
    let does = match at.on_discord(&cfg) {
        true => "it answers on Discord, where its bindings say".to_string(),
        false => format!(
            "not on Discord; the person adds it whenever they like, with `{} --keys`",
            self::command(args, &program())
        ),
    };
    steps.push(Step::new("discord", does, State::Done).into());
    steps.extend(service_steps(
        at,
        &cfg,
        named,
        unit,
        health.as_ref(),
        current,
    ));
    let bound = std::fs::read_to_string(&at.bindings).unwrap_or_default();
    let build = theseus_core::build().commit.unwrap_or_default();
    Ok(Found {
        command,
        steps,
        with: format!("{}\n{text}\n{bound}\n{build}", at.config.display()),
        cfg: Some(cfg),
    })
}

/// `--plan` and `--apply ID`. The exit status: 0 done, 2 another plan by now, 3 something is the person's to do.
pub(super) fn run(args: &InitArgs, flags: &Named<'_>, ask: &mut dyn Ask) -> Result<i32> {
    let unit = Unit::installed()?;
    let at = Place::of(args, flags, &unit)?;
    let config = at.named();
    let named = unit.named(&config, flags);
    let found = look(args, &at, &named, &unit)?;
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
        service::write_unit(&unit, &named)?;
        service::start(cfg)?;
        ask.say(&format!("Theseus runs, with {}.", at.config.display()));
        service::answers(cfg, ask)?;
        ask.say(&talk(cfg));
    }
    // What is left is looked at again: a start may have settled it, or not.
    let left = look(args, &at, &named, &Unit::installed()?)?.plan();
    Ok(self_setup::left(ask, &left))
}

/// How a person talks to it now.
pub(super) fn talk(cfg: &Config) -> String {
    let web = match cfg.web.enabled {
        true => format!(", http://127.0.0.1:{}/ in a browser", cfg.web.port),
        false => String::new(),
    };
    format!(
        "Talk to it: `{0} ask \"Hello! What can you do?\"`, `{0} tui`{web}.",
        cli(cfg)
    )
}
