//! The two things Theseus needs (issue 177), with the real daemon, not started as a scratch one: where its settings lack one it runs and
//! answers nothing but which, and how that is mended; where both are named it works, though neither addition does.

mod common;

use common::model::FakeModel;
use common::{table, Served};

/// A daemon that is no scratch one, of settings with a model's key that works, and `tweak`.
fn ordinary(model: &FakeModel, tweak: impl FnOnce(&mut toml::Table)) -> Served {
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
        let key = key.get().unwrap().clone();
        table(t, "secrets").insert("anthropic_api_key".into(), key.into());
        tweak(t);
    };
    Served::start_with(write_key, settings, |c| {
        c.env_remove("THESEUS_SCRATCH");
    })
}

/// What `theseus ask` says and its exit.
fn ask(d: &Served) -> (bool, String) {
    let out = std::process::Command::new(common::cli_bin())
        .arg("--socket")
        .arg(d.path("sock"))
        .args(["ask", "--plain", "Are you awake?"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let said = [out.stdout, out.stderr].concat();
    (
        out.status.success(),
        String::from_utf8_lossy(&said).into_owned(),
    )
}

#[test]
fn a_theseus_that_lacks_one_runs_and_says_which_instead_of_an_answer() {
    let model = FakeModel::start(|_| vec![]);
    // The test's own settings turn Jev off, as only a scratch one may. An addition that is not there is not named.
    let d = ordinary(&model, |t| {
        table(t, "secrets").remove("brave_api_key");
    });
    let (good, said) = ask(&d);
    assert!(!good, "{said}");
    for part in [
        "Theseus is not set up",
        "[judge] turns it off (enabled = false",
        "init --keys",
        "systemctl --user restart theseusd",
    ] {
        assert!(said.contains(part), "{part}: {said}\n{}", d.log());
    }
    for addition in ["Discord", "brave", "Web search"] {
        assert!(!said.contains(addition), "{said}");
    }
    assert!(model.requests().is_empty(), "a model was asked");
    let health = d.call("health", serde_json::Value::Null).unwrap();
    let line = health["features"]["line"].as_str().unwrap();
    assert!(line.contains("NOT SET UP"), "{line}");
}

/// A key that works is not spent from while another is lacking: Jev is asked nothing, though its warm-up after a start would ask.
#[test]
fn a_theseus_that_lacks_one_asks_jev_nothing() {
    let model = FakeModel::start(|_| vec![]);
    let jev = theseus_judge::fake::FakeJev::start().unwrap();
    let start = |whole: bool| {
        ordinary(&model, |t| {
            let judge = table(t, "judge");
            judge.insert("enabled".into(), true.into());
            judge.insert("api_base".into(), jev.base().into());
            let defer = table(table(t, "tools"), "defer");
            defer.insert("enabled".into(), true.into());
            let discord = table(t, "discord");
            discord.insert("enabled".into(), true.into());
            discord.insert("rest_proxy".into(), "127.0.0.1:9".into());
            discord.insert("gateway_proxy".into(), "ws://127.0.0.1:9".into());
            let secrets = table(t, "secrets");
            let key = secrets["anthropic_api_key"].clone();
            secrets.insert("jev_api_key".into(), key);
            if !whole {
                secrets.insert(
                    "anthropic_api_key".into(),
                    "op://<vault>/<item>/<field>".into(),
                );
            }
        })
    };
    let d = start(false);
    let (good, said) = ask(&d);
    assert!(
        !good && said.contains("anthropic_api_key under [secrets] is still a placeholder"),
        "{said}"
    );
    std::thread::sleep(std::time::Duration::from_secs(4));
    let asked = jev.seen().len() + jev.warmups();
    assert_eq!(asked, 0, "{}", d.log());
    drop(d);
    // The same with both: there it is asked, so the first says something.
    let d = start(true);
    let t0 = std::time::Instant::now();
    while jev.seen().is_empty() {
        assert!(t0.elapsed().as_secs() < 30, "{}", d.log());
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// Its vault gives nothing, Jev is not there and neither is Discord: a bad day, and no reason not to answer.
#[test]
fn a_theseus_whose_keys_do_not_work_today_answers_all_the_same() {
    let model = FakeModel::start(|_| vec![]);
    model.say("Are you awake?", "I am awake.");
    let nobody = "127.0.0.1:9";
    let d = ordinary(&model, |t| {
        let judge = table(t, "judge");
        judge.insert("enabled".into(), true.into());
        judge.insert("api_base".into(), format!("http://{nobody}").into());
        let discord = table(t, "discord");
        discord.insert("enabled".into(), true.into());
        discord.insert("rest_proxy".into(), nobody.into());
        discord.insert("gateway_proxy".into(), format!("ws://{nobody}").into());
    });
    let (good, said) = ask(&d);
    assert!(good && said.contains("I am awake."), "{said}\n{}", d.log());
}
