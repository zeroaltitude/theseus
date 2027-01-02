//! A Theseus with the two keys it needs and nothing else: the real daemon, not started as a scratch one, from an empty state, with
//! no word of Discord or web search in its settings. It starts and works in full; a question is answered in the terminal; what would
//! go to the owner's direct messages is told in Notices, which the terminal and the page show; and no search is offered.

mod common;

use std::time::{Duration, Instant};

use common::model::FakeModel;
use common::{table, Served};
use serde_json::{json, Value};

/// One with the two keys, and no word of anything else.
fn start(model: &FakeModel, jev: &str) -> Served {
    let key = std::cell::OnceCell::new();
    let write_key = |dir: &std::path::Path| {
        use std::os::unix::fs::PermissionsExt as _;
        let at = dir.join("key");
        std::fs::write(&at, "test-not-a-key").unwrap();
        std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o600)).unwrap();
        key.set(format!("file:{}", at.display())).unwrap();
    };
    let settings = |t: &mut toml::Table| {
        table(t, "model").insert("api_base".into(), model.base.clone().into());
        let judge = table(t, "judge");
        judge.insert("enabled".into(), true.into());
        judge.insert("api_base".into(), jev.into());
        table(t, "policy").insert("enforcement".into(), "approve".into());
        let secrets = table(t, "secrets");
        secrets.remove("discord_bot_token");
        secrets.remove("brave_api_key");
        for name in ["anthropic_api_key", "jev_api_key"] {
            secrets.insert(name.into(), key.get().unwrap().clone().into());
        }
        // As a file that says nothing of it.
        table(t, "discord").remove("enabled");
    };
    Served::start_with(write_key, settings, |c| {
        c.env_remove("THESEUS_SCRATCH");
    })
}

fn theseus(d: &Served, args: &[&str]) -> (bool, String) {
    let out = std::process::Command::new(common::cli_bin())
        .arg("--socket")
        .arg(d.path("sock"))
        .args(args)
        .env("XDG_STATE_HOME", d.path("xdg-state"))
        .env_remove("THESEUS_SESSION")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).into_owned();
    (out.status.success(), said)
}

fn until<T>(d: &Served, what: &str, mut found: impl FnMut() -> Option<T>) -> T {
    let t0 = Instant::now();
    loop {
        if let Some(v) = found() {
            return v;
        }
        assert!(t0.elapsed().as_secs() < 30, "{what}:\n{}", d.log());
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn it_works_in_the_terminal_and_on_the_page_alone() {
    let model = FakeModel::start(|prompt| match prompt.starts_with("write") {
        true => vec![(
            "fs_write",
            json!({"path": "written.txt", "content": "approved\n"}),
        )],
        false => vec![],
    });
    let jev = theseus_judge::fake::FakeJev::start().unwrap();
    let d = start(&model, &jev.base());
    let health = d.call("health", Value::Null).unwrap();
    let line = health["features"]["line"].as_str().unwrap_or_default();
    assert!(!line.contains("NOT SET UP"), "{line}");
    assert!(line.contains("not set up: Web search, Discord"), "{line}");
    let (_, shown) = theseus(&d, &["health"]);
    let named = shown
        .lines()
        .filter(|l| l.to_lowercase().contains("discord"));
    assert_eq!(named.count(), 1, "one quiet line: {shown}");
    assert!(
        !shown.contains("brave"),
        "nothing of a key nobody gave: {shown}"
    );

    // One turn.
    let (good, said) = theseus(&d, &["ask", "--plain", "Are you awake?"]);
    assert!(good && !said.contains("not set up"), "{said}\n{}", d.log());

    // No search is offered, and nothing said of one; an address is still read.
    let sent = model.requests().last().unwrap().to_string();
    assert!(!sent.contains("web_search") && !sent.contains("search the web"));
    assert!(sent.contains("http_fetch") && sent.contains("You are not on Discord"));

    // One call that waits, answered in the terminal.
    let open = d.call("session.open", json!({"label": "tide"})).unwrap();
    let sid = open["session_id"].as_str().unwrap().to_string();
    let p = json!({"session_id": sid, "input": "write it down"});
    d.call("turn.submit", p).unwrap();
    let id = until(&d, "a question", || {
        let all = d.call("confirm.list", json!({})).ok()?;
        let first = all["confirms"].as_array()?.first()?.clone();
        first["correlation_id"].as_str().map(String::from)
    });
    assert!(!d.path("projects/written.txt").exists());
    let (good, said) = theseus(&d, &["answer", &id, "approve", "--no-wait"]);
    assert!(good, "{said}\n{}", d.log());
    until(&d, "the call has run", || {
        d.path("projects/written.txt").exists().then_some(())
    });

    // One notice: a reminder, which goes to his direct messages elsewhere.
    let (good, said) = theseus(&d, &["remind", "in 1s", "The ferry leaves."]);
    assert!(good, "{said}");
    let text = until(&d, "the notice", || {
        let all = d.call("session.list", json!({})).ok()?;
        let all = all["sessions"].as_array()?.clone();
        let notices = all.iter().find(|s| s["label"] == "Notices")?;
        let p = json!({"session_id": notices["session_id"], "n": 20});
        let h = d.call("session.history", p).ok()?;
        let said = h["nodes"].as_array()?.last()?["text"].as_str()?.to_string();
        said.contains("The ferry leaves.").then_some(said)
    });
    assert!(
        text.contains("theseus answer ") && text.contains(" done"),
        "{text}"
    );

    // His next word there is his; what stands before it is not.
    let notices = until(&d, "Notices", || {
        let all = d.call("session.list", json!({})).ok()?;
        let all = all["sessions"].as_array()?.clone();
        let it = all.iter().find(|s| s["label"] == "Notices")?;
        it["session_id"].as_str().map(String::from)
    });
    let p = json!({"session_id": notices, "input": "thanks, I saw it"});
    d.call("turn.submit", p).unwrap();
    let sent = until(&d, "the turn in Notices", || {
        let last = model.requests().last()?.to_string();
        last.contains("thanks, I saw it").then_some(last)
    });
    let told = sent.find("The owner did not write it").expect(&sent);
    assert!(told < sent.find("thanks, I saw it").unwrap());

    // Nothing is left waiting for a Discord that is not there.
    until(&d, "the outbox is empty", || {
        let h = d.call("health", Value::Null).ok()?;
        let all = h["bindings"].as_array()?;
        let b = all.iter().find(|b| b["kind"] == "discord")?;
        (b["outbox"]["pending"].as_u64().unwrap_or(0) == 0).then_some(())
    });
}
