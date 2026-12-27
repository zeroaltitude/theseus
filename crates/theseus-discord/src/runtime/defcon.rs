//! DEFCON's card in the owner's DM (issue 87): the core's `defcon` post, an Alert when DEFCON worsens, with one
//! **Acknowledge** button when a hard signal is open. The button carries the time the card was made
//! (`defcon:ack:<card_ms>`), so a press is `defcon.ack {all, before_ms}` as the presser: it clears the hard signals
//! the card listed and none that came after it. The core judges the press (the owner in person: his own terminal,
//! the web UI, or a DM; never a channel, an agent's or a job's process). A counted press settles the card (its
//! button goes, and it says who acknowledged); a refused one is told to the presser alone and changes nothing.
//! The press clears the display, and that is all: it locks nothing and unlocks nothing. A child of `runtime`,
//! apart from it for the shape budget's file ceiling.

use serde_json::Value;
use theseus_protocol::defcon::DefconAckParams;
use theseus_protocol::DiscordOrigin;
use twilight_model::application::interaction::Interaction;
use twilight_model::channel::message::component::{ActionRow, Button, ButtonStyle, Component};
use twilight_model::http::interaction::InteractionResponseType;

use super::Shared;

/// The button's custom id: `defcon:ack:<card_ms>`.
const PREFIX: &str = "defcon:ack:";

/// A card's time as a custom id may carry it: digits, a millisecond count.
pub(crate) fn parse(custom_id: &str) -> Option<u64> {
    let ms = custom_id.strip_prefix(PREFIX)?;
    (!ms.is_empty() && ms.len() <= 16 && ms.bytes().all(|b| b.is_ascii_digit()))
        .then(|| ms.parse().ok())
        .flatten()
}

/// The card's one button: Acknowledge.
pub(crate) fn buttons(card_ms: u64) -> Vec<Component> {
    vec![Component::ActionRow(ActionRow {
        id: None,
        components: vec![Component::Button(Button {
            id: None,
            custom_id: Some(format!("{PREFIX}{card_ms}")),
            disabled: false,
            emoji: None,
            label: Some("Acknowledge".into()),
            style: ButtonStyle::Secondary,
            url: None,
            sku_id: None,
        })],
    })]
}

/// The card's time, when its post carries a hard signal to acknowledge: none for a card with nothing to clear.
pub(crate) fn card_ms(body: &Value) -> Option<u64> {
    (body["hard"] == true)
        .then(|| body["card_ms"].as_u64())
        .flatten()
}

/// The card as it settles after a counted press.
pub(crate) fn settled(text: &str, who: &str) -> String {
    format!("{text}\n✅ Acknowledged by {who}.")
}

/// What the presser is told of a refusal or a failure.
fn failed(e: &crate::rpc_client::CallError) -> String {
    match e.code == theseus_protocol::error_code::REFUSED {
        true => format!(
            "🔐 Your acknowledgement did not count: {}. DEFCON is as it was.",
            e.data
                .get("why")
                .and_then(Value::as_str)
                .unwrap_or(&e.message)
        ),
        false => format!("⚠️ {}", e.message),
    }
}

impl Shared {
    /// A press of Acknowledge: `defcon.ack` as the presser, for the hard signals the card listed.
    pub(super) async fn defcon_press(
        &self,
        i: &Interaction,
        card_ms: u64,
        who: &str,
        discord: Option<DiscordOrigin>,
    ) {
        self.respond(
            i,
            InteractionResponseType::DeferredUpdateMessage,
            None,
            false,
        )
        .await;
        let r = self
            .rpc
            .call::<_, Value>(
                theseus_protocol::method::DEFCON_ACK,
                DefconAckParams {
                    signal: None,
                    all: true,
                    reset: false,
                    signals: vec![],
                    before_ms: Some(card_ms),
                    author: Some(who.to_string()),
                    discord,
                },
            )
            .await;
        match r {
            Ok(_) => {
                let text = i.message.as_ref().map(|m| settled(&m.content, who));
                let client = self.interact.interaction(i.application_id);
                let mut update = client.update_response(&i.token).components(Some(&[]));
                if let Some(t) = &text {
                    update = update.content(Some(t));
                }
                if let Err(e) = update.await {
                    self.board.error("defcon card", None, e);
                }
            }
            Err(e) => self.followup(i, &failed(&e)).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The button's id carries the card's time alone, fits Discord's 100, and parses back; anything else is none.
    #[test]
    fn the_buttons_id_parses_back_and_a_stranger_is_none() {
        let c = buttons(1_765_000_000_123);
        let Component::ActionRow(row) = &c[0] else {
            panic!("a row")
        };
        assert_eq!(row.components.len(), 1);
        let Component::Button(b) = &row.components[0] else {
            panic!("a button")
        };
        assert_eq!(b.label.as_deref(), Some("Acknowledge"));
        let id = b.custom_id.as_deref().unwrap();
        assert!(id.len() <= 100, "{id}");
        assert_eq!(parse(id), Some(1_765_000_000_123));
        for bad in [
            "defcon:ack:",
            "defcon:ack:12a",
            "defcon:ack:-1",
            "defcon:ack:12345678901234567",
            "defcon:lock:1",
            "content:remove:ses_1:injection",
        ] {
            assert!(parse(bad).is_none(), "{bad}");
        }
    }

    /// Only a card with a hard signal carries the button.
    #[test]
    fn only_a_card_with_a_hard_signal_has_the_button() {
        assert_eq!(card_ms(&json!({"hard": true, "card_ms": 42})), Some(42));
        assert_eq!(card_ms(&json!({"hard": false, "card_ms": 42})), None);
        assert_eq!(card_ms(&json!({"hard": true})), None);
        assert_eq!(
            settled("DEFCON 2", "discord:ana"),
            "DEFCON 2\n✅ Acknowledged by discord:ana."
        );
    }
}
