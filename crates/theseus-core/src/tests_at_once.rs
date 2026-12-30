//! An answer at once (build 314; `turn/beside_step.rs`), through the whole core: the owner writes into a running turn, his
//! message is answered by a call of its own on the turn's request, and the turn goes on knowing what he read. The DM and a
//! long think are in `theseusd/tests/at_once.rs`.

use std::sync::atomic::Ordering;

use serde_json::{json, Value};

use crate::node::{Body, Origin};
use crate::provider::{ProviderRequest, Scripted};
use crate::tests_behind::{rig, Rig};
use crate::turn::midturn_step::{ANSWERED_TEXT, NOTE_TEXT};

/// Who wrote each message of the session and what it says, in order: `he`, `it` (its words) or `harness`.
fn talk(r: &Rig, sid: &str) -> Vec<(&'static str, String)> {
    let nodes = r.core.store.session_nodes(sid).unwrap();
    (nodes.into_iter())
        .filter_map(|(_, n)| match n.body {
            Body::UserMessage { text, .. } => Some(match n.origin {
                Origin::Harness => ("harness", text),
                _ => ("he", text),
            }),
            Body::AssistantMessage { blocks, .. } => {
                let text = crate::provider::text_of(&blocks);
                (!text.is_empty()).then_some(("it", text))
            }
            _ => None,
        })
        .collect()
}

fn all(q: &ProviderRequest) -> String {
    serde_json::to_string(&q.messages).unwrap()
}

fn rows(r: &Rig, kind: &str) -> Vec<Value> {
    (r.core.store.ledger_tail::<crate::ledger::LedgerRow>(10_000))
        .unwrap()
        .into_iter()
        .filter(|(_, row)| row.kind == kind)
        .map(|(_, row)| row.data)
        .collect()
}

fn slow_turn(rest: Vec<Scripted>) -> Vec<Scripted> {
    let first = Scripted::tools("Measuring.", &[("t1", "slow_wait", json!({}))]);
    std::iter::once(first).chain(rest).collect()
}

impl Rig {
    /// The owner's turn, its slow call running.
    async fn at_work(
        &self,
        sid: &str,
    ) -> tokio::task::JoinHandle<theseus_protocol::TurnSubmitResult> {
        let turn = self.submit_as(sid, "measure the tide", true);
        self.until("run", || self.runs.load(Ordering::SeqCst) == 1)
            .await;
        turn
    }

    fn will_say(&self, texts: &[&str]) {
        let mut b = self.fake.beside.lock().unwrap();
        b.extend(texts.iter().map(|t| t.to_string()));
    }
}

/// KEY. His message is answered by a call of its own, on the turn's own request; the turn reads both, is told not to answer
/// again and what is still owed; and the call is in the books.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn his_message_is_answered_beside_the_turn_and_the_turn_knows() {
    let r = rig(
        slow_turn(vec![Scripted::text("The tide is high.")]),
        5_000,
        60,
    );
    r.will_say(&["MORE\nPier four. I will look up the hour."]);
    let sid = r.session(false);
    let turn = r.at_work(&sid).await;
    let his = r
        .submit_as(&sid, "which pier, and when", true)
        .await
        .unwrap();
    assert_eq!(his.turn_id, turn.await.unwrap().turn_id);

    let besides = r.fake.besides.lock().unwrap().clone();
    assert_eq!(besides.len(), 1);
    let (own, beside) = (&r.fake.requests()[0], &besides[0]);
    assert_eq!(beside.system, own.system);
    assert_eq!(beside.tools, own.tools);
    let said = all(beside);
    assert!(said.contains("which pier, and when"), "{said}");
    assert!(
        said.contains("you called slow_wait") && said.contains("still runs"),
        "{said}"
    );

    let talk = talk(&r, &sid);
    let who: Vec<_> = talk.iter().map(|(w, _)| *w).collect();
    assert_eq!(who, ["he", "it", "he", "it", "harness", "it"], "{talk:?}");
    assert_eq!(talk[3].1, "Pier four. I will look up the hour.");
    let note = &talk[4].1;
    assert!(
        note.starts_with(ANSWERED_TEXT) && !note.contains(NOTE_TEXT),
        "{note}"
    );
    assert!(
        note.contains("Still owed for \"which pier, and when\""),
        "{note}"
    );
    let next = all(&r.fake.requests()[1]);
    assert!(
        next.contains("Pier four. I will look up the hour."),
        "{next}"
    );

    let row = &rows(&r, "turn.answered_beside")[0];
    assert_eq!(
        (&row["more"], row["node"].is_string()),
        (&json!(true), true),
        "{row}"
    );
    let calls = rows(&r, "action.succeeded");
    let providers = calls.iter().filter(|c| {
        c["producer"]
            .as_str()
            .is_some_and(|p| p.starts_with("provider:"))
    });
    assert_eq!(
        providers.count(),
        3,
        "the turn's two calls and the one beside it"
    );
}

/// Thanks want no words: none are posted, and the turn is not told to answer them. No words at all, and the turn answers
/// him, told which words are his.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn thanks_are_not_answered_and_a_call_without_words_leaves_him_to_the_turn() {
    for (says, noted) in [("NONE", false), ("", true)] {
        let r = rig(slow_turn(vec![Scripted::text("Done.")]), 5_000, 60);
        r.will_say(&[says]);
        let sid = r.session(false);
        let turn = r.at_work(&sid).await;
        r.submit_as(&sid, "good, thanks", true).await.unwrap();
        turn.await.unwrap();
        let talk = talk(&r, &sid);
        let notes: Vec<_> = talk.iter().filter(|(w, _)| *w == "harness").collect();
        assert_eq!(notes.len(), usize::from(noted), "{says:?}: {talk:?}");
        if noted {
            let note = &notes[0].1;
            assert!(note.starts_with(NOTE_TEXT), "{note}");
            assert!(
                note.contains("What the person wrote: \"good, thanks\""),
                "{note}"
            );
        }
    }
}

/// Two messages: each has its own answer, and the second is answered knowing the first.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_of_two_messages_is_answered_and_the_second_knows_the_first() {
    let r = rig(slow_turn(vec![Scripted::text("Done.")]), 6_000, 60);
    r.will_say(&["DONE\nPier four.", "DONE\nAt six."]);
    let sid = r.session(false);
    let turn = r.at_work(&sid).await;
    let one = r.submit_as(&sid, "which pier", true);
    r.until("the first call", || {
        r.fake.besides.lock().unwrap().len() == 1
    })
    .await;
    let two = r.submit_as(&sid, "and what hour", true);
    one.await.unwrap();
    two.await.unwrap();
    turn.await.unwrap();
    let second = all(&r.fake.besides.lock().unwrap()[1]);
    let (theirs, ours) = (second.find("which pier"), second.find("Pier four."));
    assert!(theirs.is_some() && ours > theirs, "{second}");
    let talk = talk(&r, &sid);
    let texts: Vec<_> = talk.iter().map(|(_, t)| t.as_str()).collect();
    let at = |t: &str| texts.iter().position(|x| *x == t).unwrap();
    assert!(at("which pier") < at("Pier four.") && at("Pier four.") < at("and what hour"));
    assert_eq!(at("At six."), at("and what hour") + 1, "{texts:?}");
}

/// Somebody else's message joins the turn as it did, and no call is made in the owner's name.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nobody_else_is_answered_beside_the_turn() {
    let r = rig(slow_turn(vec![Scripted::text("Done.")]), 5_000, 60);
    let sid = r.session(false);
    let turn = r.at_work(&sid).await;
    r.submit_as(&sid, "which pier", false).await.unwrap();
    turn.await.unwrap();
    assert!(r.fake.besides.lock().unwrap().is_empty());
}

/// The turn was told that it owes him an answer, and would stop with nothing written to him since: it is asked once more,
/// with his words.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_that_stops_without_a_word_to_him_is_asked_once_more() {
    let r = rig(
        slow_turn(vec![Scripted::text(""), Scripted::text("Pier four.")]),
        5_000,
        60,
    );
    let sid = r.session(false);
    let turn = r.at_work(&sid).await;
    r.submit_as(&sid, "which pier", true).await.unwrap();
    turn.await.unwrap();
    let asked = talk(&r, &sid);
    let notes = asked
        .iter()
        .filter(|(w, t)| *w == "harness" && t.contains("which pier"));
    assert_eq!(notes.count(), 2, "{asked:?}");
    assert_eq!(asked.last().unwrap().1, "Pier four.");
}
