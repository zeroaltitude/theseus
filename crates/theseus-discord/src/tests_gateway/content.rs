//! Content labels in the Discord flow, through the stand-in's gateway. A label is its item's alone (build 316): an item
//! that seems to steer Theseus is told to the owner once, as an FYI with no button; the Remove button under an older
//! message is answered in words; and an ask that failed twice is one notice.

use std::sync::Arc;

use serde_json::json;
use theseus_core::content::{Flag, ItemKind, Label};
use theseus_core::provider::{FakeProvider, Provider, Scripted};
use theseus_judge::band::Band;
use theseus_sim::fake_discord::Msg;

use super::{bindings, guild, Rig, ANA, ANA_DM, BEN, LAB};

fn model(_: &std::path::Path, _: Arc<theseus_sim::fake_discord::FakeDiscord>) -> Arc<dyn Provider> {
    Arc::new(FakeProvider::scripted(vec![Scripted::text("Hello.")]))
}

/// A rig whose owner is ana alone (ben is a guest in the lab).
async fn rig() -> Rig {
    Rig::start_tweaked(
        model,
        guild(true),
        &bindings(false).replace(
            &format!("users = [\"{ANA}\"]"),
            &format!("users = [\"{ANA}\", \"{BEN}\"]"),
        ),
        &[],
        |c| {
            c.places.owner = Some(vec![format!("discord:{ANA}")]);
        },
    )
    .await
}

/// The DM's session, once the owner has spoken in it.
async fn dm_session(r: &Rig) -> String {
    r.say((ANA, "ana"), None, "hello");
    // The reply's LATEST content: the binding streams a reply and edits it to its end, so the content the message
    // was created with can be a part of it, and waiting for the whole text there can never come true.
    r.until_on(&[ANA_DM], "the reply", || {
        r.posted(ANA_DM)
            .iter()
            .any(|m| m.content.contains("Hello."))
    })
    .await;
    r.core
        .outbox
        .place_session(&format!("dm:{ANA}"))
        .unwrap()
        .expect("the DM has a session")
}

fn told(r: &Rig, pressed: &str, start: &str) -> impl Fn() -> bool {
    let fake = r.fake.clone();
    let (pressed, start) = (pressed.to_string(), start.to_string());
    move || {
        fake.replies().iter().any(|x| {
            x.interaction.as_deref() == Some(pressed.as_str())
                && x.content.as_deref().is_some_and(|c| c.starts_with(&start))
        })
    }
}

/// A message in `channel` as the bot's, holding one button, as a build before 316 posted one.
async fn forge(r: &Rig, channel: u64, custom_id: &str) -> String {
    let forged = json!({"content": "a copy of a note", "components": [{"type": 1,
        "components": [{"type": 2, "style": 2, "label": "Remove", "custom_id": custom_id}]}]});
    let url = format!("http://{}/api/v10/channels/{channel}/messages", r.fake.addr);
    let posted: serde_json::Value = reqwest::Client::new()
        .post(url)
        .json(&forged)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    posted["id"].as_str().unwrap().to_string()
}

/// The owner is told of an item that seems to steer Theseus by one FYI in his DM, which names the item and has no
/// button.
#[tokio::test]
async fn an_item_that_seems_to_steer_is_one_fyi_with_no_button() {
    let r = rig().await;
    let sid = dm_session(&r).await;
    let label = Label {
        flag: Flag::Injection,
        node: Some("nod_e1".into()),
        kind: ItemKind::FetchedPage,
        source: "http.fetch https://example.com/x".into(),
        confidence: 0.93,
        band: Band::Act,
        at_ms: 1,
        judgment: String::new(),
    };
    let (post, records) = r.core.stage_steering(&sid, &label).unwrap();
    r.core.store.append(&records).unwrap();
    r.core.outbox.posted(&post);
    let is_note = |m: &Msg| m.versions[0].contains("trying to steer me");
    r.until("the note", || r.posted(ANA_DM).iter().any(is_note))
        .await;
    let m = r.posted(ANA_DM).into_iter().find(is_note).unwrap();
    let text = m.versions.last().unwrap();
    assert!(text.starts_with("ℹ️ FYI"), "{text}");
    assert!(text.contains("http.fetch https://example.com/x"), "{text}");
    assert!(text.contains("theseus content clear nod_e1"), "{text}");
    assert!(m.buttons.is_empty(), "{:?}", m.buttons);
}

/// The Remove button under a message of an older build, pressed by the owner or by a guest: the message loses its
/// button, the presser is told why, and nothing is written.
#[tokio::test]
async fn an_old_remove_button_is_answered_in_words() {
    let r = rig().await;
    let sid = dm_session(&r).await;
    let old = forge(&r, LAB, &format!("content:remove:{sid}:injection")).await;
    for (who, name) in [(ANA, "ana"), (BEN, "ben")] {
        let p = r.press(&old, "Remove", (who, name));
        r.until("the answer", told(&r, &p, "Nothing to remove"))
            .await;
    }
    assert!(r.ledger("content.removed").is_empty());
}

/// **A failed content ask is one message in the DM** (theseus-gyjyo.7), through
/// the real judge against a Jev that is down, and the stand-in's gateway. The
/// owner says hello; the item is asked about, fails, is asked once more,
/// fails again, and the DM gets one `unchecked` notice (no button: there is
/// nothing to remove) and the ledger one `content.unjudged` row. Said again
/// while Jev is still down: another row, **no second notice** (told once per
/// run of failures).
#[tokio::test]
async fn a_failed_content_ask_is_one_unchecked_notice_in_the_dm() {
    use theseus_judge::fake::{FakeJev, FakeMode};
    let jev = FakeJev::start().unwrap();
    jev.set_mode(FakeMode::Down);
    let base = jev.base();
    let model = |_: &std::path::Path,
                 _: Arc<theseus_sim::fake_discord::FakeDiscord>|
     -> Arc<dyn Provider> {
        Arc::new(FakeProvider::scripted(vec![
            Scripted::text("Hello."),
            Scripted::text("Hello again."),
        ]))
    };
    let r = Rig::start_tweaked(model, guild(true), &bindings(false), &[], move |c| {
        c.judge.enabled = true;
        c.judge.api_base = base;
        c.judge.connect_secs = 1;
        c.judge.total_secs = 2;
        c.places.owner = Some(vec![format!("discord:{ANA}")]);
    })
    .await;
    let is_notice = |m: &Msg| m.versions[0].contains("could not be checked");
    r.say((ANA, "ana"), None, "hello");
    r.until("the notice in ana's DM", || {
        r.posted(ANA_DM).iter().any(is_notice)
    })
    .await;
    let notice = r.posted(ANA_DM).into_iter().find(is_notice).unwrap();
    let text = notice.versions.last().unwrap();
    assert!(text.starts_with("⚑ **unchecked** — "), "{text}");
    assert!(
        text.contains("Nothing was labelled for it"),
        "it says what that means: {text}"
    );
    assert!(
        notice.buttons.is_empty(),
        "nothing to remove: {:?}",
        notice.buttons
    );
    let rows = r.ledger("content.unjudged");
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["why"], "failed");
    r.say((ANA, "ana"), None, "and again");
    r.until("the second item's row", || {
        r.ledger("content.unjudged").len() >= 2
    })
    .await;
    assert_eq!(
        r.posted(ANA_DM).iter().filter(|m| is_notice(m)).count(),
        1,
        "told once, not once an item"
    );
}
