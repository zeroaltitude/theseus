//! A structured notice as a card of its own: posted once, then edited in place.

use serde_json::json;
use theseus_protocol::LedgerKind;
use twilight_model::channel::message::{AllowedMentions, MessageFlags};
use twilight_model::id::Id;

use super::{Lane, SendErr};
use crate::policy::Event;
use crate::render::NoticeCard;
use crate::runtime::asked_button;

/// `card` as it leaves: the vault's own values replaced by their names in its
/// title, description and fields, as a message's text is (`Lane::write`).
pub(super) fn mask_card(exits: &theseus_core::exits::Exits, card: &NoticeCard) -> NoticeCard {
    let mask = |s: &str| exits.text(s).0.into_owned();
    NoticeCard {
        title: mask(&card.title),
        description: mask(&card.description),
        fields: card
            .fields
            .iter()
            .map(|(n, v)| (mask(n), mask(v)))
            .collect(),
        ..card.clone()
    }
}

impl Lane {
    /// A structured notice (a Discord embed, no mentions): live, when the
    /// renderer posts notice cards (a test's; the binding's renderer does not).
    pub(super) async fn notice(&mut self, key: &str, card: &NoticeCard) -> Result<(), SendErr> {
        // A notice names the call it is about, command line and paths included.
        let card = &mask_card(&self.shared.core.exits, card);
        let channel = self.place_channel().await?;
        let mut b = twilight_util::builder::embed::EmbedBuilder::new()
            .title(card.title.clone())
            .color(card.color)
            .description(card.description.clone());
        for (name, value) in &card.fields {
            if !value.trim().is_empty() {
                b = b.field(twilight_util::builder::embed::EmbedFieldBuilder::new(
                    name.clone(),
                    value.clone(),
                ));
            }
        }
        let embeds = [b.build()];
        let none = AllowedMentions::default();
        // Its "Should have asked" button, or none once the tool asks first.
        let comps = asked_button(card.ask.as_ref());
        let known = match self.msgs.get(key).copied() {
            Some(k) => Some(k),
            None => self.recall(key).await,
        };
        let http = &self.shared.http;
        match known {
            Some((c, m)) => {
                http.update_message(Id::new(c), Id::new(m))
                    .embeds(Some(&embeds))
                    .components(Some(&comps))
                    .allowed_mentions(Some(&none))
                    .await
                    .map_err(|e| SendErr::of(&e))?;
                self.shared.board.update(|s| s.edits += 1);
            }
            None => {
                // A call's notice is a tool line (theseus-l1y1), held to the
                // place's window as any create is.
                let wants = self.pings(Event::ToolLine);
                let (now, window) = (tokio::time::Instant::now(), self.window());
                let ping = wants && self.shared.pings.open(channel, now, window);
                let mut req = http
                    .create_message(Id::new(channel))
                    .embeds(&embeds)
                    .allowed_mentions(Some(&none));
                if !ping {
                    req = req.flags(MessageFlags::SUPPRESS_NOTIFICATIONS);
                }
                if !comps.is_empty() {
                    req = req.components(&comps);
                }
                let m = req
                    .await
                    .map_err(|e| SendErr::of(&e))?
                    .model()
                    .await
                    .map_err(|e| SendErr {
                        away: true,
                        unsure: true,
                        gone: false,
                        message: e.to_string(),
                    })?;
                if ping {
                    self.shared.pings.mark(channel, now, window);
                }
                self.touch(key);
                self.msgs.insert(key.to_string(), (channel, m.id.get()));
                self.shared.board.update(|s| s.messages_out += 1);
                self.shared.core.binding_ledger_soon(
                    LedgerKind::DiscordMessageOut,
                    None,
                    json!({"place": self.label, "target": self.target, "message_id": m.id.to_string(), "channel": channel.to_string(), "part": key, "notice": card.title,
                           "ping": ping, "held": wants && !ping}),
                );
            }
        }
        Ok(())
    }
}
