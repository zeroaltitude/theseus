//! A test a self change removes or changes is answered for by name (issue 174, 14): main's guard names it by its
//! place, the reviewer's form answers for it, and an accept that leaves it out, or says it is not right, is a reject.
//! The answer stands on the owner's card.

use std::sync::Arc;

use theseus_protocol::rsi::SelfMode;

use super::review::{Ask, CheckTurn, Fut, Review, Reviewer};
use super::tests::{git, rig, Rig, PROVED, SONNET};
use super::tests_publish::PassYes;
use super::Seams;
use crate::verdict_form::TestAnswer;
use crate::Core;

/// Names one changed test and holds nothing.
const NAMES_ONE: &str =
    "print('keel: test: crates/sails/src/lib.rs:7: test-changed: the_jib_holds')\n\
                         print('keel: tests named: 1')\n";

/// Put `guard` on main as its keel guard.
fn main_guard(r: &Rig, guard: &str) {
    let root = r.f.place.state.parent().unwrap().to_path_buf();
    let other = root.join("guard");
    let (from, to) = (r.f.upstream.to_str().unwrap(), other.to_str().unwrap());
    git(&root, &["clone", "-q", from, to]);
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
    main_guard(&r, NAMES_ONE);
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
    for (answers, says) in [
        (vec![], "one answer, with why, for each of T1"),
        (answer(false), "not right"),
    ] {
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

/// A guard that did not say how many tests it named has not read the change: nothing is reviewed on its word.
#[tokio::test]
async fn a_guard_that_broke_off_reviews_nothing() {
    for guard in [
        "",
        "raise SystemExit(1)\n",
        "print('keel: tests named: 2')\n",
    ] {
        let r = rig(SelfMode::Act);
        main_guard(&r, guard);
        r.seed("trim-the-sails", PROVED, SONNET);
        let pass = r.core.self_join_pass_yes(&r.seams()).await;
        assert!(
            r.rows("self.review.verdict").is_empty(),
            "{guard:?}: {pass:?}"
        );
        assert!(super::tests_publish::cards(&r.core).is_empty(), "{guard:?}");
    }
}

/// Main changed the file of a test that the change changed too: they merge, and nobody has read what comes out. The
/// change goes back to its builder, as with a conflict.
#[tokio::test]
async fn a_test_main_changed_meanwhile_sends_the_change_back() {
    const FILE: &str = "crates/sails/src/lib.rs";
    let r = rig(SelfMode::Act);
    main_guard(&r, NAMES_ONE);
    let root = r.f.place.state.parent().unwrap().to_path_buf();
    let push = |text: &str| {
        let other = root.join("guard");
        std::fs::create_dir_all(other.join("crates/sails/src")).unwrap();
        std::fs::write(other.join(FILE), text).unwrap();
        git(&other, &["add", "-A"]);
        git(&other, &["commit", "-q", "-m", "sails"]);
        git(&other, &["push", "-q", "origin", "HEAD:refs/heads/main"]);
        git(&r.f.place.repo, &["fetch", "-q", "origin"]);
    };
    let middle = "a line\n".repeat(9);
    push(&format!("one\n{middle}two\n"));
    let mut files = PROVED.to_vec();
    let mine = format!("one\n{middle}mine\n");
    files.push((FILE, &mine));
    let (branch, head) = r.seed("trim-the-sails", &files, SONNET);
    let p = &r.f.place;
    let main = r.upstream_main();
    assert_eq!(super::keel::fits(p, &main, &head).unwrap(), Ok(()));
    push(&format!("theirs\n{middle}two\n"));
    let main = r.upstream_main();
    let merges = super::git::dry_run(p, &main, &head).unwrap();
    assert_eq!(merges, Ok(()), "apart, so git is content");
    let why = super::keel::fits(p, &main, &head).unwrap().unwrap_err();
    assert!(why.contains(FILE), "{why}");
    let pass = r.core.self_join_pass_yes(&r.seams()).await.unwrap();
    assert!(
        pass.joined.is_empty() && pass.reviewed.is_empty(),
        "{branch}: {pass:?}"
    );
    assert_eq!(r.rows("self.join.stopped")[0]["numbers"]["conflict"], true);
}

/// An accept from before a review answered for tests says nothing of them: the head is reviewed again.
#[test]
fn an_accept_without_answers_proves_nothing() {
    let row = |tests: serde_json::Value| serde_json::json!({"verdict": "accept", "asked": "a-model", "tests": tests});
    assert!(!super::unproven_accept(&row(serde_json::json!([]))));
    assert!(super::unproven_accept(&row(serde_json::json!(["T1"]))));
    assert!(super::unproven_accept(
        &serde_json::json!({"verdict": "accept", "asked": "a-model"})
    ));
    assert!(!super::unproven_accept(
        &serde_json::json!({"verdict": "reject", "asked": ""})
    ));
}

/// The form was filled in by the model a refused call went to, and the reviewer's own only ended the turn: the accept is
/// the first one's word.
#[test]
fn a_verdict_is_the_word_of_the_model_that_filled_it_in() {
    use crate::node::{Body, Node};
    let dir = tempfile::tempdir().unwrap();
    let store = crate::store::Store::open(&dir.path().join("store")).unwrap();
    let node = |id: &str, body: serde_json::Value| {
        let body: Body = serde_json::from_value(body).unwrap();
        let mut n = Node::harness_body("nod", "ses_review", "test", body);
        n.id = id.into();
        n.record().unwrap()
    };
    let says = |model: &str| {
        serde_json::json!({"kind": "assistant_message", "model": model, "provider": "fake",
                           "blocks": [{"type": "text", "text": "Done."}]})
    };
    store
        .append(&[
            node("nod_1", says("the-builders")),
            node("nod_2", serde_json::json!({"kind": "tool_call", "tool_use_id": "v1", "tool": "verdict.give",
                "wire_name": "verdict_give", "input": {"verdict": "accept", "reasons": []}, "assistant_node": "nod_1"})),
            node("nod_3", serde_json::json!({"kind": "tool_result", "tool_use_id": "v1", "tool": "verdict.give",
                "status": "ok", "is_error": false, "content": "Taken"})),
            node("nod_4", says("the-reviewers")),
        ])
        .unwrap();
    let by = crate::verdict_form::given_by(&store, "ses_review");
    assert_eq!(by.as_deref(), Some("the-builders"));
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
