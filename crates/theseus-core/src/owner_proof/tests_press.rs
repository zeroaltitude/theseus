//! What a press must hold to stand for his signature (`press`): each part of it taken away makes it none.

use theseus_protocol::Proposal;

use super::press::Pressed;
use super::{Answer, Proof, Proofs};
use crate::approval::Answerer;
use crate::rsi::join::contribute::book::{answer_row, Said};
use crate::rsi::join::handed::tests::{desk, Desk};
use crate::rsi::join::tests_publish::{owner_in_dm, owner_presses};

async fn asked() -> (Desk, String, String) {
    let d = desk();
    let path = "scripts/long-files.txt";
    let c = d.builds(
        "reef",
        &[(path, "crates/demo/src/big.rs 3200 it is long\n")],
    );
    d.hands_in(d.file("reef", &c, &[path])).await.unwrap();
    let q = d.card().correlation_id;
    (d, q, c)
}

fn of(d: &Desk, q: &str, c: &str) -> Result<String, &'static str> {
    let core = &d.r.core;
    Pressed::of(&core.store, &core.kernel, q, c)
        .unwrap()
        .map(|p| p.commit().to_string())
}

#[tokio::test]
async fn a_press_with_a_code_counts_for_the_commit_its_card_named_and_no_other() {
    let (d, q, c) = asked().await;
    assert!(of(&d, &q, &c).is_err(), "before his yes");
    owner_presses(&d.r.core, &q).unwrap();
    assert_eq!(of(&d, &q, &c), Ok(c.clone()));
    assert_eq!(
        of(&d, &q, &"a".repeat(40)),
        Err("his card named another commit")
    );
    assert_eq!(of(&d, &q, &c[..12]), Err("his card named another commit"));
    assert_eq!(of(&d, "act_none", &c), Err("it is no question of a change"));
}

/// A yes whose code is not on record: one from before this build, or one that got round the answer path. It is asked again.
#[tokio::test]
async fn a_yes_with_no_receipt_counts_for_nothing_and_is_asked_again() {
    let (d, q, c) = asked().await;
    let core = &d.r.core;
    let a = core.kernel.action(&q).unwrap().unwrap();
    let proposal: Proposal = a.proposal.clone().unwrap();
    core.store
        .append(&[answer_row(&q, Said::Yes).unwrap()])
        .unwrap();
    core.kernel
        .frame(&[&a.execution_id], |k| {
            k.bind_confirm(&q, "operator", &proposal).map(drop)
        })
        .unwrap();
    assert_eq!(of(&d, &q, &c), Err("no code came with his yes"));
    let main = d.main();
    d.pass().await;
    assert_eq!(d.main(), main, "nothing is merged on it");
    let again = d.card();
    assert_ne!(again.correlation_id, q, "a new card asks");
    assert!(again.needs_fresh_proof);
}

/// Only his own DM writes one.
#[test]
fn no_other_place_leaves_a_receipt() {
    let written = |who: Answerer| {
        let d = desk();
        let core = &d.r.core;
        let good = Proofs::stand_in_code(&core.proofs.enrol_stand_in(), 0);
        let judged = |code: Option<&str>, fresh| {
            let place = who.via();
            let answer = Answer {
                code,
                place: &place,
            };
            let (proof, kept) = core.proofs.judge_kept("act_1", fresh, &answer, &who);
            (proof, kept.unwrap().is_some())
        };
        assert!(!judged(None, true).1, "none without a code");
        assert!(!judged(Some("000000"), true).1, "none with a wrong one");
        let (proof, kept) = judged(Some(&good), true);
        assert_eq!(proof, Proof::Given);
        assert!(!judged(Some(&good), true).1, "none with one used before");
        kept
    };
    assert!(written(owner_in_dm()));
    assert!(!written(crate::test_support::owner_cli()));
    let mut channel = owner_in_dm();
    channel.discord.as_mut().unwrap().guild_id = Some("4100000000000000309".into());
    assert!(!written(channel));
    let agent = Answerer {
        agent: Some("claude".into()),
        ..owner_in_dm()
    };
    assert!(!written(agent));
}
