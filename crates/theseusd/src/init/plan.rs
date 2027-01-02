//! `theseus init` for the agent a person already has (issue 168): `--plan` looks and changes nothing, `--apply ID` starts Theseus
//! as it was planned and asks nothing. What is the person's own is said and never done: their part is `theseus init --keys`.

use std::path::Path;

use anyhow::Result;
use theseus_core::config::needs;
use theseus_core::Config;
use theseus_protocol::setup::{Maker, Need, Plan, State, Step, ADDITIONS, NEEDS};

use super::service::{self, Unit};
use super::steps::{self, blocked, plan_of, Named, Seen};
use super::{mine, tell, Ask, InitArgs, Place};

/// A path or a word as a shell takes it back.
pub(super) fn quoted(word: &str) -> String {
    format!("'{}'", word.replace('\'', "'\\''"))
}

/// The command as it was given, but for what looks and what does: `theseus init`, or that and `--dir DIR`.
pub(super) fn command(args: &InitArgs, program: &str) -> String {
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
        "One command in your own terminal. It asks for the two things Theseus needs and only you can get, a key for Claude and one \
         for Jev, says where each is made, and tries it at once. Then it offers what is worth adding, and Enter leaves it out: a key for \
         web search, and a Discord bot, which gives you a code to send it in a direct message within ten minutes, so that it knows \
         you. It also asks whether a task you give Theseus may start \
         without asking you each time. You can leave it at any question, and the same command goes on from there. It shows no key, and \
         I never see one.",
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
    /// The service runs, as systemd says.
    active: bool,
}

impl Daemon {
    pub fn asked(at: &Place, cfg: &Config, unit: &Unit) -> Result<Self> {
        // In this order: a service that comes up between the two looks is not taken for one that was started by hand.
        let health = steps::theseus(cfg, &["health"]);
        let active = service::active(health.is_some())?;
        let current = (health.as_ref()).is_some_and(|h| up_to_date(at, cfg, unit, h));
        let mut said = Self {
            health,
            current,
            active,
        };
        // A key its service is given since is a change too.
        said.current = current
            && NEEDS.iter().chain(&ADDITIONS).all(|need| {
                let name = needs::secret(cfg, need);
                let var = cfg.secrets.get(name).and_then(|r| r.strip_prefix("env:"));
                var.is_none_or(|v| said.has(name) || !service::gives(v))
            });
        Ok(said)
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

/// The one step of what is the person's: what is there and works, what is missing, and what could be added. A key the running Theseus
/// has is not tried again.
fn look_at_keys(args: &InitArgs, at: &Place, cfg: &Config, daemon: &Daemon) -> Seen {
    // Of each: whether it is there, in a few words; nothing where its maker is to be asked.
    let mut found = Vec::new();
    for need in NEEDS.iter().chain(&ADDITIONS) {
        let secret = needs::secret(cfg, need);
        let from = cfg.secrets.get(secret).cloned().unwrap_or_default();
        let lacks = needs::why_not(cfg, need).is_some();
        if NEEDS.contains(need) && !lacks && from.starts_with("op://") && daemon.lacks(secret) {
            return unread(need.name, &from);
        }
        let known = need.maker != Maker::Discord || mine::knows_its_person(&at.bindings);
        let said = if !lacks && from.starts_with("env:") && daemon.current && !daemon.has(secret) {
            let why = format!("{} (its service is not given {from})", need.name);
            Some((false, why))
        } else if !lacks && daemon.has(secret) && known {
            Some((true, format!("{} (the running Theseus has it)", need.name)))
        } else {
            None
        };
        found.push((need, said));
    }
    // The makers are asked all at once: a look waits for the slowest of them, and not for one after another.
    let (mut there, mut missing, mut more) = (Vec::new(), Vec::new(), Vec::new());
    std::thread::scope(|s| {
        let one = |(need, said): (&'static Need, Option<_>)| {
            s.spawn(move || {
                let said = said.unwrap_or_else(|| {
                    let s = mine::stands(args, cfg, &at.bindings, need);
                    match &s {
                        mine::Stands::Missing(_) if ADDITIONS.contains(need) => {
                            (false, need.name.to_string())
                        }
                        _ => (s.good(), s.brief(need)),
                    }
                });
                (NEEDS.contains(need), said)
            })
        };
        let all: Vec<_> = found.into_iter().map(one).collect();
        for asked in all {
            match asked.join() {
                Ok((_, (true, words))) => there.push(words),
                Ok((true, (false, words))) => missing.push(words),
                // No fault: it is said, and nothing is asked for it.
                Ok((false, (false, words))) => more.push(words),
                Err(p) => std::panic::resume_unwind(p),
            }
        }
    });
    let mut does = there.join("; ");
    if !more.is_empty() && missing.is_empty() {
        does = format!(
            "{does}. Worth adding, by `theseus init`: {}",
            more.join("; ")
        );
    }
    if missing.is_empty() {
        // Whether a maker was reached is of this minute, and no part of the plan.
        return Seen {
            passing: true,
            ..Step::new(
                "keys",
                format!("what it needs is there: {does}"),
                State::Done,
            )
            .into()
        };
    }
    if there.is_empty() {
        does = "none".into();
    }
    keys_step(
        args,
        format!("missing: {}. There: {does}", missing.join("; ")),
    )
}

/// The person's, where the running Theseus can't read the key of `name`, in 1Password at `from`.
fn unread(name: &str, from: &str) -> Seen {
    let does = format!("the running Theseus can't read its key for {name} from 1Password");
    first(Step {
        say: Some(format!(
            "Theseus runs, and 1Password does not give it its key for {name}, {from}. `theseus health` says why. Look whether the item \
             is there, and whether Theseus's service account may read it: that account sees only the vaults it was given."
        )),
        check: Some("`theseus health` no longer names it as failed; it is read again by itself, or at the next start".into()),
        ..Step::new("keys", does, State::Yours)
    })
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
    same && steps::started_ms(cfg).is_some_and(|at| at > last)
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
    let active = daemon.active;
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
        let does = "a key for Claude and one for Jev: Theseus has no settings yet".into();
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
    let daemon = Daemon::asked(at, &cfg, unit)?;
    let mut steps = vec![look_at_keys(args, at, &cfg, &daemon)];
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
        return steps::shown(ask, &plan, args.json);
    };
    if !steps::same(ask, &plan, id) {
        return Ok(2);
    }
    let (Some(cfg), false) = (&found.cfg, blocked(&found.steps)) else {
        return Ok(steps::left(ask, &plan));
    };
    if plan.has_to_do() {
        service::write_unit(&unit, &named)?;
        service::start(cfg)?;
        ask.say(&format!("Theseus runs, with {}.", at.config.display()));
        // Before the question, which may take minutes or fail: it runs all the same, and this has to be heard.
        ask.say(&talk(cfg));
        ask.say(&tell::said(cfg));
        service::answers(cfg, ask)?;
    }
    // What is left is looked at again: a start may have settled it, or not.
    let left = look(args, &at, &named, &Unit::installed()?)?.plan();
    Ok(steps::left(ask, &left))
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
