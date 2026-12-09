//! The unseen tail (issue 97, review round 1, B2): a program call longer than the undo judge's state can carry is
//! held where the model said it was reversible, because what the judge was not shown may merge, mail or force-push;
//! a short one is not; and a final answer about a long one still raises its card. The commands end in `true` and
//! never run here (the launcher records them).

use super::self_own::{drive_says, nothing};
use super::*;

/// A shell line whose first part posts a comment and whose length passes what the state carries whole.
fn long(_: &Path) -> Value {
    let filler = "echo checking the next file in the list && ".repeat(80);
    json!({"command": format!("gh pr comment 12 --body 'Fixed.' && {filler}true")})
}

fn short(_: &Path) -> Value {
    json!({"command": "gh pr comment 12 --body 'Fixed.' && true"})
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_longer_than_the_judge_reads_is_held_when_the_model_says_reversible() {
    let (r, sid) = drive_says(REVERSIBLE, "operator", "proc_run", long, nothing);
    r.turn(&sid).await;
    let held = r.rows("tool.held");
    assert_eq!(held.len(), 1, "{held:?}");
    let results = r.results(&sid);
    assert!(
        results.iter().any(|(_, text, _)| text.contains("longer than the reversibility check can read whole")),
        "{results:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_short_command_the_model_calls_reversible_is_not_held() {
    let (r, sid) = drive_says(REVERSIBLE, "operator", "proc_run", short, nothing);
    r.turn(&sid).await;
    assert!(r.rows("tool.held").is_empty(), "{:?}", r.rows("tool.held"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_final_answer_about_a_long_command_still_raises_its_card() {
    let (r, sid) = drive_says(FINAL, "operator", "proc_run", long, nothing);
    r.turn(&sid).await;
    assert_eq!(
        r.rows("tool.raised").len(),
        1,
        "the card is not lowered to a hold"
    );
    assert!(r.rows("tool.held").is_empty());
}
