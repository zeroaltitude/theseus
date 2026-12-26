//! What an accept must say beside its verdict: how the reviewer checked a proof that was only a broken build
//! (`planted::Outcome::BuildBroke`) or a change to test files alone, which no run can prove
//! (`planted::Outcome::TestOnly`), and an answer for each test the change removes or changes (issue 174). Both are
//! fields of its form (`crate::verdict_form`); an accept that leaves one out does not count, and is a reject.
//!
//! While a reviewer cannot run an experiment inside the sandbox (`planted::REVIEWER_CAN_RUN_THE_EXPERIMENT` is false)
//! it is told to check by reading, and only `reading` counts. The verdict's row records which (`proof_check`), for a
//! build-broke proof and a test-only change, and each test's answer. A test-only change is always checked by reading:
//! there is no fix in it to break.

use super::planted::{Outcome, REVIEWER_CAN_RUN_THE_EXPERIMENT};
use super::review::Review;
use crate::verdict_form::Checked;

/// The reviewer ran the experiment.
pub const RUNNING: &str = "running";
/// The reviewer checked by reading.
pub const READING: &str = "reading";

/// How `r` says the proof was checked: none for a proof that needs no such word, none where it said nothing, and
/// none for an experiment it cannot have run.
pub fn how(planted: &Outcome, r: &Review, experiment: bool) -> Option<&'static str> {
    match (planted, r.checked) {
        (Outcome::BuildBroke { .. } | Outcome::TestOnly { .. }, Some(Checked::Reading)) => {
            Some(READING)
        }
        (Outcome::BuildBroke { .. }, Some(Checked::Running)) if experiment => Some(RUNNING),
        _ => None,
    }
}

/// Why `r`'s accept does not count: it says nothing of how it checked a build-broke proof or a test-only change, it
/// leaves out one of the `asked` tests, or it says that one is not right. None when it counts.
pub fn falls_short(planted: &Outcome, asked: &[String], r: &Review) -> Option<String> {
    let unproved = match planted {
        Outcome::BuildBroke { .. } => Some("only the build broke without the fix"),
        Outcome::TestOnly { .. } => Some("the change touches test files only, so no run proved it"),
        _ => None,
    };
    if let (Some(what), None) = (unproved, how(planted, r, REVIEWER_CAN_RUN_THE_EXPERIMENT)) {
        return Some(format!(
            "the review did not say how it checked the proof: {what}, and its accept gave no `checked` that \
             counts, so it does not count"
        ));
    }
    let owed: Vec<String> = (0..asked.len()).map(finding).collect();
    if let Some(why) = crate::verdict_form::unanswered(&owed, &r.tests) {
        return Some(format!(
            "the review does not answer for the tests this change removes or changes ({why}: {}), so its accept does \
             not count",
            asked.join("; ")
        ));
    }
    let weaker = r.tests.iter().find(|t| !t.right)?;
    let what = (owed.iter().position(|w| w == weaker.finding.trim())).map_or("", |n| &asked[n]);
    Some(format!(
        "the review says a test this change removes or changes is not right ({what}): {}",
        weaker.why
    ))
}

/// The name the `n`th test asked about goes by on the form.
pub fn finding(n: usize) -> String {
    format!("T{}", n + 1)
}
