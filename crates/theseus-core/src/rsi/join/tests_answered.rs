//! A test a self change removes or changes is answered for by name (issue 174, 14): main's guard names it by its
//! place, the reviewer's form answers for it, and an accept that leaves it out, or says it is not right, is a reject.
//! The answer stands on the owner's card.

use std::sync::Arc;

use theseus_protocol::rsi::SelfMode;

use super::review::{Ask, CheckTurn, Fut, Review, Reviewer};
use super::tests::{git, rig, Rig, PROVED, SONNET};
use super::Seams;
use crate::verdict_form::TestAnswer;
use crate::Core;

/// Main's guard, which names one changed test and holds nothing.
fn guard_that_names_a_test(r: &Rig) {
    let root = r.f.place.state.parent().unwrap().to_path_buf();
    let other = root.join("guard");
    let (from, to) = (r.f.upstream.to_str().unwrap(), other.to_str().unwrap());
    git(&root, &["clone", "-q", from, to]);
    let guard = "print('keel: test: crates/sails/src/lib.rs:7: test-changed: the_jib_holds')\n";
    std::fs::write(other.join("scripts/keel-guard.py"), guard).unwrap();
    git(&other, &["add", "-A"]);
    git(&other, &["commit", "-q", "-m", "the guard"]);
    git(&other, &["push", "-q", "origin", "HEAD:refs/heads/main"]);
    git(&r.f.place.repo, &["fetch", "-q", "origin"]);
}

/// A reviewer that accepts, with these answers for the tests it was asked about.
struct Answers(Vec<TestAnswer>);

impl Reviewer for Answers {
    fn review<'a>(&'a self, _core: &'a Arc<Core>, ask: &'a Ask) -> Fut<'a> {
        Box::pin(async move {
            Ok(Review {
                accept: true,
                reasons: vec!["the jib holds".into()],
                tests: self.0.clone(),
                profile: ask.target.profile.clone(),
                model: ask.target.model.clone(),
                ..Review::default()
            })
        })
    }
}

fn answer(right: bool) -> Vec<TestAnswer> {
    vec![TestAnswer {
        finding: "T1".into(),
        right,
        why: "the_boom_holds checks it now".into(),
    }]
}

/// One pass over a branch whose change main's guard names a test of: the verdict's row and the owner's cards.
async fn reviewed_by(
    reviewer: Arc<dyn Reviewer>,
) -> (serde_json::Value, Vec<theseus_protocol::ConfirmRequest>) {
    let r = rig(SelfMode::Act);
    guard_that_names_a_test(&r);
    r.seed("trim-the-sails", PROVED, SONNET);
    let seams = Seams {
        reviewer,
        ..r.seams()
    };
    r.core.self_join_pass(&seams).await.unwrap();
    let rows = r.rows("self.review.verdict");
    assert_eq!(rows.len(), 1, "{rows:?}");
    (rows[0].clone(), super::tests_publish::cards(&r.core))
}

#[tokio::test]
async fn an_answer_for_a_changed_test_stands_on_the_owners_card() {
    let (v, cards) = reviewed_by(Arc::new(Answers(answer(true)))).await;
    assert_eq!(v["verdict"], "accept", "{v}");
    let test = v["tests"][0]["test"].as_str().unwrap();
    assert!(
        test.contains("the_jib_holds") && test.contains("changed"),
        "{v}"
    );
    let card = cards[0].reason.clone();
    assert!(
        card.contains("the_jib_holds") && card.contains("the_boom_holds checks it now"),
        "{card}"
    );
}

#[tokio::test]
async fn an_accept_that_leaves_a_changed_test_out_or_calls_it_weaker_is_a_reject() {
    for (answers, says) in [(vec![], "no answer"), (answer(false), "not right")] {
        let (v, cards) = reviewed_by(Arc::new(Answers(answers))).await;
        assert_eq!(v["verdict"], "reject", "{v}");
        let reasons = v["reasons"].to_string();
        assert!(
            reasons.contains(says) && reasons.contains("the_jib_holds"),
            "{v}"
        );
        assert!(cards.is_empty(), "nothing to publish");
    }
}

/// The real reviewer's turn: its form says accept and nothing of the test, so it is not taken, and a review with no
/// form is a reject.
#[tokio::test]
async fn a_form_without_the_answers_is_not_taken() {
    let (v, cards) = reviewed_by(Arc::new(CheckTurn)).await;
    assert_eq!(v["verdict"], "reject", "{v}");
    assert!(v["reasons"].to_string().contains("gave no verdict"), "{v}");
    assert!(cards.is_empty());
}
