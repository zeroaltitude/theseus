//! `ontology.proposals_offer` (theseus-p4k9): when the owner asks to go
//! through Jev's waiting proposals in chat, a turn can only OFFER the cards.
//! The tool posts the first ten cards about the waiting PEOPLE to the owner's
//! direct messages (`proposal_cards`: their order, what they quote, and the
//! next ten), and answers nothing itself: only the owner's own press does
//! (`theseus-discord`'s `proposal_press`, as the presser, so the core judges
//! it as it judges the cockpit's). The listing already leaves out the owner's
//! own and his agents' names; a card never carries a handle, a session or its
//! title, or the role line Jev kept. A person whose bare first name two or
//! more people hold is posted with Reject alone; a person already carded within the window gets none again, unless their
//! proposals changed since (the old card then refuses, as stale, and says to ask again).

use std::fmt::Write as _;

use serde::Deserialize;
use serde_json::{json, Value};
use theseus_protocol::OntologyPersonProposals;
use theseus_tools::{parse, Backend, Plan, Retry, Tool, ToolClass, ToolCtx};

use crate::proposal_cards::{count, people_words, Posted, Quote, BATCH};
use crate::toolrun::{ToolRuntime, TurnCtx};

pub const OFFER: &str = "ontology.proposals_offer";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    #[serde(default)]
    limit: Option<u32>,
    #[serde(default)]
    min_confidence: Option<f64>,
}

/// The card's words for one person: their name, in how many conversations, how sure Jev is, and the sentences that
/// name them. Never a handle, a session, a title or the role line.
pub fn card_text(g: &OntologyPersonProposals, quotes: &[Quote]) -> String {
    let name = crate::secrets::look::clean(&g.name);
    let mut out = format!(
        "👤 **{name}**{} · {} · Jev {:.2}",
        if g.new { " (new)" } else { "" },
        count(g.sessions as usize, "conversation"),
        g.confidence_min
    );
    if (g.confidence_max - g.confidence_min).abs() > 0.005 {
        let _ = write!(out, "–{:.2}", g.confidence_max);
    }
    if !g.bands.is_empty() {
        let _ = write!(out, " · {}", g.bands.join("/"));
    }
    // The real-person score (issue 117): how sure Jev is the name is a person at all.
    if let Some(r) = g.real_min {
        let _ = write!(out, " · real {r:.2}");
    }
    for (words, place, day) in quotes {
        let _ = write!(out, "\n> “{words}” ({place}, {day})");
    }
    if quotes.is_empty() {
        out.push_str("\n> No sentence that names them could be found.");
    }
    if !g.first_names.is_empty() {
        let names: Vec<String> = g
            .first_names
            .iter()
            .map(|n| crate::secrets::look::clean(n))
            .collect();
        let _ = write!(out, "\nFirst names filed inside: {}.", names.join(", "));
    }
    if !g.ambiguous.is_empty() {
        let names: Vec<String> = g
            .ambiguous
            .iter()
            .map(|n| crate::secrets::look::clean(n))
            .collect();
        let _ = write!(
            out,
            "\n⚠️ A bare first name of {}: it is never accepted in bulk. Reject it here, or name \
             the person in the cockpit.",
            names.join(" or ")
        );
    }
    out.push_str(
        "\n**Accept** files every one of their conversations under them. **Reject** records a no.",
    );
    out
}

/// One card per person and per set of proposals is limited to once in the window `mcp::offer`
/// fixes: a person whose proposals changed since their last card gets a new one at once (the old
/// card refuses, as stale, and says to ask again), and an unchanged person is not carded twice.
pub(crate) fn target_of(key: &str, judgments: &[String]) -> String {
    use sha2::{Digest, Sha256};
    let mut ids: Vec<&str> = judgments.iter().map(String::as_str).collect();
    ids.sort_unstable();
    ids.dedup();
    let set = hex::encode(Sha256::digest(ids.join("\n").as_bytes()));
    format!("proposal:{key}:{}", &set[..16])
}

/// What the tool answers: how many cards, and what was left out.
fn answer(p: &Posted) -> String {
    let mut out = format!(
        "Posted {} about {} to the owner's direct messages. Nothing was answered: only the owner's press does that.",
        count(p.cards, "proposal card"),
        people_words(p.people)
    );
    if p.again > 0 {
        let _ = write!(
            out,
            " {} already have a card there from the last fifteen minutes.",
            people_words(p.again)
        );
    }
    if p.left > 0 {
        let _ = write!(
            out,
            " {} wait beyond these; the button \"Ten more\" under the cards brings the next, so do not call this again for them.",
            people_words(p.left)
        );
    }
    if p.hidden > 0 {
        let _ = write!(
            out,
            " {} more are the owner's and his agents' names, never carded.",
            p.hidden
        );
    }
    out
}

/// Register the tool in a daemon started from a config, as the look family is: a default test
/// config has none, so no request a test builds carries it, and the tests that tune a window to the
/// size of the tools block are not moved by a tool a real daemon always has.
pub fn register(cfg: &crate::Config, r: &mut theseus_tools::Registry) {
    if cfg.config_file.is_some() || cfg.config_copy.is_some() {
        r.register(std::sync::Arc::new(Offer));
    }
}

/// `ontology.proposals_offer`.
pub struct Offer;

impl Tool for Offer {
    fn name(&self) -> &str {
        OFFER
    }

    fn description(&self) -> &str {
        "Offer the owner the people Jev proposes as cards in their direct messages, when they ask in \
         words to go through them: each quotes what was said of the person and has Accept and \
         Reject. Ten cards a call, and a button under them for the next ten; `min_confidence` \
         narrows. It answers nothing: only the owner's own press does. The owner's own and his agents' names are never carded, and a bare first \
         name that two people hold carries Reject alone. Offered only in the owner's own \
         conversation, in a private place."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "limit": {"type": "integer", "description": "At most this many cards (1-10, 10)."},
                "min_confidence": {"type": "number", "description": "Only people Jev is at least this sure of (0-1)."}
            },
            "additionalProperties": false
        })
    }

    fn class(&self) -> ToolClass {
        ToolClass::Read
    }

    fn backend(&self) -> Backend {
        Backend::Harness
    }

    fn retry(&self) -> Retry {
        Retry::SafeToRepeat
    }

    fn plan(&self, input: &Value, _ctx: &ToolCtx) -> Result<Plan, String> {
        let i: Input = parse(input)?;
        Ok(Plan {
            summary: format!(
                "offer the owner up to {} proposal cards in their direct messages",
                i.limit.map_or(BATCH, |n| n as usize).clamp(1, BATCH)
            ),
            ..Default::default()
        })
    }
}

/// The one arm the dispatcher keeps for both offers: a Sign in button, or Jev's people.
pub fn offer(
    rt: &ToolRuntime,
    tc: &TurnCtx<'_>,
    name: &str,
    input: &Value,
) -> Result<(String, Value), String> {
    match name {
        crate::mcp::offer::OFFER => crate::mcp::offer::run(rt, tc, input),
        _ => run(rt, tc, input),
    }
}

/// Why this call may not offer cards, or `None` when it may: the wall `config.show` keeps, so
/// cards go out on the owner's own turn in a place only he writes in, never a task's, a shared
/// place's or another participant's.
pub(crate) fn refusal(tc: &TurnCtx<'_>) -> Option<String> {
    worded(crate::config_change::wall::refusal(tc))
}

/// The wall's refusal, in this tool's own words: cards name people.
pub(crate) fn worded(why: Option<&'static str>) -> Option<String> {
    use crate::config_change::wall;
    Some(match why? {
        w if w == wall::NOT_PRIVATE => {
            "proposal cards name people, so they are only for the owner's own private place".into()
        }
        w if w == wall::OTHERS_TURN => format!(
            "proposal cards name people, so they are only for the owner's own turn: {}",
            wall::OTHERS_TAIL
        ),
        w if w == wall::NOT_A_TASK => {
            "proposal cards are not for a task's session: report what is needed and the owner asks for them".into()
        }
        _ => "proposal cards are only for the owner's own conversation: this session belongs to a job or a connected client".into(),
    })
}

/// Run the offer: the cards to the owner's direct messages, or why not.
pub fn run(rt: &ToolRuntime, tc: &TurnCtx<'_>, input: &Value) -> Result<(String, Value), String> {
    if let Some(why) = refusal(tc) {
        return Err(why);
    }
    let i: Input = parse(input)?;
    let core = rt
        .look
        .core_handle()
        .ok_or("the core is not built, so no card can be offered")?;
    let limit = i.limit.map_or(BATCH, |n| n as usize).clamp(1, BATCH);
    // A person carded in the last minutes is not carded twice.
    let window = crate::mcp::offer::ONE_CARD_PER.as_millis() as u64;
    let since = theseus_protocol::now_unix_ms().saturating_sub(window);
    let p = crate::proposal_cards::post(&core, since, limit, i.min_confidence.unwrap_or(0.0))
        .map_err(|e| format!("the cards were not posted: {e:#}"))?;
    Ok((
        answer(&p),
        json!({"posted": p.cards, "people": p.people, "already_carded": p.again, "left": p.left,
               "answered": false}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every refusal of the wall is said in the cards' own words, and none says a setting changes.
    #[test]
    fn every_refusal_is_in_the_cards_own_words() {
        use crate::config_change::wall;
        for w in [
            wall::NOT_PRIVATE,
            wall::OTHERS_TURN,
            wall::NOT_A_TASK,
            wall::NOT_THE_OWNER,
        ] {
            let said = worded(Some(w)).unwrap();
            assert!(said.starts_with("proposal cards"), "{said}");
            assert!(!said.contains("config.propose"), "{said}");
        }
        assert_eq!(worded(None), None);
    }

    fn group(over: Value) -> OntologyPersonProposals {
        let mut v = json!({
            "key": "person:per_1", "name": "Marlo Quill", "new": false, "as_person": "per_1",
            "judgments": ["jdg_1"], "sessions": 3, "confidence_min": 0.61, "confidence_max": 0.72,
            "bands": ["confirm", "escalate"], "handles": ["@marlo-secret-handle"],
            "role_line": "owns the SECRET role", "titles": ["A private session title"],
            "first_names": [], "ambiguous": [], "at_ms": 0
        });
        for (k, x) in over.as_object().unwrap() {
            v[k] = x.clone();
        }
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn a_card_names_the_person_and_never_a_handle_title_or_role() {
        let t = card_text(&group(json!({})), &[]);
        assert!(
            t.contains("Marlo Quill") && t.contains("3 conversations"),
            "{t}"
        );
        assert!(
            t.contains("0.61–0.72") && t.contains("confirm/escalate"),
            "{t}"
        );
        for secret in ["secret-handle", "SECRET", "private session title"] {
            assert!(!t.contains(secret), "{secret} leaked: {t}");
        }
    }

    #[test]
    fn a_new_person_and_a_single_session_read_plainly() {
        let t = card_text(
            &group(json!({"new": true, "sessions": 1, "confidence_max": 0.61})),
            &[],
        );
        assert!(t.contains("(new)") && t.contains("1 conversation ·"), "{t}");
        assert!(!t.contains("0.61–"), "{t}");
    }

    #[test]
    fn an_ambiguous_name_says_it_is_never_accepted_in_bulk() {
        let t = card_text(&group(json!({"ambiguous": ["Eric A", "Eric B"]})), &[]);
        assert!(
            t.contains("Eric A or Eric B") && t.contains("never accepted in bulk"),
            "{t}"
        );
    }

    #[test]
    fn the_answer_says_what_was_left_out_and_that_nothing_was_answered() {
        let a = answer(&Posted {
            cards: 3,
            people: 12,
            again: 2,
            left: 4,
            hidden: 7,
        });
        for said in [
            "Posted 3 proposal cards about 12 people",
            "Nothing was answered",
            "2 people already",
            "4 people wait beyond",
            "7 more are the owner's",
        ] {
            assert!(a.contains(said), "{said}: {a}");
        }
    }

    #[test]
    fn a_card_quotes_where_and_when_or_says_it_found_nothing() {
        let q = (
            "Marlo Quill signed it.".into(),
            "#dock".into(),
            "Fri 25 Dec".into(),
        );
        let t = card_text(&group(json!({})), &[q]);
        assert!(
            t.contains("> “Marlo Quill signed it.” (#dock, Fri 25 Dec)"),
            "{t}"
        );
        assert!(!t.contains("could be found"), "{t}");
        let none = card_text(&group(json!({})), &[]);
        assert!(
            none.contains("No sentence that names them could be found"),
            "{none}"
        );
    }

    #[test]
    fn a_changed_set_of_proposals_is_carded_again_and_an_unchanged_one_is_not() {
        let js = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let was = target_of("person:per_1", &js(&["jdg_1", "jdg_2"]));
        assert_eq!(
            was,
            target_of("person:per_1", &js(&["jdg_2", "jdg_1"])),
            "order"
        );
        assert_ne!(
            was,
            target_of("person:per_1", &js(&["jdg_1"])),
            "one answered"
        );
        assert_ne!(
            was,
            target_of("person:per_1", &js(&["jdg_1", "jdg_2", "jdg_3"])),
            "one added"
        );
        assert_ne!(
            was,
            target_of("person:per_2", &js(&["jdg_1", "jdg_2"])),
            "another person"
        );
        assert!(
            was.starts_with("proposal:person:per_1:") && was.len() < 60,
            "{was}"
        );
    }
}
