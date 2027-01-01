//! A press on one of the owner's DM notices: which card's button it is. A
//! child of `runtime`, apart from it for the shape budget's file ceiling.

use theseus_protocol::DiscordOrigin;
use twilight_model::application::interaction::Interaction;
use twilight_model::http::interaction::InteractionResponseType;

use super::Shared;

/// What a press on an old card of a standing record says.
const RETIRED: &str = "Standing records are retired, so this button does nothing. A rule for every conversation is a \
                       line of your own instruction file: tell Theseus the line, and it asks you to add it.";

/// What a press on a card that nothing makes now says, by whose button it is: a standing record's, or a note's about his own work.
fn of_what_is_gone(custom_id: &str) -> Option<&'static str> {
    match custom_id.split(':').next() {
        Some("standing" | "orders-revoke") => Some(RETIRED),
        Some("snote") => Some(ONE_WORK),
        _ => None,
    }
}

/// What a press on an old note about work on himself says.
const ONE_WORK: &str = "This button does nothing any more: Theseus's work on himself is work like any other. `/pause` holds it all, and \
                        `/tasks` lists it.";

impl Shared {
    /// A press on one of the owner's DM notices: Jev's label, a question's, an old card's. Whether it was one of them.
    pub(super) async fn notice_press(
        &self,
        i: &Interaction,
        custom_id: &str,
        who: &str,
        discord: Option<DiscordOrigin>,
    ) -> bool {
        if let Some(press) = super::jev::parse(custom_id) {
            self.jev_press(i, press, who, discord).await;
        } else if let Some(press) = super::proposal_press::parse(custom_id) {
            self.proposal_press(i, press, discord).await;
        } else if let Some(press) = super::proposal_press::parse_people(custom_id) {
            self.people_press(i, press, discord).await;
        } else if let Some(press) = super::plans::parse(custom_id) {
            self.plan_press(i, press, who, discord).await;
        } else if let Some(press) = super::card_question::parse(custom_id) {
            self.card_question_press(i, press, who, discord).await;
        } else if let Some(press) = super::remind::parse(custom_id) {
            self.remind_press(i, press, who).await;
        } else if let Some(write) = super::onto_card::parse(custom_id) {
            self.onto_press(i, write, who, discord).await;
        } else if let Some(card_ms) = super::defcon::parse(custom_id) {
            self.defcon_press(i, card_ms, who, discord).await;
        } else {
            return self.notice_press_more(i, custom_id, who, discord).await;
        }
        true
    }

    /// The rest of `notice_press`'s chain, apart from it for clippy's complexity limit.
    async fn notice_press_more(
        &self,
        i: &Interaction,
        custom_id: &str,
        who: &str,
        discord: Option<DiscordOrigin>,
    ) -> bool {
        if let Some(post) = super::told::parse(custom_id) {
            self.told_press(i, post, who, discord).await;
        } else if let Some(press) = super::persona_soul::parse(custom_id) {
            self.persona_soul_press(i, press, who).await;
        } else if let Some(press) = super::mcp_sign_in::parse(custom_id) {
            self.mcp_sign_in_press(i, press, who).await;
        } else if let Some(press) = super::google_sign_in::parse(custom_id) {
            self.google_sign_in_press(i, press, who).await;
        } else if super::aws_alerts::parse(custom_id) {
            self.aws_alerts_press(i).await;
        } else if super::content::parse(custom_id) {
            self.content_press(i).await;
        } else if let Some(press) = super::ask::parse(custom_id) {
            self.ask_press(i, press, who, discord).await;
        } else if let Some(q) = super::ask::parse_again(custom_id) {
            self.ask_again_press(i, q, who, discord).await;
        } else if let Some(q) = super::ask::parse_details(custom_id) {
            self.ask_details(i, &q, discord).await;
        } else if let Some(press) = super::failed_task::parse(custom_id) {
            self.failed_task_press(i, press, discord).await;
        } else {
            return self.notice_press_last(i, custom_id, who, discord).await;
        }
        true
    }

    /// The end of the chain: a card's code, a pursuit's buttons, and those of a card of what is retired, answered with what took its
    /// place.
    async fn notice_press_last(
        &self,
        i: &Interaction,
        custom_id: &str,
        who: &str,
        discord: Option<DiscordOrigin>,
    ) -> bool {
        if let Some((q, open)) = super::code_press::parse(custom_id) {
            self.code_press(i, &q, open, discord).await;
        } else if let Some((verb, task)) = super::pursuit_press::parse(custom_id) {
            self.pursuit_press(i, verb, &task, who, discord).await;
        } else if let Some(said) = of_what_is_gone(custom_id) {
            self.respond(
                i,
                InteractionResponseType::ChannelMessageWithSource,
                Some(said.into()),
                true,
            )
            .await;
        } else {
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_buttons_of_old_cards_are_known() {
        for id in [
            "standing:undo:std_1",
            "standing:keep:ask_1",
            "orders-revoke:std_1",
        ] {
            assert_eq!(of_what_is_gone(id), Some(RETIRED), "{id}");
        }
        assert_eq!(of_what_is_gone("snote:halt"), Some(ONE_WORK));
        assert_eq!(of_what_is_gone("card:keep:cdp_1"), None);
        assert!(RETIRED.contains("instruction file"));
    }
}
