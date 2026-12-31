//! A change handed in with "no review": it reaches the owner's card with no reviewer's turn paid, the card and the ledger
//! say so and why, everything that is code still stops it, and nothing else is loosened. The choice is written here as the
//! row of a built branch holds it, so these run on the code from before it too.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use serde_json::{json, Value};
use theseus_protocol::rsi::SelfMode;
use theseus_protocol::ConfirmRequest;

use super::contribute::tests::{port_on, Port};
use super::review::{Ask, Fut, Review, Reviewer};
use super::tests::{git, rig, Rig, PROVED, SONNET};
use super::tests_publish::{cards, owner_says_yes};
use super::{Pass, Seams};
use crate::config::contribute::Choice;
use crate::config::self_improve::SelfInstall;
use crate::rsi::tests_tree::fixture;
use crate::Core;

const WHY: &str = "One word in a log line; it is undone in a minute.";

/// Accepts, answers for no test, and counts the turns that would be paid.
#[derive(Default)]
struct Paid(AtomicUsize);

impl Reviewer for Paid {
    fn review<'a>(&'a self, _core: &'a Arc<Core>, ask: &'a Ask) -> Fut<'a> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            Ok(Review {
                accept: true,
                reasons: vec!["the sails hold".into()],
                profile: ask.target.profile.clone(),
                model: ask.target.model.clone(),
                ..Review::default()
            })
        })
    }
}

fn none() -> Value {
    json!({"decision": "no review", "why": WHY, "by": "claude-opus-5-5"})
}

/// A pass over what is seeded, and how many reviews it paid for.
async fn pass(r: &Rig) -> (Pass, usize) {
    let paid = Arc::new(Paid::default());
    let seams = Seams {
        reviewer: paid.clone(),
        ..r.seams()
    };
    let pass = r.core.self_join_pass(&seams).await.unwrap();
    (pass, paid.0.load(Ordering::SeqCst))
}

fn verdict(r: &Rig) -> Value {
    r.rows("self.review.verdict").pop().expect("a verdict")
}

fn has(text: &str, all: &[&str]) {
    for want in all {
        assert!(text.contains(want), "{want:?} is missing: {text}");
    }
}

fn only(cards: Vec<ConfirmRequest>) -> ConfirmRequest {
    assert_eq!(cards.len(), 1, "{cards:?}");
    cards.into_iter().next().unwrap()
}

/// Put `guard` on main as its keel guard: it names one changed test.
fn names_a_test(r: &Rig) {
    let root = r.f.place.state.parent().unwrap().to_path_buf();
    let other = root.join("guard");
    let (from, to) = (r.f.upstream.to_str().unwrap(), other.to_str().unwrap());
    git(&root, &["clone", "-q", from, to]);
    let guard = "print('keel: test: crates/sails/src/lib.rs:7: test-changed: the_jib_holds')\n\
                 print('keel: tests named: 1')\n";
    std::fs::write(other.join("scripts/keel-guard.py"), guard).unwrap();
    git(&other, &["add", "-A"]);
    git(&other, &["commit", "-q", "-m", "the guard"]);
    git(&other, &["push", "-q", "origin", "HEAD:refs/heads/main"]);
    git(&r.f.place.repo, &["fetch", "-q", "origin"]);
}

/// KEY: no reviewer is paid, the card says so first with the reason and the model, and nothing on it, in what is sent, on
/// main or in the notice after calls the change reviewed.
#[tokio::test]
async fn no_review_reaches_his_card_which_says_so_and_why() {
    let r = rig(SelfMode::Act);
    let (branch, _) = r.seed_chosen("trim-the-sails", PROVED, SONNET, None, Some(none()));
    let (done, paid) = pass(&r).await;
    assert_eq!((paid, r.requests().len()), (0, 0), "a reviewer was paid");
    assert_eq!(done.reviewed, [(branch, "not-reviewed".to_string())]);
    let v = verdict(&r);
    assert_eq!(v["verdict"], "not-reviewed", "{v}");
    assert_eq!(v["planted_revert"], "failed", "its proof still ran: {v}");
    assert_eq!(v["choice"]["why"], WHY, "{v}");
    has(
        v["what"].as_str().unwrap(),
        &["was not reviewed", "claude-opus-5-5"],
    );
    let card = only(cards(&r.core));
    println!("--- the card with no review\n{}\n---", card.reason);
    let line = format!(
        "⚠️ Review: none. No second model has read this change. claude-opus-5-5, which handed it in, decided so: {WHY}"
    );
    has(
        &card.reason,
        &[
            &line,
            "no other model reviewed it",
            "no second model read the change",
        ],
    );
    assert!(
        card.reason.find(&line) < card.reason.find("Yes publishes this change"),
        "it opens with it: {}",
        card.reason
    );
    for never in ["accepted it", "another model reviewed", "and accepted"] {
        assert!(!card.reason.contains(never), "{never:?}: {}", card.reason);
    }
    // His reason stays here; that there was no review is public.
    let sent = card.input["what"].to_string();
    assert!(!sent.contains(WHY), "{sent}");
    has(&sent, &["The review: none."]);
    assert_eq!(owner_says_yes(&r.core), 1);
    let (joined, paid) = pass(&r).await;
    assert_eq!((joined.joined.len(), paid), (1, 0), "{joined:?}");
    let merge = r.upstream_main();
    let said = git(&r.f.upstream, &["show", "-s", "--format=%B", &merge]);
    has(&said, &["no other model reviewed it"]);
    r.core.self_installed_as(&merge).unwrap();
    let told = r.posts().join("\n");
    has(&told, &["no second model reviewed it", WHY]);
    assert!(!told.contains("tested, reviewed"), "{told}");
}

/// Silence is a review, and so is asking for one: the card then names who read it.
#[tokio::test]
async fn with_nothing_said_and_when_asked_for_it_is_reviewed() {
    let asks = json!({"decision": "review", "why": "It is new ground.", "by": "claude-opus-5-5"});
    for choice in [
        None,
        Some(asks),
        Some(json!({"decision": "no revue", "why": "", "by": ""})),
    ] {
        let r = rig(SelfMode::Act);
        r.seed_chosen("trim-the-sails", PROVED, SONNET, None, choice.clone());
        let (_, paid) = pass(&r).await;
        assert_eq!(paid, 1, "{choice:?}");
        assert_eq!(verdict(&r)["verdict"], "accept", "{choice:?}");
        let card = only(cards(&r.core));
        has(
            &card.reason,
            &["The review: claude-fable-5-2 read the whole change and accepted it."],
        );
        assert!(!card.reason.contains("Review: none"), "{}", card.reason);
    }
}

/// The planted revert, which is code, stops it as it stops any change, and says that no review sent it back.
#[tokio::test]
async fn a_change_that_nothing_proves_is_stopped_all_the_same() {
    let r = rig(SelfMode::Act);
    let unproved = &[("fix.txt", "fixed\n"), ("tests/fix.sh", "true\n")];
    r.seed_chosen("trim-the-sails", unproved, SONNET, None, Some(none()));
    let (_, paid) = pass(&r).await;
    let v = verdict(&r);
    assert_eq!(
        (paid, &v["verdict"], &v["planted_revert"]),
        (0, &json!("reject"), &json!("passed")),
        "{v}"
    );
    has(v["reviewer"].as_str().unwrap(), &["no reviewer asked"]);
    assert!(cards(&r.core).is_empty());
}

async fn own_port() -> Port {
    let p = port_on(fixture(), |c| {
        c.contribute.fork = Some(super::contribute::tests::ROOT.into());
    })
    .await;
    p.hub
        .st()
        .writes
        .push(super::contribute::tests::ROOT.into());
    p
}

/// A secret Theseus knows stops it, and is said nowhere.
#[tokio::test]
async fn a_change_that_holds_a_secret_is_stopped_all_the_same() {
    const SECRET: &str = "zq9-planted-secret-value-4471";
    let p = own_port().await;
    let key = format!("key = \"{SECRET}\"\n");
    let files = [PROVED, &[("own.txt", key.as_str())]].concat();
    p.r.seed_chosen("trim-the-sails", &files, SONNET, None, Some(none()));
    let (_, paid) = pass(&p.r).await;
    let v = verdict(&p.r);
    assert_eq!((paid, &v["verdict"]), (0, &json!("reject")), "{v}");
    assert!(p.cards().is_empty());
    assert!(!v.to_string().contains(SECRET), "{v}");
}

/// A changed test that the model answered for goes on, its answer on the card as its own; one it left out is reviewed.
#[tokio::test]
async fn it_answers_for_a_changed_test_itself_or_a_reviewer_does() {
    let test = "`the_jib_holds` in crates/sails/src/lib.rs, changed";
    let mut answered = none();
    answered["tests"] =
        json!([{"test": test, "right": true, "why": "the_boom_holds checks it now"}]);
    let r = rig(SelfMode::Act);
    names_a_test(&r);
    r.seed_chosen("trim-the-sails", PROVED, SONNET, None, Some(answered));
    let (_, paid) = pass(&r).await;
    assert_eq!((paid, &verdict(&r)["verdict"]), (0, &json!("not-reviewed")));
    let card = only(cards(&r.core)).reason;
    has(
        &card,
        &[
            "No reviewer answered for them: this is what the model that handed the change in says of each itself:",
            &format!("- {test}: the_boom_holds checks it now"),
            "nobody else has read that",
        ],
    );
    assert!(!card.contains("the review says each is right"), "{card}");

    let r = rig(SelfMode::Act);
    names_a_test(&r);
    r.seed_chosen("trim-the-sails", PROVED, SONNET, None, Some(none()));
    let (_, paid) = pass(&r).await;
    assert_eq!(paid, 1, "nobody answered for the test, so it is reviewed");
}

/// The choice is of one commit: a fixer's on top of it was never chosen for, and is reviewed.
#[tokio::test]
async fn a_commit_made_since_the_choice_is_reviewed() {
    let r = rig(SelfMode::Act);
    let mut old = none();
    old["of"] = json!("1".repeat(40));
    r.seed_chosen("trim-the-sails", PROVED, SONNET, None, Some(old));
    let (_, paid) = pass(&r).await;
    assert_eq!((paid, &verdict(&r)["verdict"]), (1, &json!("accept")));
}

/// A fixer's commit that nobody approved goes no further, with no review as with one.
#[tokio::test]
async fn an_unapproved_fix_is_stopped_all_the_same() {
    let r = rig(SelfMode::Act);
    let (branch, head) = r.seed("trim-the-sails", PROVED, SONNET);
    let repo = &r.f.place.repo;
    let tree = git(repo, &["rev-parse", &format!("{head}^{{tree}}")]);
    let words = format!("self: a repair\n\n{} gate", super::fix::TRAILER);
    let fixed = git(repo, &["commit-tree", &tree, "-p", &head, "-m", &words]);
    git(
        repo,
        &["update-ref", &format!("refs/heads/{branch}"), &fixed],
    );
    let mut c = none();
    c["of"] = json!(fixed);
    r.core
        .rec(None)
        .record(&crate::fact::rsi_pr::SelfBranchBuilt {
            lines: None,
            item: "trim-the-sails",
            issue: "theseus-sail1",
            branch: &branch,
            head: Some(&fixed),
            gate: "green",
            report: None,
            cost_usd: 0.0,
            stopped_at: None,
            why: "Trim the sails before the wind.",
            numbers: json!({ "review": c }),
        });
    pass(&r).await;
    let rows = r.rows("self.review.verdict");
    let v = rows.iter().find(|v| v["head"] == fixed.as_str()).unwrap();
    assert_eq!(v["verdict"], "reject", "{v}");
    has(&v["reasons"].to_string(), &["no other model approved"]);
}

/// An earlier review elsewhere is named with its task and the commit it read, as the model's word; and where that is not the
/// commit handed in, that is said.
#[tokio::test]
async fn an_earlier_review_is_named_and_never_called_an_accept() {
    let (read, other) = ("a".repeat(40), "b".repeat(40));
    for (handed, says, never) in [
        (
            &read,
            "That is the commit that was handed in.",
            "is another one",
        ),
        (
            &other,
            "The commit handed in is another one, bbbbbbbbbbbb",
            "That is the commit",
        ),
    ] {
        let r = rig(SelfMode::Act);
        let mut c = none();
        c["earlier"] = json!({"task": "tsk_look", "title": "Read the trim", "model": "gpt-5.5", "commit": read, "handed": handed});
        r.seed_chosen("trim-the-sails", PROVED, SONNET, None, Some(c));
        pass(&r).await;
        let card = only(cards(&r.core)).reason;
        has(
            &card,
            &[
                "Review: none.",
                "an earlier review, whose word Theseus has not checked: task tsk_look (\"Read the trim\", on gpt-5.5), which read commit aaaaaaaaaaaa",
                says,
            ],
        );
        assert!(!card.contains(never), "{card}");
    }
}

/// A review sent the version before back, and the next is handed in with none: the card says both.
#[tokio::test]
async fn a_rejection_before_it_stands_on_the_card() {
    let r = rig(SelfMode::Act);
    r.core
        .rec(None)
        .record(&crate::fact::rsi_join::SelfReviewVerdict {
            lines: None,
            item: "trim-the-sails".into(),
            branch: "self/20261013-trim-the-sails".into(),
            head: "2".repeat(40),
            reviewer: "fable (claude-fable-5-2)".into(),
            model: "claude-fable-5-2".into(),
            asked: "claude-fable-5-2".into(),
            verdict: "reject".into(),
            planted_revert: "failed".into(),
            proof_check: None,
            tests: vec![],
            reasons: vec!["it trims the jib alone".into()],
            cost_usd: 0.5,
            public: None,
        });
    r.seed_chosen("trim-the-sails", PROVED, SONNET, None, Some(none()));
    pass(&r).await;
    has(
        &only(cards(&r.core)).reason,
        &["An earlier version of it was sent back by its review (fable (claude-fable-5-2)): it trims the jib alone"],
    );
}

/// A contributor's standing yes sends what a review read whole, and nothing else: with no review the card asks. Nor does
/// `[self] install = "auto"` build it in unasked.
#[tokio::test]
async fn no_yes_that_stands_takes_it() {
    let standing = |c: &mut crate::Config| {
        c.contribute.keep = Choice::Yes;
        c.contribute.propose = Choice::Yes;
        c.self_improve.install = SelfInstall::Auto;
    };
    let p = port_on(fixture(), standing).await;
    p.r.seed("trim-the-sails", PROVED, SONNET);
    pass(&p.r).await;
    assert!(
        p.cards().is_empty(),
        "reviewed whole, it goes by the standing yes"
    );
    assert_eq!(p.hub.st().pulls.len(), 1);

    let p = port_on(fixture(), standing).await;
    p.r.seed_chosen("trim-the-sails", PROVED, SONNET, None, Some(none()));
    let (_, paid) = pass(&p.r).await;
    assert_eq!(paid, 0);
    assert!(p.hub.st().pulls.is_empty(), "nothing was sent");
    let asks: Vec<String> = (p.cards().iter())
        .map(|c| c.input["what"]["ask"].as_str().unwrap().to_string())
        .collect();
    assert!(
        asks.contains(&"send".into()) && asks.contains(&"use".into()),
        "{asks:?}"
    );
    for c in p.cards() {
        has(&c.reason, &["Review: none.", WHY]);
        assert!(!c.reason.contains("accepted it"), "{}", c.reason);
    }
}
