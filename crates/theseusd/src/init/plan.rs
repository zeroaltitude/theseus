//! `theseus init` for the agent a person already has (issue 168): `--plan` looks and changes nothing, `--apply ID` starts Theseus
//! as it was planned and asks nothing. What is the person's own is said and never done: their part is `theseus init --keys`.

use std::path::Path;

use anyhow::Result;
use theseus_core::provider::key::Takes;
use theseus_core::Config;
use theseus_protocol::setup::{Plan, State, Step};

use super::service::{self, Unit};
use super::{mine, tell, Ask, InitArgs, Place, MODEL_SECRET};
use crate::self_setup::{self, blocked, plan_of, Named, Seen};

/// A path or a word as a shell takes it back.
fn quoted(word: &str) -> String {
    format!("'{}'", word.replace('\'', "'\\''"))
}

/// The command as it was given, but for what looks and what does: `theseus init`, or that and `--dir DIR`.
fn command(args: &InitArgs, program: &str) -> String {
    let dir = args.dir.as_ref().map(|d| d.display().to_string());
    match dir {
        Some(d) => format!("{program} init --dir {}", quoted(&d)),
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
        false => format!(
            "{} --socket {}",
            program(),
            quoted(&at.display().to_string())
        ),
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
        "One command in your own terminal. It asks for your Anthropic API key, whether a task you give Theseus may start without \
         asking you each time, and for your Discord bot's token if you want Discord (Enter goes on without). For Discord it then \
         asks what to call you and shows a code: send that to your bot in a direct message within ten minutes, so that it knows \
         you. It shows no key, and I never see one.",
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

/// What the daemon at the settings' socket says of itself.
pub(super) struct Daemon {
    health: Option<serde_json::Value>,
    /// It started after every change of the settings: what it says is of these.
    current: bool,
}

impl Daemon {
    pub fn asked(at: &Place, cfg: &Config, unit: &Unit) -> Self {
        let health = self_setup::theseus(cfg, &["health"]);
        let current = (health.as_ref()).is_some_and(|h| up_to_date(at, cfg, unit, h));
        let mut said = Self { health, current };
        // A key its service is given since is a change too.
        let key = &cfg.model.api_key_secret;
        if let Some(var) = cfg.secrets[key].strip_prefix("env:") {
            said.current = current && (said.has(key) || !service::gives(var));
        }
        said
    }

    fn secrets(&self, list: &str) -> &[serde_json::Value] {
        let health = self.health.as_ref().filter(|_| self.current);
        (health.and_then(|h| h["secrets"][list].as_array())).map_or(&[], Vec::as_slice)
    }

    /// It has the value of the secret `name`.
    fn has(&self, name: &str) -> bool {
        self.secrets("ready").iter().any(|n| n == name)
    }

    /// It could not read the secret `name`.
    fn lacks(&self, name: &str) -> bool {
        self.secrets("failed").iter().any(|f| f["name"] == name)
    }
}

/// The person's, where the running Theseus can't read `what`, a secret in 1Password at `there`.
fn unread(step: &str, what: &str, there: &str) -> Seen {
    let does = format!("the running Theseus can't read {what} from 1Password");
    first(Step {
        say: Some(format!(
            "Theseus runs, and 1Password does not give it {what}, {there}. `theseus health` says why. Look whether the item is \
             there, and whether Theseus's service account may read it: that account sees only the vaults it was given."
        )),
        check: Some("`theseus health` no longer names it as failed; it is read again by itself, or at the next start".into()),
        ..Step::new(step, does, State::Yours)
    })
}

/// The step of the model's key.
fn look_at_key(args: &InitArgs, cfg: &Config, daemon: &Daemon) -> Seen {
    let name = &cfg.model.api_key_secret;
    let there = cfg.secrets.get(name).cloned().unwrap_or_default();
    let done = |does: String| Step::new("keys", does, State::Done).into();
    if mine::placeholder(&there) {
        return keys_step(args, "there is no key for the model yet".into());
    }
    if there.starts_with("op://") {
        return match daemon.lacks(name) {
            true => unread("keys", "the model's key", &there),
            false => done("the model's key is read from 1Password".into()),
        };
    }
    if there.starts_with("env:") {
        // A variable is the service's own: what this shell has says nothing of it.
        return match (daemon.current, daemon.has(name)) {
            (true, false) => keys_step(
                args,
                format!("the running Theseus has no key for the model: its service is not given {there}"),
            ),
            (true, true) => done(format!("the running Theseus has the model's key ({there})")),
            _ => done(format!("the model's key is the service's {there}, which shows when it starts")),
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
    let token = unit.token_file.as_deref().map(theseus_core::config::expand);
    let files = [at.config.clone(), at.bindings.clone()];
    let last = (keys.chain(files).chain(token))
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

/// When a service of theirs runs: with the machine where services go on without a login.
fn kept_on() -> &'static str {
    match service::linger().as_deref() {
        Some("yes") => "now and with the machine, logged in or not",
        _ => "now and at every login",
    }
}

/// How the service stands with these settings, and what a start would be: the one look at it, for a plan and for a person at a
/// terminal.
pub(super) fn service_steps(
    args: &InitArgs,
    at: &Place,
    cfg: &Config,
    named: &Named<'_>,
    unit: &Unit,
    daemon: &Daemon,
) -> Vec<Seen> {
    if let Some(other) = another_service(at, unit) {
        return vec![other];
    }
    let look = format!("{} --plan --json", command(args, &program()));
    let active = service::active();
    if !active && daemon.health.is_some() {
        return vec![first(Step::yours(
            "service",
            "a Theseus that was started by hand runs, and a service can't start beside it",
            "A Theseus that you started by hand is running. Stop it, and it can run as a service.",
            &format!("{} shutdown", cli(cfg)),
            &format!("`{look}` has this step as to do"),
        ))];
    }
    let reads = |(name, there): (&String, &String)| there.starts_with("op://") && daemon.has(name);
    let token =
        named.token_file.is_some() || service::has_a_token() || cfg.secrets.iter().any(reads);
    if cfg.names_a_vault() && !token {
        return vec![first(Step::yours(
            "service",
            format!("{} names keys in 1Password, and the service needs the file with its token", at.config.display()),
            "Theseus reads its keys from 1Password with a service account's token, in a file only you can read: docs/user-service.md, \
             \"A token file\", shows how to make one. Start Theseus once with that file's name in the place of FILE, from its checkout.",
            &format!("scripts/setup.sh --config {} --op-token-file FILE", quoted(&at.named())),
            &format!("`{look}` has this step as done"),
        ))];
    }
    if active && daemon.current {
        let does = format!("Theseus runs, with {}", at.config.display());
        let mut steps = vec![Step::new("service", does, State::Done).into()];
        if !service::lingers() {
            let linger = Step::yours(
                "linger",
                "Theseus stops when its person logs out",
                "Theseus runs, and stops when you log out. This lets it go on; it asks for your password.",
                "sudo loginctl enable-linger \"$USER\"",
                &format!("`{look}` no longer has this step"),
            );
            steps.push(linger.into());
        }
        return steps;
    }
    let mut does = match active {
        true => {
            "start Theseus again: its settings, its keys or its programs changed since it started"
                .to_string()
        }
        false => format!("start Theseus as a service of this user, {}", kept_on()),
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

fn look(args: &InitArgs, at: &Place, named: &Named<'_>, unit: &Unit) -> Result<Found> {
    let command = command(args, "theseus");
    if !at.config.exists() {
        let does =
            "the model's key and, for Discord, a bot's token: Theseus has no settings yet".into();
        let start = Step::new(
            "service",
            format!(
                "once the keys are there: start Theseus as a service of this user, {}",
                kept_on()
            ),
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
    let daemon = Daemon::asked(at, &cfg, unit);
    let mut steps = vec![look_at_key(args, &cfg, &daemon)];
    let token = &cfg.discord.token_secret;
    let discord = |does: String| Step::new("discord", does, State::Done).into();
    steps.push(match (at.on_discord(&cfg), daemon.lacks(token)) {
        (true, true) if cfg.secrets[token].starts_with("op://") => Seen {
            first: false,
            ..unread("discord", "its Discord bot's token", &cfg.secrets[token])
        },
        (true, _) if daemon.current => {
            discord("it answers on Discord, where its bindings say".into())
        }
        (true, _) => discord("Discord is set up, and it answers there once Theseus runs".into()),
        (false, _) => discord(format!(
            "not on Discord; the person adds it whenever they like, with `{} --keys`",
            self::command(args, &program())
        )),
    });
    steps.extend(service_steps(args, at, &cfg, named, unit, &daemon));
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
        // An answer that does not come takes nothing from what the person has to hear: it runs all the same.
        let answered = service::answers(cfg, ask);
        ask.say(&talk(cfg));
        ask.say(&tell::said(cfg, &at.config, &at.dir));
        answered?;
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
