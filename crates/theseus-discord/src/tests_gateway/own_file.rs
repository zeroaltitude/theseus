//! The owner accepts his new instruction file from his DM (build 315): he says
//! so in his own words, the model puts the card there, and his press, or his
//! reply to the card, accepts the text it shows. His words accept nothing.

use std::sync::Arc;

use serde_json::json;
use theseus_core::project_context::own_file::{Accepted, Look};
use theseus_core::provider::{FakeProvider, Provider, Scripted};
use theseus_sim::fake_discord::{FakeDiscord, Msg, Typed};

use super::{bindings, guild, Rig, ANA, ANA_DM};

const RULES: &str = "# Everywhere\n\n- Answer in plain words.\n- Never write in my name.\n";

/// The model makes `call`, then talks.
fn model(call: serde_json::Value) -> Arc<dyn Provider> {
    let mut script = vec![Scripted::tools("", &[("t1", "config_propose_file", call)])];
    script.extend((0..6).map(|_| Scripted::text("It is on the card above.")));
    Arc::new(FakeProvider::scripted(script))
}

/// A daemon whose first start found no file, `text` written since, and the
/// card his message brings, drawn as one V2 message or as the classic card.
async fn asked(text: &str, v2: bool) -> (Rig, Msg) {
    let r = rig(
        json!({"on_disk": true, "reason": "he says his new file is accepted"}),
        v2,
    )
    .await;
    std::fs::write(look(&r).path, text).unwrap();
    r.say((ANA, "ana"), None, "my new agents file is accepted");
    r.until("the card", || card(&r).is_some()).await;
    assert_eq!(seq(&r), 1, "his words accepted nothing");
    let c = card(&r).unwrap();
    (r, c)
}

/// A daemon whose first start found no file, and whose model makes `call`.
async fn rig(call: serde_json::Value, v2: bool) -> Rig {
    let start = |_: &std::path::Path, _: Arc<FakeDiscord>| model(call);
    let r = Rig::start_tweaked(start, guild(true), &bindings(false), &[], |c| {
        c.tools.defer.always_loaded.push("prompt-files".into());
        c.discord.live_board = v2;
        // The tool is offered where the daemon has a settings file.
        let file = std::path::Path::new(&c.server.state_dir).join("theseus.toml");
        std::fs::write(&file, "").unwrap();
        c.config_file = Some(file);
    })
    .await;
    r.core.own_file_first_start().unwrap().unwrap();
    r
}

fn look(r: &Rig) -> Look {
    Look::of(&r.core.cfg, &r.core.store, &r.core.runner.context_files)
}

fn seq(r: &Rig) -> u64 {
    match look(r).accepted {
        Accepted::Some(n) => n.seq,
        other => panic!("{other:?}"),
    }
}

/// The message with the card's buttons.
fn card(r: &Rig) -> Option<Msg> {
    r.posted(ANA_DM)
        .into_iter()
        .find(|m| m.buttons.iter().any(|b| b.label == "Approve"))
}

#[tokio::test]
async fn his_press_on_the_card_accepts_the_file_it_shows() {
    for v2 in [true, false] {
        his_press_on_the_card_accepts_the_file_it_shows_on(v2).await;
    }
}

async fn his_press_on_the_card_accepts_the_file_it_shows_on(v2: bool) {
    let (r, c) = asked(RULES, v2).await;
    assert!(
        c.content.contains("+- Answer in plain words.\n")
            && c.content.contains("+- Never write in my name.\n"),
        "{}",
        c.content
    );
    let labels: Vec<&str> = c.buttons.iter().map(|b| b.label.as_str()).collect();
    assert_eq!(labels, ["Approve", "Decline"], "all of it is on the card");
    r.press(&c.id, "Approve", (ANA, "ana"));
    r.until("the accept", || seq(&r) == 2).await;
    assert!(!look(&r).differs());
    r.until("the card says so", || {
        r.posted(ANA_DM).iter().any(|m| {
            m.id == c.id && m.buttons.is_empty() && m.content.contains("accept what is on disk")
        })
    })
    .await;
}

#[tokio::test]
async fn his_yes_as_a_reply_to_the_card_accepts_it() {
    for v2 in [true, false] {
        his_yes_as_a_reply_to_the_card_accepts_it_on(v2).await;
    }
}

async fn his_yes_as_a_reply_to_the_card_accepts_it_on(v2: bool) {
    let (r, c) = asked(RULES, v2).await;
    let yes = Typed {
        user: ANA,
        name: "ana",
        channel: None,
        content: "yes",
        file: None,
    };
    r.fake.say_reply(&yes, &c.id).unwrap();
    r.until("the accept", || seq(&r) == 2).await;
    assert!(r.core.confirm_list().unwrap().is_empty());
}

/// "Always" is a rule for his own file: one line on one card, and his press
/// writes and accepts it.
#[tokio::test]
async fn a_rule_he_gives_is_written_at_his_press() {
    let r = rig(
        json!({"add": "- Use plain words.", "reason": "he wants it from now on"}),
        true,
    )
    .await;
    r.say((ANA, "ana"), None, "from now on always use plain words");
    r.until("the card", || card(&r).is_some()).await;
    let c = card(&r).unwrap();
    assert!(c.content.contains("+- Use plain words.\n"), "{}", c.content);
    assert!(!look(&r).path.exists(), "his words wrote nothing");
    r.press(&c.id, "Approve", (ANA, "ana"));
    r.until("the accept", || seq(&r) == 2).await;
    assert_eq!(
        std::fs::read_to_string(look(&r).path).unwrap(),
        "- Use plain words.\n"
    );
}

/// A text too long for the card has Details, which shows the presser alone
/// every line of it.
#[tokio::test]
async fn details_shows_a_long_file_whole() {
    for v2 in [true, false] {
        details_shows_a_long_file_whole_on(v2).await;
    }
}

async fn details_shows_a_long_file_whole_on(v2: bool) {
    let long: String = (1..=400)
        .map(|i| format!("- Rule {i}: be careful.\n"))
        .collect();
    let (r, c) = asked(&long, v2).await;
    let labels: Vec<&str> = c.buttons.iter().map(|b| b.label.as_str()).collect();
    assert_eq!(labels, ["Approve", "Decline", "Details"]);
    let press = r.press(&c.id, "Details", (ANA, "ana"));
    let shown = || -> Vec<String> {
        r.fake
            .replies()
            .into_iter()
            .filter(|x| x.interaction.as_deref() == Some(press.as_str()) && x.ephemeral)
            .filter_map(|x| x.content)
            .collect()
    };
    r.until("every line", || {
        let all = shown().concat();
        (1..=400).all(|i| all.contains(&format!("Rule {i}: be careful.")))
    })
    .await;
    assert!(shown().iter().all(|m| m.chars().count() <= 2_000));
    assert_eq!(seq(&r), 1, "it answers nothing");
}
