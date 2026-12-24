//! `theseus init`'s files (issue 121): what it writes loads as a start loads it, names every secret by reference and
//! never by value, fills the owner's identity everywhere from one answer, never replaces a file without saying so, and
//! its check says what is missing and how to fix it.

use std::path::Path;

use super::mine::{self, token_reference};
use super::{
    bindings_text, check, config_text, may_replace, Answers, Ask, InitArgs, Place, MODEL_SECRET,
};

/// Invented.
const ANA: u64 = 900_000_000_000_000_101;

/// Scripted answers, and what was said.
#[derive(Default)]
struct Script {
    answers: Vec<Option<String>>,
    said: Vec<String>,
}

impl Ask for Script {
    fn line(&mut self, _q: &str) -> anyhow::Result<Option<String>> {
        Ok(if self.answers.is_empty() {
            None
        } else {
            self.answers.remove(0)
        })
    }
    fn say(&mut self, words: &str) {
        self.said.push(words.to_string());
    }
}

fn answers(dir: &Path, default_dir: bool) -> Answers {
    Answers {
        dir: dir.to_path_buf(),
        default_dir,
        token: Some(format!("file:{}/secrets/discord-bot-token", dir.display())),
        model_key: "env:THESEUS_INIT_TEST_KEY_UNSET".into(),
        name: "Ana Quill".into(),
        user: Some(ANA),
        auto: Some(false),
    }
}

/// The template a new setup starts from, as this machine can run it.
fn template() -> String {
    theseus_core::sandbox::new_install::this_host().0
}

fn bindings(a: &Answers) -> String {
    bindings_text(a.user.unwrap(), &a.name, "2026-12-13 00:00 UTC")
}

#[test]
fn the_files_load_name_secrets_by_reference_and_fill_the_owner_from_one_answer() {
    let dir = tempfile::tempdir().unwrap();
    let a = answers(dir.path(), false);
    let config = config_text(&a, "2026-12-13 00:00 UTC", &template()).unwrap();
    let (cfg, _) = theseus_core::Config::parse(&config).unwrap();
    assert_eq!(cfg.secrets["discord_bot_token"], *a.token.as_ref().unwrap());
    assert_eq!(cfg.secrets["anthropic_api_key"], a.model_key);
    assert_eq!(cfg.places.owner, Some(vec![format!("discord:{ANA}")]));
    assert_eq!(cfg.server.state_dir, dir.path().display().to_string());
    let bindings = bindings(&a);
    let b = theseus_discord::bindings::Bindings::parse(&bindings).unwrap();
    assert_eq!(b.dm.len(), 1);
    assert_eq!(b.dm[0].user, ANA.to_string());
    assert_eq!(b.dm[0].name.as_deref(), Some("Ana Quill"));
    // The three channels made in a trusted server are named side by side, commented (issue 122): the file loads
    // with the defaults, and loads the same with the block taken in.
    for key in [
        "forum_channel = \"theseus\"",
        "task_home = \"theseus-tasks\"",
        "notify_channel = \"theseus-notify\"",
    ] {
        assert!(config.contains(&format!("# {key}")), "{key}: {config}");
    }
    let taken_in = config
        .replace("# [discord]", "[discord]")
        .replace("# forum_channel", "forum_channel")
        .replace("# task_home", "task_home")
        .replace("# notify_channel", "notify_channel");
    let (on, _) = theseus_core::Config::parse(&taken_in).unwrap();
    assert_eq!(
        (
            on.discord.forum_channel,
            on.discord.task_home,
            on.discord.notify_channel
        ),
        (
            cfg.discord.forum_channel.clone(),
            cfg.discord.task_home.clone(),
            cfg.discord.notify_channel.clone()
        )
    );
    assert_eq!(cfg.discord.notify_channel, "theseus-notify");
    // At the daemon's own place, nothing about where it lives is written: the defaults say it.
    let home = config_text(&answers(dir.path(), true), "x", &template()).unwrap();
    assert!(!home.contains("[server]"), "{home}");
}

/// A new install keeps what the template gives one (the sandbox where it runs, the projects' folder), names no key nobody gave,
/// no provider and no model such a key is for, and asks before a task starts until the person says otherwise. Discord can wait.
#[test]
fn a_new_config_is_the_template_with_the_keys_there_are() {
    let dir = tempfile::tempdir().unwrap();
    let with = "[sandbox]\ndefault = \"l1\"\n";
    let sandboxed = match template()
        .parse::<toml::Table>()
        .unwrap()
        .contains_key("sandbox")
    {
        true => template(),
        false => format!("{}\n{with}", template()),
    };
    let mut a = answers(dir.path(), true);
    (a.token, a.user) = (None, None);
    let text = config_text(&a, "x", &sandboxed).unwrap();
    let (cfg, _) = theseus_core::Config::parse(&text).unwrap();
    assert_eq!(cfg.secrets.keys().collect::<Vec<_>>(), [MODEL_SECRET]);
    assert_eq!(cfg.tools.projects_dir.as_deref(), Some("~/projects"));
    assert_eq!(cfg.places.owner, None);
    let written: toml::Table = text.parse().unwrap();
    assert_eq!(cfg.tasks.start, theseus_core::config::Start::Ask);
    assert!(!written.contains_key("providers"), "{text}");
    for (name, p) in written
        .get("profiles")
        .and_then(|p| p.as_table())
        .into_iter()
        .flatten()
    {
        assert!(p.get("provider").is_none(), "{name}: {text}");
    }
    let of = |t: &str| t.parse::<toml::Table>().unwrap().get("sandbox").cloned();
    assert_eq!(of(&text), of(&sandboxed), "the sandbox is the template's");
    a.auto = Some(true);
    assert!(config_text(&a, "x", &sandboxed)
        .unwrap()
        .contains("start = \"auto\""));
    a.auto = None;
    assert!(!config_text(&a, "x", &sandboxed)
        .unwrap()
        .contains("[tasks]"));
}

#[test]
fn a_pasted_token_goes_to_a_private_file_and_a_flag_never_takes_a_value() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Script {
        answers: vec![Some("MTIz.fake-token-value".into())],
        ..Script::default()
    };
    let r = token_reference(&InitArgs::default(), dir.path(), &mut s)
        .unwrap()
        .unwrap();
    let path = dir.path().join("secrets/discord-bot-token");
    assert_eq!(r, format!("file:{}", path.display()));
    use std::os::unix::fs::PermissionsExt as _;
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "MTIz.fake-token-value"
    );
    // A reference is kept as given; a value in the flag is refused.
    let mut none = Script::default();
    let args = InitArgs {
        token: Some("env:DISCORD_TOKEN".into()),
        ..InitArgs::default()
    };
    assert_eq!(
        token_reference(&args, dir.path(), &mut none)
            .unwrap()
            .as_deref(),
        Some("env:DISCORD_TOKEN")
    );
    // Enter alone is no Discord for now.
    let mut enter = Script {
        answers: vec![Some(String::new())],
        ..Script::default()
    };
    assert_eq!(
        token_reference(&InitArgs::default(), dir.path(), &mut enter).unwrap(),
        None
    );
    let raw = InitArgs {
        token: Some("MTIz.fake-token-value".into()),
        ..InitArgs::default()
    };
    assert!(token_reference(&raw, dir.path(), &mut none).is_err());
}

#[test]
fn an_existing_file_is_never_replaced_without_saying_so() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("theseus.toml");
    let bindings = dir.path().join("bindings.toml");
    assert!(may_replace(
        &[&config, &bindings],
        &InitArgs::default(),
        &mut Script::default()
    )
    .unwrap());
    std::fs::write(&config, "# mine\n").unwrap();
    // Nobody to ask: refused, and said with the way on.
    let mut quiet = Script::default();
    assert!(!may_replace(&[&config, &bindings], &InitArgs::default(), &mut quiet).unwrap());
    assert!(
        quiet.said[0].contains("nothing was written") && quiet.said[0].contains("--force"),
        "{:?}",
        quiet.said
    );
    // Asked: a no keeps it, a yes or --force replaces it, the old one kept first.
    let mut no = Script {
        answers: vec![Some("n".into())],
        ..Script::default()
    };
    assert!(!may_replace(&[&config], &InitArgs::default(), &mut no).unwrap());
    let force = InitArgs {
        force: true,
        ..InitArgs::default()
    };
    assert!(may_replace(&[&config], &force, &mut Script::default()).unwrap());
    let mut said = Script::default();
    super::replace(&config, "# new\n", 7, &mut said).unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("theseus.toml.bak-7")).unwrap(),
        "# mine\n"
    );
    assert!(said.said[0].starts_with("Kept the old"), "{:?}", said.said);
}

#[test]
fn the_check_says_what_is_missing_and_how_to_fix_it() {
    let dir = tempfile::tempdir().unwrap();
    let a = answers(dir.path(), false);
    std::fs::create_dir_all(dir.path().join("secrets")).unwrap();
    super::write_private(&dir.path().join("secrets/discord-bot-token"), "fake-token").unwrap();
    let at = Place::at(dir.path().to_path_buf(), false);
    let config = at.config.clone();
    std::fs::write(&config, config_text(&a, "x", &template()).unwrap()).unwrap();
    std::fs::write(&at.bindings, bindings(&a)).unwrap();
    let c = check(&config, Some(&at.bindings));
    assert!(c.ok.iter().any(|l| l.contains("loads")), "{c:?}");
    assert!(
        c.ok.iter()
            .any(|l| l.starts_with("discord_bot_token") && l.ends_with("is set.")),
        "{c:?}"
    );
    assert!(
        c.ok.iter().any(|l| l.contains("binds 1 direct message.")),
        "{c:?}"
    );
    let model = c
        .missing
        .iter()
        .find(|l| l.starts_with("anthropic_api_key"))
        .expect("the unset model key");
    assert!(model.contains("Theseus needs it to answer"), "{model}");
    assert!(
        c.missing
            .iter()
            .any(|l| l.starts_with("jev_api_key (optional)")),
        "{c:?}"
    );
    // The token's value is in its file alone.
    assert!(!std::fs::read_to_string(&config)
        .unwrap()
        .contains("fake-token\""));
}

/// A provider that answers each request with the next of `statuses`, the last one for ever.
fn provider(statuses: &[&'static str]) -> String {
    use std::io::{Read as _, Write as _};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let mut statuses = statuses.to_vec();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let (mut s, mut got, mut b) = (s.unwrap(), Vec::new(), [0u8; 4096]);
            while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                match s.read(&mut b) {
                    Ok(n) if n > 0 => got.extend_from_slice(&b[..n]),
                    _ => break,
                }
            }
            let status = match statuses.len() {
                1 => statuses[0],
                _ => statuses.remove(0),
            };
            let _ = write!(
                s,
                "HTTP/1.1 {status}\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{{}}"
            );
        }
    });
    base
}

fn script(answers: &[&str]) -> Script {
    Script {
        answers: answers.iter().map(|a| Some((*a).to_string())).collect(),
        ..Script::default()
    }
}

/// A pasted key is tried, asked for again while the provider does not take it, and kept in a file of the person's own. It is
/// never said back.
#[test]
fn a_pasted_model_key_is_tried_and_kept_in_a_private_file() {
    let dir = tempfile::tempdir().unwrap();
    let at = Place::at(dir.path().to_path_buf(), true);
    let base = provider(&["401 Unauthorized", "200 OK"]);
    let mut s = script(&["", "sk-made-up-cut", "sk-made-up-whole", "n", ""]);
    let a = mine::all(&InitArgs::default(), &at, &base, &mut s).unwrap();
    let file = dir.path().join("secrets/anthropic-api-key");
    assert_eq!(a.model_key, format!("file:{}", file.display()));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "sk-made-up-whole");
    assert_eq!((a.token, a.user, a.auto), (None, None, Some(false)));
    let said = s.said.join("\n");
    assert!(
        said.contains("Anthropic does not take that key")
            && said.contains("Anthropic takes the key"),
        "{said}"
    );
    assert!(!said.contains("sk-made-up"), "a key was said back: {said}");
    // Three that are not one: nothing is written.
    let none = tempfile::tempdir().unwrap();
    let at = Place::at(none.path().to_path_buf(), true);
    let mut s = script(&["a-made-up", "b-made-up", "c-made-up"]);
    let e = mine::all(
        &InitArgs::default(),
        &at,
        &provider(&["401 Unauthorized"]),
        &mut s,
    );
    assert!(e.unwrap_err().to_string().contains("nothing was written"));
    assert!(!none.path().join("secrets").exists());
}

/// The person's part again, on settings that are there: Enter keeps everything, another key takes the old one's place, and
/// whatever else they wrote stays as it is, to the letter.
#[test]
fn the_persons_part_again_changes_what_is_answered_and_nothing_else() {
    let dir = tempfile::tempdir().unwrap();
    let at = Place::at(dir.path().to_path_buf(), true);
    let old = dir.path().join("mine");
    super::write_private(&old, "sk-made-up-old").unwrap();
    let base = provider(&["200 OK"]);
    let text = format!(
        "# my own words\n[model]\napi_base = \"{base}\" # and here\n\n[tasks]\nstart = \"auto\"\n\n[secrets]\n\
         anthropic_api_key = \"file:{}\"\n",
        old.display()
    );
    std::fs::write(&at.config, &text).unwrap();
    let args = InitArgs {
        keys: true,
        ..InitArgs::default()
    };
    // Enter twice: the key stays, and there is still no Discord.
    let mut s = script(&["", ""]);
    assert_eq!(mine::again(&args, &at, &mut s).unwrap(), 0);
    assert_eq!(std::fs::read_to_string(&at.config).unwrap(), text);
    assert!(
        s.said.join("\n").contains("Anthropic takes it"),
        "{:?}",
        s.said
    );
    assert!(s.answers.is_empty(), "it asked for less: {:?}", s.answers);
    // Another key: only its line changes, and the old settings are kept beside the new ones.
    let mut s = script(&["sk-made-up-new", ""]);
    assert_eq!(mine::again(&args, &at, &mut s).unwrap(), 0);
    let new = dir.path().join("secrets/anthropic-api-key");
    assert_eq!(std::fs::read_to_string(&new).unwrap(), "sk-made-up-new");
    assert_eq!(
        std::fs::read_to_string(&at.config).unwrap(),
        text.replace(&old.display().to_string(), &new.display().to_string())
    );
    assert_eq!(std::fs::read_to_string(&old).unwrap(), "sk-made-up-old");
    assert!(
        s.said.iter().any(|l| l.starts_with("Kept the old")),
        "{:?}",
        s.said
    );
    // A variable is the service's: another key under its name in this terminal is no reason to refuse Enter.
    let env = text.replace(&format!("file:{}", old.display()), "env:HOME");
    std::fs::write(&at.config, &env).unwrap();
    let mut s = script(&["", ""]);
    assert_eq!(mine::again(&args, &at, &mut s).unwrap(), 0);
    assert_eq!(std::fs::read_to_string(&at.config).unwrap(), env);
    // A provider that is busy says nothing of the key: Enter keeps it all the same, and what comes after is asked.
    let busy = text.replace(&base, &provider(&["529 Busy"]));
    std::fs::write(&at.config, &busy).unwrap();
    let mut s = script(&["", ""]);
    assert_eq!(mine::again(&args, &at, &mut s).unwrap(), 0);
    assert_eq!(std::fs::read_to_string(&at.config).unwrap(), busy);
    assert!(
        s.said.join("\n").contains("was not tried") && s.answers.is_empty(),
        "{:?}",
        s.said
    );
    // One in 1Password is changed there, and is neither read nor asked for here.
    let vault = "[secrets]\nanthropic_api_key = \"op://Work/Model/key\"\n";
    std::fs::write(&at.config, vault).unwrap();
    let mut s = script(&["", "n"]);
    assert_eq!(mine::again(&args, &at, &mut s).unwrap(), 0);
    assert!(
        s.said.join("\n").contains("change it there"),
        "{:?}",
        s.said
    );
    let now = std::fs::read_to_string(&at.config).unwrap();
    assert!(
        now.starts_with(vault) && now.contains("start = \"ask\""),
        "{now}"
    );
}

/// The unit that is installed says which settings, store and socket the Theseus here has: they are gone on with, unless another
/// config is named.
#[test]
fn what_the_installed_service_names_is_gone_on_with() {
    use super::service::Unit;
    use crate::self_setup::Named;
    let shown = "{ path=/usr/local/lib/theseus/0a1b2c3d/theseusd ; argv[]=/usr/local/lib/theseus/0a1b2c3d/theseusd --config \
                 /home/ana/my files/t.toml --state-dir /srv/t --op-token-file /home/ana/op ; ignore_errors=no ; pid=7 }";
    let unit = Unit::read(shown);
    assert!(unit.another_program().is_some());
    let own = "/home/ana/my files/t.toml";
    assert!(unit.starts(own) && !unit.starts("/etc/theseus/theseus.toml"));
    // What the unit gives its own settings goes before what a shell names; other settings get nothing of it.
    let flags = Named {
        socket: Some(Path::new("/shell/sock")),
        token_file: Some("/shell/op"),
        ..Named::default()
    };
    let of = unit.named(own, &flags);
    assert_eq!((of.socket, of.token_file), (None, Some("/home/ana/op")));
    assert_eq!(of.state_dir, Some(Path::new("/srv/t")));
    let of = unit.named("/srv/other.toml", &flags);
    assert_eq!((of.state_dir, of.token_file), (None, Some("/shell/op")));
    assert_eq!(of.socket, Some(Path::new("/shell/sock")));
    // A shell's store and socket that go with the settings it names are not for others.
    let flags = Named {
        config: Some("/srv/third.toml"),
        ..flags
    };
    assert_eq!(unit.named("/srv/other.toml", &flags).socket, None);
    // Written by hand, with `=`; and none at all.
    let by_hand = Unit::read("{ path=/x/theseusd ; argv[]=/x/theseusd --config=/c.toml ; }");
    assert_eq!(by_hand.config.as_deref(), Some("/c.toml"));
    let none = Unit::read("");
    assert_eq!(none, Unit::default());
    assert!(!none.starts("/x") && none.another_program().is_none());
}

/// The settings say where the bindings are and what else Theseus keeps.
#[test]
fn the_place_is_where_the_settings_say() {
    let dir = tempfile::tempdir().unwrap();
    let text = "[server]\nstate_dir = \"/srv/t\"\n\n[discord]\nbindings_file = \"who.toml\"\n\n[secrets]\n\
                anthropic_api_key = \"file:/x\"\n";
    std::fs::write(dir.path().join("theseus.toml"), text).unwrap();
    let args = InitArgs {
        dir: Some(dir.path().to_path_buf()),
        ..InitArgs::default()
    };
    let at = Place::of(
        &args,
        &crate::self_setup::Named::default(),
        &super::service::Unit::default(),
    )
    .unwrap();
    assert_eq!(at.bindings, Path::new("/srv/t/who.toml"));
    assert_eq!(at.dir, Path::new("/srv/t"));
}
