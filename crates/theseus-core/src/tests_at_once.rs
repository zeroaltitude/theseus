//! An answer at once (build 314; `turn/beside_step.rs`), through the whole core: the owner writes into a running turn, his
//! message is answered by a call of its own on the turn's request, and the turn goes on knowing what he read. The DM and a
//! long think are in `theseusd/tests/at_once.rs`.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use serde_json::{json, Value};

use crate::answered::Answered;
use crate::at_once::{AtOnce, Outcome};
use crate::node::{Body, Node, Origin};
use crate::provider::{ProviderRequest, Scripted};
use crate::tests_behind::{rig, Rig};
use crate::turn::midturn_step::{ANSWERED_TEXT, BESIDE_TEXT, NOTE_TEXT};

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

    /// The owner's own message, typed on `surface`, in the slot `slot`.
    fn submit_marked(
        &self,
        sid: &str,
        input: &str,
        surface: &str,
        slot: Arc<AtOnce>,
    ) -> tokio::task::JoinHandle<theseus_protocol::TurnSubmitResult> {
        let core = self.core.clone();
        let (live, _) = core.live_profile();
        let mut sink = crate::bus::EventSink::new(core.bus.clone(), sid, None)
            .from_owner(true)
            .with_arrival(Some(mark(sid, surface)));
        sink.at_once = slot;
        let req = crate::turn::TurnRequest {
            prompt: None,
            sink,
            session: core.store.get_session(sid).unwrap().unwrap(),
            input: Some(input.into()),
            target: core.runner.resolve_target(&live, None, None, None).unwrap(),
            author: "web#1".into(),
            attachments: vec![],
            arrived: None,
            reply_to: None,
            answer_at: None,
        };
        tokio::spawn(async move { core.runner.run(req).await.unwrap() })
    }

    /// `#lab` is bound, others read it, and it runs on `sid`.
    fn lab(&self, sid: &str, private: bool) {
        use crate::places::{BoundPlace, Viewed};
        self.core.runner.place_rule.bind(vec![BoundPlace {
            target: LAB.into(),
            name: "#lab".into(),
            private,
            ..Default::default()
        }]);
        let ben = Viewed::Others(vec!["ben".into()]);
        self.core.runner.place_rule.viewed(LAB, ben);
        let bare = LAB.strip_prefix("discord:").unwrap();
        self.core.outbox.bind_place(bare, sid).unwrap();
    }

    /// What of his words and the answers waits for `#lab`, in order.
    fn posts(&self) -> Vec<String> {
        let posts = self.core.outbox.open_for(LAB);
        (posts.iter().map(|a| crate::outbox::kind_of(a).to_string()))
            .filter(|k| ["his_words", "answer", "reply"].contains(&k.as_str()))
            .collect()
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
    let order = ["he", "it", "he", "it", "harness", "it", "harness"];
    assert_eq!(who, order, "the last is the look at the end: {talk:?}");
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
        4,
        "the turn's two calls, the one beside it, and the look at the end"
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
        let is_note = |(w, t): &&(&str, String)| *w == "harness" && t.starts_with(NOTE_TEXT);
        let notes: Vec<_> = talk.iter().filter(is_note).collect();
        assert_eq!(notes.len(), usize::from(noted), "{says:?}: {talk:?}");
        if noted {
            let note = &notes[0].1;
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

/// The turns' checks at their stop, each as its last message has it.
fn checks(r: &Rig) -> Vec<String> {
    let of = |q: &ProviderRequest| q.messages.last().unwrap()["content"].to_string();
    r.fake.checks.lock().unwrap().iter().map(of).collect()
}

/// Two questions that no call beside the turn answered, and words about one of them: the turn is asked at its stop
/// whether each has had its answer, with the words of both, and answers the one it left.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn words_about_one_of_two_questions_do_not_pay_for_the_other() {
    let r = rig(slow_turn(vec![Scripted::text("Pier four.")]), 6_000, 60);
    let sid = r.session(false);
    (r.fake.checked.lock().unwrap()).push_back("It sails at six.".into());
    let turn = r.at_work(&sid).await;
    let one = r.submit_as(&sid, "which pier", true);
    let two = r.submit_as(&sid, "and what hour", true);
    one.await.unwrap();
    two.await.unwrap();
    let out = turn.await.unwrap().output;
    let asked = checks(&r);
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(
        asked[0].contains("which pier") && asked[0].contains("and what hour"),
        "{asked:?}"
    );
    assert!(out.ends_with("Pier four.\n\nIt sails at six."), "{out}");
}

/// The model wrote words while his question was on its way: they were written by a model that had not read it, so the turn
/// is still asked to answer, and at its stop whether it did. With nothing to add it says so, and nobody reads that.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn words_written_before_the_question_was_read_do_not_answer_it() {
    let r = rig(
        vec![
            Scripted::tools("The report is in.", &[("t1", "slow_wait", json!({}))]),
            Scripted::text("Pier four."),
        ],
        5_000,
        60,
    );
    let sid = r.session(false);
    let turn = r.at_work(&sid).await;
    r.submit_as(&sid, "which pier", true).await.unwrap();
    let out = turn.await.unwrap().output;
    let notes: Vec<_> = (talk(&r, &sid).into_iter())
        .filter(|(w, _)| *w == "harness")
        .collect();
    assert!(notes[0].1.starts_with(NOTE_TEXT), "{notes:?}");
    assert_eq!(checks(&r).len(), 1);
    assert_eq!(out, "The report is in.\n\nPier four.");
}

/// His question opens a turn together with a result that came in: the line keeps the two apart, and a turn that ends with
/// nothing written is asked for his words.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_question_that_opens_a_turn_with_a_result_is_owed_an_answer() {
    let r = rig(
        slow_turn(vec![
            Scripted::text("Going on."),
            Scripted::text(""),
            Scripted::text("Pier four."),
        ]),
        5_000,
        1,
    );
    let sid = r.session(false);
    r.submit_as(&sid, "measure the tide", true).await.unwrap();
    r.until("the end", || queued(&r, &sid)).await;
    let out = r.submit_as(&sid, "which pier", true).await.unwrap().output;
    assert_eq!(out, "Pier four.");
    let talk = talk(&r, &sid);
    let notes: Vec<_> = talk
        .iter()
        .filter(|(w, t)| *w == "harness" && t.contains("\"which pier\""))
        .collect();
    assert!(notes[0].1.starts_with(BESIDE_TEXT), "{talk:?}");
    assert!(notes[1].1.starts_with(NOTE_TEXT), "{talk:?}");
}

/// Whether a call's result waits for the session's next turn.
fn queued(r: &Rig, sid: &str) -> bool {
    r.core.tools.behind.count() == 0 && r.execution(sid).queued_results.len() == 1
}

/// His message, made of the surface's message 42, answered beside a turn; the daemon ended before a turn wrote it.
fn on_record(r: &Rig, sid: &str, more: bool) {
    on_record_as(r, sid, more, ("42", "which pier", "Pier four."));
}

fn on_record_as(r: &Rig, sid: &str, more: bool, (id, text, words): (&str, &str, &str)) {
    let mut answer = Node::user(sid, None, "it", "");
    answer.body = Body::AssistantMessage {
        blocks: vec![json!({"type": "text", "text": words})],
        model: "m".into(),
        provider: "p".into(),
        stop_reason: None,
        usage: Default::default(),
        cost_usd: None,
        catalog_version: None,
        request_id: None,
        correlation_id: None,
        compilation_id: None,
        request_digest: None,
        effort: None,
    };
    let answer = Node {
        id: match id {
            "42" => "msg_answer".into(),
            _ => format!("msg_answer_{id}"),
        },
        origin: Origin::Agent,
        ..answer
    };
    let a = Answered {
        message: Node::user(sid, None, "test", text),
        answer,
        more,
        messages: vec![id.into()],
        mark: None,
    };
    r.core.store.append(&[a.record().unwrap()]).unwrap();
}

fn history(r: &Rig, sid: &str) -> Vec<String> {
    let p = theseus_protocol::SessionHistoryParams {
        session_id: sid.into(),
        n: Some(20),
        ..Default::default()
    };
    let h = r.core.session_history(p).unwrap();
    h.nodes.into_iter().map(|n| n.node_id).collect()
}

/// KEY. What he has read is never lost to the conversation: history shows it while no turn has written it, and the next turn
/// writes both, whole and once, and marks his message as taken in.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_answer_that_no_turn_wrote_is_written_by_the_next_one() {
    let r = rig(
        vec![Scripted::text("Done."), Scripted::text("At six.")],
        10,
        60,
    );
    let sid = r.session(false);
    on_record(&r, &sid, true);
    let shown = history(&r, &sid);
    assert_eq!(shown.len(), 2, "{shown:?}");
    assert_eq!(shown[1], "msg_answer");

    r.submit_as(&sid, "and what hour", true).await.unwrap();
    let said = talk(&r, &sid);
    let who: Vec<_> = said.iter().map(|(w, _)| *w).collect();
    assert_eq!(&who[..4], ["he", "it", "harness", "he"], "{said:?}");
    assert_eq!((&*said[0].1, &*said[1].1), ("which pier", "Pier four."));
    assert!(said[2].1.starts_with(ANSWERED_TEXT), "{said:?}");
    assert!(crate::answered::of(&r.core.store, &sid).unwrap().is_empty());
    assert!(crate::taken::is(&r.core.store, 42).unwrap());
    let shown = history(&r, &sid);
    assert_eq!(shown.iter().filter(|n| *n == "msg_answer").count(), 1);
}

/// The same message brought again before that: it has its answer, and is not given a second one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_brought_again_is_not_answered_twice() {
    let r = rig(vec![Scripted::text("Nothing to add.")], 10, 60);
    let sid = r.session(false);
    on_record(&r, &sid, false);
    let made_of = vec!["42".to_string()];
    let own = r
        .submit_made_of(&sid, "which pier", true, made_of)
        .await
        .unwrap();
    assert_eq!(own.output, "");
    let said = talk(&r, &sid);
    let count = |t: &str| said.iter().filter(|(_, x)| x == t).count();
    assert_eq!((count("which pier"), count("Pier four.")), (1, 1));
    assert!(crate::answered::of(&r.core.store, &sid).unwrap().is_empty());
}

/// His request goes away once his message was answered, before the turn took it in: the next turn has both.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_request_that_went_away_leaves_its_answer_to_the_next_turn() {
    let r = rig(
        slow_turn(vec![Scripted::text("Done."), Scripted::text("At six.")]),
        5_000,
        60,
    );
    r.will_say(&["DONE\nPier four."]);
    let sid = r.session(false);
    let turn = r.at_work(&sid).await;
    let his = r.submit_as(&sid, "which pier", true);
    r.until("the answer", || rows(&r, "turn.answered_beside").len() == 1)
        .await;
    his.abort();
    let _ = his.await;
    turn.await.unwrap();
    r.submit_as(&sid, "and what hour", true).await.unwrap();
    let said = talk(&r, &sid);
    let at = |t: &str| said.iter().position(|(_, x)| x == t);
    assert_eq!(
        at("Pier four."),
        at("which pier").map(|i| i + 1),
        "{said:?}"
    );
    assert!(at("which pier") < at("and what hour"), "{said:?}");
}

/// A turn that calls a tool and then has nothing to add: no surface is sent those words, streamed or whole, and what it
/// says otherwise comes as ever.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nothing_to_add_is_streamed_to_nobody() {
    for (last, seen) in [
        ("Nothing to add.", ""),
        ("Nothing is left.", "Nothing is left."),
    ] {
        let script = vec![
            Scripted::tools("", &[("t1", "slow_wait", json!({}))]),
            Scripted::text(last),
        ];
        let r = rig(script, 10, 60);
        let sid = r.session(false);
        on_record(&r, &sid, true);
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        r.core.bus.watch(&sid, "watcher", tx);
        let made_of = vec!["42".to_string()];
        let own = r
            .submit_made_of(&sid, "which pier", true, made_of)
            .await
            .unwrap();
        assert_eq!(own.output, seen);
        let (mut streamed, mut whole) = (String::new(), String::new());
        while let Ok(m) = rx.try_recv() {
            let theseus_protocol::Message::Notification(n) = m else {
                continue;
            };
            let text = n.params["text"].as_str().unwrap_or_default();
            match n.method.as_str() {
                theseus_protocol::notify::MODEL_DELTA => streamed.push_str(text),
                theseus_protocol::notify::MODEL_ANSWERED => whole.push_str(text),
                _ => {}
            }
        }
        assert_eq!((&*streamed, &*whole), (seen, seen));
        let said = talk(&r, &sid);
        let kept = said.iter().any(|(w, t)| *w == "it" && t == last);
        assert_eq!(kept, !seen.is_empty(), "nor in history: {said:?}");
    }
}

/// A question opens the turn and another comes in without an answer: words for the second do not pay for the first.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_question_that_opened_the_turn_is_looked_at_with_the_other() {
    let r = rig(
        slow_turn(vec![Scripted::text("It sails at six.")]),
        5_000,
        60,
    );
    let sid = r.session(false);
    let turn = r.at_work(&sid).await;
    r.submit_as(&sid, "and what hour", true).await.unwrap();
    turn.await.unwrap();
    let asked = checks(&r);
    assert_eq!(asked.len(), 1, "{asked:?}");
    let (first, second) = (
        asked[0].find("measure the tide"),
        asked[0].find("and what hour"),
    );
    assert!(first.is_some() && first < second, "{asked:?}");
}

/// A message on record with work still owed comes in before a new question: words about the first do not pay for the new one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_new_question_after_a_recovered_one_is_looked_at() {
    let r = rig(vec![Scripted::text("The pier is booked.")], 10, 60);
    let sid = r.session(false);
    on_record(&r, &sid, true);
    r.submit_as(&sid, "and what hour", true).await.unwrap();
    let asked = checks(&r);
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].contains("and what hour"), "{asked:?}");
}

/// Two messages brought again as one, the first or the last of them answered before, or both: his words stay in his order,
/// what was answered keeps its answer and is named, and the rest is looked at when the turn ends.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn messages_brought_again_together_keep_their_order_and_their_answers() {
    let pier = ("42", "which pier", "Pier four.");
    let hour = ("43", "what hour", "At six.");
    for had in [vec![pier], vec![hour], vec![pier, hour]] {
        let all = had.len() == 2;
        let last = if all { "Nothing to add." } else { "So it is." };
        let r = rig(vec![Scripted::text(last)], 10, 60);
        let sid = r.session(false);
        had.iter().for_each(|h| on_record_as(&r, &sid, false, *h));
        let whole = "which pier\n\nwhat hour";
        let made_of = vec!["42".to_string(), "43".to_string()];
        let turn = r.submit_made_of(&sid, whole, true, made_of);
        assert_eq!(turn.await.unwrap().output.is_empty(), all);
        let said = talk(&r, &sid);
        let texts: Vec<&str> = said.iter().map(|(_, t)| t.as_str()).collect();
        let answers: Vec<&str> = had.iter().map(|h| h.2).collect();
        assert_eq!(texts[0], whole);
        assert_eq!(texts[1..=had.len()], answers[..], "{said:?}");
        let note = texts[had.len() + 1];
        for h in [pier, hour] {
            let named = note.contains(&format!("\"{}\"", h.1));
            assert_eq!(named, had.contains(&h), "{note}");
        }
        assert_eq!(checks(&r).len(), usize::from(!all));
        assert!(crate::answered::of(&r.core.store, &sid).unwrap().is_empty());
    }
}

/// The surface brings its messages again in their order: a message written before an answered one is written before it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_answered_message_waits_for_the_ones_before_it() {
    let script = vec![Scripted::text("Done."), Scripted::text("Nothing to add.")];
    let r = rig(script, 10, 60);
    let sid = r.session(false);
    on_record(&r, &sid, false);
    let made_of = |id: &str| vec![id.to_string()];
    let first = r.submit_made_of(&sid, "book the boat", true, made_of("41"));
    first.await.unwrap();
    assert_eq!(crate::answered::of(&r.core.store, &sid).unwrap().len(), 1);
    let own = r.submit_made_of(&sid, "which pier", true, made_of("42"));
    own.await.unwrap();
    let said = talk(&r, &sid);
    let at = |t: &str| said.iter().position(|(_, x)| x == t).unwrap();
    assert!(at("book the boat") < at("which pier"), "{said:?}");
    assert_eq!(at("Pier four."), at("which pier") + 1, "{said:?}");
}

/// The question that opened the turn is looked at too when the other had an answer and still wants work: words about that
/// work do not pay for the first.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_question_that_opened_the_turn_is_looked_at_with_work_for_the_other() {
    let r = rig(slow_turn(vec![Scripted::text("It is booked.")]), 5_000, 60);
    r.will_say(&["MORE\nI will book it."]);
    let sid = r.session(false);
    let turn = r.at_work(&sid).await;
    r.submit_as(&sid, "book the boat", true).await.unwrap();
    turn.await.unwrap();
    let asked = checks(&r);
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].contains("measure the tide"), "{asked:?}");
}

const LAB: &str = "discord:channel:314159265358979323";

fn mark(sid: &str, surface: &str) -> crate::exchange::OwnerMark {
    crate::exchange::OwnerMark {
        node: String::new(),
        in_person: true,
        owner_handle: None,
        peer: crate::exchange::Peer::Person,
        agent: None,
        surface: surface.into(),
        place: String::new(),
        arrived_session: sid.into(),
        ran_session: sid.into(),
        author: None,
        at_ms: 0,
    }
}

/// The slot of a message from a box that said, or did not say, that others read it.
fn slot(told: bool) -> Arc<AtOnce> {
    let s = Arc::new(AtOnce::default());
    s.others_told.store(told, Ordering::Relaxed);
    s
}

/// What he writes from the web into a channel others read, while a turn of it runs, is posted there once and before the
/// answer to it: with the answer beside the turn (a channel of his that another reads), and where the turn itself takes
/// it in (a shared one). Not what he writes at his terminal, nor in a box that did not say that others read it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn his_words_from_the_web_stand_before_the_answer_to_them() {
    for (private, surface, told, kinds) in [
        (true, "web", true, vec!["his_words", "answer", "reply"]),
        (false, "web", true, vec!["his_words", "reply"]),
        (false, "web", false, vec!["reply"]),
        (false, "cli", true, vec!["reply"]),
    ] {
        let said = |t| Scripted::text(t);
        let script = slow_turn(vec![said("Six metres."), said("Pier four."), said("Yes.")]);
        let r = rig(script, 3_000, 60);
        r.will_say(&["DONE\nPier four."]);
        let sid = r.session(false);
        // At work before the place is bound: a shared one offers it no such tool.
        let turn = r.at_work(&sid).await;
        r.lab(&sid, private);
        let his = r.submit_marked(&sid, "which pier?", surface, slot(told));
        assert_eq!(his.await.unwrap().words_unseen, None);
        turn.await.unwrap();
        assert_eq!(r.posts(), kinds, "private: {private}, {surface}, {told}");
        if kinds[0] == "his_words" {
            let first = &r.core.outbox.open_for(LAB)[0];
            assert_eq!(crate::outbox::body_of(first)["text"], "which pier?");
        }
        let heard = talk(&r, &sid);
        let once = heard
            .iter()
            .filter(|(w, t)| *w == "he" && t == "which pier?");
        assert_eq!(once.count(), 1, "in the conversation once: {heard:?}");
    }
}

/// Where the channel hears nothing of the conversation itself, it gets none of his words: a task only reports there, and
/// an older conversation is one the channel moved on from.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_task_and_an_older_conversation_post_none_of_his_words() {
    for task in [true, false] {
        let r = rig(vec![Scripted::text("Done.")], 10, 60);
        let (sid, now) = (r.session(task), r.session(false));
        r.lab(&sid, false);
        r.lab(&now, false);
        if task {
            r.core.outbox.task_bound(&sid, LAB);
            assert_eq!(r.core.outbox.target(&sid).as_deref(), Some(LAB));
        }
        assert_eq!(r.core.outbox.own_place(&sid), None);
        let his = r.submit_marked(&sid, "leave it out", "web", slot(true));
        his.await.unwrap();
        assert!(
            !r.posts().contains(&"his_words".to_string()),
            "{:?}",
            r.posts()
        );
    }
}

/// A turn takes his message in just while the answer beside the turn before it is being written, with his words: they
/// are posted once. The turn asks only after it has the slot, which the other side holds until they are marked.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn his_words_are_posted_once_when_a_turn_takes_them_while_their_answer_is_written() {
    let r = rig(vec![Scripted::text("Nothing to add.")], 10, 60);
    let sid = r.session(false);
    r.lab(&sid, true);
    let slot = slot(true);
    assert!(slot.begin(), "an answer is on its way");
    let (began, begun) = std::sync::mpsc::channel();
    let (core, s, id) = (r.core.clone(), slot.clone(), sid.clone());
    let writes = std::thread::spawn(move || {
        s.say(|| {
            let (his, text) = (mark(&id, "web"), "which pier?");
            let post = core.runner.his_words(&id, (Some(&his), &s), text, vec![])?;
            let (post, records) = post.expect("the answer's side posts them");
            began.send(()).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(500));
            core.store.append(&records)?;
            core.runner.his_words_posted(&s, Some(&post));
            let node = Box::new(Node::user(&id, None, "test", "Pier four."));
            anyhow::Ok(Outcome::Said { node, more: false })
        })
    });
    begun.recv().unwrap();
    let turn = r.submit_marked(&sid, "which pier?", "web", slot);
    turn.await.unwrap();
    assert!(writes.join().unwrap().unwrap(), "the answer held");
    let his = r.posts().iter().filter(|k| *k == "his_words").count();
    assert_eq!(his, 1, "{:?}", r.posts());
}
