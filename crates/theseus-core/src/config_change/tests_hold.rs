//! The hold's words ([`super::outside_words`]), fitting whole in what a card prints; and that no label an item carries
//! holds a call (build 316): a card that goes to the owner anyway names it as a warning.

use serde_json::json;

use super::tests::Rig;
use super::OUTSIDE_HOLD;
use crate::content::Flag;

/// A conversation with an item in front of the model that the check says steers: its first message, labelled after its
/// own turn. An older build's label on the conversation itself is there too, and says nothing.
pub(super) async fn with_a_labelled_item(r: &Rig) -> (String, String) {
    let sid = r.session();
    r.run_turn(&sid).await;
    let nodes = r.core.store.session_nodes(&sid).unwrap();
    let message = (nodes.iter())
        .find(|(_, n)| matches!(n.body, crate::node::Body::UserMessage { .. }))
        .map(|(_, n)| n.id.clone())
        .expect("its message");
    let kind = crate::content::ItemKind::PersonMessage;
    let label = crate::content::deterministic::label(
        Flag::Injection,
        &message,
        kind,
        "someone's message".into(),
        1,
    );
    (r.core.runner.judge).land_deterministic(&sid, vec![(label, 1)]);
    crate::test_support::label_session(&r.core, &sid, Flag::Injection);
    let standing = crate::item_labels::standing(&r.core.store, &message, &sid, Flag::Injection);
    assert!(standing.unwrap().is_some(), "the item is labelled");
    (sid, message)
}

/// The card of a change asked for with such an item in the request's context says so, and not once the owner cleared the
/// label. It says nothing of text read since his last message: there was none.
#[tokio::test]
async fn a_settings_card_warns_of_a_labelled_item_in_front_of_the_model() {
    for cleared in [false, true] {
        let r = super::tests::rig();
        let (sid, message) = with_a_labelled_item(&r).await;
        if cleared {
            r.core
                .clear_label(&message, "injection", super::tests_answer::owner_in_dm())
                .unwrap();
        }
        let change = json!({"changes": [{"path": "narrative", "value": true}],
                            "reason": "the owner asked"});
        r.turn_with("config_propose", &sid, change).await;
        let asked = r.asked();
        assert_eq!(asked.len(), 1, "{asked:?}");
        let card = asked[0].input["question"].as_str().unwrap();
        assert_eq!(card.contains("trying to steer it"), !cleared, "{card}");
        assert!(!card.contains("since your last message"), "{card}");
    }
}

/// What a card prints of a hold's words: the clause of the reason the gate gives a call held
/// at layer 1 (`policy.rs`'s wording), as every surface reads it.
fn printed(name: &str, said: &str) -> String {
    crate::needs_you::rule_clause(&format!("look: {name} — approve (layer 1: {said})"))
        .unwrap_or_default()
}

/// A clean turn is not held; one that read text from outside is, in words that fit whole in what a card prints.
pub(crate) fn outside_is_said(name: &str, held: impl Fn(bool) -> Option<String>) {
    assert_eq!(held(false), None, "{name}");
    let said = held(true).expect(name);
    assert!(said.ends_with(&format!(": {OUTSIDE_HOLD}")), "{said}");
    assert_eq!(
        printed(name, &said),
        said,
        "{name}: the card prints it whole"
    );
    assert!(said.chars().count() <= 200, "{name}: {said}");
}
