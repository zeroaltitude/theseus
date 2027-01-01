//! A person Jev proposes, as a card in the owner's DM (theseus-p4k9): one
//! card per person, however many sessions proposed them, with **Accept** and
//! **Reject**. A press is `ontology.proposal.accept_all` or `.reject_all`
//! for that person's proposals, as the presser, from where they pressed, so
//! the core judges it as it judges the cockpit's: the owner, from a private
//! place. Nothing is answered without a press. The button carries only a
//! short hash of the person's key and a hash of the proposals the card showed
//! (its snapshot); a press reads the live group again and answers only when
//! the group's proposals are exactly that snapshot, so a card that went stale
//! (a proposal added, or answered, since) answers nothing and says so. A
//! person whose first name is ambiguous carries **Reject** alone: it is never
//! accepted in bulk.
//! A card about several people (`theseus_core::proposal_cards`) is answered person by person in the same way, for
//! those whose proposals still are what it showed; **One by one** and **Ten more** only post cards.
//! A child of `runtime`, apart from it for the shape budget's file ceiling.

use serde_json::{json, Value};
use theseus_core::proposal_cards as cards;
use theseus_protocol::{
    method, DiscordOrigin, LedgerKind, OntologyPersonProposals, OntologyProposalAcceptAllParams,
    OntologyProposalAcceptAllResult, OntologyProposalRejectAllParams,
    OntologyProposalRejectAllResult, OntologyProposalsParams, OntologyProposalsResult,
};
use twilight_model::application::interaction::Interaction;
use twilight_model::channel::message::component::{ActionRow, Button, ButtonStyle, Component};
use twilight_model::http::interaction::InteractionResponseType;

use super::Shared;

/// A card button's custom id: `prop:<a|r>:<hash of the person's key>:<hash of its snapshot>`.
const PREFIX: &str = "prop";

/// The most groups a press reads to find its person.
const SCAN: u32 = 1000;

/// What a press answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Answer {
    Accept,
    Reject,
}

impl Answer {
    fn letter(self) -> char {
        match self {
            Self::Accept => 'a',
            Self::Reject => 'r',
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Accept => "accepted",
            Self::Reject => "rejected",
        }
    }
}

/// A person's key as sixteen hex digits (FNV-1a): short enough for a custom
/// id, and the same wherever it is computed.
pub(crate) fn hash_of(key: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in key.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// The proposals a card showed, as one hash: the judgments sorted, so the same set is the same
/// snapshot wherever it is computed, and a set with one more or one fewer is not.
pub(crate) fn snapshot_of(judgments: &[String]) -> String {
    let mut ids: Vec<&str> = judgments.iter().map(String::as_str).collect();
    ids.sort_unstable();
    ids.dedup();
    hash_of(&ids.join("\n"))
}

fn button(answer: Answer, key: &str, snap: &str, words: &str, style: ButtonStyle) -> Component {
    let id = format!("{PREFIX}:{}:{}:{snap}", answer.letter(), hash_of(key));
    button_of(id, words, style)
}

fn button_of(id: String, words: &str, style: ButtonStyle) -> Component {
    Component::Button(Button {
        id: None,
        custom_id: Some(id),
        disabled: false,
        emoji: None,
        label: Some(words.to_string()),
        style,
        url: None,
        sku_id: None,
    })
}

/// A person card's buttons, for the person's key and the snapshot of what the card showed. An
/// ambiguous person offers Reject alone.
pub(crate) fn buttons((key, ambiguous, snap): &(String, bool, String)) -> Vec<Component> {
    let (key, ambiguous) = (key.as_str(), *ambiguous);
    let mut row = Vec::new();
    if !ambiguous {
        row.push(button(
            Answer::Accept,
            key,
            snap,
            "Accept",
            ButtonStyle::Success,
        ));
    }
    row.push(button(
        Answer::Reject,
        key,
        snap,
        "Reject",
        ButtonStyle::Danger,
    ));
    vec![Component::ActionRow(ActionRow {
        id: None,
        components: row,
    })]
}

/// The buttons of a card about several people, or of "Ten more".
pub(crate) fn people_buttons(row: &[(String, &'static str)]) -> Vec<Component> {
    let style = |words: &str| match words {
        "Accept all" => ButtonStyle::Success,
        "Reject all" => ButtonStyle::Danger,
        _ => ButtonStyle::Secondary,
    };
    vec![Component::ActionRow(ActionRow {
        id: None,
        components: (row.iter())
            .map(|(id, words)| button_of(id.clone(), words, style(words)))
            .collect(),
    })]
}

/// A press on one of those: `prop:<A|R|O>:<the card>`, or `prop:M:<what the next ten are read with>`.
pub(crate) fn parse_people(custom_id: &str) -> Option<(char, String)> {
    let rest = custom_id.strip_prefix(PREFIX)?.strip_prefix(':')?;
    let (letter, what) = rest.split_once(':')?;
    let letter = (letter.chars().next()).filter(|c| letter.len() == 1 && "AROM".contains(*c))?;
    Some((letter, what.to_string()))
}

/// A press: its answer, the hash of the person's key, and the hash of the card's snapshot.
pub(crate) fn parse(custom_id: &str) -> Option<(Answer, String, String)> {
    let rest = custom_id.strip_prefix(PREFIX)?.strip_prefix(':')?;
    let mut parts = rest.splitn(3, ':');
    let answer = match parts.next()? {
        "a" => Answer::Accept,
        "r" => Answer::Reject,
        _ => return None,
    };
    let (hash, snap) = (parts.next()?, parts.next()?);
    let hex = |h: &str| h.len() == 16 && h.chars().all(|c| c.is_ascii_hexdigit());
    (hex(hash) && hex(snap)).then(|| (answer, hash.to_string(), snap.to_string()))
}

/// The courier's draw of the core's `proposal_card` post: its words, its custom-id stem, and the
/// person's key, whether they are ambiguous, and the snapshot of the proposals the post named
/// (a post that names none has the empty snapshot, which no live group matches).
pub(crate) fn card(body: &Value, correlation_id: &str) -> (String, String, crate::render::Buttons) {
    let (text, stem) = (
        body["text"].as_str().unwrap_or("").to_string(),
        format!("{PREFIX}:{correlation_id}"),
    );
    let id = |letter: &str, what: &str| format!("{PREFIX}:{letter}:{what}");
    if let Some(was) = body["more"].as_str() {
        let row = vec![(id("M", was), "Ten more")];
        return (text, stem, crate::render::Buttons::People(row));
    }
    if let Some(group) = body["group"].as_str() {
        let answer = match body["accept"] == true {
            true => (id("A", group), "Accept all"),
            false => (id("R", group), "Reject all"),
        };
        let row = vec![answer, (id("O", group), "One by one")];
        return (text, stem, crate::render::Buttons::People(row));
    }
    let key = body["key"].as_str().unwrap_or("").to_string();
    let shown: Vec<String> = body["judgments"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|j| j.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    (
        text,
        stem,
        crate::render::Buttons::Proposal((key, body["ambiguous"] == true, snapshot_of(&shown))),
    )
}

/// The group a hash names, among the live groups.
fn find<'a>(r: &'a OntologyProposalsResult, hash: &str) -> Option<&'a OntologyPersonProposals> {
    r.people.iter().find(|g| hash_of(&g.key) == hash)
}

impl Shared {
    /// A person card's button: the person's live proposals are answered as
    /// the presser's act. A refused press tells only the presser why.
    pub(super) async fn proposal_press(
        &self,
        i: &Interaction,
        (answer, hash, snap): (Answer, String, String),
        discord: Option<DiscordOrigin>,
    ) {
        self.respond(
            i,
            InteractionResponseType::DeferredUpdateMessage,
            None,
            false,
        )
        .await;
        let text = self.proposal_answer(answer, &hash, &snap, discord).await;
        self.followup(i, &text).await;
    }

    async fn proposal_answer(
        &self,
        answer: Answer,
        hash: &str,
        snap: &str,
        discord: Option<DiscordOrigin>,
    ) -> String {
        let read = self
            .rpc
            .call::<_, OntologyProposalsResult>(
                method::ONTOLOGY_PROPOSALS,
                OntologyProposalsParams {
                    limit: Some(SCAN),
                    by_person: true,
                    ..Default::default()
                },
            )
            .await;
        let Ok(read) = read else {
            return "⚠️ The proposals could not be read just now, so nothing was answered.".into();
        };
        let Some(group) = find(&read, hash) else {
            return "That person has no waiting proposal now: it was answered already, or Jev \
                    withdrew it. Nothing was changed."
                .into();
        };
        if snapshot_of(&group.judgments) != snap {
            return "This card is out of date: that person's proposals changed since it was \
                    posted. Nothing was answered; ask for fresh cards."
                .into();
        }
        if answer == Answer::Accept && !group.ambiguous.is_empty() {
            return format!(
                "🔒 {} is a bare first name of {}. It is never accepted in bulk: name the person \
                 in the cockpit.",
                group.name,
                group.ambiguous.join(" or ")
            );
        }
        let n = group.judgments.len();
        match self.answer_person(answer, group, discord).await {
            Ok(0) => format!(
                "{}: none of their proposals was taken: another answer got there first, or they \
                 are no longer waiting. Nothing changed.",
                group.name
            ),
            Ok(took) => format!(
                "✅ {}: {took} of {n} proposals {}.",
                group.name,
                answer.word()
            ),
            Err(e) => failed_words(&e),
        }
    }

    /// One person's proposals answered as the presser's act: how many were taken.
    async fn answer_person(
        &self,
        answer: Answer,
        group: &OntologyPersonProposals,
        discord: Option<DiscordOrigin>,
    ) -> Result<usize, crate::rpc_client::CallError> {
        let judgments = group.judgments.clone();
        let done = match answer {
            Answer::Accept => self
                .rpc
                .call::<_, OntologyProposalAcceptAllResult>(
                    method::ONTOLOGY_PROPOSAL_ACCEPT_ALL,
                    OntologyProposalAcceptAllParams {
                        judgments: judgments.clone(),
                        as_person: Some(group.as_person.clone()),
                        discord,
                        ..Default::default()
                    },
                )
                .await
                .map(|done| done.accepted.len()),
            Answer::Reject => self
                .rpc
                .call::<_, OntologyProposalRejectAllResult>(
                    method::ONTOLOGY_PROPOSAL_REJECT_ALL,
                    OntologyProposalRejectAllParams {
                        judgments: judgments.clone(),
                        discord,
                        ..Default::default()
                    },
                )
                .await
                .map(|done| done.rejected.len()),
        };
        self.core.binding_ledger(
            LedgerKind::DiscordLabel,
            None,
            json!({"person": group.key, "label": answer.word(), "by": "card press",
                   "ok": done.is_ok(), "proposals": judgments.len(),
                   "taken": done.as_ref().ok(),
                   "error": done.as_ref().err().map(|e| e.code)}),
        );
        done
    }

    /// A press on a card about several people, or on "Ten more".
    pub(super) async fn people_press(
        &self,
        i: &Interaction,
        (letter, what): (char, String),
        discord: Option<DiscordOrigin>,
    ) {
        let kind = InteractionResponseType::DeferredUpdateMessage;
        self.respond(i, kind, None, false).await;
        let his = i.author_id().is_some_and(|u| self.is_owner(u.get()));
        let said = match (his, letter) {
            (false, _) => Ok(NOT_HIS.to_string()),
            (_, 'M') => cards::more(&self.core, &what).map(|p| match (p.cards, p.left) {
                (0, _) => "📇 Nobody else waits.".into(),
                (_, 0) => "📇 Those were the last.".into(),
                _ => String::new(),
            }),
            (_, 'O') => cards::each(&self.core, &what).map(|n| match n {
                0 => "Nobody on this card waits any more as it showed them.".into(),
                _ => format!("📇 {}, a card each.", cards::people_words(n)),
            }),
            (_, 'A') => self.answer_people(Answer::Accept, &what, discord).await,
            _ => self.answer_people(Answer::Reject, &what, discord).await,
        };
        let said = said.unwrap_or_else(|e| {
            tracing::warn!(error = %format!("{e:#}"), "a press on a card about several people failed");
            "⚠️ The people who wait could not be read just now. Press again in a moment.".into()
        });
        if !said.is_empty() {
            self.followup(i, &said).await;
        }
    }

    /// Everyone on the card `id` who still waits as it showed them, answered one after the other.
    async fn answer_people(
        &self,
        answer: Answer,
        id: &str,
        discord: Option<DiscordOrigin>,
    ) -> anyhow::Result<String> {
        let (people, listed) = cards::members(&self.core, id)?;
        let mut took = 0;
        for g in &people {
            match self.answer_person(answer, g, discord.clone()).await {
                Ok(n) => took += usize::from(n > 0),
                Err(e) => {
                    return Ok(format!(
                        "{took} of {listed} {}. {}",
                        answer.word(),
                        failed_words(&e)
                    ))
                }
            }
        }
        let mut said = format!("✅ {took} of {listed} {}.", answer.word());
        if took < listed {
            said.push_str(" The others were answered already, or changed since this card: ask for fresh cards.");
        }
        Ok(said)
    }
}

/// What a press that is not the owner's is told.
const NOT_HIS: &str =
    "🔐 Your answer did not count: only the owner can answer these cards, from a private place. \
                       Nothing was changed.";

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

    fn group(key: &str, ambiguous: &[&str]) -> OntologyPersonProposals {
        serde_json::from_value(json!({
            "key": key, "name": "Marlo Quill", "new": false, "as_person": "per_1",
            "judgments": ["jdg_1", "jdg_2"], "sessions": 2,
            "confidence_min": 0.6, "confidence_max": 0.7, "bands": ["confirm"],
            "handles": [], "role_line": null, "titles": [], "first_names": [],
            "ambiguous": ambiguous, "at_ms": 0
        }))
        .unwrap()
    }

    fn ids3(key: &str, ambiguous: bool, shown: &[&str]) -> Vec<String> {
        let shown: Vec<String> = shown.iter().map(|s| s.to_string()).collect();
        ids(&buttons(&(key.to_string(), ambiguous, snapshot_of(&shown))))
    }

    #[test]
    fn a_person_has_accept_and_reject_and_parses_back() {
        let key = "person:per_1";
        let got = ids3(key, false, &["jdg_1", "jdg_2"]);
        let (h, snap) = (
            hash_of(key),
            snapshot_of(&["jdg_1".to_string(), "jdg_2".to_string()]),
        );
        assert_eq!(
            got,
            [format!("prop:a:{h}:{snap}"), format!("prop:r:{h}:{snap}")]
        );
        for id in &got {
            assert!(id.len() <= 100, "Discord's limit");
        }
        assert_eq!(
            parse(&got[0]),
            Some((Answer::Accept, h.clone(), snap.clone()))
        );
        assert_eq!(parse(&got[1]), Some((Answer::Reject, h, snap)));
    }

    #[test]
    fn a_card_is_tied_to_the_proposals_it_showed() {
        let shown = |v: &[&str]| snapshot_of(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        // The order a group lists them in does not matter; a proposal more or fewer does.
        assert_eq!(shown(&["jdg_1", "jdg_2"]), shown(&["jdg_2", "jdg_1"]));
        assert_ne!(shown(&["jdg_1"]), shown(&["jdg_1", "jdg_2"]), "one added");
        assert_ne!(
            shown(&["jdg_1", "jdg_2"]),
            shown(&["jdg_2"]),
            "one answered"
        );
        assert_ne!(shown(&["jdg_1"]), shown(&["jdg_3"]), "a later batch");
        assert_ne!(shown(&[]), shown(&["jdg_1"]));
    }

    #[test]
    fn a_post_without_a_snapshot_has_the_empty_one_that_no_live_group_matches() {
        let body = json!({"key": "person:per_1", "ambiguous": false, "text": "t"});
        let (_, _, crate::render::Buttons::Proposal((_, _, snap))) = card(&body, "c1") else {
            panic!("a proposal card")
        };
        assert_eq!(snap, snapshot_of(&[]));
        assert_ne!(snap, snapshot_of(&["jdg_1".to_string()]));
        let with = json!({"key": "person:per_1", "judgments": ["jdg_1", "jdg_2"], "text": "t"});
        let (_, stem, crate::render::Buttons::Proposal((key, amb, snap))) = card(&with, "c1")
        else {
            panic!("a proposal card")
        };
        assert_eq!(
            (key.as_str(), amb, stem.as_str()),
            ("person:per_1", false, "prop:c1")
        );
        assert_eq!(
            snap,
            snapshot_of(&["jdg_2".to_string(), "jdg_1".to_string()])
        );
    }

    #[test]
    fn a_card_of_several_people_and_ten_more_have_their_buttons_and_parse_back() {
        let of = |body: Value| {
            let (_, _, crate::render::Buttons::People(row)) = card(&body, "c1") else {
                panic!("a card about several people")
            };
            assert!(row.iter().all(|(id, _)| id.len() <= 100), "Discord's limit");
            assert_eq!(ids(&people_buttons(&row)).len(), row.len());
            let words: Vec<&str> = row.iter().map(|(_, w)| *w).collect();
            let press: Vec<_> = row.iter().filter_map(|(id, _)| parse_people(id)).collect();
            (words, press)
        };
        let (words, press) = of(json!({"group": "ab12", "accept": false, "text": "t"}));
        assert_eq!(words, ["Reject all", "One by one"]);
        assert_eq!(
            press,
            [('R', "ab12".to_string()), ('O', "ab12".to_string())]
        );
        let (words, _) = of(json!({"group": "ab12", "accept": true, "text": "t"}));
        assert_eq!(words, ["Accept all", "One by one"]);
        let (words, press) = of(json!({"more": "1700000000000:0", "text": "t"}));
        assert_eq!(words, ["Ten more"]);
        assert_eq!(press, [('M', "1700000000000:0".to_string())]);
        let h = "0123456789abcdef";
        assert_eq!(
            parse_people(&format!("prop:a:{h}:{h}")),
            None,
            "one person's"
        );
        assert_eq!(parse("prop:A:ab12"), None);
    }

    #[test]
    fn an_ambiguous_person_offers_reject_alone() {
        let got = ids3("name:eric", true, &["jdg_1"]);
        assert_eq!(got.len(), 1);
        assert!(got[0].starts_with("prop:r:"));
    }

    #[test]
    fn the_hash_is_stable_and_tells_keys_apart() {
        assert_eq!(hash_of("name:eric"), hash_of("name:eric"));
        assert_ne!(hash_of("name:eric"), hash_of("name:erin"));
        assert_eq!(
            hash_of("name:a very long name ".repeat(20).as_str()).len(),
            16
        );
    }

    #[test]
    fn a_press_that_is_not_a_persons_does_not_parse() {
        let h = "0123456789abcdef";
        assert_eq!(parse(&format!("prop:x:{h}:{h}")), None);
        assert_eq!(
            parse(&format!("prop:a:{h}")),
            None,
            "no snapshot: a card of the old form"
        );
        assert_eq!(parse(&format!("prop:a:0123:{h}")), None);
        assert_eq!(parse(&format!("prop:a:{h}:0123")), None);
        assert_eq!(parse(&format!("prop:a:0123456789abcdeg:{h}")), None);
        assert_eq!(parse(&format!("prop:a:zzzzzzzzzzzzzzzz:{h}")), None);
        assert_eq!(parse("jev:right:jdg_1"), None);
    }

    #[test]
    fn a_press_finds_its_group_by_hash_and_no_other() {
        let r = OntologyProposalsResult {
            people: vec![
                group("person:per_1", &[]),
                group("name:eric", &["Eric A", "Eric B"]),
            ],
            ..Default::default()
        };
        assert_eq!(find(&r, &hash_of("name:eric")).unwrap().key, "name:eric");
        assert!(find(&r, &hash_of("name:nobody")).is_none());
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
