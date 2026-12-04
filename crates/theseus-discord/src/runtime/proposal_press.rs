//! A press on one of Jev's waiting proposals (theseus-p4k9): the owner's DM
//! card for one proposal has **Accept** and **Reject**. A press is
//! `ontology.proposal.accept` or `ontology.proposal.reject` as the presser,
//! from where they pressed, so the core judges it as it judges the cockpit's:
//! the owner, from a private place. Nothing is answered without a press. A
//! proposal whose name is ambiguous carries no Accept: it names the
//! candidates, and the owner answers it by hand. A child of `runtime`, apart
//! from it for the shape budget's file ceiling.

use serde_json::{json, Value};
use theseus_protocol::{
    method, DiscordOrigin, LedgerKind, OntologyProposalAcceptParams, OntologyProposalAnswered,
    OntologyProposalRejectParams,
};
use twilight_model::application::interaction::Interaction;
use twilight_model::channel::message::component::{ActionRow, Button, ButtonStyle, Component};
use twilight_model::http::interaction::InteractionResponseType;

use super::Shared;

/// A proposal button's custom id: `prop:<accept|reject>:<judgment>`.
const PREFIX: &str = "prop";

/// What a press answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Answer {
    Accept,
    Reject,
}

impl Answer {
    fn word(self) -> &'static str {
        match self {
            Self::Accept => "accept",
            Self::Reject => "reject",
        }
    }
}

fn button(answer: Answer, judgment: &str, words: &str, style: ButtonStyle) -> Component {
    Component::Button(Button {
        id: None,
        custom_id: Some(format!("{PREFIX}:{}:{judgment}", answer.word())),
        disabled: false,
        emoji: None,
        label: Some(words.to_string()),
        style,
        url: None,
        sku_id: None,
    })
}

/// A proposal's buttons. An ambiguous one offers Reject alone: an accept of a
/// bare first name is never taken without the owner naming the person.
pub(crate) fn buttons(judgment: &str, ambiguous: bool) -> Vec<Component> {
    let mut row = Vec::new();
    if !ambiguous {
        row.push(button(
            Answer::Accept,
            judgment,
            "Accept",
            ButtonStyle::Success,
        ));
    }
    row.push(button(
        Answer::Reject,
        judgment,
        "Reject",
        ButtonStyle::Danger,
    ));
    vec![Component::ActionRow(ActionRow {
        id: None,
        components: row,
    })]
}

/// A press: its answer and the judgment it answers.
pub(crate) fn parse(custom_id: &str) -> Option<(Answer, String)> {
    let rest = custom_id.strip_prefix(PREFIX)?.strip_prefix(':')?;
    let (word, judgment) = rest.split_once(':')?;
    let answer = match word {
        "accept" => Answer::Accept,
        "reject" => Answer::Reject,
        _ => return None,
    };
    (judgment.starts_with("jdg_")
        && judgment
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'))
    .then(|| (answer, judgment.to_string()))
}

impl Shared {
    /// A proposal's button: the answer goes to the core as the presser, from
    /// where they pressed. A refused press tells only the presser why; an
    /// answered one says what was written.
    pub(super) async fn proposal_press(
        &self,
        i: &Interaction,
        (answer, judgment): (Answer, String),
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
        let r = match answer {
            Answer::Accept => {
                self.rpc
                    .call::<_, OntologyProposalAnswered>(
                        method::ONTOLOGY_PROPOSAL_ACCEPT,
                        OntologyProposalAcceptParams {
                            judgment: judgment.clone(),
                            discord,
                            ..Default::default()
                        },
                    )
                    .await
            }
            Answer::Reject => {
                self.rpc
                    .call::<_, OntologyProposalAnswered>(
                        method::ONTOLOGY_PROPOSAL_REJECT,
                        OntologyProposalRejectParams {
                            judgment: judgment.clone(),
                            discord,
                            ..Default::default()
                        },
                    )
                    .await
            }
        };
        self.core.binding_ledger(
            LedgerKind::DiscordLabel,
            None,
            json!({"judgment": judgment, "label": answer.word(), "by": who, "ok": r.is_ok(),
                   "error": r.as_ref().err().map(|e| e.message.clone())}),
        );
        let text = match r {
            Ok(done) => format!("✅ {} recorded as **{}**.", done.judgment, done.label),
            Err(e) => {
                let why = e
                    .data
                    .get("why")
                    .and_then(Value::as_str)
                    .unwrap_or(&e.message);
                match e.code == theseus_protocol::error_code::REFUSED {
                    true => format!("🔐 Your answer did not count: {why}."),
                    false => format!("⚠️ The answer was not written: {}", e.message),
                }
            }
        };
        self.followup(i, &text).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(b: &[Component]) -> Vec<String> {
        let Component::ActionRow(row) = &b[0] else {
            panic!("a row")
        };
        row.components
            .iter()
            .filter_map(|c| match c {
                Component::Button(b) => b.custom_id.clone(),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_proposal_has_accept_and_reject_and_parses_back() {
        let got = ids(&buttons("jdg_0123", false));
        assert_eq!(got, ["prop:accept:jdg_0123", "prop:reject:jdg_0123"]);
        for id in &got {
            assert!(id.len() <= 100, "Discord's limit");
        }
        assert_eq!(
            parse("prop:accept:jdg_0123"),
            Some((Answer::Accept, "jdg_0123".into()))
        );
        assert_eq!(
            parse("prop:reject:jdg_0123"),
            Some((Answer::Reject, "jdg_0123".into()))
        );
    }

    #[test]
    fn an_ambiguous_name_offers_reject_alone() {
        assert_eq!(ids(&buttons("jdg_9", true)), ["prop:reject:jdg_9"]);
    }

    #[test]
    fn a_press_that_is_not_a_proposals_does_not_parse() {
        assert_eq!(parse("prop:maybe:jdg_1"), None);
        assert_eq!(parse("prop:accept:act_1"), None);
        assert_eq!(parse("prop:accept:"), None);
        assert_eq!(parse("prop:accept:jdg_1;drop"), None);
        assert_eq!(parse("jev:right:jdg_1"), None);
        assert_eq!(parse("confirm:approve:act_1"), None);
    }
}
