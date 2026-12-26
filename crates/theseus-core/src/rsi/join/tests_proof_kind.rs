//! How a change was proved reaches the review that follows: a failing test as a sentence, a
//! build that only broke as a paragraph that asks the reviewer to check it by reading (the
//! experiment waits for the sandbox), and how the reviewer says it did that (`proof_check`). Also the proof step's stop that
//! repeats, held for the owner. Through the whole join over the throwaway repository, with
//! stand-ins for the test runs and the reviewer.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use theseus_protocol::rsi::SelfMode;

use super::planted::{Outcome, Ran, Tests};
use super::proof_check::{falls_short, finding, how};
use super::review::{self, Ask, Fut, Review, Reviewer};
use super::tests::{rig, Rig, PROVED, SONNET};
use super::Seams;
use crate::rsi::tree::{Place, Tree};
use crate::verdict_form::{Checked, TestAnswer};
use crate::Core;

/// Says what each run of the tests comes to, in turn.
struct Runs(Mutex<VecDeque<Ran>>);

impl Tests for Runs {
    fn run(&self, _p: &Place, _t: &Tree, _tests: &[String]) -> anyhow::Result<(Ran, String)> {
        let ran = self.0.lock().unwrap().pop_front().unwrap();
        Ok((ran, "tail".into()))
    }
}

/// Answers with one review, and keeps every ask it was given.
struct Keeps(Mutex<Vec<Ask>>, Review);

impl Reviewer for Keeps {
    fn review<'a>(&'a self, _core: &'a Arc<Core>, ask: &'a Ask) -> Fut<'a> {
        self.0.lock().unwrap().push(ask.clone());
        let (profile, model) = (ask.target.profile.clone(), ask.target.model.clone());
        let said = self.1.clone();
        Box::pin(async move {
            Ok(Review {
                profile,
                model,
                ..said
            })
        })
    }
}

/// A review that says how it checked, and one reason.
fn saying(accept: bool, checked: Option<Checked>, reason: &str) -> Review {
    Review {
        accept,
        checked,
        reasons: vec![reason.into()],
        ..Review::default()
    }
}

/// A proved branch through one join pass with the two runs `runs`: the pass, the asks the reviewer
/// had, and the verdict rows.
async fn joined(runs: &[Ran]) -> (super::Pass, Vec<Ask>, Vec<serde_json::Value>) {
    joined_saying(runs, saying(true, None, "the stand-in accepts")).await
}

/// [`joined`], with the reviewer's answer.
async fn joined_saying(
    runs: &[Ran],
    review: Review,
) -> (super::Pass, Vec<Ask>, Vec<serde_json::Value>) {
    joined_of(PROVED, runs, review).await
}

/// [`joined_saying`], of a branch that changes `files`.
async fn joined_of(
    files: &[(&str, &str)],
    runs: &[Ran],
    review: Review,
) -> (super::Pass, Vec<Ask>, Vec<serde_json::Value>) {
    let r = rig(SelfMode::Act);
    r.seed("trim-the-sails", files, SONNET);
    let keeps = Arc::new(Keeps(Mutex::default(), review));
    let seams = Seams {
        reviewer: keeps.clone(),
        tests: Arc::new(Runs(Mutex::new(runs.iter().copied().collect()))),
        ..r.seams()
    };
    let pass = r.core.self_join_pass(&seams).await.unwrap();
    let asks = keeps.0.lock().unwrap().clone();
    (pass, asks, r.rows("self.review.verdict"))
}

/// A test that failed without the fix: the reviewer is told so in one plain sentence, with the
/// test names, and the record says `failed`.
#[tokio::test]
async fn a_failing_test_reaches_the_reviewer_as_one_sentence() {
    let (pass, asks, rows) = joined(&[Ran::Passed, Ran::Failed]).await;
    assert_eq!(pass.reviewed.len(), 1, "{pass:?}");
    assert_eq!(rows[0]["planted_revert"], "failed");
    assert_eq!(asks.len(), 1);
    let said = review::prompt(&asks[0]);
    assert_eq!(
        asks[0].proof,
        "How it was proved: with the fix undone, at least one of its new or changed tests failed \
         (tests/fix.sh).\n\n"
    );
    assert!(said.contains(&asks[0].proof), "{said}");
    assert!(!said.contains("no longer compile"), "{said}");
    for not in ["`checked:", "experiment"] {
        assert!(!said.contains(not), "{not}: {said}");
    }
    assert!(rows[0].get("proof_check").is_none(), "{:?}", rows[0]);
}

/// What a reviewer says when it checked by reading: its test and its assertion.
const READ_IT: &str =
    "the_fix_holds, whose assert_eq of the return value would fail if f were wrong";

/// A build that only broke: the record says `build-broke`, and the reviewer's ask has the
/// paragraph the daemon uses today: an experiment would be stronger but is not available, so it
/// must not build or run the change's code, and must name a test and an assertion by reading.
#[tokio::test]
async fn a_broken_build_reaches_the_reviewer_as_a_paragraph_that_says_to_read_and_not_to_build() {
    let read = saying(true, Some(Checked::Reading), READ_IT);
    let (pass, asks, rows) = joined_saying(&[Ran::Passed, Ran::BuildFailed], read).await;
    assert_eq!(pass.reviewed.len(), 1, "{pass:?}");
    assert_eq!(rows[0]["planted_revert"], "build-broke");
    assert_eq!(rows[0]["verdict"], "accept");
    assert_eq!(asks.len(), 1);
    let said = review::prompt(&asks[0]);
    for want in [
        "the tests no longer compile (tests/fix.sh)",
        "a test mentions the fix and not that it checks what the fix does",
        "would be the stronger check, but it is not available yet, because a reviewer cannot build \
         inside the sandbox",
        "you must NOT build or run this change's code in order to check this proof",
        "at least one new or changed test whose assertion would fail if the fix's behaviour were \
         wrong",
        "name that test and that assertion among your reasons, and answer `checked: reading` on \
         your form",
        "If there is none, reject, and say so.",
        "An accept without `checked` does not count",
    ] {
        assert!(said.contains(want), "{want}: {said}");
    }
    // The review's own general instructions name the scratch and its checkout; the proof block does not.
    let proof = &asks[0].proof;
    for not in [
        "checked: running",
        "sandbox: true",
        "check it by an experiment",
        "scratch checkout",
        &format!("{}/tree", asks[0].scratch),
    ] {
        assert!(!proof.contains(not), "{not}: {proof}");
    }
}

/// The experiment's text, which the daemon does not use yet: every command of it runs with the
/// sandbox on and never outside it, and it stays in the scratch the ask names.
#[test]
fn the_experiments_text_runs_every_command_with_the_sandbox_on() {
    let o = Outcome::BuildBroke {
        tests: vec!["t".into()],
    };
    let text = o.proof_note("/s", true).unwrap();
    for want in [
        "the tests no longer compile (t)",
        "check it by an experiment, not only by reading",
        "/s/tree",
        "keep the fix's new names so that everything still compiles",
        "make the fix's behaviour wrong by the smallest change that does it",
        "Make the change with a command",
        "Run every command of the experiment with the sandbox on (`sandbox: true`), and never \
         outside it",
        "see at least one of them FAIL on its assertion",
        "The experiment is not the branch",
        "nothing is committed, pushed or written anywhere else",
        "answer `checked: running` on your form",
        "say among your reasons what you changed, and which test failed and on which assertion",
        "its tests do not check what the fix does",
        "answer `checked: reading`, say why among your reasons",
        "does not count",
    ] {
        assert!(text.contains(want), "{want}: {text}");
    }
    let today = o.proof_note("/s", false).unwrap();
    assert!(
        !today.contains("sandbox: true") && !today.contains("/s/tree"),
        "{today}"
    );
    // What the daemon says is today's text (the switch is off), whichever a test gives.
    assert_eq!(o.ask_text("/s"), today + "\n\n");
}

/// An accept that says it checked by reading is recorded so and stands; a reject that says it records it too.
#[tokio::test]
async fn a_review_that_checked_by_reading_is_recorded_as_reading() {
    for (accept, want) in [(true, "accept"), (false, "reject")] {
        let read = saying(accept, Some(Checked::Reading), READ_IT);
        let (pass, _, rows) = joined_saying(&[Ran::Passed, Ran::BuildFailed], read).await;
        assert_eq!(pass.reviewed[0].1, want);
        assert_eq!(rows[0]["verdict"], want);
        assert_eq!(rows[0]["proof_check"], "reading", "{:?}", rows[0]);
    }
}

/// While a reviewer cannot run the experiment, `running` is never recorded and its accept does not count; nor does
/// one that says nothing of how: a reject that says why, with the review's own reasons after it.
#[tokio::test]
async fn a_build_broke_accept_that_does_not_say_it_read_is_a_reject() {
    for checked in [Some(Checked::Running), None] {
        let said = saying(true, checked, "it looks fine");
        let (pass, _, rows) = joined_saying(&[Ran::Passed, Ran::BuildFailed], said).await;
        assert_eq!(pass.reviewed[0].1, "reject");
        assert_eq!(rows[0]["verdict"], "reject");
        assert_eq!(rows[0]["planted_revert"], "build-broke");
        assert!(rows[0].get("proof_check").is_none(), "{:?}", rows[0]);
        let first = rows[0]["reasons"][0].as_str().unwrap();
        assert!(
            first.starts_with("the review did not say how it checked the proof"),
            "{first}"
        );
        assert_eq!(rows[0]["reasons"][1], "it looks fine");
    }
}

/// A branch that changes a test file and nothing else.
const TEST_ONLY: &[(&str, &str)] = &[("tests/fix.sh", "true\n")];

/// No run can prove a change to test files alone: the reviewer is asked, told so and told what to
/// reject, and its accept stands when it says it checked by reading.
#[tokio::test]
async fn a_change_to_test_files_alone_is_judged_by_a_reviewer_who_reads() {
    let read = saying(true, Some(Checked::Reading), READ_IT);
    let (pass, asks, rows) = joined_of(TEST_ONLY, &[Ran::Passed], read).await;
    assert_eq!(asks.len(), 1, "{rows:?}");
    assert_eq!(pass.reviewed[0].1, "accept");
    assert_eq!(rows[0]["planted_revert"], "test-only");
    assert_eq!(rows[0]["proof_check"], "reading");
    let said = review::prompt(&asks[0]);
    assert!(said.contains(&asks[0].proof), "{said}");
    for want in [
        "it was not, by any run",
        "touches test files only (tests/fix.sh)",
        "do NOT build or run this change's code",
        "the assertion that still fails when the code under test is wrong",
        "Reject if the fault may be in the code under test",
        "if a test now holds less than it did",
        "if it only waits longer",
        "an accept without `checked` does not count",
    ] {
        assert!(asks[0].proof.contains(want), "{want}: {}", asks[0].proof);
    }
}

/// An accept of one that does not say it read is a reject, and so is the reviewer's own no.
#[tokio::test]
async fn a_test_only_accept_that_does_not_say_it_read_is_a_reject() {
    for checked in [Some(Checked::Running), None] {
        let said = saying(true, checked, "it looks fine");
        let (pass, _, rows) = joined_of(TEST_ONLY, &[Ran::Passed], said).await;
        assert_eq!(pass.reviewed[0].1, "reject");
        assert!(rows[0].get("proof_check").is_none(), "{:?}", rows[0]);
        let first = rows[0]["reasons"][0].as_str().unwrap();
        assert!(first.contains("touches test files only"), "{first}");
        assert_eq!(rows[0]["reasons"][1], "it looks fine");
    }
    let no = saying(false, Some(Checked::Reading), "it hides a fault");
    let (pass, _, rows) = joined_of(TEST_ONLY, &[Ran::Passed], no).await;
    assert_eq!(pass.reviewed[0].1, "reject");
    assert_eq!(rows[0]["reasons"][0], "it hides a fault");
}

/// An accept of a proof that was a failing test needs no such word and records none; the experiment counts only
/// where a reviewer can run one.
#[tokio::test]
async fn only_a_build_broke_proof_needs_and_records_how_it_was_checked() {
    let said = saying(true, None, "it looks fine");
    let (_, _, rows) = joined_saying(&[Ran::Passed, Ran::Failed], said).await;
    assert_eq!(rows[0]["verdict"], "accept");
    assert!(rows[0].get("proof_check").is_none(), "{:?}", rows[0]);
    let built = Outcome::BuildBroke { tests: vec![] };
    let failed = Outcome::Failed { tests: vec![] };
    let ran = saying(true, Some(Checked::Running), "it failed on its assertion");
    assert_eq!(how(&built, &ran, false), None);
    assert_eq!(how(&built, &ran, true), Some("running"));
    assert_eq!(how(&failed, &ran, true), None);
}

/// Issue 174: an accept counts only with an answer for each test the change removes or changes, and none that is not
/// right. A reject needs no answer.
#[test]
fn an_accept_answers_for_each_changed_test_by_name() {
    let failed = Outcome::Failed { tests: vec![] };
    let asked = [
        "`tests::the_card_wraps` in crates/demo/src/card.rs, changed".to_string(),
        "`tests::the_card_fits` in crates/demo/src/card.rs, removed".to_string(),
    ];
    let answer = |n: usize, right: bool| TestAnswer {
        finding: finding(n),
        right,
        why: "the width it held is held by the new case".into(),
    };
    let with = |tests: Vec<TestAnswer>| Review {
        tests,
        ..saying(true, None, "fine")
    };
    assert_eq!(finding(0), "T1");
    assert_eq!(falls_short(&failed, &[], &with(vec![])), None);
    let why = falls_short(&failed, &asked, &with(vec![answer(0, true)])).expect("one is left out");
    assert!(
        why.contains("the_card_fits") && why.contains("one answer, with why, for each of T2"),
        "{why}"
    );
    let both = with(vec![answer(1, false), answer(0, true)]);
    let why = falls_short(&failed, &asked, &both).expect("one is not right");
    assert!(
        why.contains("the_card_fits") && why.contains("is not right"),
        "{why}"
    );
    let all = with(vec![answer(1, true), answer(0, true)]);
    assert_eq!(falls_short(&failed, &asked, &all), None);
}

/// An end that is neither a failing test nor a failing build proves nothing and rejects nothing:
/// the step stops (and is tried again), no verdict is written and no reviewer is paid.
#[tokio::test]
async fn any_other_end_stops_and_neither_proves_nor_rejects() {
    let (pass, asks, rows) = joined(&[Ran::Passed, Ran::Other(Some(106))]).await;
    assert_eq!(pass.stopped.len(), 1, "{pass:?}");
    assert_eq!(pass.stopped[0].1, "planted");
    assert!(pass.reviewed.is_empty(), "{pass:?}");
    assert!(rows.is_empty(), "{rows:?}");
    assert!(asks.is_empty());
}

/// The paragraph is not part of the claim, so the cut of a long diff never reaches it; and a
/// change proved some other way is told nothing.
#[tokio::test]
async fn the_proof_is_told_after_the_diff_whatever_its_length() {
    let (_, asks, _) = joined_saying(
        &[Ran::Passed, Ran::BuildFailed],
        saying(true, Some(Checked::Reading), READ_IT),
    )
    .await;
    let mut ask = asks[0].clone();
    ask.diff = "+x\n".repeat(review::DIFF_CHARS);
    let said = review::prompt(&ask);
    let (cut, at, who) = (
        said.find("[the diff is cut here")
            .expect("the diff was cut"),
        said.find("How it was proved").unwrap(),
        said.find("You are the independent reviewer").unwrap(),
    );
    assert!(cut < at && at < who, "{cut} {at} {who}");
    ask.proof = String::new();
    assert!(!review::prompt(&ask).contains("How it was proved"));
    for o in [Outcome::NoTests, Outcome::Passed { tests: vec![] }] {
        assert_eq!(o.proof_note("/s", false), None);
    }
}

/// The runs of `passes` passes of a head whose run with the fix undone ends in an exit that says
/// nothing (106, an incomplete run): the tests on the head, then with the fix undone.
fn runs_that_stop(passes: usize) -> Arc<Runs> {
    let runs = (0..passes).flat_map(|_| [Ran::Passed, Ran::Other(Some(106))]);
    Arc::new(Runs(Mutex::new(runs.collect())))
}

/// The heads held by the proof step's stops.
fn held_stops(r: &Rig) -> usize {
    let stops = r.rows("self.join.stopped");
    stops
        .iter()
        .filter(|d| d["numbers"]["held"] == true)
        .count()
}

/// KEY: the same head stopping the same way three times in a row is held for the owner with one
/// card in plain words (what stopped, how many times, the exit), as a review that keeps failing is;
/// and no pass after it runs the tests again.
#[tokio::test]
async fn a_proof_step_that_stops_the_same_way_three_times_holds_the_head() {
    let r = rig(SelfMode::Act);
    r.seed("trim-the-sails", PROVED, SONNET);
    let runs = runs_that_stop(10);
    let seams = Seams {
        reviewer: Arc::new(Keeps(Mutex::default(), saying(true, None, "x"))),
        tests: runs.clone(),
        ..r.seams()
    };
    for pass in 1..=2 {
        let p = r.core.self_join_pass(&seams).await.unwrap();
        assert_eq!(p.stopped.len(), 1, "pass {pass}: {p:?}");
        assert!(r.posts().is_empty(), "no card before the third");
        assert_eq!(held_stops(&r), 0, "pass {pass}");
    }
    let third = r.core.self_join_pass(&seams).await.unwrap();
    assert_eq!(third.stopped.len(), 1, "{third:?}");
    let cards = r.posts();
    assert_eq!(cards.len(), 1, "{cards:?}");
    for want in [
        "Theseus could not prove its change",
        "That check could not run 3 times in a row",
        "with the fix undone exited with code 106",
        "`theseus self retry",
    ] {
        assert!(cards[0].contains(want), "{want}: {}", cards[0]);
    }
    assert_eq!(held_stops(&r), 1);
    let last = r.rows("self.join.stopped").pop().unwrap();
    assert_eq!(last["numbers"]["class"], "second-run-exit-106");
    assert_eq!(last["numbers"]["repeats"], 3);
    assert!(
        last["why"]
            .as_str()
            .unwrap()
            .contains("could not answer the same way 3 times"),
        "{last}"
    );
    // Nothing runs the tests again, however many passes follow.
    let left = runs.0.lock().unwrap().len();
    for _ in 0..3 {
        let again = r.core.self_join_pass(&seams).await.unwrap();
        assert!(
            again.stopped.is_empty() && again.reviewed.is_empty(),
            "{again:?}"
        );
    }
    assert_eq!((runs.0.lock().unwrap().len(), r.posts().len()), (left, 1));
}

/// A different head starts the count again: the second head is held on its own third stop, with
/// its own card, and not before.
#[tokio::test]
async fn another_head_starts_the_count_again() {
    let r = rig(SelfMode::Act);
    r.seed("trim-the-sails", PROVED, SONNET);
    r.seed("mend-the-mast", PROVED, SONNET);
    let seams = Seams {
        reviewer: Arc::new(Keeps(Mutex::default(), saying(true, None, "x"))),
        tests: runs_that_stop(10),
        ..r.seams()
    };
    for _ in 1..=3 {
        r.core.self_join_pass(&seams).await.unwrap();
    }
    assert_eq!((held_stops(&r), r.posts().len()), (1, 1));
    // The fourth pass is the other head's first stop: not held, no card.
    let fourth = r.core.self_join_pass(&seams).await.unwrap();
    assert_eq!(fourth.stopped.len(), 1, "{fourth:?}");
    assert_eq!((held_stops(&r), r.posts().len()), (1, 1));
    for _ in 5..=6 {
        r.core.self_join_pass(&seams).await.unwrap();
    }
    assert_eq!((held_stops(&r), r.posts().len()), (2, 2));
}

/// A stop that is no exit of the tests (git could not start, say) clears by itself: it is tried
/// again every pass, as it always was, and never held.
struct Breaks;

impl Tests for Breaks {
    fn run(&self, _p: &Place, _t: &Tree, _tests: &[String]) -> anyhow::Result<(Ran, String)> {
        anyhow::bail!("git could not start")
    }
}

#[tokio::test]
async fn a_stop_that_is_no_exit_of_the_tests_is_never_held() {
    let r = rig(SelfMode::Act);
    r.seed("trim-the-sails", PROVED, SONNET);
    let seams = Seams {
        reviewer: Arc::new(Keeps(Mutex::default(), saying(true, None, "x"))),
        tests: Arc::new(Breaks),
        ..r.seams()
    };
    for pass in 1..=5 {
        let p = r.core.self_join_pass(&seams).await.unwrap();
        assert_eq!(p.stopped.len(), 1, "pass {pass}: {p:?}");
    }
    assert_eq!((held_stops(&r), r.posts().len()), (0, 0));
}
