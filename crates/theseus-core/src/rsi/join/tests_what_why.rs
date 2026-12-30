//! What the owner's card opens with (`rsi::what_why`): the builder's two lines, and whether the review found them true, above
//! everything the card said before, which stays whole. A card of a change with none says so.

use std::sync::Arc;

use serde_json::json;
use theseus_protocol::rsi::SelfMode;
use theseus_protocol::ConfirmRequest;

use super::review::{Ask, CheckTurn, Fut, Review, Reviewer};
use super::tests::{rig_with, Rig, PROVED, SONNET};
use super::tests_publish::cards;
use super::Seams;
use crate::config::self_improve::SelfInstall;
use crate::rsi::what_why::{Lines, Said, NONE};
use crate::Core;

/// A reviewer that accepts, with this word on the two lines.
struct Says(Option<Said>);

impl Reviewer for Says {
    fn review<'a>(&'a self, _core: &'a Arc<Core>, ask: &'a Ask) -> Fut<'a> {
        Box::pin(async move {
            Ok(Review {
                accept: true,
                reasons: vec!["the sails hold".into()],
                lines: self.0.clone(),
                profile: ask.target.profile.clone(),
                model: ask.target.model.clone(),
                ..Review::default()
            })
        })
    }
}

fn said(what: bool, note: &str) -> Option<Said> {
    Some(Said {
        what,
        why: true,
        note: note.into(),
    })
}

fn lines() -> Lines {
    let (what, why) = (
        "Theseus trims his own sails when the wind turns.",
        "You are not woken at night to do it.",
    );
    Lines::read(Some(what), Some(why)).unwrap().unwrap()
}

const TOP: &str = "What: Theseus trims his own sails when the wind turns.\n\
                   Why: You are not woken at night to do it.\n";

async fn asked(lines: Option<&Lines>, reviewer: Arc<dyn Reviewer>) -> (Rig, Vec<ConfirmRequest>) {
    let r = rig_with(SelfMode::Act, |c| {
        c.self_improve.install = SelfInstall::Auto
    });
    let mut files = PROVED.to_vec();
    files.push(("scripts/long-files.txt", "crates/x.rs 9999\n"));
    r.seed_saying("trim-the-sails", &files, SONNET, lines);
    let seams = Seams {
        reviewer,
        ..r.seams()
    };
    r.core.self_join_pass(&seams).await.unwrap();
    let all = cards(&r.core);
    (r, all)
}

/// Whole and first on every surface, and every warning after them as it was.
#[tokio::test]
async fn a_card_opens_with_what_and_why_and_keeps_every_warning() {
    let (_r, cards) = asked(Some(&lines()), Arc::new(Says(said(true, "")))).await;
    let c = &cards[0];
    let body = c.preview.as_ref().unwrap().body.as_str();
    println!(
        "--- a card's opening\n{}\n---",
        &body[..body.find("Checked first").unwrap()]
    );
    let opening = format!(
        "{TOP}Checked: a second model read the change and says both lines are true of it.\n\n\
         Yes publishes this change to main AND installs it"
    );
    assert!(body.starts_with(&opening), "{body}");
    // Discord, the terminal and the web console draw one text.
    let plain = c.plain.as_ref().unwrap();
    assert_eq!((c.reason.as_str(), plain.detail.as_str()), (body, body));
    let at = |s: &str| body.find(s).unwrap_or_else(|| panic!("{s}: {body}"));
    let guarded = at("It changes guarded code. Approve asks for the code");
    assert!(guarded < at("(keel): scripts/long-files.txt"));
    assert!(at("(keel): scripts/long-files.txt") < at("```diff"));
    assert!(plain.what.contains("merge and install"), "{}", plain.what);
    // Nothing of them goes public.
    let sent = c.input["what"].to_string();
    assert!(!sent.contains("trims his own sails"), "{sent}");
}

#[tokio::test]
async fn a_line_the_review_finds_untrue_is_said_so_on_the_card() {
    let no = Says(said(false, "It trims the jib alone."));
    let (r, cards) = asked(Some(&lines()), Arc::new(no)).await;
    let body = &cards[0].reason;
    assert!(body.starts_with(TOP), "{body}");
    assert!(
        body.contains(
            "says the What line is NOT true of it: It trims the jib alone.\n\nYes publishes"
        ),
        "{body}"
    );
    let row = r.rows("self.review.verdict")[0].clone();
    assert_eq!(row["lines"]["what"], false, "{row}");
}

/// A change with none, a review's word on nothing included, and a card asked before cards opened so.
#[tokio::test]
async fn a_card_with_no_lines_says_so_and_makes_none_up() {
    let (r, cards) = asked(None, Arc::new(Says(said(true, "")))).await;
    let c = &cards[0];
    let opening = format!("{NONE}\n\nYes publishes this change to main AND installs it");
    assert!(c.reason.starts_with(&opening), "{}", c.reason);
    assert!(
        !c.reason.contains("What: ") && !c.reason.contains("Checked: "),
        "{}",
        c.reason
    );
    let row = r.rows("self.review.verdict")[0].clone();
    assert!(row.get("lines").is_none(), "{row}");
    let mut old = r.core.kernel.action(&c.correlation_id).unwrap().unwrap();
    let args = &mut old.proposal.as_mut().unwrap().args;
    args.as_object_mut().unwrap().remove("opening");
    let session = r.core.store.get_session(&c.session_id).unwrap().unwrap();
    let now = super::contribute::card::confirm_request(&old, &session, 1);
    assert_eq!(now.reason, c.reason);
}

/// The reviewer's own turn is asked for its word on them, and a form that accepts without one is not taken.
#[tokio::test]
async fn an_accept_owes_its_word_on_the_two_lines() {
    let (r, cards) = asked(Some(&lines()), Arc::new(CheckTurn)).await;
    let all = r.says.requests.lock().unwrap();
    let texts: Vec<String> = all.iter().map(|q| json!(q.messages).to_string()).collect();
    assert!(
        texts
            .iter()
            .any(|t| t.contains("trims his own sails when the wind turns")
                && t.contains("NOT true")
                || t.contains("is not true")),
        "it was asked"
    );
    assert!(
        texts
            .iter()
            .any(|t| t.contains("`lines` says whether each of the card's two lines")),
        "{texts:?}"
    );
    assert!(
        cards.is_empty(),
        "no form was taken, so nothing is accepted"
    );
}

/// A review's word is of the lines it read: lines written since are not called true by it.
#[tokio::test]
async fn a_word_on_other_lines_is_not_shown_beside_these() {
    let (r, _) = asked(Some(&lines()), Arc::new(Says(said(true, "")))).await;
    let row = r.rows("self.review.verdict")[0].clone();
    let (branch, head) = (
        row["branch"].as_str().unwrap(),
        row["head"].as_str().unwrap(),
    );
    let now = r.core.what_why_of(branch, head);
    assert!(now.contains("says both lines are true"), "{now}");
    let newer = Lines::read(Some("Theseus sails alone."), Some("You may sleep."));
    r.core
        .rec(None)
        .record(&crate::fact::rsi_pr::SelfBranchBuilt {
            lines: newer.unwrap().as_ref(),
            item: "trim-the-sails",
            issue: "theseus-sail1",
            branch,
            head: Some(head),
            gate: "green",
            report: None,
            cost_usd: 0.0,
            stopped_at: None,
            why: "Trim the sails before the wind.",
            numbers: serde_json::Value::Null,
        });
    let now = r.core.what_why_of(branch, head);
    assert!(now.starts_with("What: Theseus sails alone."), "{now}");
    assert!(now.contains("Checked: no."), "{now}");
}
