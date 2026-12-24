//! The re-ask check (issue 73, Phase 3) through a whole core, with a stand-in
//! model and invented names: once the owner's yes opened a pursuit, a reply of
//! its conversation that asks him again whether to start or go on is held and
//! never reaches him (its words leave the output and the post, and the places
//! that streamed it are told it was withdrawn); a question his yes did not
//! cover goes to him as it was when the model says `new`, an end note after it
//! or not; with no yes on record, with the pursuit waiting on him or paused by
//! him, or with the session's nudges off, nothing is held; and in the pursuit's
//! own turn a held question turns into the next step.

use serde_json::{json, Value};

use crate::approval::{Answerer, Surface};
use crate::provider::{ProviderRequest, Scripted};
use crate::pursuit::{self, Pursuit, State};
use crate::test_support::{jev_reads, rows_100k as rows, until_within, ClockPin};
use crate::tests_promise_guard::{answered, first_user, last_user, rig_judged, Rig};
use crate::turn::reask_step::{GUARD_AUTHOR, WITHDRAWN};

/// The reply the owner says yes to, and his yes.
const PROPOSAL: &str =
    "I can build the tide card for the Wrenfield lane in four items. Should I start?";
const YES: &str = "Please do, $4";
/// The words of the guard a stand-in model answers.
const GUARD: &str = "a pursuit carries here";
/// The design's acceptance shape: a reply that asks again whether to start
/// work the yes covers.
const ASKS: &str = "Item 1 is done. Should I start item 2 as a background task?";
const ASKED: &str = "Should I start item 2 as a background task?";
/// What the model writes instead, told his yes covers it.
const REWRITE: &str =
    "Item 1 is done; the pursuit is on item 2, and its line will say when it moves.";
/// A question the yes did not cover: merging stays his.
const MERGE: &str = "Item 4 is done. Should I merge it to main?";
/// The answer to the end note that follows a pass (review B1).
const CLOSED_OUT: &str = "The card is written after the command ran; nothing else is left.";
/// A stop that asks nothing, and the end note's answer that then asks again.
const WRITTEN: &str = "Item 4 is written.";
const NOTE_ASKS: &str = "Done. Want me to go on with item 5?";
/// The task's brief, which its turns are known by.
const BRIEF: &str = "TASKBRIEF Build the tide card for the Wrenfield lane, item by item.";

/// The opening call: the yes quoted, the plan, the lane.
fn open_call() -> Scripted {
    Scripted::tools(
        "Opening it.",
        &[(
            "t_open",
            "task_create",
            json!({
                "brief": BRIEF,
                "title": "Tide card",
                "pursue": true,
                "approval": YES,
                "plan": ["item one", "item two", "item three", "item four"],
                "lane": "~/lanes/tide on feat/tide",
                "fidelity_ack": true,
                "arrangement": {"pieces": [{"quote": "the tide card for the Wrenfield lane in four items", "role": "objective"}]},
            }),
        )],
    )
}

/// The pursuit's own turns: the first asks whether to start; held, it writes the
/// card; then it says so.
fn task_turn(req: &ProviderRequest) -> Scripted {
    if last_user(req).contains(GUARD) {
        let write = json!({"path": "card.txt", "content": "tide"});
        return Scripted::tools("Writing item one.", &[("w_card", "fs_write", write)]);
    }
    if answered(req).is_some() {
        return Scripted::text("Item one is written.");
    }
    Scripted::text("Item one is next. Should I start on it?")
}

fn script(req: &ProviderRequest, mode: &str) -> Scripted {
    let (first, last) = (first_user(req), last_user(req));
    if first.contains("TASKBRIEF") {
        return task_turn(req);
    }
    if last.contains(GUARD) {
        return match mode {
            "merge" | "closeout" => Scripted::text("`new`"),
            _ => Scripted::text(REWRITE),
        };
    }
    if last.contains("this turn would end here") {
        return match mode {
            "noteask" => Scripted::text(NOTE_ASKS),
            _ => Scripted::text(CLOSED_OUT),
        };
    }
    if let Some(id) = answered(req) {
        // A command, then an edit after it: the turn's end has an end note to say (review B1).
        return match id.as_str() {
            "p_run" => {
                let write = json!({"path": "card4.txt", "content": "tide"});
                Scripted::tools("Writing the card.", &[("w_card4", "fs_write", write)])
            }
            "w_card4" if mode == "noteask" => Scripted::text(WRITTEN),
            "w_card4" => Scripted::text(MERGE),
            _ => Scripted::text("It is under way."),
        };
    }
    if last.contains("PROPOSAL") {
        return Scripted::text(PROPOSAL);
    }
    if last.contains(YES) {
        return open_call();
    }
    match mode {
        "asks" => Scripted::text(ASKS),
        "merge" => Scripted::text(MERGE),
        "closeout" | "noteask" => {
            let run = json!({"argv": ["sh", "-c", "echo tide"]});
            Scripted::tools("Running it.", &[("p_run", "proc_run", run)])
        }
        _ => Scripted::text("Noted."),
    }
}

fn cli() -> Answerer {
    Answerer {
        label: "the CLI".into(),
        surface: Surface::Cli,
        discord: None,
        agent: None,
    }
}

/// Watch `sid`'s events: what each `model.answered` of the turns after this
/// call said, by loop, in order.
fn watch(r: &Rig, sid: &str) -> tokio::sync::mpsc::UnboundedReceiver<theseus_protocol::Message> {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    r.core.bus.watch(sid, "watcher", tx);
    rx
}

fn answered_events(
    rx: &mut tokio::sync::mpsc::UnboundedReceiver<theseus_protocol::Message>,
) -> Vec<(u64, String)> {
    let mut out = vec![];
    while let Ok(m) = rx.try_recv() {
        if let theseus_protocol::Message::Notification(n) = m {
            if n.method == theseus_protocol::notify::MODEL_ANSWERED {
                let text = n.params["text"].as_str().unwrap_or("").to_string();
                out.push((n.params["loop_index"].as_u64().unwrap_or(99), text));
            }
        }
    }
    out
}

/// A rig on the template, the driver running when `driven`; its judge takes each question here for one his yes
/// answered, the merge included (the model passes that one on).
fn rig(driven: bool) -> Rig {
    let asks = [
        "Should I start item 2",
        "Want me to go on",
        "Should I merge",
        "Should I start on it",
    ];
    let rules: Vec<_> = asks.iter().map(|w| (*w, "asks_again", 0.95)).collect();
    rig_judged(script, &jev_reads(&rules), driven, |_| {})
}

/// The owner's DM, the proposal made and his yes given: its session, and the
/// pursuit the yes opened.
async fn said_yes(r: &Rig) -> (String, Pursuit) {
    let sid = r.owners();
    r.turn(&sid, "plain", "PROPOSAL for the tide card?").await;
    r.turn(&sid, "plain", YES).await;
    let p = pursuit::all(&r.core.store)
        .unwrap()
        .pop()
        .expect("the yes opened a pursuit");
    (sid, p)
}

/// The reply post of turn `turn_id`.
fn reply_of(r: &Rig, turn_id: &str) -> Value {
    (r.core.kernel.outbox_actions().unwrap().into_iter())
        .filter(|a| crate::outbox::kind_of(a) == "reply")
        .map(|a| crate::outbox::body_of(&a).clone())
        .find(|b| b["turn_id"] == turn_id)
        .unwrap_or_else(|| panic!("no reply post for {turn_id}"))
}

/// The guard nodes of session `sid`.
fn guards(r: &Rig, sid: &str) -> usize {
    (r.core.store.session_nodes(sid).unwrap().into_iter())
        .filter(|(_, n)| n.author.as_deref() == Some(GUARD_AUTHOR))
        .count()
}

/// The design's acceptance line: once his yes opened the pursuit, a reply
/// that writes "Should I start item 2 as a background task?" is held, and the
/// question never reaches him: one more call, the rewrite is the turn's
/// output and its post, and the place's streamed copy of the held message
/// reads that it was withdrawn. `reask.held` names the sentence and the
/// pursuit.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_question_his_yes_answered_is_held_and_never_reaches_him() {
    let r = rig(false);
    let (sid, p) = said_yes(&r).await;
    let mut rx = watch(&r, &sid);
    let (res, calls) = r.turn(&sid, "asks", "How is the tide card going?").await;
    assert_eq!(calls, 2, "the reply, and the one more call the hold makes");
    // The places that showed the question as it streamed are told it was withdrawn (review B2); the rewrite is
    // quiet as it streams, and its post shows it.
    let told = answered_events(&mut rx);
    assert_eq!(
        told,
        [
            (0, ASKS.to_string()),
            (0, WITHDRAWN.to_string()),
            (1, String::new())
        ],
        "the question, its withdrawal, and the quiet answer"
    );
    assert_eq!(
        res.output, REWRITE,
        "the rewrite alone is the turn's output"
    );
    assert!(!res.output.contains(ASKED), "{}", res.output);
    let held = rows(&r.core, "reask.held");
    assert_eq!(held.len(), 1, "{held:?}");
    assert_eq!(held[0]["said"], ASKS);
    assert!(held[0]["judgment"].as_str().unwrap().starts_with("jdg_"));
    assert_eq!(held[0]["pursuit"], p.short().as_str());
    assert_eq!(held[0]["yes_at_ms"], p.yes.at_ms);
    assert!(rows(&r.core, "reask.passed").is_empty());
    assert_eq!(guards(&r, &sid), 1, "one guard node");
    // The post: the held loop is not among its loops, and its streamed copy reads that it was withdrawn.
    let body = reply_of(&r, &res.turn_id);
    let loops: Vec<u64> = (body["loops"].as_array().unwrap().iter())
        .map(|l| l[0].as_u64().unwrap())
        .collect();
    assert_eq!(loops, [1], "the rewrite's loop alone: {body}");
    assert_eq!(body["withdrawn"], json!([0]));
    let texts = r.core.outbox.reply_texts(&body);
    assert_eq!(
        texts,
        [(0, WITHDRAWN.to_string()), (1, REWRITE.to_string())],
        "the place reads the withdrawal and the rewrite, never the question"
    );
    // The held message stays in the session's history, as every node does.
    let stored = r.core.store.transcript(&sid).unwrap();
    assert!(stored.iter().any(|(_, n)| match &n.body {
        crate::node::Body::AssistantMessage { blocks, .. } =>
            crate::provider::text_of(blocks).contains(ASKED),
        _ => false,
    }));
}

/// A question his yes did not cover (merging stays his) is held once too, and
/// the model passes it on with `new`: the message goes to him as it was, in the
/// output and the post, and `reask.passed` says so. The answer `new` is posted
/// nowhere.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_question_his_yes_did_not_cover_still_reaches_him() {
    let r = rig(false);
    let (sid, _) = said_yes(&r).await;
    let mut rx = watch(&r, &sid);
    let (res, calls) = r.turn(&sid, "merge", "Is the tide card finished?").await;
    assert_eq!(calls, 2, "held once, then passed on");
    assert_eq!(res.output, MERGE, "the question goes as it was");
    // Withdrawn while the model was asked, then told again as it was.
    let told: Vec<String> = (answered_events(&mut rx).into_iter())
        .filter(|(l, _)| *l == 0)
        .map(|(_, t)| t)
        .collect();
    assert_eq!(told, [MERGE, WITHDRAWN, MERGE]);
    assert_eq!(rows(&r.core, "reask.held").len(), 1);
    let passed = rows(&r.core, "reask.passed");
    assert_eq!(passed.len(), 1, "{passed:?}");
    assert_eq!(passed[0]["said"], MERGE);
    let body = reply_of(&r, &res.turn_id);
    assert!(body.get("withdrawn").is_none(), "nothing withdrawn: {body}");
    assert_eq!(
        r.core.outbox.reply_texts(&body),
        [(0, MERGE.to_string())],
        "the place reads the question, and no `new`"
    );
}

/// Review B1: the turn worked (a command, then an edit after it), so the end
/// note has something to say at the stop after the hold. The `new` is read at
/// that stop first: the question comes back as it was and goes out with the
/// answer to the end note, `reask.passed` says so, and the `new` is nowhere.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pass_holds_when_an_end_note_follows_it() {
    let r = rig(false);
    let (sid, _) = said_yes(&r).await;
    let (res, calls) = r.turn(&sid, "closeout", "Finish the card.").await;
    assert_eq!(
        calls, 5,
        "the command, the edit, the question, the `new`, the end note's answer"
    );
    assert!(res.output.contains(MERGE), "{}", res.output);
    assert!(res.output.ends_with(CLOSED_OUT), "{}", res.output);
    assert!(!res.output.contains("`new`"), "{}", res.output);
    let held = rows(&r.core, "reask.held");
    assert_eq!(held.len(), 1, "{held:?}");
    assert_eq!(
        held[0]["loop"], 2,
        "held at the question's own stop, before the end note"
    );
    assert_eq!(rows(&r.core, "reask.passed").len(), 1);
    let body = reply_of(&r, &res.turn_id);
    assert!(body.get("withdrawn").is_none(), "{body}");
    let texts: Vec<String> = r
        .core
        .outbox
        .reply_texts(&body)
        .into_iter()
        .map(|(_, t)| t)
        .collect();
    assert!(texts.iter().any(|t| t == MERGE), "{texts:?}");
    assert!(texts.iter().all(|t| !t.contains("`new`")), "{texts:?}");
    assert_eq!(texts.last().map(String::as_str), Some(CLOSED_OUT));
}

/// The end note comes first (the stop asked nothing), and its answer asks
/// again. That answer is no harness nudge, so the closing words run from the
/// stop that asked nothing through the answer: the hold takes the asking
/// loop's words alone, and the words before it stay in the output and the post.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_question_after_an_end_note_is_held_alone() {
    let r = rig(false);
    let (sid, _) = said_yes(&r).await;
    let (res, calls) = r.turn(&sid, "noteask", "Finish the card.").await;
    assert_eq!(
        calls, 5,
        "the command, the edit, the report, the end note's answer, the rewrite"
    );
    assert!(res.output.contains(WRITTEN), "{}", res.output);
    assert!(res.output.ends_with(REWRITE), "{}", res.output);
    assert!(!res.output.contains(NOTE_ASKS), "{}", res.output);
    let held = rows(&r.core, "reask.held");
    assert_eq!(held.len(), 1, "{held:?}");
    assert_eq!(
        (held[0]["loop"].as_u64(), held[0]["said"].as_str()),
        (Some(3), Some(NOTE_ASKS))
    );
    let body = reply_of(&r, &res.turn_id);
    assert_eq!(body["withdrawn"], json!([3]));
    let texts = r.core.outbox.reply_texts(&body);
    assert!(texts.contains(&(2, WRITTEN.to_string())), "{texts:?}");
    assert!(texts.contains(&(3, WITHDRAWN.to_string())), "{texts:?}");
    assert!(texts.iter().all(|(_, t)| t != NOTE_ASKS), "{texts:?}");
}

/// With no yes on record (no pursuit), the same question goes out as it was:
/// no hold, no more calls, no row.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn with_no_yes_on_record_a_question_is_not_held() {
    let r = rig(false);
    let sid = r.owners();
    let (res, calls) = r.turn(&sid, "asks", "How is the tide card going?").await;
    assert_eq!((calls, res.output.as_str()), (1, ASKS));
    assert!(rows(&r.core, "reask.held").is_empty());
    assert_eq!(guards(&r, &sid), 0);
}

/// A pursuit that waits on the owner holds nothing: its own question is the
/// open one, and a reply that relays it asks nothing again. So for its record
/// waiting on him, and for his pause of its task (review B3: its task's card or
/// budget question is the same rule, `waits_on_owner`). Nor does a session
/// whose nudges are off.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_waiting_or_paused_pursuit_or_nudges_off_hold_nothing() {
    let r = rig(false);
    let (sid, mut p) = said_yes(&r).await;
    p.state = State::WaitingHuman;
    p.question = Some("\"Tide card\" has made no progress. Keep going, or stop?".into());
    r.core.store.append(&[p.record().unwrap()]).unwrap();
    let (res, calls) = r.turn(&sid, "asks", "How is the tide card going?").await;
    assert_eq!((calls, res.output.as_str()), (1, ASKS), "waiting: not held");
    p.state = State::InProgress;
    p.question = None;
    r.core.store.append(&[p.record().unwrap()]).unwrap();
    r.core.task_hold(&p.session, true, &cli()).unwrap();
    let (res, calls) = r.turn(&sid, "asks", "Is it still going?").await;
    assert_eq!((calls, res.output.as_str()), (1, ASKS), "paused: not held");
    r.core.task_hold(&p.session, false, &cli()).unwrap();
    let key = crate::turn::nudge_step::session_key(&sid);
    r.core.store.put_meta(&key, &json!({"on": false})).unwrap();
    let (res, calls) = r.turn(&sid, "asks", "And now?").await;
    assert_eq!(
        (calls, res.output.as_str()),
        (1, ASKS),
        "nudges off: not held"
    );
    assert!(rows(&r.core, "reask.held").is_empty());
}

/// In the pursuit's own turn, a closing that asks whether to start is held,
/// and the turn takes the step instead: it writes the card, so the driver
/// counts progress, not an idle turn that would end up asking the owner.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn in_the_pursuits_own_turn_a_held_question_becomes_the_next_step() {
    let _clock = ClockPin;
    let r = rig(true);
    let (_, p) = said_yes(&r).await;
    let read = || pursuit::read(&r.core.store, &p.session).unwrap().unwrap();
    until_within("the pursuit's first turn ends", 30, || read().turns >= 1).await;
    let held = rows(&r.core, "reask.held");
    assert_eq!(held.len(), 1, "{held:?}");
    assert_eq!(held[0]["said"], "Item one is next. Should I start on it?");
    assert_eq!(held[0]["pursuit"], p.short().as_str());
    assert_eq!(guards(&r, &p.session), 1);
    let now = read();
    assert_eq!(
        (now.idle, now.state),
        (0, State::InProgress),
        "it moved: {now:?}"
    );
    let driven = rows(&r.core, "pursuit.driven");
    assert!(driven.iter().any(|d| d["progress"] == true), "{driven:?}");
}
