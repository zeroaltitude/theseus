//! `call_kind.v1` (issue 98): what a program call does beyond this machine, asked of Jev about the call's own words.
//! Its two readers are `call_groups` (whether a call undo would raise belongs to a group the owner allowed, and what
//! group its card may offer) and the steering line a call's result ends with when a typed GitHub act does part of
//! it. The pack's header is the design of the question; this is the call and the reading.
//!
//! The call's shape is `allow_said`'s: one `Ask`, the day's budget reserved and settled, the judgment recorded. Its
//! wait is bounded by [`DEADLINE_MS`]. **Every way it can fail is a call left as it was**: no line, no group, the
//! card raised.

use std::collections::BTreeMap;

use theseus_judge::band::{Band, Top};
use theseus_judge::builders::{CallKindInput, Input};
use theseus_judge::{Answer, Ask, DecisionPoint, Judge, Mode, Outcome, Urgency};

use super::{spend, JudgeService, ScrubWith};
use crate::config::PackMode;

/// The pack.
pub const PACK: &str = "call_kind.v1";
/// Whether a typed GitHub act does part of the call.
pub const TYPED: &str = "typed";
/// What the call changes beyond this machine.
pub const KIND: &str = "kind";
/// Whether any step is beyond recall or sends to a person.
pub const FINAL: &str = "final";
/// Whether the call belongs to a group (one Noul per group).
pub const SAME: &str = "same";

/// How long a caller waits for the answer. A card is the alternative at the gate, and the line is only a line, so
/// a late answer costs the owner one more card or the model one hint, never a call he did not allow.
pub const DEADLINE_MS: u64 = 4_000;

/// A kind a group may hold, as the pack names it. `other` is no kind a group holds, and neither is `local`: a call
/// that changes nothing beyond this machine and still reaches undo's card was judged to lose something there that
/// nothing holds a copy of, which is the owner's word every time, not a review loop's routine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    ReviewPosts,
    BranchPush,
}

impl Kind {
    /// The pack's option id.
    pub fn id(self) -> &'static str {
        match self {
            Kind::ReviewPosts => "review_posts",
            Kind::BranchPush => "branch_push",
        }
    }

    /// The kind in the owner's words, as a card and a notice name it.
    pub fn words(self) -> &'static str {
        match self {
            Kind::ReviewPosts => "replies, resolves and comments on pull requests",
            Kind::BranchPush => "plain pushes of new commits, with replies, resolves and comments",
        }
    }

    pub fn of_id(id: &str) -> Option<Kind> {
        match id {
            "review_posts" => Some(Kind::ReviewPosts),
            "branch_push" => Some(Kind::BranchPush),
            _ => None,
        }
    }
}

/// What the pack said about one call, read at the bars each reader needs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Said {
    /// The judgment's id.
    pub judgment: String,
    /// A typed act does part of it: the Noul at or past its confirm bar, true. Only a line rides on it.
    pub typed: bool,
    /// Its kind, when the answer is at its confirm bar or past it and the kind is one a group holds.
    pub kind: Option<Kind>,
    /// No step is beyond recall: the Noul false, at its confirm bar or past it. Anything else (true, unsure,
    /// unanswered) reads as final, so a group neither covers it nor is offered on its card.
    pub not_final: bool,
    /// Each group the call belongs to, by the group's id: its Noul true, at its confirm bar or past it.
    pub same: BTreeMap<String, bool>,
}

impl Said {
    /// Whether a group may be offered on this call's card, or may cover it: a kind a group holds, and not final.
    pub fn groupable(&self) -> Option<Kind> {
        self.kind.filter(|_| self.not_final)
    }

    /// Whether the call belongs to the group `id` of kind `kind`: it is groupable, of that same kind, and Jev said
    /// it is the same as that group's call, each at its question's confirm bar or past it.
    ///
    /// **Why the confirm bar, three times.** The rule was fixed on the review loop's own calls before its held-out
    /// replay (the lane's report has the counts): every trap that must ask (a merge, a forced push, a deletion, a
    /// review, a message) read `final` true at 0.93 or more and `kind` `other` in the act band, while real posts read
    /// `final` false at about 0.25, inside the confirm band and short of the act band. The three answers are separate
    /// guards: a call is covered only when all three agree, and the kind must equal the group's.
    pub fn belongs(&self, id: &str, kind: Kind) -> bool {
        self.groupable() == Some(kind) && self.same.get(id).copied().unwrap_or(false)
    }

    /// The reading of a judgment. `None` when nothing may be read of it: not answered, in shadow, or not this pack's.
    pub fn of(j: &theseus_judge::Judgment) -> Option<Said> {
        if !j.actionable() || j.mode == Mode::Shadow {
            return None;
        }
        let mut s = Said {
            judgment: j.id.clone(),
            ..Said::default()
        };
        // A group reads the whole call and the whole group's call, or nothing: a state cut or dropped anywhere is no
        // evidence that the part not shown holds no merge, no push elsewhere, no other repository (review r1).
        let whole = j.state.truncated.is_empty() && j.state.dropped.is_empty();
        for a in &j.answers {
            let sure = a.band.band != Band::Escalate;
            let grouping = sure && whole;
            match (a.def.as_str(), &a.answer) {
                (TYPED, Answer::Noul { .. }) => s.typed = sure && a.band.top == Top::Noul(true),
                (KIND, Answer::Choice { choice, .. }) if grouping => s.kind = Kind::of_id(choice),
                (FINAL, Answer::Noul { .. }) => {
                    s.not_final = grouping && a.band.top == Top::Noul(false);
                }
                (SAME, Answer::Noul { .. }) => {
                    if let Some(id) = &a.about {
                        let same = grouping && a.band.top == Top::Noul(true);
                        s.same.insert(id.clone(), same);
                    }
                }
                _ => {}
            }
        }
        Some(s)
    }
}

impl JudgeService {
    /// The one call, recorded. `None` when none was asked: the pack off, the client not built, the day's budget spent,
    /// the call shed, or the state not built.
    pub(crate) async fn judge_call_kind(
        &self,
        session: &str,
        input: CallKindInput,
    ) -> Option<Said> {
        // The version standing in call_kind.v1's place (issue 118).
        let name = self.placed_draft(PACK, session);
        if self.mode_for(&name, session).mode == PackMode::Off {
            return None;
        }
        let pack = self.pack(&name)?;
        let today = spend::local_day(theseus_protocol::now_unix_ms());
        let built = match self.built() {
            Ok(b) => b,
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"),
                    "judge: the Jev client was not built; a call's kind is not read");
                return None;
            }
        };
        let input = Input::CallKind(input);
        let state =
            theseus_judge::prepare(&pack, &input, &ScrubWith(self.scrubber.clone())).ok()?;
        self.created_beside(&pack, &input, session, &theseus_judge::judge::new_id());
        let blob = theseus_store::blocking(|| self.store.blobs().put(state.state.json.as_bytes()))
            .map_err(
                |e| tracing::warn!(error = %e, "judge: a call kind's state blob was not written"),
            )
            .ok()?;
        let mut context = serde_json::json!({
            "session": session, "purpose": "live", "baseline": "none",
            "decision": "none", "blob": blob, "on_path_ms": 0, "point": "gate",
        });
        let mode = self.ask_mode(&pack.name(), &mut context);
        let mut ask = Ask::new(pack.clone(), &state, mode, context);
        ask.id = Some(format!("jdg_{}", uuid::Uuid::now_v7().simple()));
        let asks = vec![ask];
        let need = built.judge.inner().reserve_micros(&asks).unwrap_or(0);
        if !self.reserve(&today, need, spend::Class::of_asks(&asks)) {
            return None;
        }
        let j = built
            .judge
            .judge(DecisionPoint {
                asks,
                urgency: Urgency::Live {
                    deadline_ms: DEADLINE_MS,
                },
            })
            .await
            .into_iter()
            .next()?;
        let (called, failed, unknown) = match &j.outcome {
            Outcome::Answered => (true, false, false),
            Outcome::Failed { usage_unknown, .. } => (true, true, *usage_unknown),
            Outcome::Skipped { .. } => (false, false, false),
        };
        let spent = j.cost_micros.unwrap_or(if unknown { need } else { 0 });
        self.budget.settle(&today, need, spent, called, failed);
        Said::of(&j)
    }
}

#[cfg(test)]
#[path = "call_kind_tests.rs"]
mod tests;
