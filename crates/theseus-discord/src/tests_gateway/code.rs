//! **Show code** on a real question's card, through the stand-in: the card is edited in place, for the owner alone, answers
//! nothing, and the answer after it counts as ever.

use serde_json::json;
use theseus_core::provider::Scripted;

use super::{outside, Rig, ANA, BEN, LAB};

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
