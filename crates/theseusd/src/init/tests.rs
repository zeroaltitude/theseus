//! `theseus init`'s files (issue 121): what it writes loads as a start loads it, names every secret by reference and
//! never by value, fills the owner's identity everywhere from one answer, never replaces a file without saying so, and
//! its check says what is missing and how to fix it.

use std::path::Path;

use super::{
    bindings_text, check, config_text, may_replace, token_reference, Answers, Ask, InitArgs,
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
        token: format!("file:{}/secrets/discord-bot-token", dir.display()),
        model_key: "env:THESEUS_INIT_TEST_KEY_UNSET".into(),
        name: "Ana Quill".into(),
        user: ANA,
    }
}

#[test]
fn the_files_load_name_secrets_by_reference_and_fill_the_owner_from_one_answer() {
    let dir = tempfile::tempdir().unwrap();
    let a = answers(dir.path(), false);
    let config = config_text(&a, "2026-12-13 00:00 UTC");
    let (cfg, _) = theseus_core::Config::parse(&config).unwrap();
    assert_eq!(cfg.secrets["discord_bot_token"], a.token);
    assert_eq!(cfg.secrets["anthropic_api_key"], a.model_key);
    assert_eq!(cfg.places.owner, Some(vec![format!("discord:{ANA}")]));
    assert_eq!(cfg.server.state_dir, dir.path().display().to_string());
    let bindings = bindings_text(&a, "2026-12-13 00:00 UTC");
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
    let home = config_text(&answers(dir.path(), true), "x");
    assert!(!home.contains("[server]"), "{home}");
}

#[test]
fn a_pasted_token_goes_to_a_private_file_and_a_flag_never_takes_a_value() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Script {
        answers: vec![Some("MTIz.fake-token-value".into())],
        ..Script::default()
    };
    let r = token_reference(&InitArgs::default(), dir.path(), &mut s).unwrap();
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
        token_reference(&args, dir.path(), &mut none).unwrap(),
        "env:DISCORD_TOKEN"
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
    let (config, bindings) = (
        dir.path().join("theseus.toml"),
        dir.path().join("bindings.toml"),
    );
    std::fs::write(&config, config_text(&a, "x")).unwrap();
    std::fs::write(&bindings, bindings_text(&a, "x")).unwrap();
    let c = check(&config, &bindings);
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
