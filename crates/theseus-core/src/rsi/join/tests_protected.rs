//! Issue 111: a self change that touches what is protected runs to the owner's one card with no hold
//! before it; the card says at its top what a yes does and names, whole, every protected thing the
//! change touches; only his press in the DM answers it yes, and that press reaches main's gate on the
//! merge as the keel's acknowledgement for that head alone. No press: main and the install untouched.
//! A press for a head the branch no longer has counts for nothing: the join asks again
//! (`tests_publish::a_moved_head_voids_the_yes`), and main's keel guard takes a press only for the
//! merge's own second parent (`scripts/test_keel_guard.py`, the press's cases).

use super::contribute::card::NOT_THE_PRESS;
use super::contribute::PHASE;
use super::tests::{rig_with, Rig, PROVED, SONNET};
use super::tests_publish::{cards, owner_in_dm, owner_presses};
use crate::config::self_improve::SelfInstall;
use theseus_protocol::rsi::SelfMode;

/// A branch whose change carries a keel file (a ceiling raised) beside a proved fix.
fn keel_branch(r: &Rig, name: &str) -> (String, String) {
    let mut files = PROVED.to_vec();
    files.push(("scripts/long-files.txt", "crates/x.rs 9999\n"));
    files.push(("keel.txt", "a loosened test\n"));
    r.seed(name, &files, SONNET)
}

/// The one card waiting for `branch`.
fn card_of(r: &Rig, branch: &str) -> theseus_protocol::ConfirmRequest {
    cards(&r.core)
        .into_iter()
        .find(|c| c.input["branch"] == branch)
        .unwrap_or_else(|| panic!("no card for {branch}"))
}

/// Every gate log that names `pressed <head>`: main's gate on a merge, run with the owner's press.
fn pressed_logs(r: &Rig, head: &str) -> Vec<String> {
    let want = format!("pressed {head}");
    std::fs::read_dir(r.f.place.gates())
        .map(|d| {
            d.filter_map(Result::ok)
                .filter_map(|e| std::fs::read_to_string(e.path()).ok())
                .filter(|t| t.contains(&want))
                .collect()
        })
        .unwrap_or_default()
}

#[tokio::test]
async fn a_keel_touching_change_runs_to_the_card_and_joins_on_the_press_alone() {
    let r = rig_with(SelfMode::Act, |c| {
        c.self_improve.install = SelfInstall::Auto
    });
    let main = r.upstream_main();
    let (branch, head) = keel_branch(&r, "raise-a-ceiling");
    let seams = r.seams();

    // To the card, with no hold before it: the only stop is the card's own wait.
    let pass = r.core.self_join_pass(&seams).await.unwrap();
    assert!(pass.stopped.iter().all(|(_, p)| p == PHASE), "{pass:?}");
    assert_eq!(pass.parked.len(), 1, "{pass:?}");
    let c = card_of(&r, &branch);
    let body = c
        .preview
        .as_ref()
        .map(|p| p.body.clone())
        .unwrap_or_default();
    assert_eq!(
        c.preview.as_ref().map(|p| p.kind.as_str()),
        Some(theseus_protocol::ConfirmPreview::POST),
        "the whole words, never cut"
    );
    assert!(
        body.contains("\n\nYes publishes this change to main AND installs it"),
        "{body}"
    );
    assert!(
        body.contains(
            "It changes guarded code. Approve asks for the code from your authenticator app"
        ),
        "{body}"
    );
    assert!(c.needs_proof && c.needs_fresh_proof, "a code each time");
    assert!(body.contains("(keel): scripts/long-files.txt"), "{body}");
    assert!(
        r.posts().is_empty(),
        "no separate keel card: {:?}",
        r.posts()
    );

    // No press: main is untouched however many passes run.
    r.core.self_join_pass(&seams).await.unwrap();
    assert_eq!(r.upstream_main(), main, "nothing joined without the press");

    // A yes from the CLI is not the press: refused, and the card still waits.
    let e = r
        .core
        .confirm_action(&c.correlation_id, true, None, "cli")
        .unwrap_err();
    assert!(format!("{e:#}").contains(NOT_THE_PRESS), "{e:#}");
    assert_eq!(cards(&r.core).len(), 1, "it still waits");
    r.core.self_join_pass(&seams).await.unwrap();
    assert_eq!(r.upstream_main(), main, "a refused yes joins nothing");

    // Nor is his press with no code: a session of his in other hands has none. The card still waits.
    let e = (r.core)
        .confirm_action(&c.correlation_id, true, None, owner_in_dm())
        .unwrap_err();
    assert!(format!("{e:#}").contains("authenticator"), "{e:#}");
    r.core.self_join_pass(&seams).await.unwrap();
    assert_eq!(
        r.upstream_main(),
        main,
        "a press with no code joins nothing"
    );

    // His press in the DM with the code: the merge's gate gets the commit he pressed for as the acknowledgement, and it joins.
    owner_presses(&r.core, &c.correlation_id).unwrap();
    let pass = r.core.self_join_pass(&seams).await.unwrap();
    assert_eq!(pass.joined.len(), 1, "{pass:?}");
    assert_ne!(r.upstream_main(), main);
    assert!(
        !pressed_logs(&r, c.input["what"]["sending"]["commit"].as_str().unwrap()).is_empty(),
        "main's gate on the merge ran with the press for {head}"
    );
}

/// A card that names nothing protected says so, and is answered as before (the CLI included).
#[tokio::test]
async fn a_plain_change_says_it_touches_nothing_protected() {
    let r = rig_with(SelfMode::Act, |c| c.self_improve.install = SelfInstall::Off);
    let (branch, _) = r.seed("trim-the-sails", PROVED, SONNET);
    r.core.self_join_pass(&r.seams()).await.unwrap();
    let c = card_of(&r, &branch);
    let body = c.preview.map(|p| p.body).unwrap_or_default();
    assert!(
        body.contains("\n\nYes publishes this change to main. It is not installed by this yes."),
        "{body}"
    );
    assert!(body.contains("It touches nothing protected."), "{body}");
    r.core
        .confirm_action(&c.correlation_id, true, None, "cli")
        .unwrap();
}
