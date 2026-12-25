//! `same_fault.v1` (issue 160): which of the root's own changes mend the fault this Theseus is about to mend. When it is
//! asked, and what a yes does, is `rsi/pipeline/at_root.rs`; the call is `one.rs`.

use std::time::Duration;

use theseus_judge::builders::{Input, RerankInput};

use super::JudgeService;

pub const PACK: &str = "same_fault.v1";

/// How long one question may take: nobody waits for it but the next build.
const WITHIN: Duration = Duration::from_secs(20);

impl JudgeService {
    /// The keys of the changes in `input` that mend its fault, for the backlog's `item`. `None` when nobody said.
    pub(crate) async fn judge_same_fault(
        &self,
        item: &str,
        input: RerankInput,
    ) -> Option<Vec<String>> {
        let j = self
            .ask_one(PACK, (item, item), Input::Rerank(input), WITHIN)
            .await?;
        let yes = j.answers.iter().filter(|a| a.band.acts_true());
        Some(yes.filter_map(|a| a.about.clone()).collect())
    }
}
