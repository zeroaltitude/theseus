//! The **Remove** button of a label's message, which a conversation's place was posted until build 316
//! (`content:remove:<session>:<flag>`). A label is its item's alone now and a conversation carries none, so a press of
//! one that still stands says that, and the message loses its button. `/trust` ([`Place::trust`]) clears the
//! `injection` label from the items themselves.
//!
//! A child of `runtime`, apart from it for the shape budget's file ceiling.

use serde_json::Value;
use theseus_protocol::{
    method, ContentClearParams, ContentCleared, ContentListParams, ContentListResult, DiscordOrigin,
};
use twilight_model::application::interaction::Interaction;
use twilight_model::http::interaction::InteractionResponseType;

use super::{Place, Shared};

/// A button's custom id: `content:remove:<session>:<flag>`.
const PREFIX: &str = "content:remove:";

/// The flags' words, as the button carries them.
const FLAGS: [&str; 4] = ["injection", "secret", "confidential", "personal"];

/// The label `/trust` clears.
const INJECTION: &str = "injection";

/// What a press is answered.
pub(crate) const GONE: &str = "Nothing to remove: a conversation carries no labels any more, and nothing is held or \
     refused for one. A label stands on the one item it was found in; `theseus content` lists those of a conversation \
     and `theseus content clear` or `/trust` clears it.";

/// A session id as a custom id may carry it.
fn session_ok(s: &str) -> bool {
    s.starts_with("ses_")
        && s.len() <= 48
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Whether `custom_id` is such a button's.
pub(crate) fn parse(custom_id: &str) -> bool {
    (custom_id.strip_prefix(PREFIX))
        .and_then(|rest| rest.rsplit_once(':'))
        .is_some_and(|(session, flag)| session_ok(session) && FLAGS.contains(&flag))
}

impl Shared {
    /// A press of an old Remove button: its message loses the button, and the presser is told why.
    pub(super) async fn content_press(&self, i: &Interaction) {
        let client = self.interact.interaction(i.application_id);
        let update = client.update_response(&i.token).components(Some(&[]));
        self.respond(
            i,
            InteractionResponseType::DeferredUpdateMessage,
            None,
            false,
        )
        .await;
        if let Err(e) = update.await {
            self.board.error("content label", None, e);
        }
        self.followup(i, GONE).await;
    }
}

impl Place {
    /// `/trust`: clear the `injection` label from each item of this place's conversation that carries it, one
    /// `content.clear` an item as the presser. The core judges each as a card's press, so a person who is not the owner
    /// is refused at the first and nothing is cleared. No other label moves.
    pub(super) async fn trust(&self, origin: Option<DiscordOrigin>, by: &str) -> String {
        let listed = ContentListParams {
            session_id: self.session_id.clone(),
        };
        let items = match (self.shared.rpc)
            .call::<_, ContentListResult>(method::CONTENT_LIST, listed)
            .await
        {
            Ok(r) => r.items,
            Err(e) => return format!("⚠️ Could not read the labels here: {e}."),
        };
        let mut cleared = 0;
        for item in (items.iter())
            .filter(|i| (i.flags.iter()).any(|f| f.flag == INJECTION && f.removed.is_none()))
        {
            let p = ContentClearParams {
                node: item.node.clone(),
                flag: INJECTION.into(),
                author: Some(by.to_string()),
                discord: origin.clone(),
            };
            match (self.shared.rpc)
                .call::<_, ContentCleared>(method::CONTENT_CLEAR, p)
                .await
            {
                Ok(_) => cleared += 1,
                Err(e) if e.code == theseus_protocol::error_code::REFUSED => {
                    return format!(
                        "🔐 Your /trust did not count: {}. The `injection` label stays.",
                        (e.data.get("why").and_then(Value::as_str)).unwrap_or(&e.message)
                    )
                }
                Err(e) => {
                    return format!(
                        "⚠️ Cleared {cleared}, then could not clear the `injection` label from {}: {e}.",
                        item.node
                    )
                }
            }
        }
        match cleared {
            0 => "No item of this conversation carries an `injection` label, so there is nothing to clear.".into(),
            1 => format!("Cleared the `injection` label from one item (by {by})."),
            n => format!("Cleared the `injection` label from {n} items (by {by})."),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The buttons that still stand under old messages are known, and nothing else is.
    #[test]
    fn an_old_remove_button_is_known() {
        assert!(parse("content:remove:ses_01a1:injection"));
        assert!(parse("content:remove:ses_1:personal"));
        for id in [
            "content:remove:ses_1:open",
            "content:remove:tsk_1:injection",
            "content:remove:ses_1",
            "content:remove:",
            "confirm:yes:act_1",
        ] {
            assert!(!parse(id), "{id}");
        }
    }
}
