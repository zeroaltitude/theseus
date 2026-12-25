//! `stuck.v1` (issue 174): one question about a turn whose checks keep failing, *is it going round in circles?*
//! When it is asked, and what is made of the answer, is `turn/progress_step.rs`; the call is `one.rs`.

use theseus_judge::builders::{Input, StuckInput};

use super::JudgeService;

/// The pack, and its one question.
pub const PACK: &str = "stuck.v1";
pub const STUCK: &str = "stuck";

impl JudgeService {
    /// Whether the rounds in `input` show turn `turn` of `session` stuck. `None` when nobody said.
    pub(crate) async fn judge_stuck(
        &self,
        session: &str,
        turn: &str,
        input: StuckInput,
    ) -> Option<bool> {
        let of = (session, turn);
        let j = self
            .ask_one(PACK, of, Input::Stuck(input), self.stop_wait())
            .await?;
        j.answer(STUCK).map(|a| a.band.acts_true())
    }
}
