//! A program call longer than one state of the undo judge's is judged in pieces and the strictest answer holds
//! (issue 174): it runs where every piece is reversible, and one piece near its end that is not decides for the whole.

use super::self_own::{drive_says, nothing};
use super::*;

/// A shell line past what one state carries, with a word of its own at the end.
fn long(_: &Path) -> Value {
    let filler = "echo checking the next file in the list && ".repeat(80);
    json!({"command": format!("{filler}echo the last of it")})
}

#[tokio::test(flavor = "multi_thread")]
async fn a_long_command_whose_every_piece_is_reversible_runs() {
    let (r, sid) = drive_says(REVERSIBLE, "operator", "proc_run", long, nothing);
    r.turn(&sid).await;
    let asked = r.jev.seen().len();
    assert!(asked > 2, "asked in pieces: {asked}");
    assert!(r.rows("tool.held").is_empty(), "{:?}", r.rows("tool.held"));
    assert!(r.rows("tool.raised").is_empty());
    let ran = r.results(&sid);
    assert!(
        ran.iter()
            .any(|(_, text, _)| text.contains("the last of it")),
        "{ran:?}"
    );
}

/// The answer is final for one piece alone, and it raises the call's card: nothing ran.
#[tokio::test(flavor = "multi_thread")]
async fn one_final_piece_raises_the_whole_command() {
    let (r, sid) = drive_says(REVERSIBLE, "operator", "proc_run", long, nothing);
    r.jev.script_when(
        "the last of it",
        None,
        "reversible",
        Jev::Choice {
            option: FINAL.into(),
            confidence: 0.96,
        },
    );
    r.turn(&sid).await;
    assert_eq!(r.rows("tool.raised").len(), 1);
    assert!(r.rows("tool.held").is_empty());
    assert!(r.rows("tool.job_started").is_empty());
}
