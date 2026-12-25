//! One question asked while its asker waits: the state and its blob, the day's budget reserved and settled, the call,
//! and the judgment when it may be acted on. `stuck.v1` (issue 174) and `same_fault.v1` (issue 160) are asked this way;
//! when each is asked, and what its answer does, is its asker's.

use std::time::Duration;

use theseus_judge::builders::Input;
use theseus_judge::{Ask, DecisionPoint, Judge, Judgment, Outcome, Urgency};

use super::{spend, JudgeService, ScrubWith};
use crate::config::PackMode;

impl JudgeService {
    /// The judgment of `root` (or of the version standing in its place, issue 118) on `input`, asked for `node` of
    /// `session`. `None` when nobody said: the pack off or not acting, Jev down or late, the day's budget spent.
    pub(super) async fn ask_one(
        &self,
        root: &str,
        (session, node): (&str, &str),
        input: Input,
        within: Duration,
    ) -> Option<Judgment> {
        let name = self.placed_draft(root, session);
        if self.mode_for(&name, session).mode == PackMode::Off || self.jev_unreachable() {
            return None;
        }
        let pack = self.pack(&name)?;
        let today = spend::local_day(theseus_protocol::now_unix_ms());
        let built = self.built().ok()?;
        let state =
            theseus_judge::prepare(&pack, &input, &ScrubWith(self.scrubber.clone())).ok()?;
        self.created_beside(&pack, &input, session, node);
        let blob = theseus_store::blocking(|| self.store.blobs().put(state.state.json.as_bytes()))
            .map_err(|e| tracing::warn!(error = %e, pack = %name, "judge: a state's blob was not written"))
            .ok()?;
        let mut context = serde_json::json!({
            "session": session, "turn": node, "purpose": "live", "baseline": "none",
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
                    deadline_ms: within.as_millis() as u64,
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
        (j.actionable() && j.mode != theseus_judge::Mode::Shadow).then_some(j)
    }
}
