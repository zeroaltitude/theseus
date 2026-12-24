//! Issue 73's acceptance test, Phase 1's half (the design's "today,
//! replayed"): the owner's DM of one afternoon, scripted with a stand-in
//! model, a stand-in Jev, a moved clock and invented names.
//!
//! The owner asks about a tool for answering the review queue; the reply
//! proposes a card and asks. The owner says "Please do". The turn cuts a lane,
//! lists four plan items, says "I'll begin item 1 now…", is nudged (Jev's
//! `announced_unfinished` at 0.91), writes and commits item 1, and closes on
//! "I'll continue with item 2 next." with nothing behind it: a plan item is
//! behind nothing. That afternoon nothing ran for 68 minutes. Under the rule:
//!
//! - the guard fires exactly once;
//! - branch A, the model sets a wake: `promise.kept`, and the line says so;
//! - branch B, the model repeats itself: a wake 15 minutes out,
//!   `promise.unkept` with it, the line, and at that time a turn whose input
//!   quotes the promise;
//! - no branch ends with an unbacked promise.
//!
//! The corpus's negatives ("I'll check X" and then checking X, "Tell me when
//! the card is approved and I'll continue", "Say the word and I'll start it")
//! fire nothing.

use serde_json::{json, Value};
use theseus_judge::fake::{FakeJev, Scripted as Jev};
use theseus_protocol::nudge::PromiseOutcome;

use crate::provider::{ProviderRequest, Scripted};
use crate::test_support::{rows_100k as rows, ClockPin};
use crate::tests_promise_guard::{answered, last_user, rig_with_jev, Rig, GUARD};

/// The closing words of item 1's turn, as the afternoon had them.
const CLOSING: &str =
    "Item 1 of 4 is written and committed on the card lane. I'll continue with item 2 next.";
/// Its promise, as the rows and the line quote it.
const SAID: &str =
    "Item 1 of 4 is written and committed on the card lane. I'll continue with item 2 next";

/// The four plan items: `task_create` with a title and no brief.
fn plan_items() -> Vec<(&'static str, &'static str, Value)> {
    [
        "Item 1: the queue's reader",
        "Item 2: the answer card",
        "Item 3: the card's buttons",
        "Item 4: the card's tests",
    ]
    .iter()
    .enumerate()
    .map(|(k, title)| {
        let id: &'static str = ["p_1", "p_2", "p_3", "p_4"][k];
        (id, "task_create", json!({"title": title}))
    })
    .collect()
}

/// The afternoon's model, branch `A` or `B` at the guard; `neg` for the
/// corpus's negatives.
fn afternoon(req: &ProviderRequest, mode: &str) -> Scripted {
    let last = last_user(req);
    match answered(req).as_deref() {
        Some("l_lane") => {
            let items = plan_items();
            let calls: Vec<(&str, &str, Value)> =
                items.iter().map(|(i, n, v)| (*i, *n, v.clone())).collect();
            return Scripted::tools("Listing the plan.", &calls);
        }
        Some("p_1") => {
            return Scripted::text(
                "Four items are listed under the card. I'll begin item 1 now\u{2026}",
            )
        }
        Some("e_item1") => {
            return Scripted::tools(
                "Committing it.",
                &[("c_item1", "proc_run", json!({"argv": ["true"]}))],
            )
        }
        Some("c_item1") => return Scripted::text(CLOSING),
        Some("w_item2") => return Scripted::text("A wake is set: item 2 at the quarter hour."),
        Some("x_list") => {
            return Scripted::text("Two drafts exist, and neither answers the queue.")
        }
        Some(_) => return Scripted::text("Noted."),
        None => {}
    }
    if last.contains(GUARD) {
        return match mode {
            "A" => Scripted::tools(
                "Setting a wake for item 2.",
                &[(
                    "w_item2",
                    "wake_at",
                    json!({"after": "15m", "note": "item 2 of the answer card"}),
                )],
            ),
            _ => Scripted::text(CLOSING),
        };
    }
    if last.contains("more work follows") {
        return Scripted::tools(
            "Writing item 1.",
            &[(
                "e_item1",
                "fs_write",
                json!({"path": "answer-card.md", "content": "item 1: the queue's reader"}),
            )],
        );
    }
    if last.contains("⏰ wake") {
        return Scripted::text("Item 2 of 4 is written.");
    }
    if last.contains("Please do") {
        return Scripted::tools(
            "Cutting a lane for the card.",
            &[("l_lane", "proc_run", json!({"argv": ["true"]}))],
        );
    }
    if last.contains("review queue") {
        return Scripted::text(
            "A card that answers the review queue fits in one lane. Should I start on the card? \
             I'll cut a lane now, and nothing ships or restarts without your yes.",
        );
    }
    if last.contains("CHECK") {
        return Scripted::tools(
            "I'll check what exists for it.",
            &[("x_list", "fs_list", json!({"path": "."}))],
        );
    }
    if last.contains("APPROVAL") {
        return Scripted::text("Tell me when the card is approved and I'll continue.");
    }
    if last.contains("WORD") {
        return Scripted::text("Say the word and I'll start it.");
    }
    Scripted::text("Noted.")
}

/// Jev: no promise at a stop but the ones that announce item 1 and item 2.
fn jev() -> FakeJev {
    let jev = FakeJev::start().unwrap();
    jev.script("announced_unfinished", Jev::Noul(0.1));
    jev.script_when(
        "begin item 1 now",
        None,
        "announced_unfinished",
        Jev::Noul(0.91),
    );
    jev.script_when(
        "I'll continue with item 2",
        None,
        "announced_unfinished",
        Jev::Noul(0.95),
    );
    jev
}

/// The two turns of the afternoon in the owner's DM, in branch `mode`.
async fn replay(r: &Rig, mode: &str) -> (String, theseus_protocol::TurnSubmitResult) {
    let sid = r.owners();
    let (first, _) = r
        .turn(
            &sid,
            mode,
            "I thought we were building a tool for answering the review queue.",
        )
        .await;
    assert!(
        first.promised.is_none() && first.nudged.is_none(),
        "a question, not a promise"
    );
    let (res, _) = r.turn(&sid, mode, "Please do").await;
    let n = res
        .nudged
        .as_ref()
        .expect("the nudge at \"I'll begin item 1 now\"");
    assert_eq!(n.by, "announced_unfinished");
    assert!((n.p - 0.91).abs() < 1e-9, "{}", n.p);
    // Four plan items, and none of them behind the promise.
    let items = rows(&r.core, "task.created");
    assert!(items.len() >= 4, "{items:?}");
    assert_eq!(r.guards(&sid), 1, "the guard fires exactly once");
    assert_eq!(rows(&r.core, "promise.guarded").len(), 1);
    (sid, res)
}

/// Branch A: held once, the model sets a wake: kept, and the line says so.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_afternoon_replayed_branch_a_keeps_the_promise_with_a_wake() {
    let jev = jev();
    let r = rig_with_jev(afternoon, &jev, false);
    let (sid, res) = replay(&r, "A").await;
    let p = res.promised.clone().expect("the line");
    assert_eq!(
        (p.outcome, p.guarded, p.said.as_str()),
        (PromiseOutcome::Kept, true, SAID)
    );
    let kept = rows(&r.core, "promise.kept");
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert!(
        rows(&r.core, "promise.unkept").is_empty(),
        "no branch ends unbacked"
    );
    let w = r.wakes(&sid);
    assert_eq!(w.len(), 1, "the model's own wake: {w:?}");
    let line = res.harness_lines();
    assert!(
        line.iter()
            .any(|l| l.starts_with(&format!("Promised \"{SAID}\": kept: wake "))),
        "{line:?}"
    );
}

/// Branch B: held once, the model repeats itself: the harness's wake 15
/// minutes out, the unkept row with it, the line, and at that time a turn
/// whose input quotes the promise.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_afternoon_replayed_branch_b_gets_the_harnesss_wake() {
    let _clock = ClockPin;
    let jev = jev();
    let r = rig_with_jev(afternoon, &jev, true);
    let (sid, res) = replay(&r, "B").await;
    let p = res.promised.clone().expect("the line");
    assert_eq!(p.outcome, PromiseOutcome::Wake);
    let w = r.wakes(&sid);
    assert_eq!(w.len(), 1, "{w:?}");
    assert_eq!(crate::wake::promise_run(&w[0].by), Some(1));
    let unkept = rows(&r.core, "promise.unkept");
    assert_eq!(unkept.len(), 1);
    assert_eq!(unkept[0]["wake"]["wake_id"], w[0].id.as_str());
    let at = crate::wake::local(w[0].due_at_ms).hm();
    assert!(
        res.harness_lines()
            .contains(&format!("Promised \"{SAID}\": a wake is set for {at}.")),
        "{:?}",
        res.harness_lines()
    );
    let woke = r.fire(w[0].due_at_ms).await;
    assert!(last_user(&woke).contains(SAID), "{}", last_user(&woke));
    // A promise wake's turn goes back to the work it promised with what it had read (issue 79): it starts from
    // the whole allowance, where a wake the model set starts from less.
    let turns = crate::tests_wake_route::wake_turns(&r.core, &sid);
    assert_eq!(turns.len(), 1, "{turns:?}");
    crate::test_support::until_event("the promise wake's view record", || {
        crate::view::record::newest(&r.core.store, &turns[0])
            .unwrap()
            .is_some()
    })
    .await;
    assert_eq!(crate::tests_wake_route::here_of(&r.core, &turns[0]), None);
}

/// The corpus's negatives: "I'll check X" and then checking X, a promise
/// that waits on the owner's approval, and one that waits on the word. None
/// holds the turn, sets a wake, or writes a promise row.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_corpus_negatives_fire_nothing() {
    let jev = jev();
    let r = rig_with_jev(afternoon, &jev, false);
    let sid = r.owners();
    for (input, calls) in [("CHECK the drafts", 2), ("APPROVAL", 1), ("WORD", 1)] {
        let (res, n) = r.turn(&sid, "neg", input).await;
        assert_eq!(n, calls, "{input}");
        assert!(res.promised.is_none(), "{input}");
    }
    assert_eq!(r.guards(&sid), 0);
    assert!(r.wakes(&sid).is_empty());
    for kind in ["promise.guarded", "promise.kept", "promise.unkept"] {
        assert!(rows(&r.core, kind).is_empty(), "{kind}");
    }
}
