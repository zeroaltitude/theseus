//! A change the owner asked for (`rsi::owner_work`) at the join: a rejection or a conflict leaves it with the session that
//! has it, and he is told; the loop does not get it.

use crate::rsi::join::tests_publish::PassYes as _;
use theseus_protocol::rsi::SelfMode;
use theseus_protocol::tasks::{TaskEvidence, TaskState};

use super::tests::{rig, Rig, SONNET};
use super::tests_notify::{conflicting, item, main_moves};

fn asked(r: &Rig) {
    let mut t = crate::task_graph::get(&r.core.store, "tsk_sails")
        .unwrap()
        .unwrap();
    t.version += 1;
    t.session = Some("ses_his".into());
    t.evidence.push(TaskEvidence {
        node: None,
        identity: format!("{}ses_his", crate::rsi::owner_work::ASKED),
        note: None,
        by: "self-pr".into(),
        at_ms: 1,
    });
    r.core
        .store
        .append(&[crate::task_graph::record(&t).unwrap()])
        .unwrap();
}

fn stays(r: &Rig, why: &str) {
    let t = crate::task_graph::get(&r.core.store, "tsk_sails")
        .unwrap()
        .unwrap();
    assert_eq!(
        t.state,
        TaskState::InProgress,
        "{why}: not proposed to the loop"
    );
    assert_eq!(t.session.as_deref(), Some("ses_his"), "{why}");
    let posts = r.posts();
    assert!(posts.iter().any(|p| p.contains(why)), "{why}: {posts:?}");
}

#[tokio::test]
async fn a_rejected_one_stays_with_its_session() {
    let r = rig(SelfMode::Act);
    item(&r, "tsk_sails", 0);
    asked(&r);
    // No test in it, so its proof fails and the review rejects it.
    r.seed("tsk_sails", &[("fix.txt", "fixed\n")], SONNET);
    r.core.self_join_pass_yes(&r.seams()).await.unwrap();
    assert_eq!(r.rows("self.review.verdict")[0]["verdict"], "reject");
    stays(&r, "was sent back by its review");
}

#[tokio::test]
async fn one_in_conflict_with_main_stays_with_its_session() {
    let r = rig(SelfMode::Act);
    item(&r, "tsk_sails", 0);
    asked(&r);
    r.seed("tsk_sails", &conflicting(), SONNET);
    main_moves(&r);
    r.core.self_join_pass_yes(&r.seams()).await.unwrap();
    stays(&r, "no longer fits main");
    let place = &r.f.place;
    assert!(
        crate::rsi::tree::find(place, "tsk_sails").is_none(),
        "no tree is made for the loop"
    );
}

/// The model kept at the build is the one a review must differ from, whatever the session runs on since.
#[tokio::test]
async fn the_review_is_independent_of_the_model_that_built_it() {
    let r = rig(SelfMode::Act);
    let (branch, _) = r.seed("trim-the-sails", super::tests::PROVED, SONNET);
    let mut b = super::seen_in(&r.core.store)
        .unwrap()
        .unwrap()
        .built
        .remove(0);
    assert_eq!(
        (b.branch.as_str(), b.model.as_deref()),
        (branch.as_str(), None)
    );
    let on = super::reviewing::reviewer_for(&r.core, Some(SONNET.into()), "x").await;
    assert!(on.refusal.is_none(), "{:?}", on.refusal);
    b.model = Some(on.model.clone());
    let on = super::reviewing::reviewer_for(&r.core, b.model, "x").await;
    assert!(on
        .refusal
        .unwrap()
        .contains("the model that built the branch"));
}
