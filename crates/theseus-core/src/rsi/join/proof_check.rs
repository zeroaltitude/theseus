//! What an accept must say beside its verdict: how the reviewer checked a proof that was only a broken build
//! (`planted::Outcome::BuildBroke`), and an answer for each test the change removes or changes (issue 174). Both are
//! fields of its form (`crate::verdict_form`); an accept that leaves one out does not count, and is a reject.
//!
//! While a reviewer cannot run an experiment inside the sandbox (`planted::REVIEWER_CAN_RUN_THE_EXPERIMENT` is false)
//! it is told to check by reading, and only `reading` counts. The verdict's row records which (`proof_check`), for a
//! build-broke proof only, and each test's answer.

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
        (Outcome::BuildBroke { .. }, Some(Checked::Reading)) => Some(READING),
        (Outcome::BuildBroke { .. }, Some(Checked::Running)) if experiment => Some(RUNNING),
        _ => None,
    }
}

/// Why `r`'s accept does not count: it says nothing of how it checked a build-broke proof, it leaves out one of the
/// `asked` tests, or it says that one is not right. None when it counts.
pub fn falls_short(planted: &Outcome, asked: &[String], r: &Review) -> Option<String> {
    let broke = matches!(planted, Outcome::BuildBroke { .. });
    if broke && how(planted, r, REVIEWER_CAN_RUN_THE_EXPERIMENT).is_none() {
        return Some(
            "the review did not say how it checked the proof: only the build broke without the fix, and its accept \
             gave no `checked`, so it does not count"
                .into(),
        );
    }
    let said = |finding: &str| r.tests.iter().find(|t| t.finding.trim() == finding);
    for (n, what) in asked.iter().enumerate() {
        match said(&finding(n)) {
            None => {
                return Some(format!(
                    "the review gave no answer for a test this change removes or changes ({what}), so its accept does \
                     not count"
                ))
            }
            Some(t) if !t.right => {
                return Some(format!(
                    "the review says a test this change removes or changes is not right ({what}): {}",
                    t.why
                ))
            }
            Some(_) => {}
        }
    }
    None
}

/// The name the `n`th test asked about goes by on the form.
pub fn finding(n: usize) -> String {
    format!("T{}", n + 1)
}
