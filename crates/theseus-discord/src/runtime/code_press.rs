//! **Show code** and **Hide code** on a question's card (`render/code.rs`): a press edits the card in place, and answers
//! nothing.
//!
//! The button's id holds the question and which way it goes, `code:o:<question id>` or `code:c:<question id>`, and nothing
//! else is kept: what is shown is read from the question again, and every other button and word of the card is the pressed
//! message's own, so a press works after a restart and the answers stay as they were. The question is read as the presser
//! (`confirm.list`), and only one whose answer would count there is shown its code. A question that was answered meanwhile
//! has a card its settle writes; a press that crossed it takes the buttons away again.

use serde_json::Value;
use theseus_protocol::{method, DiscordOrigin};
use twilight_model::application::interaction::Interaction;
use twilight_model::channel::message::component::{ActionRow, Button, ButtonStyle, Component};
use twilight_model::channel::message::{AllowedMentions, MessageFlags};
use twilight_model::http::interaction::{
    InteractionResponse, InteractionResponseData, InteractionResponseType,
};

use super::{command_reply, Shared};
use crate::render::code::{self, Hidden};
use crate::render::v2;

const PREFIX: &str = "code:";

/// What a press on a card whose question is over is told.
const OVER: &str = "That question is not open any more.";
/// What anyone else is told.
const NOT_YOURS: &str =
    "Only the owner may see this, where an answer of theirs counts. Nothing changed.";

/// The id of the button that shows the code of `question`'s card, or hides it.
pub(crate) fn id(question: &str, open: bool) -> String {
    format!("{PREFIX}{}:{question}", if open { "o" } else { "c" })
}

/// A press: the question's id, and whether it shows the code.
pub(crate) fn parse(custom_id: &str) -> Option<(String, bool)> {
    let (way, q) = custom_id.strip_prefix(PREFIX)?.split_once(':')?;
    let open = match way {
        "o" => true,
        "c" => false,
        _ => return None,
    };
    (!q.is_empty()).then(|| (q.to_string(), open))
}

/// `rows`, and the button that shows the code after them, in the last row that has room.
pub(crate) fn beside(mut rows: Vec<Component>, question: &str, label: &str) -> Vec<Component> {
    let show = Component::Button(Button {
        id: None,
        custom_id: Some(id(question, true)),
        disabled: false,
        emoji: None,
        label: Some(label.to_string()),
        style: ButtonStyle::Secondary,
        url: None,
        sku_id: None,
    });
    match rows.last_mut() {
        Some(Component::ActionRow(row)) if row.components.len() < 5 => row.components.push(show),
        _ => rows.push(Component::ActionRow(ActionRow {
            id: None,
            components: vec![show],
        })),
    }
    rows
}

/// The pressed button turned round, wherever in `parts` it is.
fn turned(parts: &mut Value, question: &str, (open, hidden): (bool, &Hidden)) {
    match parts {
        Value::Array(all) => all
            .iter_mut()
            .for_each(|p| turned(p, question, (open, hidden))),
        Value::Object(o) => {
            if o.get("custom_id").and_then(Value::as_str) == Some(&id(question, open)) {
                o.insert("custom_id".into(), id(question, !open).into());
                o.insert("label".into(), Hidden::label(open).into());
            }
            o.values_mut()
                .for_each(|p| turned(p, question, (open, hidden)));
        }
        _ => {}
    }
}

/// The first text of a Components V2 message: the card's words.
fn words_in(parts: &mut Value) -> Option<&mut Value> {
    match parts {
        Value::Array(all) => all.iter_mut().find_map(words_in),
        Value::Object(o) => match o.get("type").and_then(Value::as_u64) {
            Some(10) => o.get_mut("content"),
            _ => o.get_mut("components").and_then(words_in),
        },
        _ => None,
    }
}

/// The pressed card as it is to be: its text, none where that is in its components; its components; and what its presser is
/// sent beside it.
struct Turned {
    content: Option<String>,
    parts: Vec<Component>,
    more: Vec<String>,
}

/// The card `content` with `parts`, its code shown or hidden.
fn turn(
    (content, parts): (&str, &[Component]),
    question: &str,
    (open, hidden): (bool, &Hidden),
) -> Option<Turned> {
    let mut parts = serde_json::to_value(parts).ok()?;
    turned(&mut parts, question, (open, hidden));
    let turn = |words: &str, most: usize| match open {
        true => hidden.open(words, most),
        false => (code::closed(words).to_string(), vec![]),
    };
    let (content, more) = match words_in(&mut parts) {
        Some(at) => {
            // What the card's other texts take is a line at most.
            let (words, more) = turn(at.as_str()?, v2::MAX_TEXT - 100);
            *at = words.into();
            (None, more)
        }
        None => {
            let (words, more) = turn(content, crate::render::DISCORD_LIMIT);
            (Some(words), more)
        }
    };
    let parts = serde_json::from_value(parts).ok()?;
    Some(Turned {
        content,
        parts,
        more,
    })
}

impl Shared {
    /// A press: the card's code shown on it, or taken off it.
    pub(super) async fn code_press(
        &self,
        i: &Interaction,
        question: &str,
        open: bool,
        discord: Option<DiscordOrigin>,
    ) {
        let told = match self.code_of(question, discord).await {
            Err(why) => why,
            Ok(hidden) => {
                let card = i
                    .message
                    .as_ref()
                    .and_then(|m| turn((&m.content, &m.components), question, (open, &hidden)));
                match card {
                    Some(c) => return self.code_shown(i, question, c).await,
                    None => "The card could not be read. Nothing changed.".into(),
                }
            }
        };
        let alone = InteractionResponseType::ChannelMessageWithSource;
        self.respond(i, alone, Some(told), true).await;
    }

    /// What the card of `question` hides, read as the presser; or what they are told.
    async fn code_of(
        &self,
        question: &str,
        discord: Option<DiscordOrigin>,
    ) -> Result<Hidden, String> {
        let listed: theseus_protocol::ConfirmListResult = self
            .rpc
            .call(
                method::CONFIRM_LIST,
                theseus_protocol::answer::ConfirmListParams { discord },
            )
            .await
            .map_err(|e| format!("Could not read it: {}", e.message))?;
        let mut all = listed.confirms.into_iter();
        let mut req = all.find(|c| c.correlation_id == question).ok_or(OVER)?;
        if req.may_answer != Some(true) {
            return Err(NOT_YOURS.into());
        }
        crate::render::leaving::request(&self.core.exits, &mut req);
        code::of(&req).ok_or_else(|| "This card hides nothing.".into())
    }

    /// Write the pressed card as `c`, then what goes to its presser alone.
    async fn code_shown(&self, i: &Interaction, question: &str, c: Turned) {
        let v2 = c.content.is_none();
        let masked = |s: String| command_reply::leaving(&self.core.exits, &s);
        let resp = InteractionResponse {
            kind: InteractionResponseType::UpdateMessage,
            data: Some(InteractionResponseData {
                content: c.content.map(masked),
                components: Some(c.parts),
                // An edit of such a message keeps its flag only where it says it.
                flags: v2.then_some(MessageFlags::IS_COMPONENTS_V2),
                allowed_mentions: Some(AllowedMentions::default()),
                ..Default::default()
            }),
        };
        let to = self.interact.interaction(i.application_id);
        if let Err(e) = to.create_response(i.id, &i.token, &resp).await {
            self.board.error("interaction response", None, e);
            return;
        }
        for part in c.more {
            self.followup(i, &part).await;
        }
        self.code_crossed(i, question, v2).await;
    }

    /// Its question was answered while the card was written: its settle may have come first, so the card is closed again.
    async fn code_crossed(&self, i: &Interaction, question: &str, v2: bool) {
        let a = self.core.kernel.action(question).ok().flatten();
        if a.is_none_or(|a| a.state == theseus_kernel::ActionState::Planned) {
            return;
        }
        let said = "This question was answered.";
        let to = self.interact.interaction(i.application_id);
        let none = AllowedMentions::default();
        let closed: Result<Vec<Component>, _> =
            serde_json::to_value(crate::render::card_v2::closed(said))
                .and_then(serde_json::from_value);
        let edit = to.update_response(&i.token).allowed_mentions(Some(&none));
        let r = match (v2, &closed) {
            (true, Ok(parts)) => edit.components(Some(parts)).await,
            _ => edit.content(Some(said)).components(Some(&[])).await,
        };
        if let Err(e) = r {
            self.board.error("a card's code", None, e);
        }
    }
}

#[cfg(test)]
mod tests;
