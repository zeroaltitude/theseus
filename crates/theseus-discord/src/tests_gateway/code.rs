//! **Show code** on a real question's card, through the stand-in: the card is edited in place, for the owner alone, answers
//! nothing, and the answer after it counts as ever.

use serde_json::json;
use theseus_core::provider::Scripted;

use super::{outside, Rig, ANA, ANA_DM, BEN, LAB};

/// The card in #lab, and all it shows: its words, wherever its form has them.
fn card(r: &Rig) -> (theseus_sim::fake_discord::Msg, String) {
    let mut all = r.posted(LAB).into_iter();
    let m = all.find(|m| m.versions[0].contains("**Approve?**"));
    let m = m.expect("a card");
    let text = format!("{}{}", m.content, m.components_json);
    (m, text)
}

fn labels(r: &Rig) -> Vec<String> {
    card(r).0.buttons.iter().map(|b| b.label.clone()).collect()
}

#[tokio::test]
async fn a_cards_code_is_shown_and_hidden_in_place_and_the_answer_still_counts() {
    let lines: Vec<String> = (0..8).map(|i| format!("the tide at bell {i}")).collect();
    let r = Rig::start(
        |dir| {
            let input =
                json!({"path": outside(dir).to_string_lossy(), "content": lines.join("\n")});
            vec![
                Scripted::tools("Writing it.", &[("t1", "fs_write", input)]),
                Scripted::text("Done."),
            ]
        },
        false,
    )
    .await;
    r.fake.apply_updates();
    r.say((ANA, "ana"), Some(LAB), "write the tides down");
    let up = || {
        r.posted(LAB)
            .iter()
            .any(|m| m.versions[0].contains("**Approve?**"))
    };
    r.until("the card", up).await;
    let (m, text) = card(&r);
    println!("--- a real card\n{}\n---", m.versions[0]);
    assert!(!text.contains("bell 7"), "the code starts hidden: {text}");
    assert!(text.contains("The change adds 8 lines"), "{text}");
    assert_eq!(labels(&r), ["Approve", "Decline", "Show code"]);

    // Somebody else of the place is told no, alone, and the card stays shut.
    let no = r.press(&m.id, "Show code", (BEN, "ben"));
    let told = || {
        let all = r.fake.replies();
        all.iter()
            .any(|x| x.interaction.as_deref() == Some(no.as_str()) && x.ephemeral)
    };
    r.until("the refusal", told).await;
    assert!(!card(&r).1.contains("bell 7"));

    r.press(&m.id, "Show code", (ANA, "ana"));
    r.until("the code", || card(&r).1.contains("bell 7")).await;
    println!("--- shown\n{}\n---", card(&r).1);
    assert_eq!(labels(&r), ["Approve", "Decline", "Hide code"]);
    assert_eq!(
        r.core.confirm_list().unwrap().len(),
        1,
        "it answers nothing"
    );
    r.press(&m.id, "Hide code", (ANA, "ana"));
    r.until("the card as it was", || !card(&r).1.contains("bell 7"))
        .await;
    assert_eq!(labels(&r), ["Approve", "Decline", "Show code"]);

    r.press(&m.id, "Show code", (ANA, "ana"));
    r.until("the code again", || card(&r).1.contains("bell 7"))
        .await;
    r.press(&m.id, "Approve", (ANA, "ana"));
    r.until("the held call ran", || outside(r.dir.path()).exists())
        .await;
    let closed = || card(&r).0.buttons.is_empty() && !card(&r).1.contains("bell 7");
    r.until("the card is settled", closed).await;
}

/// Theseus stopped and started again while the card waited: the button that was drawn before shows the code, hides it, and
/// the answer after it runs the call.
#[tokio::test]
async fn a_button_drawn_before_a_restart_works_after_it() {
    let lines: Vec<String> = (0..8).map(|i| format!("the tide at bell {i}")).collect();
    let before = Rig::start(
        |dir| {
            let input =
                json!({"path": outside(dir).to_string_lossy(), "content": lines.join("\n")});
            vec![Scripted::tools("Writing it.", &[("t1", "fs_write", input)])]
        },
        false,
    )
    .await;
    before.fake.apply_updates();
    before.say((ANA, "ana"), Some(LAB), "write the tides down");
    let up = || {
        let all = before.posted(LAB);
        all.iter().any(|m| m.versions[0].contains("**Approve?**"))
    };
    before.until("the card", up).await;
    let id = card(&before).0.id;

    let dir = super::missed::killed(before.dir.path());
    before.stop();
    let next = super::missed::Model::new(vec![Scripted::text("Done.")]);
    let r = super::missed::run(&before.fake, dir, &next).await;
    assert_eq!(r.core.confirm_list().unwrap().len(), 1, "it still waits");
    r.press(&id, "Show code", (ANA, "ana"));
    r.until("the code", || card(&r).1.contains("bell 7")).await;
    r.press(&id, "Hide code", (ANA, "ana"));
    r.until("the card as it was", || !card(&r).1.contains("bell 7"))
        .await;
    assert_eq!(r.core.confirm_list().unwrap().len(), 1);
    r.press(&id, "Approve", (ANA, "ana"));
    r.until("the held call ran", || outside(before.dir.path()).exists())
        .await;
}

/// The posts in the owner's DM have the button too: of a question that waited elsewhere, whose code it shows there, and of a
/// merge, whose long parts are folded.
#[tokio::test]
async fn the_posts_in_the_dm_have_the_button_too() {
    let r = Rig::start(
        |dir| {
            let input =
                json!({"path": outside(dir).to_string_lossy(), "content": "low\nhigh\nlow\nbell 7"});
            vec![Scripted::tools(
                "Writing it.",
                &[("t1", "fs_write", input)],
            )]
        },
        false,
    )
    .await;
    r.fake.apply_updates();
    r.say((ANA, "ana"), Some(LAB), "write the tides down");
    r.until("the question", || {
        !r.core.confirm_list().unwrap().is_empty()
    })
    .await;
    let q = r.core.confirm_list().unwrap().remove(0);
    let post = |body: serde_json::Value| {
        let (a, frame) = r.core.outbox.stage_to_operator(None, body).unwrap();
        r.core.store.append(&frame).unwrap();
        r.core.outbox.posted(&a);
    };
    let in_dm = |words: &str| {
        let all = r.posted(ANA_DM).into_iter();
        all.rev().find(|m| m.versions[0].contains(words))
    };
    let labels = |words: &str| -> Vec<String> {
        let m = in_dm(words).unwrap();
        m.buttons.iter().map(|b| b.label.clone()).collect()
    };

    let a = r.core.kernel.action(&q.correlation_id).unwrap().unwrap();
    post(theseus_core::needs_you::card_body(&a, &q, "harbour", None));
    r.until_on(&[ANA_DM], "the question's post", || {
        in_dm("Needs you").is_some()
    })
    .await;
    assert_eq!(
        labels("Needs you"),
        ["Approve", "Decline", "Details", "Show code"]
    );
    let id = in_dm("Needs you").unwrap().id;
    r.press(&id, "Show code", (ANA, "ana"));
    r.until_on(&[ANA_DM], "the code", || {
        in_dm("Needs you").unwrap().content.contains("+bell 7")
    })
    .await;

    let change = theseus_core::rsi::join::contribute::CHANGE_WHOLE;
    let detail = format!("What: The sails trim.\n\n{change}+taut\n```\n\nThe end.");
    post(
        json!({"kind": "needs_you", "text": "a merge", "prompt": "a merge", "question": "act_merge",
        "settings": {"detail": detail, "short": "feed", "folds": true}}),
    );
    r.until_on(&[ANA_DM], "the merge's post", || {
        in_dm("The sails trim").is_some()
    })
    .await;
    assert!(!in_dm("The sails trim").unwrap().content.contains("+taut"));
    let has = labels("The sails trim");
    assert!(has.iter().any(|l| l == "Show code"), "{has:?}");
}
