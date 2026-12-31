//! Messages written while Theseus was away (build 313, `runtime/missed.rs`),
//! through the stand-in: each is answered once, in its place and in order,
//! whatever cut the run before it off, and what is left out is said.
//!
//! A run ends here as a kill ends it: its store's log is copied as it stands
//! ([`killed`]), and the next run opens the copy.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;
use theseus_core::answered::Answered;
use theseus_core::node::{Body, Node};
use theseus_core::provider::{
    DeltaSink, FakeProvider, Provider, ProviderFuture, ProviderRequest, Scripted,
};
use theseus_sim::fake_discord::{FakeDiscord, Typed};

use super::{bindings, guild, outside, write_script, Rig, ANA, ANA_DM, BEN, LAB};

const HOUR: u64 = 60 * 60 * 1000;

/// A model that runs `script`, then says "Noted.", and holds every answer
/// while `held`.
pub(super) struct Model {
    script: FakeProvider,
    held: AtomicBool,
    asked: Mutex<Vec<String>>,
}

impl Model {
    pub(super) fn new(script: Vec<Scripted>) -> Arc<Self> {
        let more = (0..80).map(|_| Scripted::text("Noted."));
        Arc::new(Self {
            script: FakeProvider::scripted(script.into_iter().chain(more).collect()),
            held: AtomicBool::new(false),
            asked: Mutex::default(),
        })
    }

    /// How many requests it got, a turn without tools being one.
    fn turns(&self) -> usize {
        self.asked.lock().unwrap().len()
    }

    fn last(&self) -> String {
        self.asked.lock().unwrap().last().cloned().unwrap()
    }
}

impl Provider for Model {
    fn name(&self) -> &str {
        "fake"
    }
    fn stream_message<'a>(
        &'a self,
        req: &'a ProviderRequest,
        on_delta: DeltaSink<'a>,
    ) -> ProviderFuture<'a> {
        Box::pin(async move {
            let asked = serde_json::to_string(&req.messages).unwrap();
            self.asked.lock().unwrap().push(asked);
            while self.held.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            self.script.stream_message(req, on_delta).await
        })
    }
}

/// The store in `dir` as a kill leaves it now: its log and its manifest. The
/// index is made again from the log.
pub(crate) fn killed(dir: &Path) -> tempfile::TempDir {
    let to = tempfile::tempdir().unwrap();
    let (from, store) = (dir.join("store"), to.path().join("store"));
    std::fs::create_dir_all(store.join("wal")).unwrap();
    std::fs::copy(from.join("MANIFEST.json"), store.join("MANIFEST.json")).unwrap();
    for f in std::fs::read_dir(from.join("wal")).unwrap() {
        let f = f.unwrap();
        std::fs::copy(f.path(), store.join("wal").join(f.file_name())).unwrap();
    }
    to
}

pub(super) async fn run(
    fake: &Arc<FakeDiscord>,
    dir: tempfile::TempDir,
    model: &Arc<Model>,
) -> Rig {
    // The run before has left the gateway.
    for _ in 0..2000 {
        if fake.gateway_state().is_some_and(|g| !g.connected) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let m = model.clone();
    let model = move |_: &Path, _| m as Arc<dyn Provider>;
    Rig::start_seeded_in(
        dir,
        fake.clone(),
        model,
        &bindings(true),
        &[],
        |_| {},
        |_| {},
    )
    .await
}

async fn first(model: &Arc<Model>) -> Rig {
    let fake = FakeDiscord::start_with_gateway();
    fake.set_guild(guild(false));
    run(&fake, tempfile::tempdir().unwrap(), model).await
}

/// The run `r` is killed; `model` runs the next one.
async fn restarted(r: Rig, model: &Arc<Model>, away: impl FnOnce(&FakeDiscord)) -> Rig {
    let (dir, fake) = (killed(r.dir.path()), r.fake.clone());
    r.stop();
    away(&fake);
    run(&fake, dir, model).await
}

pub(super) fn typed<'a>(
    user: (u64, &'static str),
    channel: Option<u64>,
    content: &'a str,
) -> Typed<'a> {
    Typed {
        user: user.0,
        name: user.1,
        channel,
        content,
        file: None,
    }
}

const ANA_: (u64, &str) = (ANA, "ana");

/// The texts people wrote in the session of `place`, oldest first.
fn heard(r: &Rig, place: &str) -> Vec<String> {
    let Some(sid) = r.core.outbox.place_session(place).unwrap() else {
        return vec![];
    };
    let nodes = r.core.store.session_nodes(&sid).unwrap();
    // The harness writes to the model in the same shape, under its own name.
    let person = |a: &Option<String>| a.as_deref().is_some_and(|a| a.starts_with("discord:"));
    let texts = nodes.into_iter().filter_map(|(_, n)| match n.body {
        Body::UserMessage { text, .. } if person(&n.author) => Some(text),
        _ => None,
    });
    texts.collect()
}

fn dm(r: &Rig) -> Vec<String> {
    heard(r, &format!("dm:{ANA}"))
}

/// The bot's answers to message `id` in the DM.
fn answers(r: &Rig, id: &str) -> usize {
    let to = |m: &theseus_sim::fake_discord::Msg| m.reply_to.as_deref() == Some(id);
    r.posted(ANA_DM).iter().filter(|m| to(m)).count()
}

/// The places' reads after a connect are over: a message typed now has its
/// answer. Its text.
async fn barrier(r: &Rig, words: &str) {
    let id = r.say(ANA_, None, words);
    r.until_on(&[ANA_DM], "the barrier's answer", || answers(r, &id) > 0)
        .await;
}

fn read_requests(r: &Rig, channel: u64) -> usize {
    let path = format!("/channels/{channel}/messages");
    let read = |s: &theseus_sim::fake_discord::Seen| s.method == "GET" && s.path == path;
    r.fake.seen().iter().filter(|s| read(s)).count()
}

/// The owner's case: a message in his DM while the daemon was down is answered
/// when it is back, as a reply to it, and not again after another restart.
#[tokio::test]
async fn a_message_written_while_away_is_answered_once() {
    let model = Model::new(vec![]);
    let r = first(&model).await;
    barrier(&r, "hello").await;
    let mut id = String::new();
    let next = Model::new(vec![Scripted::text("Back, and here.")]);
    let r = restarted(r, &next, |f| {
        id = f.say_unheard(&typed(ANA_, None, "are you there?"), None, false, 0);
    })
    .await;
    r.until_on(&[ANA_DM], "the answer", || answers(&r, &id) > 0)
        .await;
    assert_eq!(dm(&r), ["hello", "are you there?"]);
    let rows = r.ledger("discord.missed");
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(
        (&rows[0]["taken"], &rows[0]["left"]),
        (&json!(1), &json!(0))
    );

    let last = Model::new(vec![]);
    let r = restarted(r, &last, |_| {}).await;
    barrier(&r, "and now?").await;
    assert_eq!(dm(&r), ["hello", "are you there?", "and now?"]);
    assert_eq!(last.turns(), 1, "the barrier's alone");
    assert_eq!(answers(&r, &id), 1);
}

/// What one person wrote one after another is one turn, and what comes live
/// while the place is still read waits and follows it.
#[tokio::test]
async fn missed_messages_run_in_order_and_together_and_a_live_one_follows() {
    let model = Model::new(vec![]);
    let r = first(&model).await;
    barrier(&r, "hello").await;
    // Discord answers slowly; the gateway comes back as a new session.
    r.fake.set_delay_ms(400);
    r.fake
        .say_unheard(&typed(ANA_, None, "book the boat"), None, false, 0);
    r.fake
        .say_unheard(&typed(ANA_, None, "for two"), None, false, 0);
    assert!(r.fake.gateway().unwrap().ready_again());
    let id = r.say(ANA_, None, "on Friday");
    r.until_on(&[ANA_DM], "the answer", || answers(&r, &id) > 0)
        .await;
    assert_eq!(dm(&r), ["hello", "book the boat\n\nfor two\n\non Friday"]);
    assert_eq!(model.turns(), 2, "one turn for the three");
}

/// The DM's session.
fn dm_session(r: &Rig) -> String {
    let place = format!("dm:{ANA}");
    r.core.outbox.place_session(&place).unwrap().unwrap()
}

/// The message `id` had its answer beside a turn, and the run was killed before a turn wrote either (build 314).
fn answered_beside(r: &Rig, id: &str, text: &str, words: &str) {
    let sid = dm_session(r);
    let body = Body::AssistantMessage {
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
    let mut answer = Node::assistant(&sid, "turn_cut", 0, body);
    answer.loop_index = None;
    let a = Answered {
        message: Node::user(&sid, None, &format!("discord:{ANA}"), text),
        answer,
        more: false,
        messages: vec![id.into()],
        mark: None,
    };
    r.core.store.append(&[a.record().unwrap()]).unwrap();
}

/// What was said in the DM's session, his words and the model's, in order.
fn talk(r: &Rig) -> Vec<String> {
    let nodes = r.core.store.session_nodes(&dm_session(r)).unwrap();
    let said = |n: &Node| match &n.body {
        Body::UserMessage { text, .. } if !text.starts_with('[') => Some(text.clone()),
        Body::AssistantMessage { blocks, .. } => {
            Some(theseus_core::provider::text_of(blocks)).filter(|t| !t.is_empty())
        }
        _ => None,
    };
    nodes.iter().filter_map(|(_, n)| said(n)).collect()
}

/// Messages read together after a kill, the first of them or the second answered before it, or both: they are one message in
/// his order, and what had its answer is not answered again.
#[tokio::test]
async fn an_answered_message_among_the_missed_keeps_its_answer() {
    for (first_had, second_had) in [(true, false), (false, true), (true, true)] {
        let model = Model::new(vec![]);
        let r = first(&model).await;
        barrier(&r, "hello").await;
        let say = |t: &str| r.fake.say_unheard(&typed(ANA_, None, t), None, false, 0);
        let (pier, hour) = (say("which pier"), say("what hour"));
        if first_had {
            answered_beside(&r, &pier, "which pier", "Pier four.");
        }
        if second_had {
            answered_beside(&r, &hour, "what hour", "At six.");
        }
        let both = first_had && second_had;
        let nothing = both.then(|| Scripted::text("Nothing to add."));
        let next = Model::new(nothing.into_iter().collect());
        let r = restarted(r, &next, |_| {}).await;
        r.until("both read", || dm(&r).len() == 2).await;
        barrier(&r, "go on").await;
        assert_eq!(dm(&r), ["hello", "which pier\n\nwhat hour", "go on"]);
        let talk = talk(&r);
        let mut answers_: Vec<&str> = vec![];
        answers_.extend(first_had.then_some("Pier four."));
        answers_.extend(second_had.then_some("At six."));
        let from = talk.iter().position(|t| t.contains("which pier")).unwrap() + 1;
        assert_eq!(talk[from..from + answers_.len()], answers_[..], "{talk:?}");
        assert_eq!(
            answers(&r, &hour) + answers(&r, &pier) > 0,
            !both,
            "{talk:?}"
        );
    }
}

/// A control typed among them runs as one, between the turns around it, and a
/// restart does not run it again.
#[tokio::test]
async fn a_control_among_them_runs_once() {
    let model = Model::new(vec![]);
    let r = first(&model).await;
    barrier(&r, "hello").await;
    let next = Model::new(vec![]);
    let mut id = String::new();
    let r = restarted(r, &next, |f| {
        f.say_unheard(&typed(ANA_, None, "/new"), None, false, 0);
        id = f.say_unheard(&typed(ANA_, None, "a new subject"), None, false, 0);
    })
    .await;
    let fresh = |r: &Rig| {
        let said = |m: &theseus_sim::fake_discord::Msg| m.content.starts_with("🆕");
        r.posted(ANA_DM).iter().filter(|m| said(m)).count()
    };
    r.until_on(&[ANA_DM], "the answer", || answers(&r, &id) > 0)
        .await;
    r.until_on(&[ANA_DM], "the control's answer", || fresh(&r) == 1)
        .await;
    assert_eq!(dm(&r), ["a new subject"], "in a session of its own");
    let last = Model::new(vec![]);
    let r = restarted(r, &last, |_| {}).await;
    barrier(&r, "go on").await;
    assert_eq!(fresh(&r), 1);
    assert_eq!(dm(&r), ["a new subject", "go on"]);
}

/// `/new`, and the daemon is killed before the next message: that message
/// still begins a conversation of its own.
#[tokio::test]
async fn a_new_conversation_asked_for_before_a_restart_begins_after_it() {
    let r = first(&Model::new(vec![])).await;
    barrier(&r, "hello").await;
    barrier(&r, "/new").await;
    let r = restarted(r, &Model::new(vec![]), |_| {}).await;
    barrier(&r, "a new subject").await;
    assert_eq!(dm(&r), ["a new subject"]);
    let r = restarted(r, &Model::new(vec![]), |_| {}).await;
    barrier(&r, "go on").await;
    assert_eq!(dm(&r), ["a new subject", "go on"], "and goes on");
}

/// A kill between the message and its turn: one whose file was still being
/// fetched is run after the start, and a later one that had been taken in is
/// not run again.
#[tokio::test]
async fn a_message_whose_turn_had_not_begun_runs_after_the_kill_and_a_later_one_does_not() {
    let model = Model::new(vec![]);
    let r = first(&model).await;
    barrier(&r, "hello").await;
    let chart = r.dir.path().join("chart.txt");
    std::fs::write(&chart, "high water at 06:12").unwrap();
    r.fake.set_delay_ms(5000);
    let with_file = r
        .fake
        .say(&Typed {
            file: Some(&chart),
            ..typed(ANA_, None, "what does the chart say?")
        })
        .unwrap();
    r.until("the message came in", || {
        r.ledger("discord.message.in").len() == 2
    })
    .await;
    // The second is steered to the core beside it, and its turn takes it in.
    r.say(ANA_, None, "no hurry");
    r.until("the later one's turn", || dm(&r) == ["hello", "no hurry"])
        .await;
    let next = Model::new(vec![]);
    let r = restarted(r, &next, |f| f.set_delay_ms(0)).await;
    r.until_on(&[ANA_DM], "the answer", || answers(&r, &with_file) > 0)
        .await;
    assert_eq!(dm(&r), ["hello", "no hurry", "what does the chart say?"]);
    let asked = next.asked.lock().unwrap().join("\n");
    assert!(asked.contains("high water at 06:12"), "its file with it");
}

/// A message steered into a running turn is taken in by that turn's frame: a
/// kill before the turn ends does not have it run again.
#[tokio::test]
async fn a_message_a_running_turn_took_in_is_not_run_again() {
    let list = Scripted::tools("", &[("t1", "fs_list", json!({"path": "."}))]);
    let model = Model::new(vec![list]);
    let r = first(&model).await;
    model.held.store(true, Ordering::SeqCst);
    r.say(ANA_, None, "look around");
    r.until("the turn's first call", || model.turns() == 1)
        .await;
    r.say(ANA_, None, "and say hello");
    r.until("both came in", || r.ledger("discord.message.in").len() == 2)
        .await;
    let steers = r.core.tools.job_waits.steers.clone();
    r.until("the second is offered to the running turn", || steers.any())
        .await;
    model.held.store(false, Ordering::SeqCst);
    r.until("the steer is taken in", || dm(&r).len() == 2).await;
    let next = Model::new(vec![]);
    let r = restarted(r, &next, |_| {}).await;
    barrier(&r, "still there?").await;
    assert_eq!(dm(&r), ["look around", "and say hello", "still there?"]);
}

/// The bound in age: what is over a day old is left out, and that is said
/// once; a message of some hours ago is run and says when it was written.
#[tokio::test]
async fn what_is_too_old_is_left_out_and_said_once() {
    let model = Model::new(vec![]);
    let r = first(&model).await;
    barrier(&r, "hello").await;
    let next = Model::new(vec![]);
    let mut id = String::new();
    let r = restarted(r, &next, |f| {
        for (words, ago) in [("the oldest", 50 * HOUR), ("the older", 49 * HOUR)] {
            f.say_unheard(&typed(ANA_, None, words), None, false, ago);
        }
        id = f.say_unheard(
            &typed(ANA_, None, "wake me in an hour"),
            None,
            false,
            3 * HOUR,
        );
    })
    .await;
    let said = "I was away. I read the last message written here meanwhile, and not the 2 before \
                it. Say again what still matters.";
    let told = |r: &Rig| {
        let posted = r.posted(ANA_DM);
        posted.iter().filter(|m| m.content == said).count()
    };
    r.until_on(&[ANA_DM], "the answer", || answers(&r, &id) > 0)
        .await;
    r.until_on(&[ANA_DM], "what was left out", || told(&r) == 1)
        .await;
    let asked = next.last();
    assert!(!asked.contains("the older") && !asked.contains("the oldest"));
    assert!(asked.contains("wake me in an hour"));
    assert!(asked.contains("while Theseus was away; read at"), "{asked}");
    let last = Model::new(vec![]);
    let r = restarted(r, &last, |_| {}).await;
    barrier(&r, "thanks").await;
    assert_eq!(told(&r), 1, "said once");
    assert_eq!(dm(&r).len(), 3);
}

/// The bound in number: the last 50, in one turn; the 7 before them are said.
#[tokio::test]
async fn only_the_last_fifty_are_run_and_the_rest_is_said() {
    let model = Model::new(vec![]);
    let r = first(&model).await;
    barrier(&r, "hello").await;
    let next = Model::new(vec![]);
    let mut id = String::new();
    let r = restarted(r, &next, |f| {
        for n in 1..=57 {
            id = f.say_unheard(&typed(ANA_, None, &format!("item {n}.")), None, false, 0);
        }
    })
    .await;
    r.until_on(&[ANA_DM], "the answer", || answers(&r, &id) > 0)
        .await;
    let heard = dm(&r).pop().unwrap();
    assert!(heard.starts_with("item 8.\n\nitem 9."), "{heard}");
    assert!(heard.ends_with("item 57."), "{heard}");
    let said = "I read the last 50 messages written here meanwhile, and not the 7 before them.";
    r.until_on(&[ANA_DM], "what was left out", || {
        r.posted(ANA_DM).iter().any(|m| m.content.contains(said))
    })
    .await;
}

/// A bound channel's are run there, for the people it lists alone: another's
/// message starts nothing, as it does live.
#[tokio::test]
async fn in_a_channel_only_those_who_may_speak_are_heard() {
    let model = Model::new(vec![]);
    let r = first(&model).await;
    let before = r.say(ANA_, Some(LAB), "hello, lab");
    let replied = |r: &Rig, id: &str| {
        let posted = r.posted(LAB);
        posted.iter().any(|m| m.reply_to.as_deref() == Some(id))
    };
    r.until_on(&[LAB], "the lab's answer", || replied(&r, &before))
        .await;
    let next = Model::new(vec![]);
    let mut id = String::new();
    let r = restarted(r, &next, |f| {
        f.say_unheard(
            &typed((BEN, "ben"), Some(LAB), "drop the anchor"),
            None,
            false,
            0,
        );
        id = f.say_unheard(&typed(ANA_, Some(LAB), "raise the sail"), None, false, 0);
    })
    .await;
    r.until_on(&[LAB], "the lab's answer", || replied(&r, &id))
        .await;
    let lab = heard(&r, &format!("channel:{LAB}"));
    assert_eq!(lab, ["hello, lab", "raise the sail"]);
    assert!(dm(&r).is_empty(), "nothing in her DM");
    let ignored = r.ledger("discord.ignored");
    assert_eq!(ignored.len(), 1, "{ignored:?}");
    assert_eq!(ignored[0]["author"], "ben");
}

/// A daemon that never listened in a channel takes nothing from before it did.
#[tokio::test]
async fn what_stands_in_a_channel_from_before_the_first_start_is_left_alone() {
    let fake = FakeDiscord::start_with_gateway();
    fake.set_guild(guild(false));
    fake.say_unheard(&typed(ANA_, None, "an old word"), None, false, 0);
    let model = Model::new(vec![]);
    let r = run(&fake, tempfile::tempdir().unwrap(), &model).await;
    barrier(&r, "hello").await;
    assert_eq!(dm(&r), ["hello"]);
}

/// While Discord does not say what was missed, a live message is answered all
/// the same, and what was missed is run once it does.
#[tokio::test]
async fn a_read_that_fails_holds_up_nobody_and_is_tried_again() {
    let model = Model::new(vec![]);
    let r = first(&model).await;
    barrier(&r, "hello").await;
    let next = Model::new(vec![]);
    let mut id = String::new();
    let r = restarted(r, &next, |f| {
        f.fail_message_lists(true);
        id = f.say_unheard(&typed(ANA_, None, "the one between"), None, false, 0);
    })
    .await;
    barrier(&r, "now").await;
    assert_eq!(dm(&r), ["hello", "now"]);
    r.fake.fail_message_lists(false);
    r.until_on(&[ANA_DM], "the missed one's answer", || {
        answers(&r, &id) > 0
    })
    .await;
    assert_eq!(dm(&r), ["hello", "now", "the one between"]);
}

/// A message that comes live while a late read has it too is one message:
/// whichever is first has it.
#[tokio::test]
async fn a_message_the_read_and_the_gateway_both_bring_is_one() {
    let model = Model::new(vec![]);
    let r = first(&model).await;
    barrier(&r, "hello").await;
    r.fake.fail_message_lists(true);
    assert!(r.fake.gateway().unwrap().ready_again());
    let before = read_requests(&r, ANA_DM);
    r.until("a read failed", || read_requests(&r, ANA_DM) > before)
        .await;
    r.fake.fail_message_lists(false);
    // The next try comes in two seconds: these stand in it, and come live.
    for n in 0..30 {
        r.say(ANA_, None, &format!("word {n};"));
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    barrier(&r, "done").await;
    let all = dm(&r).join("\n");
    for n in 0..30 {
        assert_eq!(all.matches(&format!("word {n};")).count(), 1, "{all}");
    }
}

/// Discord refuses to show a channel's messages (no permission to read its
/// history), and connects anew meanwhile: what is typed there is still
/// answered.
#[tokio::test]
async fn a_refused_read_holds_nothing_for_good() {
    let model = Model::new(vec![]);
    let r = first(&model).await;
    barrier(&r, "hello").await;
    r.fake.refuse_message_lists(true);
    r.fake.set_delay_ms(300);
    let gw = r.fake.gateway().unwrap().clone();
    // The second comes while the first's read waits for its answer.
    assert!(gw.ready_again() && gw.ready_again());
    barrier(&r, "still there?").await;
    assert!(gw.ready_again());
    barrier(&r, "and now?").await;
}

/// The DM's channel is not to be had at the start: it is asked for until
/// Discord gives it, and what was missed there runs with no further word.
#[tokio::test]
async fn a_dm_whose_channel_was_not_known_at_the_start_is_read_once_it_is() {
    let model = Model::new(vec![]);
    let r = first(&model).await;
    barrier(&r, "hello").await;
    let next = Model::new(vec![]);
    let mut id = String::new();
    let r = restarted(r, &next, |f| {
        f.fail_dm_opens(true);
        id = f.say_unheard(&typed(ANA_, None, "are you there?"), None, false, 0);
    })
    .await;
    r.until("the DM's channel is asked for", || {
        r.fake.failed_dm_opens() > 1
    })
    .await;
    assert_eq!(dm(&r), ["hello"]);
    r.fake.fail_dm_opens(false);
    r.until_on(&[ANA_DM], "the answer", || answers(&r, &id) > 0)
        .await;
}

/// A connection Discord resumes brings what was missed itself: nothing is
/// read. A new one is read.
#[tokio::test]
async fn a_resumed_connection_reads_nothing() {
    let model = Model::new(vec![]);
    let r = first(&model).await;
    barrier(&r, "hello").await;
    let before = read_requests(&r, ANA_DM);
    let gw = r.fake.gateway().unwrap().clone();
    assert!(gw.dispatch("RESUMED", serde_json::Value::Null));
    barrier(&r, "after the resume").await;
    assert_eq!(read_requests(&r, ANA_DM), before);
    assert!(gw.ready_again());
    r.until("the DM is read", || read_requests(&r, ANA_DM) > before)
        .await;
}

/// A message the gateway sends twice is one message.
#[tokio::test]
async fn a_message_that_comes_twice_is_one() {
    let model = Model::new(vec![]);
    let r = first(&model).await;
    barrier(&r, "hello").await;
    let at = theseus_sim::fake_gateway::Where {
        channel: ANA_DM,
        guild: None,
    };
    let id: u64 = r.say(ANA_, None, "once").parse().unwrap();
    let again = theseus_sim::fake_gateway::message_create(id, at, ANA_, "once", &[]);
    assert!(r.fake.gateway().unwrap().dispatch("MESSAGE_CREATE", again));
    barrier(&r, "done").await;
    assert_eq!(dm(&r), ["hello", "once", "done"]);
}

/// After a cold start the work board takes many seconds to fill. Discord does
/// not wait for it: a message is answered in a place that opens its session,
/// and one missed in a place that resumes it, before the board stands.
#[tokio::test]
async fn a_dm_is_answered_while_the_board_is_still_being_filled() {
    let held = tempfile::NamedTempFile::new().unwrap();
    std::env::set_var("THESEUS_TEST_HOLD_SEED", held.path());
    let r = first(&Model::new(vec![])).await;
    barrier(&r, "hello").await;
    assert!(!r.core.push.seeded(), "a session opened, and nobody waited");
    let next = Model::new(vec![]);
    let mut id = String::new();
    let r = restarted(r, &next, |f| {
        id = f.say_unheard(&typed(ANA_, None, "are you there?"), None, false, 0);
    })
    .await;
    r.until_on(&[ANA_DM], "the answer", || answers(&r, &id) > 0)
        .await;
    assert!(
        !r.core.push.seeded(),
        "a session resumed, and nobody waited"
    );
    // The tasks are not read yet, and that is said: no empty list.
    let ana = theseus_sim::fake_discord::commands::Sender {
        user: ANA,
        name: "ana",
        channel: None,
    };
    let still = |r: &Rig, i: &str| {
        let of = |x: &theseus_sim::fake_discord::Reply| x.interaction.as_deref() == Some(i);
        let all = r.fake.replies();
        let first = all.iter().find(|x| of(x))?;
        Some(first.content.as_deref() == Some(crate::runtime::STILL_READING))
    };
    for command in ["tasks", "agenda", "digest"] {
        let asked = r.fake.slash(&ana, command, &[]).unwrap();
        r.until("an answer", || still(&r, &asked).is_some()).await;
        assert_eq!(still(&r, &asked), Some(true), "/{command}");
    }
    for (command, field) in [("task", "name"), ("cancel", "id")] {
        let typed = r.fake.autocomplete_typed(&ana, command, field, "re");
        let typed = typed.unwrap();
        r.until("the choices", || still(&r, &typed).is_some()).await;
        let all = r.fake.replies();
        let of = |x: &&theseus_sim::fake_discord::Reply| x.interaction.as_ref() == Some(&typed);
        let offered = &all.iter().find(of).unwrap().choices;
        assert!(offered[0].0.starts_with("Still reading"), "{offered:?}");
    }
    barrier(&r, "and a word after them").await;
    assert!(!r.core.push.seeded(), "none of them held the place up");
    drop(held);
    r.until("the board stands", || r.core.push.seeded()).await;
    // The binding reads them a moment later.
    loop {
        let asked = r.fake.slash(&ana, "tasks", &[]).unwrap();
        r.until("an answer to /tasks", || still(&r, &asked).is_some())
            .await;
        if still(&r, &asked) == Some(false) {
            break; // the tasks themselves
        }
    }
}

/// A button pressed while Theseus is away reaches nobody; the card stands and
/// the same button counts once he is back.
#[tokio::test]
async fn a_card_from_before_still_works_after_the_restart() {
    let dir = tempfile::tempdir().unwrap();
    let proof = outside(dir.path());
    let model = Model::new(write_script(dir.path()));
    let fake = FakeDiscord::start_with_gateway();
    fake.set_guild(guild(false));
    let r = run(&fake, dir, &model).await;
    r.say(ANA_, None, "Write the proof file.");
    r.until_on(&[ANA_DM], "the card", || r.card(ANA_DM).is_some())
        .await;
    let card = r.card(ANA_DM).unwrap();
    let next = Model::new(vec![]);
    // The path the approved write names is the first run's.
    let first_dir = r.dir.path().to_path_buf();
    let copy = killed(&first_dir);
    r.stop();
    for _ in 0..2000 {
        if fake.gateway_state().is_some_and(|g| !g.connected) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let pressed = theseus_sim::fake_discord::Pressed {
        message: &card.id,
        button: "Approve",
        user: ANA,
        name: "ana",
    };
    assert!(fake.press(&pressed).is_err(), "nobody listens");
    let again = run(&fake, copy, &next).await;
    again.press(&card.id, "Approve", ANA_);
    again.until("the file written", || proof.exists()).await;
}
