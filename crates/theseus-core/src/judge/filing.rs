//! `filing.v1` (issue 157): in which of the owner's open projects one new task belongs. When it is asked, and what is made of
//! the answer, is `project::filing`; the call is `one.rs`. No answer is "none": the task stays in the Inbox.

use std::time::Duration;

use theseus_judge::builders::{FilingInput, Input};

use super::JudgeService;

/// The pack, and its one question.
pub const PACK: &str = "filing.v1";
const PROJECT: &str = "project";
const WITHIN: Duration = Duration::from_secs(10);

impl JudgeService {
    /// The key of the project that the judge is sure of; none for "none", under the bar, and where nobody said.
    pub(crate) async fn judge_filing(
        &self,
        session: &str,
        task: &str,
        input: FilingInput,
    ) -> Option<String> {
        let of = (session, task);
        let j = self.ask_one(PACK, of, Input::Filing(input), WITHIN).await?;
        // A task moves at the act band alone: under it, it stays where it is.
        let said = j.answer(PROJECT)?;
        let sure = said.band.band == theseus_judge::band::Band::Act;
        said.ran()
            .filter(|key| sure && *key != "none")
            .map(Into::into)
    }
}
