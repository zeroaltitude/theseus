//! Which of what the root has is about the fault this Theseus has in hand. `same_fault.v1` (issue 160): which of its changes mend the
//! fault that is about to be mended here; when it is asked, and what a yes does, is `rsi/pipeline/at_root.rs`. `same_report.v1` (issue
//! 180): which of its open reports tell of the fault that is about to be reported (`rsi/join/contribute/report.rs`). The call
//! is `one.rs`.

use std::time::Duration;

use theseus_judge::builders::{Input, RerankInput};

use super::JudgeService;

pub const PACK: &str = "same_fault.v1";
pub const REPORTS: &str = "same_report.v1";

/// How long one question may take: nobody waits for it but the next build.
const WITHIN: Duration = Duration::from_secs(20);

impl JudgeService {
    /// The keys of the notes in `input` that are about its fault, by the question of `pack`, for the backlog's `item`. `None` when
    /// nobody said.
    pub(crate) async fn judge_same_fault(
        &self,
        pack: &str,
        item: &str,
        input: RerankInput,
    ) -> Option<Vec<String>> {
        let j = self
            .ask_one(pack, (item, item), Input::Rerank(input), WITHIN)
            .await?;
        let yes = j.answers.iter().filter(|a| a.band.acts_true());
        Some(yes.filter_map(|a| a.about.clone()).collect())
    }
}
