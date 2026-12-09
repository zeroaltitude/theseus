//! The unseen tail (issue 97, review round 1, B2): a program call longer than the undo judge's state can carry is
//! held where the model said it was reversible, because what the judge was not shown may merge, mail or force-push;
//! a short one is not; and a final answer about a long one still raises its card. The commands end in `true` and
//! never run here (the launcher records them).

use super::self_own::{drive_says, nothing, tree};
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

/// A self session's own-removal relaxation lowers an ordinary hold on a sandboxed line that removes its own file,
/// and never the unseen tail's: what the judge was not shown may be a publish to a registry the sandbox reaches
/// (review round 2, B1). The short line runs; the same line made too long to read whole is held.
#[tokio::test(flavor = "multi_thread")]
async fn a_self_session_does_not_lower_the_unseen_tails_hold() {
    let notes = |t: &Path| tree(t, "sails").join("notes.txt");
    let short_line = move |t: &Path| json!({"command": format!("rm -rf {} && true", notes(t).display()), "sandbox": true});
    let long_line = move |t: &Path| {
        let filler = "echo checking the next file in the list && ".repeat(80);
        json!({"command": format!("rm -rf {} && {filler}true", notes(t).display()), "sandbox": true})
    };
    let (r, sid) = drive_says(RESHAPEABLE, "self", "proc_run", short_line, nothing);
    r.turn(&sid).await;
    assert!(
        r.rows("tool.held").is_empty(),
        "the own-removal relaxation still lowers an ordinary hold"
    );
    let (r, sid) = drive_says(REVERSIBLE, "self", "proc_run", long_line, nothing);
    r.turn(&sid).await;
    assert_eq!(
        r.rows("tool.held").len(),
        1,
        "the unseen tail's hold survives a self session"
    );
}
