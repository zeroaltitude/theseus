//! `stuck.v1` (issue 174): one question about a turn whose checks keep failing, *is it going round in circles?*
//! When it is asked, and what is made of the answer, is `turn/progress_step.rs`; this is only the call. The shape
//! is `task_words`' and `allow_said`'s: one `Ask`, the day's budget reserved and settled, the judgment scoped to
//! this pack.

use theseus_judge::builders::{Input, StuckInput};
use theseus_judge::{Ask, DecisionPoint, Judge, Outcome, Urgency};

use super::{spend, JudgeService, ScrubWith};
use crate::config::PackMode;

/// The pack, and its one question.
pub const PACK: &str = "stuck.v1";
pub const STUCK: &str = "stuck";

/// How long the call waits. The turn is blocked on it.
const DEADLINE_MS: u64 = 2_000;

impl JudgeService {
    /// Whether the rounds in `input` show turn `turn` of `session` stuck. `None` when nobody said: the pack off or
    /// not acting, Jev down or late, the day's budget spent.
    pub(crate) async fn judge_stuck(
        &self,
        session: &str,
        turn: &str,
        input: StuckInput,
    ) -> Option<bool> {
        // The version standing in stuck.v1's place (issue 118).
        let name = self.placed_draft(PACK, session);
        if self.mode_for(&name, session).mode == PackMode::Off || self.jev_unreachable() {
            return None;
        }
        let pack = self.pack(&name)?;
        let today = spend::local_day(theseus_protocol::now_unix_ms());
        let built = self.built().ok()?;
        let input = Input::Stuck(input);
        let state =
            theseus_judge::prepare(&pack, &input, &ScrubWith(self.scrubber.clone())).ok()?;
        self.created_beside(&pack, &input, session, turn);
        let blob = theseus_store::blocking(|| self.store.blobs().put(state.state.json.as_bytes()))
            .map_err(|e| tracing::warn!(error = %e, "judge: a stuck state's blob was not written"))
            .ok()?;
        let mut context = serde_json::json!({
            "session": session, "turn": turn, "purpose": "live", "baseline": "none",
            "decision": "none", "blob": blob,
        });
        let mode = self.ask_mode(&pack.name(), &mut context);
        let mut ask = Ask::new(pack, &state, mode, context);
        ask.id = Some(theseus_judge::new_id());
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
        let acts = j.actionable() && j.mode != theseus_judge::Mode::Shadow;
        acts.then(|| j.answer(STUCK).map(|a| a.band.acts_true()))
            .flatten()
    }
}
