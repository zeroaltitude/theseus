//! `theseus init` (issues 121, 177): what it writes loads as a start loads it and names every secret by reference, never by value;
//! each of the two things Theseus needs is asked for, tried and kept before the next, and then what is worth adding; it can be left and gone on with; and
//! settings that are there are changed in what is answered and in nothing else.

use std::path::Path;

use theseus_core::config::needs;
use theseus_core::config_change::edit::{apply, Change};
use theseus_core::Config;

use super::{bindings_text, mine, new_settings, Ask, InitArgs, Place};

/// Invented.
const ANA: u64 = 900_000_000_000_000_101;

/// Scripted answers in turn, and what was asked and said.
#[derive(Default)]
struct Script {
    answers: Vec<String>,
    said: String,
}

impl Ask for Script {
    fn line(&mut self, q: &str) -> anyhow::Result<Option<String>> {
        self.say(q);
        Ok((!self.answers.is_empty()).then(|| self.answers.remove(0)))
    }
    fn say(&mut self, words: &str) {
        self.said.push_str(words);
        self.said.push('\n');
    }
}

/// Nothing is missing.
const NONE: [&str; 0] = [];

fn script(answers: &[&str]) -> Script {
    Script {
        answers: answers.iter().map(|a| (*a).to_string()).collect(),
        ..Script::default()
    }
}

/// The template a new setup starts from, as this machine can run it.
fn template() -> String {
    theseus_core::sandbox::new_install::this_host().0
}

/// The four makers behind one address: a key with "good" in it is taken ("closed" as well: a bot's switch is off), "poor" can't pay, "busy" gets no answer that says
/// anything, and any other is refused. Every key that was tried is kept.
struct Makers {
    base: String,
    tried: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}

impl Makers {
    fn start() -> Self {
        use std::io::{Read as _, Write as _};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let tried = std::sync::Arc::<std::sync::Mutex<Vec<String>>>::default();
        let seen = tried.clone();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let (mut s, mut got, mut b) = (s.unwrap(), Vec::new(), [0u8; 4096]);
                while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                    match s.read(&mut b) {
                        Ok(n) if n > 0 => got.extend_from_slice(&b[..n]),
                        _ => break,
                    }
                }
                let head = String::from_utf8_lossy(&got).into_owned();
                let key = (head.lines())
                    .find_map(|l| {
                        let (name, v) = l.split_once(": ")?;
                        let mine = ["x-api-key", "x-subscription-token", "authorization"];
                        mine.contains(&name).then(|| v.rsplit(' ').next().unwrap())
                    })
                    .unwrap_or_default();
                let status = match key {
                    k if k.contains("good") => "200 OK",
                    k if k.contains("poor") => "402 Payment Required",
                    k if k.contains("busy") => "529 Busy",
                    _ => "401 Unauthorized",
                };
                seen.lock().unwrap().push(key.to_string());
                let on = if key.contains("closed") { 0 } else { 1 << 19 };
                let body = format!("{{\"flags\": {on}}}");
                let _ = write!(
                    s,
                    "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        Self { base, tried }
    }

    /// Settings that ask them, and the flags for those the settings can't name.
    fn new_setup(&self, at: &Place) -> (InitArgs, String) {
        let text = new_settings(at, "x", &template()).unwrap();
        let there = |table: &str| {
            Change::Set(
                vec![table.into(), "api_base".into()],
                self.base.clone().into(),
            )
        };
        let text = apply(&text, &[there("model"), there("judge")]).unwrap();
        let args = InitArgs {
            search_base: Some(format!("{}/search", self.base)),
            rest_proxy: Some(self.base.replace("http://", "")),
            ..InitArgs::default()
        };
        (args, text)
    }

    fn tried(&self) -> Vec<String> {
        std::mem::take(&mut self.tried.lock().unwrap())
    }
}

fn place(dir: &tempfile::TempDir) -> Place {
    Place::at(dir.path().to_path_buf(), true)
}

fn read(at: &Path) -> String {
    std::fs::read_to_string(at).unwrap()
}

/// The person is known to the bot already.
fn bound(at: &Place) {
    std::fs::write(&at.bindings, bindings_text(ANA, "Ana Quill", "x")).unwrap();
}

/// New settings are the template as this machine can run it, without a key, a provider or a model that is for a key nobody gave;
/// they lack both things Theseus needs, and say so.
#[test]
fn new_settings_are_the_template_and_lack_both_needs() {
    let dir = tempfile::tempdir().unwrap();
    let with = "[sandbox]\ndefault = \"l1\"\n";
    let whole: toml::Table = template().parse().unwrap();
    let sandboxed = match whole.contains_key("sandbox") {
        true => template(),
        false => format!("{}\n{with}", template()),
    };
    let text = new_settings(&place(&dir), "x", &sandboxed).unwrap();
    let (cfg, _) = Config::parse(&text).unwrap();
    assert_eq!(needs::lacking(&cfg).len(), 2);
    let names: Vec<_> = cfg.secrets.keys().map(String::as_str).collect();
    assert_eq!(
        names,
        ["anthropic_api_key"],
        "and no key nobody gave is named"
    );
    assert_eq!(cfg.tools.projects_dir.as_deref(), Some("~/projects"));
    assert_eq!(cfg.places.owner, None);
    let written: toml::Table = text.parse().unwrap();
    assert_eq!(cfg.tasks.start, theseus_core::config::Start::Ask);
    assert!(
        !written.contains_key("providers") && !written.contains_key("tasks"),
        "{text}"
    );
    let profiles = written.get("profiles").and_then(|p| p.as_table());
    for (name, p) in profiles.into_iter().flatten() {
        assert!(p.get("provider").is_none(), "{name}: {text}");
    }
    let of = |t: &str| Config::parse(t).unwrap().0.sandbox;
    assert_eq!(of(&text), of(&sandboxed), "the sandbox is the template's");
    // At the daemon's own place nothing about where it lives is written; anywhere else it is.
    assert!(!text.contains("[server]"), "{text}");
    let other = Place::at(dir.path().to_path_buf(), false);
    let (cfg, _) = Config::parse(&new_settings(&other, "x", &sandboxed).unwrap()).unwrap();
    assert_eq!(cfg.server.state_dir, dir.path().display().to_string());
    // The three channels made in a trusted server are named side by side, commented (issue 122): the file loads
    // with the defaults, and loads the same with the block taken in.
    for key in [
        "forum_channel = \"theseus\"",
        "task_home = \"theseus-tasks\"",
        "notify_channel = \"theseus-notify\"",
    ] {
        assert!(text.contains(&format!("# {key}")), "{key}: {text}");
    }
    let taken_in = text
        .replace("# [discord]", "[discord]")
        .replace("# forum_channel", "forum_channel")
        .replace("# task_home", "task_home")
        .replace("# notify_channel", "notify_channel");
    let (on, _) = Config::parse(&taken_in).unwrap();
    let of = |c: &Config| {
        let d = &c.discord;
        [&d.forum_channel, &d.task_home, &d.notify_channel].map(String::clone)
    };
    assert_eq!(of(&on), of(&cfg));
}

/// Each of the two is said, with its page, tried as it is pasted, and in the settings before the next is asked for. A refused one
/// is asked for again; one can be left; what is missing is named, and the next run goes on from there.
#[test]
fn the_two_are_asked_for_tried_and_kept_and_then_the_rest_is_offered() {
    let (dir, makers) = (tempfile::tempdir().unwrap(), Makers::start());
    let at = place(&dir);
    let (args, new) = makers.new_setup(&at);
    let mut s = script(&["cut-off", "poor-key", "good-claude", ""]);
    let left = mine::asks(&args, &at, &new, &mut s).unwrap();
    assert_eq!(left, ["Jev"], "{}", s.said);
    for part in [
        "Theseus needs two things",
        "1 of 2: Claude,",
        "https://",
        "the key is not taken. Copy it again",
        "nothing to pay with",
        "Claude works.",
        "2 of 2: Jev,",
    ] {
        assert!(s.said.contains(part), "{part}: {}", s.said);
    }
    assert!(
        !s.said.contains("Worth adding"),
        "not before what it needs: {}",
        s.said
    );
    assert!(
        !s.said.contains("may it start by itself"),
        "not before both are there: {}",
        s.said
    );
    // The one without credit was kept as it was given, and the one that works has a file of its own.
    assert_eq!(
        read(&dir.path().join("secrets/anthropic-api-key")),
        "poor-key"
    );
    let (_, cfg) = super::loaded(&at.config).unwrap();
    let file = cfg.secrets["anthropic_api_key"]
        .strip_prefix("file:")
        .unwrap();
    let file = Path::new(file).to_path_buf();
    assert_eq!(read(&file), "good-claude");
    use std::os::unix::fs::PermissionsExt as _;
    for f in [&file, &at.config] {
        assert_eq!(
            std::fs::metadata(f).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let lacks: Vec<_> = needs::lacking(&cfg).iter().map(|l| l.need.name).collect();
    assert_eq!(lacks, ["Jev"]);
    // Gone on with: what works is not asked for again.
    for key in ["cut-off", "poor-key", "good-"] {
        assert!(!s.said.contains(key), "{key} was said back: {}", s.said);
    }
    bound(&at);
    makers.tried();
    let before = read(&at.config);
    let mut s = script(&["good-jev", "good-search", "good-bot", "y"]);
    assert_eq!(
        mine::asks(&args, &at, "", &mut s).unwrap(),
        NONE,
        "{}",
        s.said
    );
    assert!(
        s.answers.is_empty()
            && s.said.contains("Claude works.")
            && s.said
                .contains("Worth adding, now or later:\n  Web search,")
            && s.said.contains("Worth adding: Discord,"),
        "{}",
        s.said
    );
    let text = read(&at.config);
    assert!(text.contains("start = \"auto\""), "{text}");
    let (cfg, _) = Config::parse(&text).unwrap();
    assert!(
        needs::lacking(&cfg).is_empty() && cfg.secrets["discord_bot_token"].starts_with("file:")
    );
    let bot = dir.path().join("secrets/discord-bot-token");
    let mode = |f: &Path| std::fs::metadata(f).unwrap().permissions().mode() & 0o777;
    assert_eq!((read(&bot).as_str(), mode(&bot)), ("good-bot", 0o600));
    let kept: Vec<_> = (std::fs::read_dir(dir.path()).unwrap())
        .map(|f| f.unwrap().path())
        .filter(|f| f.to_string_lossy().contains(".bak-"))
        .collect();
    assert_eq!(kept.len(), 1, "the settings as they were are kept once");
    assert_eq!(read(&kept[0]), before);
    // One that is there and good is replaced by a flag, and a flag that is refused is no success.
    let by_flag = |file: &str, key: &str| {
        super::write_private(&dir.path().join(file), key).unwrap();
        InitArgs {
            jev_key: Some(format!("file:{}", dir.path().join(file).display())),
            ..args.clone()
        }
    };
    let bad = by_flag("bad", "refused");
    let left = mine::asks(&bad, &at, "", &mut Script::default()).unwrap();
    assert_eq!((left, read(&at.config)), (vec!["Jev"], text.clone()));
    let good = by_flag("other", "good-other");
    let left = mine::asks(&good, &at, "", &mut Script::default()).unwrap();
    assert_eq!(left, NONE);
    assert!(read(&at.config).contains(&dir.path().join("other").display().to_string()));
    // A key is never said back, and never in the settings.
    for key in ["cut-off", "poor-key", "good-"] {
        assert!(!s.said.contains(key) && !text.contains(key), "{key}");
    }
}

/// With everything there, each is offered to be changed: Enter keeps it, and nothing that is not answered is touched, to the letter. One
/// that could not be tried does not take the place of one that is there.
#[test]
fn the_persons_part_again_changes_what_is_answered_and_nothing_else() {
    let (dir, makers) = (tempfile::tempdir().unwrap(), Makers::start());
    let at = place(&dir);
    bound(&at);
    let key = |name: &str| {
        let f = dir.path().join(name);
        super::write_private(&f, "good-old").unwrap();
        f.display().to_string()
    };
    let text = format!(
        "# my own words\n[model]\napi_base = \"{0}\" # and here\n\n[judge]\napi_base = \"{0}\"\n\n[tasks]\nstart = \"auto\"\n\n\
         [secrets]\nanthropic_api_key = \"file:{1}\"\nbrave_api_key = \"file:{2}\"\njev_api_key = \"env:MADE_UP\"\n\
         discord_bot_token = \"op://Work/Bot/token\"\n",
        makers.base,
        key("mine"),
        key("mine2")
    );
    std::fs::write(&at.config, &text).unwrap();
    // Looked at as a plan does: the 1Password of whoever runs this test is not asked.
    let args = InitArgs {
        plan: true,
        ..makers.new_setup(&at).0
    };
    let mut s = script(&["", "", "", ""]);
    assert_eq!(
        mine::asks(&args, &at, "", &mut s).unwrap(),
        NONE,
        "{}",
        s.said
    );
    assert_eq!(read(&at.config), text);
    assert!(s.answers.is_empty(), "it asked for less: {}", s.said);
    for part in [
        "Claude works.",
        "Your settings have it checked, and used, at http://127.0.0.1",
        "it is for Theseus's service to read, from env:MADE_UP",
        "it is for Theseus's service to read, from op://Work/Bot/token",
    ] {
        assert!(s.said.contains(part), "{part}: {}", s.said);
    }
    let mut s = script(&["good-new", "busy-new", "", "", ""]);
    mine::asks(&args, &at, "", &mut s).unwrap();
    assert!(
        s.said
            .contains("Put it in the place of the one that is there all the same?"),
        "{}",
        s.said
    );
    let new = dir.path().join("secrets/anthropic-api-key");
    assert_eq!(read(&new), "good-new");
    let old = dir.path().join("mine").display().to_string();
    let changed = text.replace(&format!("{old}\""), &format!("{}\"", new.display()));
    assert_eq!(read(&at.config), changed);
    assert_eq!(read(&dir.path().join("mine")), "good-old");
    assert!(s.said.contains("Kept the old"), "{}", s.said);
}

/// A maker who is down, or a place this terminal can't read, keeps nobody from going on; and what is typed after a slip is not said back.
#[test]
fn a_maker_who_is_down_keeps_nobody_from_going_on() {
    let (dir, makers) = (tempfile::tempdir().unwrap(), Makers::start());
    let at = place(&dir);
    bound(&at);
    let (args, new) = makers.new_setup(&at);
    let mut s = script(&[
        "busy-claude",
        "good-jev",
        "env:se-cret",
        "env:bsk_a_slip",
        "n",
        "env:MADE_UP_SEARCH",
        "y",
        "good-bot",
    ]);
    let left = mine::asks(&args, &at, &new, &mut s).unwrap();
    assert!(left.is_empty(), "{left:?} {}", s.said);
    assert!(
        s.said
            .contains("could not be seen just now: it answered 529"),
        "{}",
        s.said
    );
    assert!(
        s.said.contains("That names no place") && !s.said.contains("se-cret"),
        "{}",
        s.said
    );
    let (_, cfg) = super::loaded(&at.config).unwrap();
    assert_eq!(cfg.secrets["brave_api_key"], "env:MADE_UP_SEARCH");

    // The server's own name is asked for last, once it works (375): Enter leaves it, and one that can't be is asked for again.
    let asks = |args: &InitArgs, answers: &[&str]| {
        let mut s = script(answers);
        let left = mine::asks(args, &at, "", &mut s).map(|l| l.len());
        let (_, cfg) = super::loaded(&at.config).unwrap();
        (left.map_err(|e| e.to_string()), cfg.server.name, s.said)
    };
    let (left, name, said) = asks(&args, &["", "", "", "", "", ""]);
    assert_eq!((left, name), (Ok(0), None), "{said}");
    assert!(said.contains("What is this one called"), "{said}");
    let (_, name, said) = asks(&args, &["", "", "", "", "Hal!", "Halcyon"]);
    assert_eq!(name.as_deref(), Some("Halcyon"), "{said}");
    assert!(said.contains("can't be it"), "{said}");
    let (_, name, said) = asks(&args, &[]);
    assert_eq!(name.as_deref(), Some("Halcyon"));
    assert!(!said.contains("What is this one called"), "{said}");
    let by_flag = |n: &str| InitArgs {
        server_name: Some(n.into()),
        ..args.clone()
    };
    assert_eq!(
        asks(&by_flag("Sea Lantern"), &[]).1.as_deref(),
        Some("Sea Lantern")
    );
    assert!(asks(&by_flag("-"), &[])
        .0
        .unwrap_err()
        .contains("--server-name"));
}

/// A key that is known and can't be used yet is not to be pasted again: Enter tries it, and leaving keeps it.
#[test]
fn a_key_that_waits_for_its_page_is_held() {
    let (dir, makers) = (tempfile::tempdir().unwrap(), Makers::start());
    let at = place(&dir);
    let (args, new) = makers.new_setup(&at);
    let mut s = script(&["good-claude", "poor-jev", "", ""]);
    let left = mine::asks(&args, &at, &new, &mut s).unwrap();
    assert_eq!(left, ["Jev"], "{}", s.said);
    assert!(
        s.said.contains("Press Enter when that is done"),
        "{}",
        s.said
    );
    let tried = makers.tried();
    assert_eq!(
        tried.iter().filter(|k| *k == "poor-jev").count(),
        3,
        "{tried:?}"
    );
    let (_, cfg) = super::loaded(&at.config).unwrap();
    assert!(needs::lacking(&cfg).is_empty(), "it is kept");
    // The next run has them, and asks for no paste.
    std::fs::write(dir.path().join("secrets/jev-api-key"), "good-by-now").unwrap();
    // A bot with a switch off is held the same way; it is an addition, and nothing waits for it.
    let mut s = script(&["", "", "discord", "good-closed", "", ""]);
    assert_eq!(
        mine::asks(&args, &at, "", &mut s).unwrap(),
        NONE,
        "{}",
        s.said
    );
    for part in [
        "Jev works.",
        "Message Content Intent is off",
        "Discord is not there yet, and nothing waits for it",
    ] {
        assert!(s.said.contains(part), "{part}: {}", s.said);
    }
    assert!(
        !s.said.contains("What should Theseus call you"),
        "{}",
        s.said
    );
}

/// Settings that turn a part off are asked about, never changed unasked; and settings with no line for the model's key, which do not
/// load, are what the setup is for.
#[test]
fn a_part_that_is_turned_off_is_asked_about_and_a_lost_line_is_asked_for() {
    let (dir, makers) = (tempfile::tempdir().unwrap(), Makers::start());
    let at = place(&dir);
    bound(&at);
    let text = format!(
        "[model]\napi_base = \"{0}\"\n\n[judge]\napi_base = \"{0}\"\n\n[discord]\nenabled = false\n\n[secrets]\n\
         brave_api_key = \"env:B\"\njev_api_key = \"env:J\"\ndiscord_bot_token = \"env:D\"\n",
        makers.base
    );
    std::fs::write(&at.config, &text).unwrap();
    assert!(Config::parse(&text).is_err());
    let (args, _) = makers.new_setup(&at);
    let mut s = script(&["good-claude", "n"]);
    assert_eq!(
        mine::asks(&args, &at, "", &mut s).unwrap(),
        NONE,
        "{}",
        s.said
    );
    assert!(read(&at.config).contains("enabled = false"));
    let mut s = script(&["", "", "", "y"]);
    assert_eq!(
        mine::asks(&args, &at, "", &mut s).unwrap(),
        NONE,
        "{}",
        s.said
    );
    let now = read(&at.config);
    assert!(
        !now.contains("enabled = false") && now.contains("env:D"),
        "{now}"
    );
}

/// Two keys are enough: three questions with the one list of additions, where one Enter goes on. The same command adds one later.
#[test]
fn two_keys_are_enough_and_one_enter_leaves_the_rest_out() {
    let (dir, makers) = (tempfile::tempdir().unwrap(), Makers::start());
    let at = place(&dir);
    let (args, new) = makers.new_setup(&at);
    let mut s = script(&["good-claude", "good-jev", "", "n"]);
    let left = mine::asks(&args, &at, &new, &mut s).unwrap();
    assert_eq!(left, NONE, "{}", s.said);
    assert!(s.answers.is_empty(), "{}", s.said);
    let named = at.named();
    let flags = crate::init::steps::Named {
        config: Some(&named),
        ..Default::default()
    };
    assert_eq!(super::lacks(&flags), None);
    let loads = || super::loaded(&at.config).unwrap().1;
    assert_eq!(needs::not_added(&loads()), ["Web search", "Discord"]);
    let text = read(&at.config);
    assert!(
        !text.contains("enabled"),
        "nothing is written of them: {text}"
    );
    // Discord alone: by its name.
    bound(&at);
    let mut s = script(&["", "", "discord", "good-bot"]);
    assert_eq!(mine::asks(&args, &at, "", &mut s).unwrap(), NONE);
    assert_eq!(needs::not_added(&loads()), ["Web search"], "{}", s.said);
    let mut s = script(&["", "", "good-search", ""]);
    assert_eq!(mine::asks(&args, &at, "", &mut s).unwrap(), NONE);
    assert!(needs::not_added(&loads()).is_empty(), "{}", s.said);
}

/// An older Theseus's ceiling reads as Jev turned off, and there may be no line that says so. A yes takes out what does it.
#[test]
fn an_old_ceiling_that_turns_jev_off_is_taken_out_on_a_yes() {
    for (lines, says) in [
        ("max_mode = \"shadow\"\n", "([judge] max_mode = \"shadow\")"),
        (
            "enabled = false\nmax_mode = \"off\"\n",
            "([judge] enabled = false, max_mode = \"off\")",
        ),
    ] {
        let (dir, makers) = (tempfile::tempdir().unwrap(), Makers::start());
        let at = place(&dir);
        bound(&at);
        let text = format!(
            "[model]\napi_base = \"{0}\"\n\n[judge]\napi_base = \"{0}\"\n{lines}\n[tasks]\nstart = \"ask\"\n\n[secrets]\n\
             anthropic_api_key = \"env:A\"\nbrave_api_key = \"env:B\"\njev_api_key = \"env:J\"\ndiscord_bot_token = \"env:D\"\n",
            makers.base
        );
        std::fs::write(&at.config, &text).unwrap();
        assert!(!Config::parse(&text).unwrap().0.judge.wanted);
        let (args, _) = makers.new_setup(&at);
        let mut s = script(&["y"]);
        let left = mine::asks(&args, &at, "", &mut s).unwrap();
        assert!(s.said.contains(says), "{}", s.said);
        assert_eq!(left, NONE, "{}", s.said);
        let now = read(&at.config);
        assert!(Config::parse(&now).unwrap().0.judge.wanted, "{now}");
        assert!(
            !now.contains("max_mode") && !now.contains("enabled"),
            "{now}"
        );
    }
}

/// Three that are refused leave nothing behind, and a file that can't be read is no place for a key.
#[test]
fn what_is_refused_is_not_kept() {
    let (dir, makers) = (tempfile::tempdir().unwrap(), Makers::start());
    let at = place(&dir);
    let (args, new) = makers.new_setup(&at);
    let open = dir.path().join("open");
    std::fs::write(&open, "good-but-open").unwrap();
    std::fs::set_permissions(&open, std::os::unix::fs::PermissionsExt::from_mode(0o644)).unwrap();
    let open = format!("file:{}", open.display());
    let mut s = script(&["a-bad", "b-bad", "c-bad", &open, "", "", ""]);
    let left = mine::asks(&args, &at, &new, &mut s).unwrap();
    assert_eq!(left.len(), 2, "{}", s.said);
    assert!(s.said.contains("chmod 600"), "{}", s.said);
    assert!(!at.config.exists() && !dir.path().join("secrets").exists());
}

/// Run again on a bad day: a maker who is busy says nothing of the key that is there, and a variable that this terminal has too, under
/// the name of the service's, says nothing of that one. Enter keeps both.
#[test]
fn enter_keeps_what_could_not_be_seen_to_work() {
    let (dir, makers) = (tempfile::tempdir().unwrap(), Makers::start());
    let at = place(&dir);
    bound(&at);
    let (args, new) = makers.new_setup(&at);
    let busy = dir.path().join("busy");
    super::write_private(&busy, "busy-now").unwrap();
    let set = |name: &str, to: String| Change::Set(vec!["secrets".into(), name.into()], to.into());
    let text = apply(
        &new,
        &[
            set("anthropic_api_key", format!("file:{}", busy.display())),
            set("brave_api_key", "env:HOME".into()),
            set("jev_api_key", "env:HOME".into()),
            set("discord_bot_token", "env:HOME".into()),
        ],
    )
    .unwrap();
    std::fs::write(&at.config, &text).unwrap();
    let mut s = script(&["", "", "", "", ""]);
    assert_eq!(
        mine::asks(&args, &at, "", &mut s).unwrap(),
        NONE,
        "{}",
        s.said
    );
    assert!(s.said.contains("could not be seen just now"), "{}", s.said);
    assert_eq!(
        makers.tried(),
        ["busy-now"],
        "and what this terminal has is not sent"
    );
    let now = read(&at.config);
    assert!(
        now.starts_with(&text) && now.contains("start = \"ask\""),
        "{now}"
    );
}

/// A flag names a key by a reference, and is never given the key itself.
#[test]
fn a_flag_takes_a_reference_and_never_a_key() {
    let (dir, makers) = (tempfile::tempdir().unwrap(), Makers::start());
    let at = place(&dir);
    bound(&at);
    let (args, new) = makers.new_setup(&at);
    let raw = InitArgs {
        jev_key: Some("good-jev".into()),
        ..args.clone()
    };
    let e = mine::asks(&raw, &at, &new, &mut Script::default())
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("--jev-key names a key by a reference") && !e.contains("good-jev"),
        "{e}"
    );
    let named = InitArgs {
        model_key: Some("env:A".into()),
        search_key: Some("env:B".into()),
        jev_key: Some("env:C".into()),
        token: Some("env:D".into()),
        ..args
    };
    assert_eq!(
        mine::asks(&named, &at, &new, &mut Script::default()).unwrap(),
        NONE
    );
    let (_, cfg) = super::loaded(&at.config).unwrap();
    assert_eq!(
        (cfg.secrets["jev_api_key"].as_str(), makers.tried().len()),
        ("env:C", 0)
    );
}

/// The unit that is installed says which settings, store and socket the Theseus here has: they are gone on with, unless another
/// config is named.
#[test]
fn what_the_installed_service_names_is_gone_on_with() {
    use super::service::Unit;
    use crate::init::steps::Named;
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
        &crate::init::steps::Named::default(),
        &super::service::Unit::default(),
    )
    .unwrap();
    assert_eq!(at.bindings, Path::new("/srv/t/who.toml"));
    assert_eq!(at.dir, Path::new("/srv/t"));
}
