//! `ontology.proposals_offer` (theseus-p4k9): when the owner asks to go
//! through Jev's waiting proposals in chat, a turn can only OFFER the cards.
//! The tool posts one card per waiting PERSON to the owner's direct messages,
//! each with **Accept** and **Reject**, and answers nothing itself: only the
//! owner's own press does (`theseus-discord`'s `proposal_press`, as the
//! presser, so the core judges it as it judges the cockpit's). It reads
//! `ontology.proposals` by person, which already leaves out the owner's own
//! and his agents' names; a card never carries a handle, a session or its
//! title, or the role line Jev kept. A person whose bare first name two or
//! more people hold is posted with Reject alone. At most [`BATCH_MAX`] cards
//! a call, and a person already carded within the window gets none again, unless their
//! proposals changed since (the old card then refuses, as stale, and says to ask again).

use std::fmt::Write as _;

use serde::Deserialize;
use serde_json::{json, Value};
use theseus_protocol::{OntologyPersonProposals, OntologyProposalsParams};
use theseus_tools::{parse, Backend, Plan, Retry, Tool, ToolClass, ToolCtx};

use crate::toolrun::{ToolRuntime, TurnCtx};

pub const OFFER: &str = "ontology.proposals_offer";

/// The most cards one call posts. Fixed: no owner setting.
pub const BATCH_MAX: u32 = 25;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    #[serde(default)]
    limit: Option<u32>,
    #[serde(default)]
    min_confidence: Option<f64>,
}

/// The card's words for one person: their name, how many sessions, how sure
/// Jev is. Never a handle, a session, a title or the role line.
pub fn card_text(g: &OntologyPersonProposals) -> String {
    let name = crate::secrets::look::clean(&g.name);
    let mut out = format!(
        "👤 **{name}**{} · {} session{} · Jev {:.2}",
        if g.new { " (new)" } else { "" },
        g.sessions,
        if g.sessions == 1 { "" } else { "s" },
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
        "\n**Accept** files every one of their sessions under them. **Reject** records a no.",
    );
    out
}

/// One card per person and per set of proposals is limited to once in the window `mcp::offer`
/// fixes: a person whose proposals changed since their last card gets a new one at once (the old
/// card refuses, as stale, and says to ask again), and an unchanged person is not carded twice.
fn target_of(key: &str, judgments: &[String]) -> String {
    use sha2::{Digest, Sha256};
    let mut ids: Vec<&str> = judgments.iter().map(String::as_str).collect();
    ids.sort_unstable();
    ids.dedup();
    let set = hex::encode(Sha256::digest(ids.join("\n").as_bytes()));
    format!("proposal:{key}:{}", &set[..16])
}

/// What the tool answers: how many cards, and what was left out.
fn answer(posted: usize, again: usize, r: &theseus_protocol::OntologyProposalsResult) -> String {
    let mut out = format!(
        "Posted {posted} proposal card{} to the owner's direct messages. Nothing was answered: \
         only the owner's press of Accept or Reject does that.",
        if posted == 1 { "" } else { "s" }
    );
    if again > 0 {
        let _ = write!(
            out,
            " {again} person(s) already have a card there from the last fifteen minutes."
        );
    }
    if r.people_more > 0 {
        let _ = write!(
            out,
            " {} more people wait beyond this batch.",
            r.people_more
        );
    }
    if r.hidden > 0 {
        let _ = write!(
            out,
            " {} more are the owner's and his agents' names, never carded.",
            r.hidden
        );
    }
    if !r.proposals.is_empty() {
        let _ = write!(
            out,
            " {} topic proposals wait too; they are answered in the cockpit (a new topic needs a \
             name).",
            r.proposals.len() as u32 + r.more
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
        "Offer the owner Jev's waiting proposals as cards in their direct messages, one per \
         person, each with Accept and Reject, when they ask in words to go through them. At most \
         25 cards a call; `min_confidence` narrows. It answers nothing: only the owner's own \
         press does. The owner's own and his agents' names are never carded, and a bare first \
         name that two people hold carries Reject alone. Offered only in the owner's own \
         conversation, in a private place."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "limit": {"type": "integer", "description": "At most this many cards (1-25, 25)."},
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
                i.limit.unwrap_or(BATCH_MAX).clamp(1, BATCH_MAX)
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
        _ => "proposal cards are only for the owner's own conversation: this session belongs to a job, the self-improvement loop or a connected client".into(),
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
    let limit = i.limit.unwrap_or(BATCH_MAX).clamp(1, BATCH_MAX);
    let r = core
        .ontology_proposals(&OntologyProposalsParams {
            limit: Some(limit),
            by_person: true,
            min_confidence: i.min_confidence,
            ..Default::default()
        })
        .map_err(|e| format!("the proposals could not be read: {e:#}"))?;
    let (mut posted, mut again) = (0usize, 0usize);
    for g in r.people.iter().take(limit as usize) {
        let target = target_of(&g.key, &g.judgments);
        if crate::mcp::offer::card_due(tc.store, &target).is_err() {
            again += 1;
            continue;
        }
        let (post, frame) = tc
            .outbox
            .stage_to_operator(
                None,
                json!({"kind": "proposal_card", "key": g.key, "ambiguous": !g.ambiguous.is_empty(),
                       "judgments": g.judgments, "text": card_text(g)}),
            )
            .map_err(|e| format!("a card was not posted: {e:#}"))?;
        tc.store
            .append(&frame)
            .map_err(|e| format!("a card was not posted: {e:#}"))?;
        tc.outbox.posted(&post);
        crate::mcp::offer::card_staged(tc.store, &target);
        posted += 1;
    }
    Ok((
        answer(posted, again, &r),
        json!({"posted": posted, "already_carded": again, "answered": false}),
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
        let t = card_text(&group(json!({})));
        assert!(t.contains("Marlo Quill") && t.contains("3 sessions"), "{t}");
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
        let t = card_text(&group(
            json!({"new": true, "sessions": 1, "confidence_max": 0.61}),
        ));
        assert!(t.contains("(new)") && t.contains("1 session ·"), "{t}");
        assert!(!t.contains("0.61–"), "{t}");
    }

    #[test]
    fn an_ambiguous_name_says_it_is_never_accepted_in_bulk() {
        let t = card_text(&group(json!({"ambiguous": ["Eric A", "Eric B"]})));
        assert!(
            t.contains("Eric A or Eric B") && t.contains("never accepted in bulk"),
            "{t}"
        );
    }

    #[test]
    fn the_answer_says_what_was_left_out_and_that_nothing_was_answered() {
        let r = theseus_protocol::OntologyProposalsResult {
            people_more: 4,
            hidden: 7,
            ..Default::default()
        };
        let a = answer(3, 2, &r);
        assert!(
            a.contains("Posted 3 proposal cards") && a.contains("Nothing was answered"),
            "{a}"
        );
        assert!(
            a.contains("2 person(s) already") && a.contains("4 more people"),
            "{a}"
        );
        assert!(a.contains("7 more are the owner's"), "{a}");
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

    #[test]
    fn a_batch_is_capped_at_twenty_five() {
        let i: Input = serde_json::from_value(json!({"limit": 900})).unwrap();
        assert_eq!(i.limit.unwrap().clamp(1, BATCH_MAX), 25);
        let none: Input = serde_json::from_value(json!({})).unwrap();
        assert_eq!(none.limit.unwrap_or(BATCH_MAX).clamp(1, BATCH_MAX), 25);
    }
}
