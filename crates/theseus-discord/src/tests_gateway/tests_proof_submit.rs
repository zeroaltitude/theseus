//! What a card looks like once its code form is sent in. Plain cards and Components V2 cards take
//! different edits, and the fake rejects an edit meant for the other kind.

use std::sync::Arc;

use theseus_core::provider::{FakeProvider, Provider};
use theseus_sim::fake_discord::{Modal, Msg, Reply, IS_COMPONENTS_V2};

use super::{bindings, guild, told, write_script, Rig, ANA, LAB};

/// A call held at a card in `#lab`, and its form's id. The live board draws Components V2 cards;
/// without it they are plain text.
async fn waiting(v2: bool) -> (Rig, Msg, String) {
    let model = |dir: &std::path::Path, _| -> Arc<dyn Provider> {
        Arc::new(FakeProvider::scripted(write_script(dir)))
    };
    let r = Rig::start_tweaked(model, guild(false), &bindings(true), &[], |c| {
        c.discord.live_board = v2;
    })
    .await;
    r.say((ANA, "ana"), Some(LAB), "Write the proof file.");
    r.until("the card in #lab", || r.card(LAB).is_some()).await;
    let card = r.card(LAB).unwrap();
    assert_eq!(
        card.flags & IS_COMPONENTS_V2 != 0,
        v2,
        "flags {}",
        card.flags
    );
    let question = r.core.confirm_list().unwrap()[0].correlation_id.clone();
    (r, card, format!("pf:{question}"))
}

fn submit(r: &Rig, card: &Msg, form: &str) -> String {
    let modal = Modal {
        user: ANA,
        name: "ana",
        channel: LAB,
        custom_id: form,
        fields: &[("code", "123456")],
    };
    r.fake.modal_from(&modal, card).unwrap()
}

fn replies(r: &Rig, interaction: &str) -> Vec<Reply> {
    let all = r.fake.replies().into_iter();
    all.filter(|x| x.interaction.as_deref() == Some(interaction))
        .collect()
}

#[tokio::test]
async fn a_plain_card_is_marked_approved_and_a_repeat_changes_nothing() {
    let (r, card, form) = waiting(false).await;
    let first = submit(&r, &card, &form);
    r.until("the card says approved", || {
        r.card(LAB)
            .is_some_and(|c| c.content.starts_with("✅ **Approved** by discord:ana"))
    })
    .await;
    let said = replies(&r, &first);
    assert!(said.iter().all(|x| x.kind != "refused"), "{said:?}");
    // The first reply is the deferral (type 6).
    assert_eq!(said[0].response_type, Some(6), "{said:?}");

    let second = submit(&r, &card, &form);
    r.until(
        "the second is told it is approved",
        told(&r, &second, "✅ Already approved"),
    )
    .await;
    assert_eq!(replies(&r, &second)[0].response_type, Some(6));
    let answers = r.ledger("discord.confirm");
    let taken: Vec<_> = answers.iter().filter(|a| a["ok"] == true).collect();
    assert_eq!(taken.len(), 1, "{answers:?}");
    assert_eq!(r.ledger("action.confirmed").len(), 1);
}

#[tokio::test]
async fn a_components_v2_card_is_redrawn_as_approved() {
    let (r, card, form) = waiting(true).await;
    let pressed = submit(&r, &card, &form);
    r.until("the card is drawn again", || {
        replies(&r, &pressed).iter().any(|x| {
            x.kind == "original"
                && x.content
                    .as_deref()
                    .is_some_and(|c| c.contains("**Approved** by discord:ana"))
        })
    })
    .await;
    let said = replies(&r, &pressed);
    assert!(said.iter().all(|x| x.kind != "refused"), "{said:?}");
    assert_eq!(said[0].response_type, Some(6), "{said:?}");
}
