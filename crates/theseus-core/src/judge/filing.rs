//! `filing.v1` (issue 157): in which of the owner's open projects one new task belongs. The shape is `task_words`': one `Ask`,
//! the day's budget reserved and settled. When it is asked, and what is made of the answer, is `project::filing`; this is only
//! the call. No answer is "none": the task stays in the Inbox.

use theseus_judge::builders::{FilingInput, Input};
use theseus_judge::{Answer, Ask, DecisionPoint, Judge, Mode, Outcome, Urgency};

use super::{spend, JudgeService, ScrubWith};
use crate::config::PackMode;

/// The pack, and its one question.
pub const PACK: &str = "filing.v1";
const PROJECT: &str = "project";
const DEADLINE_MS: u64 = 10_000;

impl JudgeService {
    /// The key of the project that the judge is sure of; none for "none", under the bar, and where nothing was asked.
    pub(crate) async fn judge_filing(
        &self,
        session: &str,
        task: &str,
        input: FilingInput,
    ) -> Option<String> {
        // The version standing in filing.v1's place (issue 118).
        let name = self.placed_draft(PACK, session);
        if self.mode_for(&name, session).mode == PackMode::Off {
            return None;
        }
        let pack = self.pack(&name)?;
        let today = spend::local_day(theseus_protocol::now_unix_ms());
        let built = self.built().ok()?;
        let input = Input::Filing(input);
        let state =
            theseus_judge::prepare(&pack, &input, &ScrubWith(self.scrubber.clone())).ok()?;
        self.created_beside(&pack, &input, session, &theseus_judge::judge::new_id());
        let blob = theseus_store::blocking(|| self.store.blobs().put(state.state.json.as_bytes()))
            .map_err(
                |e| tracing::warn!(error = %e, "judge: the filing's state blob was not written"),
            )
            .ok()?;
        let mut context = serde_json::json!({
            "session": session, "task": task, "purpose": "live", "baseline": "none",
            "decision": "none", "blob": blob, "on_path_ms": 0,
        });
        let mode = self.ask_mode(&pack.name(), &mut context);
        let mut ask = Ask::new(pack.clone(), &state, mode, context);
        ask.id = Some(theseus_judge::judge::new_id());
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
        let sure = j.actionable() && j.mode != Mode::Shadow;
        match &j.answer(PROJECT)?.answer {
            Answer::Choice { .. } if sure => {
                let key = j.answer(PROJECT)?.ran()?.to_string();
                (key != "none").then_some(key)
            }
            _ => None,
        }
    }
}
