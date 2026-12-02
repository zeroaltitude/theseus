//! The effort a turn runs at (route.v3, theseus-qe3v; the owner's decision of
//! 2026-10-07: "jev should also set effort level, not just model"; route.v10,
//! theseus-h66v4: Jev's level is the effort, "operator knows best"). The route
//! pack asks how much effort the reply needs (`effort.v1`: low, medium, high,
//! xhigh, max; there is no `default` option), and this module decides, purely,
//! what the turn's request carries:
//!
//! - **Jev's level, when the answer reached the question's bar, is the effort**
//!   ([`decide_open`]), whatever the level and wherever the model sits: no
//!   bounds, no high-effort gate, no floor, no fixed profile. An answer under
//!   the bar is the pack's own `no_match`, `high` ([`NO_MATCH`]), for every
//!   model — never the model's own default effort, which differs for Haiku,
//!   Opus and Flash (theseus-h66v4.6.1).
//! - **Only a model that takes effort** (its catalog row's `effort`): for any
//!   other the answer is recorded and the request carries none.
//! - **Sticky on a model without per-message effort** ([`sticky`], theseus-rwpbg.4):
//!   there a change of the top-level effort restarts the messages' cache, so on a
//!   long conversation the request keeps the previous request's level unless
//!   Jev's differs from it by two steps or more. The decision keeps both: `ran`
//!   is the level Jev's answer came to, `sent` the one the request carries.
//! - **The rest are recorded only**: a verdict in shadow, a pinned turn, and a
//!   late verdict (one asked for the session's last message, which carries its
//!   model, never its effort): the profile's own effort stands.

use crate::config::Effort;

pub mod previous;

/// route.v3's effort question, by its id in the pack.
pub const QUESTION: &str = "reply_effort";

/// route.v3's answer about the reply's effort, as the turn reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct EffortAnswer {
    /// The option Jev chose: a level, or `unclear`. Kept raw whatever its band.
    pub level: String,
    pub confidence: f64,
    /// Its band reached the question's `confirm` bar (act or confirm).
    pub sure: bool,
    /// The question's own declared `no_match`, carried from the pack that was
    /// asked (`theseus_judge::AnswerRecord::ran`, theseus-ig13o): the level
    /// that runs when the band did not reach the bar. Until then this was a
    /// constant hand-copied into this file, the only declared default the
    /// daemon honoured anywhere.
    pub no_match: Option<String>,
}

impl EffortAnswer {
    /// The level this answer runs: Jev's own at or above the bar, else the
    /// question's declared default.
    pub fn ran(&self) -> Option<&str> {
        match self.sure {
            true => Some(self.level.as_str()),
            false => self.no_match.as_deref(),
        }
    }
}

/// Why a turn runs at the effort it runs at (the `route.decided` row's
/// `effort_reason`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffortReason {
    /// Jev's level.
    Applied,
    /// The turn's model takes no effort.
    NoEffort,
    /// A late verdict of the session's last message: its mode carries, its
    /// effort does not.
    Carried,
    /// Recorded only: routing in shadow, or a turn the owner pinned.
    Recorded,
    /// Jev's level (`ran`) differs from the previous request's by one step on
    /// a long conversation, and the model has no per-message effort: the
    /// request keeps the previous level (`sent`), so its cache is read.
    Sticky,
    /// A later answer that disagrees with a sticky hold ended it early: the
    /// request carries Jev's level (theseus-u5a37, [`reverts`]).
    StickyReverted,
    /// route.v10: Jev's answer was under the question's confirm bar, so the question's own declared
    /// `no_match` ran (`effort.v1`'s is `high`, the usual effort), as the replay's grade reads it
    /// (theseus-h66v4.6.1; it was the model's own default effort before, which differed for
    /// Haiku, Opus and Flash). Read from the pack since theseus-ig13o ([`EffortAnswer::ran`]).
    NoMatch,
}

impl EffortReason {
    pub fn as_str(self) -> &'static str {
        match self {
            EffortReason::Applied => "applied",
            EffortReason::NoEffort => "no_effort",
            EffortReason::Carried => "carried",
            EffortReason::Recorded => "recorded",
            EffortReason::Sticky => "sticky",
            EffortReason::StickyReverted => "sticky_reverted",
            EffortReason::NoMatch => "no_match",
        }
    }
}

/// The rule's answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffortDecision {
    pub reason: EffortReason,
    /// The effort the request carries: Jev's when applied, else the
    /// profile's own; none for a model that takes no effort.
    pub ran: Option<Effort>,
    /// The level the request carries when [`sticky`] held it at the previous
    /// request's, else none (it carries `ran`).
    pub sent: Option<Effort>,
}

impl EffortDecision {
    /// Jev's answer set the turn's effort.
    pub fn applied(&self) -> bool {
        matches!(
            self.reason,
            EffortReason::Applied
                | EffortReason::Sticky
                | EffortReason::StickyReverted
                | EffortReason::NoMatch
        )
    }
}

/// A level's name, as the pack's option and the config write it.
pub fn name(e: Effort) -> &'static str {
    match e {
        Effort::Low => "low",
        Effort::Medium => "medium",
        Effort::High => "high",
        Effort::Xhigh => "xhigh",
        Effort::Max => "max",
    }
}

/// A level from its name; none for `unclear` or any other option.
pub fn parse(level: &str) -> Option<Effort> {
    [
        Effort::Low,
        Effort::Medium,
        Effort::High,
        Effort::Xhigh,
        Effort::Max,
    ]
    .into_iter()
    .find(|e| name(*e) == level)
}

/// route.v10's effort question, by its id in the pack: route.v9's
/// `reply_effort` with `leave` renamed `default`.
pub const OPEN_QUESTION: &str = "effort";

/// What the turn's profile and model say about effort, for route.v10, where
/// Jev's answer is the effort: no bounds, no high-effort gate, no floor, no
/// fixed profile (a pinned turn is not asked).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenRuns {
    /// The profile's own `effort`, which a turn Jev did not decide runs at.
    pub own: Option<Effort>,
    /// The model's catalog row takes effort.
    pub takes: bool,
}

/// route.v10's effort rule. Jev's level, when the answer reached the bar, is
/// what the request carries, whatever the level and wherever the model sits;
/// an answer under the bar is the question's own declared `no_match`
/// (`effort.v1`'s is `high`, the usual effort — the owner, 2026-10-29 22:50:
/// "the average/median/mode effort/thinking is high"), never the model's own
/// default. The level is read from the pack that was asked
/// (`EffortAnswer::ran`); it was a `NO_MATCH` constant hand-copied into this
/// file until theseus-ig13o, kept in step with the pack by a test.
pub fn decide_open(
    runs: OpenRuns,
    answer: &EffortAnswer,
    acts: bool,
    carried: bool,
) -> EffortDecision {
    let own = runs.takes.then_some(runs.own).flatten();
    let stand = |reason| EffortDecision {
        reason,
        ran: own,
        sent: None,
    };
    if !acts {
        return stand(EffortReason::Recorded);
    }
    if carried {
        return stand(EffortReason::Carried);
    }
    if !runs.takes {
        return EffortDecision {
            reason: EffortReason::NoEffort,
            ran: None,
            sent: None,
        };
    }
    match parse(&answer.level).filter(|_| answer.sure) {
        Some(level) => EffortDecision {
            reason: EffortReason::Applied,
            ran: Some(level),
            sent: None,
        },
        // An answer under its bar: the question's own declared `no_match`, as
        // the replay grades it.
        None => match answer.no_match.as_deref().and_then(parse) {
            Some(level) => EffortDecision {
                reason: EffortReason::NoMatch,
                ran: Some(level),
                sent: None,
            },
            // A question that declares no default leaves nothing to run and
            // the profile's own effort stands;
            // `every_choice_question_declares_a_no_match` holds that no pack
            // of ours is in that state.
            None => stand(EffortReason::NoMatch),
        },
    }
}

/// Jev's level held at the model's ceiling (`CatalogEntry::effort_ceiling`): a
/// level Jev's answer set above it (`applied`, or the pack's `no_match` under
/// the bar) runs at it, so hard work moves to a stronger model before it moves
/// to a higher effort. The reason stays the answer's: the row's `effort` keeps
/// what Jev said beside `effort_ran`, the level run. A carried, recorded or
/// no-effort decision, and one with no ceiling, is as it was.
pub fn capped(d: EffortDecision, ceiling: Option<Effort>) -> EffortDecision {
    let set_by_answer = matches!(d.reason, EffortReason::Applied | EffortReason::NoMatch);
    match (d.ran, ceiling) {
        (Some(level), Some(c)) if set_by_answer && level > c => {
            EffortDecision { ran: Some(c), ..d }
        }
        _ => d,
    }
}

/// The sticky rule. A model without per-message effort pays a rewrite of its
/// messages' cache for every change of the top-level effort, so `asked` (Jev's
/// level) is held at `previous`, the level the session's last
/// request carried, when it differs by one step. It is not held when there is
/// no previous level (a first request, or a model switch, which rewrites
/// anyway), when the request is under `floor` tokens (little cache to lose), or
/// when `asked` is two steps or more away. Returns the level held at.
pub fn sticky(asked: Effort, previous: Option<Effort>, tokens: u64, floor: u64) -> Option<Effort> {
    previous.filter(|p| *p != asked && tokens >= floor && (*p as i8).abs_diff(asked as i8) < 2)
}

/// Whether an answer that disagrees with the held level ends the hold early
/// (theseus-u5a37). Inside a `sticky` window (`held`: the session's last
/// request carried a held level) the answer must be `sure` (its band reached
/// the question's own `confirm` bar). No window, no revert.
pub fn reverts(held: bool, answer: &EffortAnswer) -> bool {
    held && answer.sure
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(level: &str, confidence: f64, sure: bool) -> EffortAnswer {
        EffortAnswer {
            level: level.into(),
            confidence,
            sure,
            // As a live answer carries it, from `effort.v1`.
            no_match: Some("high".into()),
        }
    }

    #[test]
    fn every_level_is_a_pack_option() {
        for e in [
            Effort::Low,
            Effort::Medium,
            Effort::High,
            Effort::Xhigh,
            Effort::Max,
        ] {
            assert_eq!(parse(name(e)), Some(e));
        }
        assert_eq!(parse("unclear"), None);
        assert_eq!(parse("default"), None);
    }

    #[test]
    fn the_wires_doc_lists_every_effort_reason_word() {
        let doc = include_str!("../../../theseus-protocol/src/route.rs");
        let doc = &doc[doc.find("Why the turn ran at its effort").unwrap()..];
        let doc = &doc[..doc.find("pub effort_reason").unwrap()];
        let mut at = 0;
        for r in [
            EffortReason::Applied,
            EffortReason::NoEffort,
            EffortReason::Carried,
            EffortReason::Recorded,
            EffortReason::Sticky,
            EffortReason::StickyReverted,
            EffortReason::NoMatch,
        ] {
            let word = format!("`{}`", r.as_str());
            let i = doc[at..].find(&word);
            assert!(
                i.is_some(),
                "{word} is missing from the doc, or out of order"
            );
            at += i.unwrap();
        }
    }

    /// The revert's bar (theseus-u5a37): a `sticky` window needs a sure
    /// answer; no window, none.
    #[test]
    fn a_sticky_hold_reverts_on_its_own_bar() {
        for (held, sure, c, reverts_) in [
            (true, true, 0.60, true),
            (true, true, 0.95, true),
            (true, false, 0.59, false),
            (true, false, 0.35, false),
            (false, true, 0.95, false),
            (false, false, 0.59, false),
        ] {
            let got = reverts(held, &at("medium", c, sure));
            assert_eq!(got, reverts_, "held={held} sure={sure} at {c}");
        }
        assert_eq!(EffortReason::StickyReverted.as_str(), "sticky_reverted");
        let d = EffortDecision {
            reason: EffortReason::StickyReverted,
            ran: Some(Effort::Medium),
            sent: None,
        };
        assert!(d.applied());
    }

    /// A level above the model's ceiling runs at the ceiling, whether Jev's
    /// answer applied or the pack's `no_match` ran; one at or under it, one
    /// that no answer set, and any level with no ceiling are as they were.
    #[test]
    fn a_level_over_the_models_ceiling_runs_at_the_ceiling() {
        let d = |reason, ran| EffortDecision {
            reason,
            ran,
            sent: None,
        };
        let high = Some(Effort::High);
        let max = d(EffortReason::Applied, Some(Effort::Max));
        assert_eq!(capped(max, high), d(EffortReason::Applied, high));
        assert_eq!(capped(max, None), max, "no ceiling");
        assert_eq!(
            capped(max, Some(Effort::Max)),
            max,
            "a ceiling at max lifts it"
        );
        let low = d(EffortReason::Applied, Some(Effort::Low));
        assert_eq!(capped(low, high), low, "under it");
        let unsure = d(EffortReason::NoMatch, high);
        assert_eq!(
            capped(unsure, Some(Effort::Low)),
            d(EffortReason::NoMatch, Some(Effort::Low)),
            "the pack's no_match too"
        );
        for reason in [
            EffortReason::Carried,
            EffortReason::Recorded,
            EffortReason::NoEffort,
        ] {
            let own = d(reason, Some(Effort::Max));
            assert_eq!(capped(own, high), own, "{reason:?}: no answer set it");
        }
    }
}
