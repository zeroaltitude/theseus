//! `theseus init` end to end (issue 121): the daemon's binary, a scratch directory and a stand-in for Discord. The
//! terminal shows a code once the bot is ready; the person who sends it in a direct message is bound as the owner; the
//! files load and hold no secret's value; a setup that lacks a key says which and is gone on with. Never the live config, its
//! bindings or the bot.

use std::io::{BufRead as _, BufReader};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use theseus_sim::fake_discord::{FakeDiscord, Typed};

/// Invented.
const ANA: u64 = 900_000_000_000_000_101;

fn init(
    dir: &std::path::Path,
    fake: &FakeDiscord,
    url: &str,
    extra: &[&str],
) -> std::process::Child {
    // A stand-in for a systemd that knows no service: this machine's own is not asked.
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let systemctl = bin.join("systemctl");
    std::fs::write(
        &systemctl,
        "#!/bin/sh\ncase \"$*\" in *is-active*) exit 3 ;; esac\n",
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(&systemctl, std::fs::Permissions::from_mode(0o755)).unwrap();
    Command::new(env!("CARGO_BIN_EXE_theseusd"))
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("HOME", dir)
        .env_remove("THESEUS_CONFIG")
        .env_remove("THESEUS_SOCKET")
        .env_remove("THESEUS_STATE_DIR")
        .env_remove("OP_SERVICE_ACCOUNT_TOKEN")
        .args(["init", "--yes", "--dir"])
        .arg(dir.join("state"))
        .arg("--token")
        .arg(format!("file:{}", dir.join("tok").display()))
        .args(["--name", "Ana Quill", "--pair-secs", "30"])
        .args(["--model-key", "env:THESEUS_INIT_TEST_UNSET"])
        .args(["--search-key", "env:THESEUS_INIT_TEST_UNSET"])
        .args(["--gateway-proxy", url, "--rest-proxy", &fake.addr])
        .args(extra)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

#[test]
fn the_person_who_sends_the_code_is_bound_and_the_files_load() {
    let dir = tempfile::tempdir().unwrap();
    let tok = dir.path().join("tok");
    std::fs::write(&tok, "fake-bot-token-value\n").unwrap();
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(&tok, std::fs::Permissions::from_mode(0o600)).unwrap();
    let fake = FakeDiscord::start();
    let url = fake.serve_gateway("127.0.0.1:0").unwrap();
    let mut child = init(dir.path(), &fake, &url, &[]);
    let mut out = BufReader::new(child.stdout.take().unwrap());
    // The code, once the bot is ready: an indented line `XXXX-XXXX`.
    let t0 = Instant::now();
    let code = loop {
        let mut line = String::new();
        assert!(
            out.read_line(&mut line).unwrap() > 0,
            "init ended before showing a code"
        );
        let l = line.trim();
        if l.len() == 9 && l.as_bytes()[4] == b'-' && line.starts_with("    ") {
            break l.to_string();
        }
        assert!(t0.elapsed() < Duration::from_secs(30), "no code shown");
    };
    fake.say(&Typed {
        user: ANA,
        name: "ana",
        channel: None,
        content: &code,
        file: None,
    })
    .unwrap();
    let mut rest = String::new();
    std::io::Read::read_to_string(&mut out, &mut rest).unwrap();
    let status = child.wait().unwrap();
    // The key for Jev was not given: that is said, what was given is kept, and nothing is offered or started.
    assert_eq!(status.code(), Some(3), "{rest}");
    assert!(rest.contains("Still missing: Jev."), "{rest}");
    assert!(
        rest.contains(&format!("Paired with ana ({ANA}).")),
        "{rest}"
    );
    assert!(
        !rest.contains("Not installed.") && !rest.contains("language servers"),
        "{rest}"
    );
    let state = dir.path().join("state");
    let config = std::fs::read_to_string(state.join("theseus.toml")).unwrap();
    let bindings = std::fs::read_to_string(state.join("bindings.toml")).unwrap();
    // Loads as a start loads it, owner filled from the pairing, and no secret's value anywhere.
    let (cfg, _) = theseus_core::Config::parse(&config).unwrap();
    assert_eq!(cfg.places.owner, Some(vec![format!("discord:{ANA}")]));
    assert!(cfg.secrets["discord_bot_token"].starts_with("file:"));
    let b = theseus_discord::bindings::Bindings::parse(&bindings).unwrap();
    assert_eq!(b.dm.len(), 1);
    assert_eq!(b.dm[0].user, ANA.to_string());
    assert_eq!(b.dm[0].name.as_deref(), Some("Ana Quill"));
    for text in [&config, &bindings, &rest] {
        assert!(
            !text.contains("fake-bot-token-value"),
            "a secret's value was written or shown"
        );
    }
    // The bot said so in the DM.
    assert!(fake
        .messages(ANA + 1)
        .iter()
        .any(|m| m.content.starts_with("Paired")));

    // Gone on with: the bot does not connect again, and with the last key there, the rest is offered.
    let before = fake.gateway_state().unwrap().identifies;
    let again = init(
        dir.path(),
        &fake,
        &url,
        &["--jev-key", "env:THESEUS_INIT_TEST_UNSET"],
    )
    .wait_with_output()
    .unwrap();
    let said = String::from_utf8_lossy(&again.stdout);
    assert_eq!(again.status.code(), Some(0), "{said}");
    assert!(said.contains("Not installed."), "{said}");
    assert!(
        said.contains("Code questions are better with language servers")
            && said.contains("`theseus lsp setup`"),
        "{said}"
    );
    let now = std::fs::read_to_string(state.join("theseus.toml")).unwrap();
    let line = "jev_api_key = \"env:THESEUS_INIT_TEST_UNSET\"\n";
    assert_eq!(now.replace(line, ""), config);
    assert_eq!(fake.gateway_state().unwrap().identifies, before);
}
