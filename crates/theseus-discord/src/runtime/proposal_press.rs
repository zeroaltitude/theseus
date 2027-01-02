//! The cards about the people Jev proposes, in the owner's DM (theseus-p4k9, issue 68). The core makes them
//! (`theseus_core::proposal_cards`): one person or several, their words and their buttons, each of which carries the
//! card's id. **Accept** and **Reject** are `ontology.proposal.accept_all` or `.reject_all` for the proposals of the
//! card's people, as the presser, from where they pressed, so the core judges it as it judges the cockpit's: the
//! owner, from a private place. Nothing is answered without a press. A press reads who still waits with exactly the
//! proposals the card showed, and answers for those alone, so a card that went stale (a proposal added, or answered,
//! since) answers nothing and says so. **One by one** and **Ten more** only post cards.
//! A child of `runtime`, apart from it for the shape budget's file ceiling.

use serde_json::{json, Value};
use theseus_core::proposal_cards as cards;
use theseus_protocol::{
    method, DiscordOrigin, LedgerKind, OntologyPersonProposals, OntologyProposalAcceptAllParams,
    OntologyProposalAcceptAllResult, OntologyProposalRejectAllParams,
    OntologyProposalRejectAllResult,
};
use twilight_model::application::interaction::Interaction;
use twilight_model::channel::message::component::{ActionRow, Button, ButtonStyle, Component};
use twilight_model::http::interaction::InteractionResponseType;

use super::Shared;

/// A card's buttons, as the core named them: each one's custom id and words.
pub(crate) fn buttons(row: &[[String; 2]]) -> Vec<Component> {
    let one = |[id, words]: &[String; 2]| {
        Component::Button(Button {
            id: None,
            custom_id: Some(id.clone()),
            disabled: false,
            emoji: None,
            label: Some(words.clone()),
            style: match words.as_str() {
                "Accept" | "Accept all" => ButtonStyle::Success,
                "Reject" | "Reject all" => ButtonStyle::Danger,
                _ => ButtonStyle::Secondary,
            },
            url: None,
            sku_id: None,
        })
    };
    if row.is_empty() {
        return Vec::new();
    }
    vec![Component::ActionRow(ActionRow {
        id: None,
        components: row.iter().map(one).collect(),
    })]
}

/// A press, `prop:<which>:<what it carries>`: the card's id for `A`ccept, `R`eject and `O`ne by one, and for `M`ore
/// what the next ten are read with. `a` and `r` are the cards of before build 351.
pub(crate) fn parse(custom_id: &str) -> Option<(char, String)> {
    let (which, what) = custom_id.strip_prefix("prop:")?.split_once(':')?;
    let which = which.parse().ok().filter(|c| "AROMar".contains(*c))?;
    Some((which, what.to_string()))
}

/// The courier's draw of the core's `proposal_card` post: its words, its custom-id stem and its buttons.
pub(crate) fn card(body: &Value, correlation_id: &str) -> (String, String, crate::render::Buttons) {
    let row = serde_json::from_value(body["row"].clone()).unwrap_or_default();
    (
        body["text"].as_str().unwrap_or("").to_string(),
        format!("prop:{correlation_id}"),
        crate::render::Buttons::Proposal(row),
    )
}

impl Shared {
    /// A press on one of the cards. A refused press tells only the presser why.
    pub(super) async fn proposal_press(
        &self,
        i: &Interaction,
        (which, what): (char, String),
        discord: Option<DiscordOrigin>,
    ) {
        let kind = InteractionResponseType::DeferredUpdateMessage;
        self.respond(i, kind, None, false).await;
        let his = i.author_id().is_some_and(|u| self.is_owner(u.get()));
        if !his {
            return self.followup(i, NOT_HIS).await;
        }
        // The proposals, and whole conversations for a quote: read off the threads that serve Discord.
        let core = self.core.clone();
        let read = tokio::task::spawn_blocking(move || read(&core, which, &what)).await;
        let said = match read.unwrap_or_else(|e| Err(e.into())) {
            Ok(Read::People(people)) => self.proposal_answer(which == 'A', &people, discord).await,
            Ok(Read::Said(said)) => said,
            Ok(Read::Erased) => {
                self.take_quote_out(i).await;
                return;
            }
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "a press on a proposal card failed");
                "⚠️ The proposals could not be read just now, so nothing was answered.".into()
            }
        };
        self.followup(i, &said).await;
    }

    /// The pressed card quotes a message that was erased since: its words go, and its buttons.
    async fn take_quote_out(&self, i: &Interaction) {
        let Some(m) = &i.message else { return };
        let edit = (self.http.update_message(m.channel_id, m.id))
            .content(Some(ERASED))
            .components(Some(&[]));
        if let Err(e) = edit.await {
            tracing::warn!(error = %e, "an erased message's words still stand on a proposal card");
            self.followup(i, ERASED).await;
        }
    }

    /// The proposals of `people` answered as the presser's act, and what that did.
    async fn proposal_answer(
        &self,
        accept: bool,
        people: &[OntologyPersonProposals],
        discord: Option<DiscordOrigin>,
    ) -> String {
        let (name, as_person) = match people {
            [] => return STALE.into(),
            [one] => (one.name.clone(), Some(one.as_person.clone())),
            _ => (cards::people_count(people.len()), None),
        };
        if let Some(g) = people.iter().find(|g| accept && !g.ambiguous.is_empty()) {
            return format!(
                "🔒 {} is a bare first name of {}. It is never accepted in bulk: name the person \
                 in the cockpit.",
                g.name,
                g.ambiguous.join(" or ")
            );
        }
        let word = if accept { "accepted" } else { "rejected" };
        let judgments: Vec<String> = people.iter().flat_map(|g| g.judgments.clone()).collect();
        let of = judgments.len();
        let done = match accept {
            true => self
                .rpc
                .call::<_, OntologyProposalAcceptAllResult>(
                    method::ONTOLOGY_PROPOSAL_ACCEPT_ALL,
                    OntologyProposalAcceptAllParams {
                        judgments,
                        as_person,
                        discord,
                        ..Default::default()
                    },
                )
                .await
                .map(|done| done.accepted.len()),
            false => self
                .rpc
                .call::<_, OntologyProposalRejectAllResult>(
                    method::ONTOLOGY_PROPOSAL_REJECT_ALL,
                    OntologyProposalRejectAllParams {
                        judgments,
                        discord,
                        ..Default::default()
                    },
                )
                .await
                .map(|done| done.rejected.len()),
        };
        let keys: Vec<&str> = people.iter().map(|g| g.key.as_str()).collect();
        self.core.binding_ledger(
            LedgerKind::DiscordLabel,
            None,
            json!({"person": keys.join(", "), "label": word, "by": "card press",
                   "ok": done.is_ok(), "proposals": of,
                   "taken": done.as_ref().ok(),
                   "error": done.as_ref().err().map(|e| e.code)}),
        );
        match done {
            Ok(0) => format!(
                "{name}: none of their proposals was taken: another answer got there first, or they \
                 are no longer waiting. Nothing changed."
            ),
            Ok(n) => format!("✅ {name}: {n} of {of} proposals {word}."),
            Err(e) => failed_words(&e),
        }
    }
}

/// What a press is for, once the store is read.
enum Read {
    People(Vec<OntologyPersonProposals>),
    Said(String),
    Erased,
}

fn read(core: &theseus_core::Core, which: char, what: &str) -> anyhow::Result<Read> {
    if which != 'M' && cards::quote_gone(core, what)? {
        return Ok(Read::Erased);
    }
    Ok(match which {
        'A' | 'R' => Read::People(cards::still(core, what)?.0),
        'M' => Read::Said(match cards::more(core, what)? {
            None => TWICE.into(),
            Some(p) if p.left == 0 => format!("📇 The last: {}.", cards::people_count(p.people)),
            Some(p) => format!("📇 {}.", cards::people_count(p.people)),
        }),
        'O' => Read::Said(match cards::each(core, what)? {
            None => TWICE.into(),
            Some(n) => format!("📇 {}, a card each.", cards::people_count(n)),
        }),
        _ => Read::Said(STALE.into()),
    })
}

/// What stands on a card whose quote was erased.
const ERASED: &str =
    "📇 A message this card quoted was erased since, so its words are gone from here. Nothing was \
                      answered; ask for fresh cards.";

/// What a press is told when nobody on its card waits as it showed them.
const STALE: &str = "This card is out of date: its people were answered already, or their proposals changed since it \
                     was posted. Nothing was answered; ask for fresh cards.";

/// What a second press of a button that brings cards is told.
const TWICE: &str = "📇 This button brought its cards already: they are further down.";

/// What a press that is not the owner's is told.
const NOT_HIS: &str =
    "🔐 Your answer did not count: only the owner can answer these cards, from a \
                       private place. Nothing was changed.";

/// What a press whose answer was refused or failed is told, in fixed words. The core's own text is
/// for its ledger: a refusal there names the presser by surface and id (`discord:<id> is not an
/// owner`), and this card shows no one an id or a username.
fn failed_words(e: &crate::rpc_client::CallError) -> String {
    match e.code == theseus_protocol::error_code::REFUSED {
        true => NOT_HIS.into(),
        false => "⚠️ The answer was not written. Ask for the proposals again to see where they \
                  stand."
            .into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_has_the_buttons_the_core_named_and_each_parses_back() {
        let row = json!([
            ["prop:A:ab12", "Accept"],
            ["prop:M:1700000000000:0.5:cd34", "Ten more"]
        ]);
        let body = json!({"row": row, "text": "t"});
        let (text, stem, crate::render::Buttons::Proposal(row)) = card(&body, "c1") else {
            panic!("a proposal card")
        };
        assert_eq!((text.as_str(), stem.as_str()), ("t", "prop:c1"));
        let Component::ActionRow(drawn) = &buttons(&row)[0] else {
            panic!("a row")
        };
        let press: Vec<_> = (drawn.components.iter())
            .filter_map(|c| match c {
                Component::Button(b) => parse(b.custom_id.as_deref()?),
                _ => None,
            })
            .collect();
        let of = |c, what: &str| (c, what.to_string());
        assert_eq!(press, [of('A', "ab12"), of('M', "1700000000000:0.5:cd34")]);
        assert_eq!(parse("prop:a:12:34"), Some(of('a', "12:34")), "an old card");
        for not in ["prop:x:ab12", "prop:A", "jev:right:jdg_1"] {
            assert_eq!(parse(not), None, "{not}");
        }
    }

    #[test]
    fn a_refused_or_failed_press_is_told_in_fixed_words_that_name_no_one() {
        use crate::rpc_client::CallError;
        let id = "discord:123456789012345678";
        let refused = CallError {
            code: theseus_protocol::error_code::REFUSED,
            message: format!("an ontology write from {id} does not count: {id} is not an owner."),
            data: json!({"who": id, "via": "discord", "why": format!("{id} is not an owner")}),
        };
        let failed = CallError {
            code: -32603,
            message: format!("the store refused {id}'s write"),
            data: Value::Null,
        };
        for e in [&refused, &failed] {
            let said = failed_words(e);
            assert!(
                !said.contains("discord") && !said.contains("1234567890"),
                "{said}"
            );
        }
        assert!(failed_words(&refused).contains("only the owner"));
        assert_ne!(failed_words(&refused), failed_words(&failed));
    }
}
