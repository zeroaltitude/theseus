//! What he mentions becomes a task (issue 167), on a whole daemon with a scripted model and a scripted judge: what is written
//! down, what is not, that he is asked once and where, and what an answer does. The rule for one act is
//! `project/tests_acts.rs`'s, a look's run `project/look.rs`'s.

use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use theseus_judge::fake::{FakeJev, Scripted as Jev};
use theseus_protocol::help::{HelpBy, HelpHow, PlanAsk};
use theseus_protocol::method;
use theseus_protocol::plan::PlanChange;
use theseus_protocol::stage::Stage;
use theseus_protocol::tasks::{TaskRecord, TaskState};

use crate::approval::Surface;
use crate::project::{habits, heard, look, more};
use crate::provider::{ProviderRequest, Scripted};
use crate::task_graph as graph;
use crate::tests_drive::{act, he_says, his, stands, until};
use crate::tests_tasks::{answers_a_call, first_user, parent_session, rig_judged, Rig};

/// One thing of the call's form: the piece it is in, its title, the kind.
fn thing(piece: &str, title: &str, kind: &str) -> Value {
    json!({"piece": piece, "title": title, "when": "", "remind": "", "there": "", "kind": kind})
}

type Form = Arc<Mutex<Vec<Value>>>;

fn form(things: &[Value]) -> Form {
    Arc::new(Mutex::new(things.to_vec()))
}

fn asks_for_the_form(req: &ProviderRequest) -> bool {
    req.tools.iter().any(|t| t["name"] == heard::words::TOOL)
}

/// A judge that hears a thing of his in every message, and finds each his own with nothing said of help: a reminder fits.
fn jev() -> FakeJev {
    let j = FakeJev::start().unwrap();
    j.script("todo", Jev::Noul(0.97));
    j.script("his", Jev::Noul(0.95));
    j.script("dated", Jev::Noul(0.95));
    j.script("same", Jev::Noul(0.05));
    let choice = |option: &str, confidence| Jev::Choice {
        option: option.into(),
        confidence,
    };
    j.script("said", choice("nothing", 0.95));
    j.script("fits", choice("remind", 0.9));
    j.script("when", choice("tomorrow", 0.9));
    j.script("kind", choice("none", 0.9));
    j
}

/// A daemon whose conversation answers with a line, whose calls for the form get `form`, and whose looks find something.
fn mentions(j: &FakeJev, form: Form, auto: bool) -> Rig {
    rig_judged(
        j,
        move |req| {
            if asks_for_the_form(req) {
                let things = json!({"things": *form.lock().unwrap()});
                return Scripted::tools("", &[("t_form", heard::words::TOOL, things)]);
            }
            if first_user(req).contains("Look into this task") {
                return Scripted::text(
                    "The boatyard gives a course in May: https://boats.example/may",
                );
            }
            Scripted::text("Fine.")
        },
        move |c| {
            if auto {
                c.tasks.start = crate::config::Start::Auto;
            }
        },
    )
}

fn planned(r: &Rig) -> Vec<TaskRecord> {
    let mut all = graph::all(&r.core.store).unwrap();
    all.retain(|t| t.session.is_none());
    all
}

fn told(r: &Rig) -> Vec<PlanChange> {
    let all = theseus_protocol::plan::ChangesParams {
        all: true,
        session: None,
    };
    r.core.project_changes(&all).unwrap().changes
}

fn worked_through(r: &Rig) -> bool {
    heard::waiting(&r.core.store).unwrap().is_empty() && !noted(r).is_empty()
}

/// The rows of what was worked through.
fn noted(r: &Rig) -> Vec<Value> {
    let kind = theseus_protocol::LedgerKind::TodoNoted;
    let rows = r.core.synthesis_rows(kind, None).unwrap();
    rows.into_iter().map(|r| r.data).collect()
}

/// The one question, and what asked it.
fn asked(r: &Rig) -> (PlanChange, PlanAsk) {
    let c = told(r).into_iter().find(|c| !c.asks.is_empty());
    let c = c.expect("he is asked");
    let a = c.asks[0].clone();
    (c, a)
}

fn choice_of(a: &PlanAsk, how: HelpHow) -> usize {
    let at = a.choices.iter().position(|c| c.how == how);
    at.unwrap_or_else(|| panic!("no {how:?} in {:?}", a.choices))
}

fn answer(c: &PlanChange, a: &PlanAsk, how: HelpHow) -> Value {
    json!({"do": "answer", "id": c.id, "task": a.task, "choice": choice_of(a, how)})
}

fn reminders(r: &Rig) -> Vec<String> {
    let all = r.core.kernel.pending_wakes().unwrap();
    all.into_iter().map(|(_, w)| w.note).collect()
}

/// How many judgments of a pack are on record.
fn judged(r: &Rig, scope: &str) -> usize {
    r.core.store.scope_after(scope, 0).unwrap().len()
}

fn milk() -> Form {
    form(&[thing("I need to buy milk", "buy milk", "things to buy")])
}

/// KEY: in passing, in his own words: one task, his, told in one line with the one question under it, in his direct messages;
/// no reminder until he says so; one answer, once; and the Undo there takes all of it back.
#[tokio::test(flavor = "multi_thread")]
async fn what_he_mentions_is_written_down_and_asked_about_once() {
    let j = jev();
    let r = mentions(&j, milk(), false);
    let s = parent_session(&r.core);
    he_says(&r, &s, "ok thanks. I need to buy milk").await;
    until(&r, "it is on his list", || worked_through(&r)).await;
    let all = planned(&r);
    let [t] = &all[..] else {
        panic!("one task: {all:#?}")
    };
    assert_eq!((t.title.as_str(), t.owner.as_str()), ("Buy milk", "owner"));
    let (c, a) = asked(&r);
    assert_eq!(
        c.said(),
        "“Buy milk” is added to the Inbox, and yours to do."
    );
    assert_eq!(a.question(), "Shall I remind you?");
    assert_eq!(a.choices.last().unwrap().how, HelpHow::Keep);
    let post = c.post.as_deref().expect("where he speaks");
    let post = r.core.kernel.outbox_action(post).unwrap().unwrap();
    let body = crate::outbox::body_of(&post);
    assert!(
        body["text"]
            .as_str()
            .unwrap()
            .ends_with("Shall I remind you?"),
        "{body}"
    );
    assert_eq!(body["asks"][0]["task"], t.id);
    // Unanswered it is kept: his to do, and silent.
    assert!(reminders(&r).is_empty());
    let help = more::get(&r.core.store, &t.id).unwrap().help.unwrap();
    assert_eq!((help.keeps(), help.by), (true, HelpBy::Nobody));
    assert_eq!(stands(&r, &t.id).stage, Stage::WithYou);

    let done = his(&r, answer(&c, &a, HelpHow::Remind)).await;
    let now = done.told.expect("what asked, as it stands now");
    assert!(!now.asks[0].open(), "{now:?}");
    assert!(now.said().contains("with a reminder on"), "{}", now.said());
    assert_eq!(reminders(&r), ["⚑ Buy milk"]);
    let line = stands(&r, &t.id).helps.expect("a line for it");
    assert!(line.starts_with("Theseus reminds you "), "{line}");
    let twice = act(&r, answer(&c, &a, HelpHow::Keep)).await;
    assert!(twice.unwrap_err().contains("answered that already"));
    let c = told(&r).into_iter().find(|x| x.id == c.id).unwrap();
    his(&r, json!({"do": "undo", "id": c.undo()})).await;
    let gone = graph::get(&r.core.store, &t.id).unwrap().unwrap();
    assert_eq!(gone.state, TaskState::Abandoned);
    assert!(reminders(&r).is_empty(), "{:?}", reminders(&r));
}

/// KEY: what he did not mean stands nowhere: the second look says no, the message does not say it, or nobody judged.
#[tokio::test(flavor = "multi_thread")]
async fn what_he_did_not_mean_is_not_written_down() {
    let quoted = "My colleague wrote: I need to buy milk";
    for (his, things) in [
        (0.4, milk()),
        (
            0.95,
            form(&[thing("call the vet", "call the vet", "calls")]),
        ),
        (0.95, form(&[])),
    ] {
        let j = jev();
        j.script("his", Jev::Noul(his));
        let r = mentions(&j, things, true);
        let s = parent_session(&r.core);
        he_says(&r, &s, quoted).await;
        until(&r, "it was looked at", || worked_through(&r)).await;
        assert!(planned(&r).is_empty() && told(&r).is_empty());
        assert_eq!(noted(&r)[0]["written"], 0);
    }
    // The first question says no: nothing is kept of the message, and no model reads it.
    let j = jev();
    j.script("todo", Jev::Noul(0.2));
    let r = mentions(&j, milk(), true);
    let s = parent_session(&r.core);
    he_says(&r, &s, quoted).await;
    until(&r, "it was judged", || judged(&r, "judge:todo") == 1).await;
    assert!(heard::waiting(&r.core.store).unwrap().is_empty() && planned(&r).is_empty());
    let read = r.model.requests.lock().unwrap();
    assert!(!read.iter().any(asks_for_the_form));
}

/// KEY: only his own typed words. Another program's, a task's and a wake's turn are not asked about at all.
#[tokio::test(flavor = "multi_thread")]
async fn nobody_elses_words_are_listened_to() {
    let j = jev();
    let r = mentions(&j, milk(), true);
    let s = parent_session(&r.core);
    let from = |client| {
        let p = json!({"session_id": s, "input": "I need to buy milk"});
        crate::tests_m3::rpc_as(&r.core, client, method::TURN_SUBMIT, p)
    };
    let surface = crate::tests_m3::surface;
    let agent = crate::peer_proc::Behind::Agent("another".into());
    from(surface("sock#2", Surface::Cli).behind(agent))
        .await
        .unwrap();
    // A program that names no surface of his.
    from(surface("sock#3", Surface::Unnamed)).await.unwrap();
    until(&r, "both are judged", || judged(&r, "judge:classify") == 2).await;
    assert_eq!(judged(&r, "judge:todo"), 0);
    assert!(heard::waiting(&r.core.store).unwrap().is_empty());
    assert!(planned(&r).is_empty() && noted(&r).is_empty());
}

/// He says `text` in a channel that others read; its conversation.
async fn says_in_a_channel(r: &Rig, text: &str) -> String {
    let rec = crate::session::SessionRecord::new(theseus_protocol::SessionKind::Conversation, None);
    let talk = rec.session_id.clone();
    r.core.store.put_session(&talk, &rec).unwrap();
    r.core.outbox.bind_place("channel:77", &talk).unwrap();
    r.core
        .runner
        .place_rule
        .bind_one(crate::places::BoundPlace {
            target: "discord:channel:77".into(),
            name: "harbour".into(),
            private: false,
            ..Default::default()
        });
    let origin = json!({"user_id": "42", "channel_id": "77", "guild_id": "7"});
    let p = json!({"session_id": talk, "input": text, "author": "owner",
                   "speaking": {"discord": origin}});
    let discord = crate::tests_m3::surface("discord#1", Surface::Discord);
    let sent = crate::tests_m3::rpc_as(&r.core, discord, method::TURN_SUBMIT, p);
    sent.await.unwrap();
    talk
}

/// KEY: where others read: it becomes his task, told and asked in his direct messages, and nothing is said of it there.
#[tokio::test(flavor = "multi_thread")]
async fn what_he_says_in_a_channel_is_told_to_him_alone() {
    let j = jev();
    let r = mentions(&j, milk(), true);
    let dm = parent_session(&r.core);
    let talk = says_in_a_channel(&r, "I need to buy milk").await;
    until(&r, "it is on his list", || worked_through(&r)).await;
    let t = planned(&r).remove(0);
    assert_eq!(
        t.origin.session, talk,
        "a run of it takes that conversation's marks"
    );
    let there = r.core.outbox.open_for("discord:channel:77");
    let said: Vec<String> = there
        .iter()
        .map(|a| crate::outbox::body_of(a).to_string())
        .collect();
    assert!(!said.iter().any(|b| b.contains("Buy milk")), "{said:?}");
    let (c, _) = asked(&r);
    let post = r
        .core
        .kernel
        .outbox_action(c.post.as_deref().unwrap())
        .unwrap()
        .unwrap();
    assert!(!format!("{post:?}").contains("channel:77"), "{post:?}");
    // Nor in a row or an event of that conversation: the frame is Home's.
    let rows = r.core.store.scope_after(&talk, 0).unwrap();
    let named = rows
        .iter()
        .filter(|x| String::from_utf8_lossy(&x.payload).contains("Buy milk"));
    assert_eq!(named.count(), 0);
    assert_ne!(talk, dm);
}

/// KEY (review 1): his answer to what he said where others read goes into no record of that conversation either.
#[tokio::test(flavor = "multi_thread")]
async fn an_answer_about_a_channels_words_stays_out_of_the_channel() {
    let j = jev();
    let r = mentions(&j, milk(), true);
    let _dm = parent_session(&r.core);
    let talk = says_in_a_channel(&r, "I need to buy milk").await;
    until(&r, "it is on his list", || worked_through(&r)).await;
    let (c, a) = asked(&r);
    let post = c.post.clone();
    his(&r, answer(&c, &a, HelpHow::Remind)).await;
    let (c, a) = asked(&r);
    assert!(!a.open() && c.post != post, "the message is written over");
    his(&r, json!({"do": "undo", "id": c.undo()})).await;
    let rows = r.core.store.scope_after(&talk, 0).unwrap();
    let named = (rows.iter())
        .filter(|x| String::from_utf8_lossy(&x.payload).contains("Buy milk"))
        .count();
    assert_eq!(named, 0);
}

/// KEY (review 2): what he has Theseus do about a channel's words ends in no record of that channel either.
#[tokio::test(flavor = "multi_thread")]
async fn what_is_done_about_a_channels_words_ends_outside_the_channel() {
    let j = jev();
    let fits = Jev::Choice {
        option: "do".into(),
        confidence: 0.9,
    };
    j.script("fits", fits);
    let r = mentions(&j, milk(), true);
    let _dm = parent_session(&r.core);
    let talk = says_in_a_channel(&r, "I need to buy milk").await;
    until(&r, "it is on his list", || worked_through(&r)).await;
    let (c, a) = asked(&r);
    his(&r, answer(&c, &a, HelpHow::Do)).await;
    until(&r, "its run has ended", || {
        !matches!(stands(&r, &a.task).stage, Stage::Ready | Stage::InProgress)
    })
    .await;
    let rows = r.core.store.scope_after(&talk, 0).unwrap();
    let named = (rows.iter())
        .filter(|x| String::from_utf8_lossy(&x.payload).contains("Buy milk"))
        .count();
    assert_eq!(named, 0);
}

/// KEY (review 1): the call names nothing, and the judge finds it on his list all the same: it is not made twice, nor again
/// after he took it back.
#[tokio::test(flavor = "multi_thread")]
async fn what_is_on_his_list_is_not_made_twice() {
    let j = jev();
    let r = mentions(&j, milk(), false);
    let s = parent_session(&r.core);
    let add = json!({"do": "add", "to": "inbox", "title": "Milk for the week"});
    his(&r, add).await;
    j.script("same", Jev::Noul(0.95));
    he_says(&r, &s, "I need to buy milk").await;
    until(&r, "it was looked at", || worked_through(&r)).await;
    assert_eq!(planned(&r).len(), 1);
    assert!(told(&r).iter().all(|c| c.asks.is_empty()));
}

/// KEY (review 1): a kind that the judge says this is none of assumes nothing, whatever the call named it.
#[tokio::test(flavor = "multi_thread")]
async fn a_name_alone_assumes_nothing() {
    let j = jev();
    let r = mentions(&j, milk(), true);
    let look = theseus_protocol::help::HabitAnswer {
        how: HelpHow::Look,
        slot: None,
    };
    let mut all = vec![];
    for t in ["a", "b", "c"] {
        habits::answered(&mut all, "things to buy", t, look, 1);
    }
    (r.core.store.append(&[habits::record(&all).unwrap()])).unwrap();
    let s = parent_session(&r.core);
    he_says(&r, &s, "I need to buy milk").await;
    until(&r, "it is on his list", || worked_through(&r)).await;
    let (_, a) = asked(&r);
    assert!(a.open());
    assert!(look::all(&r.core.store).unwrap().is_empty());
}

/// KEY (review 1): a call that was paid for counts in the day's limit, whatever came of it.
#[tokio::test(flavor = "multi_thread")]
async fn a_paid_call_counts_though_nothing_came_of_it() {
    let j = jev();
    let down = j.clone();
    let r = rig_judged(
        &j,
        move |req| {
            if !asks_for_the_form(req) {
                return Scripted::text("Fine.");
            }
            // The judge is gone by the time the words are there.
            down.set_mode(theseus_judge::fake::FakeMode::Status(500));
            let things = json!({"things": *milk().lock().unwrap()});
            Scripted::tools("", &[("t_form", heard::words::TOOL, things)])
        },
        |_| {},
    );
    let s = parent_session(&r.core);
    he_says(&r, &s, "I need to buy milk").await;
    // It is tried again later.
    let tried = || {
        let all = heard::waiting(&r.core.store).unwrap();
        all.first().is_some_and(|h| h.tries == 1)
    };
    until(&r, "it was tried", tried).await;
    assert_eq!(noted(&r)[0]["failed"], "no_judgment");
    assert!(planned(&r).is_empty());
}

/// KEY: the turn wrote it down itself: one task, one message, and the one question is about that.
#[tokio::test(flavor = "multi_thread")]
async fn what_the_turn_wrote_down_is_not_made_twice() {
    let j = jev();
    let one = json!({"piece": "I need to buy milk", "title": "buy milk", "when": "", "remind": "",
                     "there": "D1", "kind": "things to buy"});
    let r = rig_judged(
        &j,
        move |req| {
            if asks_for_the_form(req) {
                let things = json!({"things": [one]});
                return Scripted::tools("", &[("t_form", heard::words::TOOL, things)]);
            }
            if answers_a_call(req) {
                return Scripted::text("It is on your list.");
            }
            let ask = json!({"title": "Milk", "owner": "owner"});
            Scripted::tools("", &[("t_ask", "task_create", ask)])
        },
        |_| {},
    );
    let s = parent_session(&r.core);
    he_says(&r, &s, "I need to buy milk").await;
    until(&r, "he is asked", || {
        worked_through(&r) && told(&r).iter().any(|c| !c.asks.is_empty())
    })
    .await;
    let all = planned(&r);
    assert_eq!(all.len(), 1, "{all:#?}");
    let c = told(&r);
    assert_eq!((c.len(), c[0].asks.len()), (1, 1), "{c:#?}");
    assert_eq!(c[0].asks[0].title, "Milk");
}

/// KEY (review 3): the turn wrote the dentist down for the day itself, and he asks to be reminded before: that time is kept,
/// though the call did not say that it is the same thing; and what he has Theseus do keeps it too.
#[tokio::test(flavor = "multi_thread")]
async fn a_reminder_he_asks_for_goes_to_the_task_the_turn_wrote_down() {
    let j = jev();
    let choice = |o: &str| Jev::Choice {
        option: o.into(),
        confidence: 0.95,
    };
    j.script("said", choice("remind"));
    j.script("same", Jev::Noul(0.95));
    j.script("reminded", Jev::Noul(0.95));
    let day = |ms: u64| {
        let l = crate::wake::local(ms);
        format!("{}-{:02}-{:02}", l.year, l.month, l.day)
    };
    const DAY: u64 = 86_400_000;
    let now = theseus_protocol::now_unix_ms();
    let (due, before) = (day(now + 6 * DAY), format!("{} 12:00", day(now + 4 * DAY)));
    let one = json!({"piece": "the dentist", "title": "the dentist", "when": due.clone(),
                     "remind": before, "there": "", "kind": "appointments"});
    let r = rig_judged(
        &j,
        move |req| {
            if asks_for_the_form(req) {
                let things = json!({"things": [one]});
                return Scripted::tools("", &[("t_form", heard::words::TOOL, things)]);
            }
            if answers_a_call(req) {
                return Scripted::text("It is on your list.");
            }
            let ask = json!({"title": "Dentist", "owner": "owner", "due": due});
            Scripted::tools("", &[("t_ask", "task_create", ask)])
        },
        |_| {},
    );
    let s = parent_session(&r.core);
    he_says(&r, &s, "I have the dentist, remind me two days before").await;
    until(&r, "it was looked at", || worked_through(&r)).await;
    let all = planned(&r);
    assert_eq!(all.len(), 1, "{all:#?}");
    let at = crate::project::remind::reminds_at(&r.core.store, &all[0]).unwrap();
    assert!(at.unwrap() < all[0].due_at_ms.unwrap(), "{at:?}");
    until(&r, "it reminds then", || {
        let wakes = r.core.kernel.pending_wakes().unwrap();
        wakes.iter().any(|(_, w)| Some(w.due_at_ms) == at)
    })
    .await;
    // Theseus's to do from now on: the time he named holds.
    his(
        &r,
        json!({"do": "edit", "id": all[0].id, "patch": {"start": "in 5d"}}),
    )
    .await;
    his(&r, json!({"do": "start", "ids": [all[0].id]})).await;
    let t = graph::get(&r.core.store, &all[0].id).unwrap().unwrap();
    assert_eq!(t.owner, "theseus");
    assert_eq!(
        crate::project::remind::reminds_at(&r.core.store, &t).unwrap(),
        at
    );
}

/// KEY (review 4): a reminder that he moves or cancels where his reminders are listed is moved or cancelled on its task: it
/// comes when he said, the task says so, and an edit of the task does not set it back.
#[tokio::test(flavor = "multi_thread")]
async fn a_reminder_moved_in_the_list_is_moved_on_the_task() {
    let j = jev();
    let r = mentions(&j, milk(), false);
    let s = parent_session(&r.core);
    he_says(&r, &s, "I need to buy milk").await;
    until(&r, "it is on his list", || worked_through(&r)).await;
    let (c, a) = asked(&r);
    his(&r, answer(&c, &a, HelpHow::Remind)).await;
    let wake = || r.core.kernel.pending_wakes().unwrap().pop().map(|(_, w)| w);
    let cli = |method, p: Value| {
        crate::tests_m3::rpc_as(
            &r.core,
            crate::tests_m3::surface("sock#1", Surface::Cli),
            method,
            p,
        )
    };
    let id = wake().unwrap().id;
    // One that he pauses there is not promised on the task, and the same time again says how it stands (review 18).
    let line = || stands(&r, &a.task).helps.unwrap_or_default();
    assert!(line().starts_with("Theseus reminds you"), "{}", line());
    cli(method::WAKE_PAUSE, json!({"wake": id})).await.unwrap();
    assert!(line().ends_with("is paused"), "{}", line());
    let at = a.choices[choice_of(&a, HelpHow::Remind)].at_ms.unwrap();
    let hm = crate::wake::local(at);
    let when = format!("{}-{:02}-{:02} {}", hm.year, hm.month, hm.day, hm.hm());
    let again = json!({"do": "edit", "id": a.task, "patch": {"help": "remind", "remind": when}});
    let no = act(&r, again).await.unwrap_err();
    assert!(no.contains("resume it where your reminders are"), "{no}");
    cli(method::WAKE_RESUME, json!({"wake": id})).await.unwrap();
    assert!(line().starts_with("Theseus reminds you"), "{}", line());
    assert_eq!(reminders(&r).len(), 1);
    cli(method::WAKE_SNOOZE, json!({"wake": id, "when": "in 2h"}))
        .await
        .unwrap();
    let now = wake().unwrap();
    let on_task = || {
        let t = graph::get(&r.core.store, &a.task).unwrap().unwrap();
        crate::project::remind::reminds_at(&r.core.store, &t).unwrap()
    };
    assert_eq!(on_task(), Some(now.due_at_ms));
    cli(method::WAKE_CANCEL, json!({"wake": id})).await.unwrap();
    assert_eq!((wake().is_none(), on_task()), (true, None));
    his(
        &r,
        json!({"do": "edit", "id": a.task, "patch": {"notes": "The blue one."}}),
    )
    .await;
    assert!(wake().is_none());
}

/// KEY (review 5): the turn wrote on a task that stood on his list, set a timer for something else, and he asked to be
/// reminded of the task: he is, once.
#[tokio::test(flavor = "multi_thread")]
async fn a_task_the_turn_only_wrote_on_gets_the_reminder_he_asked_for() {
    let j = jev();
    let id = Arc::new(Mutex::new(String::new()));
    let of = id.clone();
    let day = crate::wake::local(theseus_protocol::now_unix_ms() + 3 * 86_400_000);
    let at = format!("{}-{:02}-{:02} 12:00", day.year, day.month, day.day);
    let r = rig_judged(
        &j,
        move |req| {
            if asks_for_the_form(req) {
                let one = json!({"piece": "the dentist", "title": "the dentist", "when": "", "remind": at,
                                 "there": "", "kind": "appointments"});
                return Scripted::tools(
                    "",
                    &[("t_form", heard::words::TOOL, json!({"things": [one]}))],
                );
            }
            if answers_a_call(req) {
                return Scripted::text("Done.");
            }
            let edit = json!({"id": *of.lock().unwrap(), "version": 1, "patch": {"notes": "Bring the card."}});
            let wake = json!({"after": "10m", "note": "check the oven"});
            Scripted::tools(
                "",
                &[("t_edit", "task_update", edit), ("t_wake", "wake_at", wake)],
            )
        },
        |_| {},
    );
    let s = parent_session(&r.core);
    let made = his(
        &r,
        json!({"do": "add", "to": "inbox", "title": "Dentist", "owner": "owner"}),
    )
    .await;
    let task = made.changed[0].clone();
    *id.lock().unwrap() = task.id.clone();
    // The oven's timer is none of it.
    j.script("reminded", Jev::Noul(0.95));
    let dentist = "\"there_already\":\"Dentist";
    j.script_when(dentist, None, "same", Jev::Noul(0.95));
    he_says(&r, &s, "Remind me in ten minutes of the oven. Write the card on the dentist, and remind me of the dentist then")
        .await;
    until(&r, "it was looked at", || worked_through(&r)).await;
    let t = graph::get(&r.core.store, &task.id).unwrap().unwrap();
    let at = crate::project::remind::reminds_at(&r.core.store, &t).unwrap();
    assert!(at.is_some(), "{t:#?}");
    assert_eq!(planned(&r).len(), 1);
}

/// KEY (seen live): the turn set the reminder he asked for, and wrote nothing down: what he has scheduled is on his list all the
/// same, with that reminder, and he is reminded once. A timer for a thing with no date of its own stays a timer.
#[tokio::test(flavor = "multi_thread")]
async fn what_he_has_scheduled_is_on_his_list_with_the_reminder_the_turn_set() {
    let day = |n: u64| {
        let l = crate::wake::local(theseus_protocol::now_unix_ms() + n * 86_400_000);
        format!("{}-{:02}-{:02}", l.year, l.month, l.day)
    };
    for when in [format!("{} 23:00", day(4)), String::new()] {
        let j = jev();
        j.script("same", Jev::Noul(0.95));
        j.script("reminded", Jev::Noul(0.95));
        let one = json!({"piece": "the dentist", "title": "the dentist", "when": when, "remind": "",
                         "there": "D1", "kind": "appointments"});
        let r = rig_judged(
            &j,
            move |req| {
                if asks_for_the_form(req) {
                    let things = json!({"things": [one]});
                    return Scripted::tools("", &[("t_form", heard::words::TOOL, things)]);
                }
                if answers_a_call(req) {
                    return Scripted::text("Done.");
                }
                let wake = json!({"after": "72h", "note": "Dentist at three.", "for": "owner", "say_only": true});
                Scripted::tools("", &[("t_wake", "wake_at", wake)])
            },
            |_| {},
        );
        let s = parent_session(&r.core);
        he_says(&r, &s, "I have the dentist, remind me an hour before").await;
        until(&r, "it was looked at", || worked_through(&r)).await;
        let set = || r.core.kernel.pending_wakes().unwrap();
        if when.is_empty() {
            assert!(planned(&r).is_empty());
            assert_eq!(reminders(&r), ["Dentist at three."]);
            continue;
        }
        until(&r, "its task has the reminder", || {
            reminders(&r) == ["⚑ The dentist: Dentist at three."]
        })
        .await;
        let t = planned(&r).remove(0);
        let at = crate::project::remind::reminds_at(&r.core.store, &t).unwrap();
        assert_eq!(set()[0].1.due_at_ms, at.unwrap());
        assert!(at < t.due_at_ms);
        assert!(told(&r)[0].asks.is_empty());
        // The words were for that time: with another date they go, from his lists and from what is said, and the reminder comes
        // when it was to. One that he has paused stays paused (seen live, and review 24).
        let w = set().remove(0);
        r.core
            .kernel
            .pause_wake(&w.0.id, &w.1.id, None, "operator")
            .unwrap();
        let later =
            json!({"do": "edit", "id": t.id, "patch": {"due": format!("{} 22:00", day(5))}});
        let said = his(&r, later).await.said;
        assert!(!said.contains("reminded"), "{said}");
        assert_eq!(reminders(&r), ["⚑ The dentist"]);
        let now = set().remove(0).1;
        assert_eq!((&now.id, now.due_at_ms), (&w.1.id, at.unwrap()));
        assert!(now.paused_at_ms.is_some());
    }
}

/// KEY (review 16): the turn set a reminder of its own at the appointment itself: the task shows it, "at its date" adds no
/// second one; and once he has cancelled that, the task has its own.
#[tokio::test(flavor = "multi_thread")]
async fn a_conversations_reminder_is_on_the_task_and_is_not_set_twice() {
    let l = crate::wake::local(theseus_protocol::now_unix_ms() + 4 * 86_400_000);
    let due = format!("{}-{:02}-{:02} 15:00", l.year, l.month, l.day);
    let zone = theseus_kernel::KernelConfig::default().zone;
    let ms = theseus_kernel::when::parse_calendar(&due, 0, &zone)
        .unwrap()
        .unwrap();
    let at = crate::aws::hands::start::utc(ms);
    let j = jev();
    j.script("same", Jev::Noul(0.95));
    let one = json!({"piece": "a call", "title": "a call", "when": due, "remind": "", "there": "D1", "kind": "calls"});
    let r = rig_judged(
        &j,
        move |req| {
            if asks_for_the_form(req) {
                let things = json!({"things": [one]});
                return Scripted::tools("", &[("t_form", heard::words::TOOL, things)]);
            }
            if answers_a_call(req) {
                return Scripted::text("Done.");
            }
            let wake = json!({"at": at, "note": "Your call.", "for": "owner"});
            Scripted::tools("", &[("t_wake", "wake_at", wake)])
        },
        |_| {},
    );
    let s = parent_session(&r.core);
    he_says(&r, &s, "I have a call that day at three. Remind me then.").await;
    until(&r, "it is on his list", || planned(&r).len() == 1).await;
    let t = planned(&r).remove(0);
    let line = || stands(&r, &t.id).helps.unwrap_or_default();
    assert!(line().starts_with("Theseus reminds you"), "{}", line());
    let at_its_date =
        json!({"do": "edit", "id": t.id, "patch": {"help": "remind", "remind": "due"}});
    let no = act(&r, at_its_date.clone()).await.unwrap_err();
    assert!(no.contains("a conversation has set it"), "{no}");
    assert_eq!(reminders(&r), ["Your call."]);
    let (e, w) = r.core.kernel.pending_wakes().unwrap().remove(0);
    // He pauses it where reminders are listed: it is not promised, and he is told how it stands (review 17).
    let k = &r.core.kernel;
    k.pause_wake(&e.id, &w.id, None, "operator").unwrap();
    assert!(line().ends_with("is paused"), "{}", line());
    let no = act(&r, at_its_date.clone()).await.unwrap_err();
    assert!(no.contains("resume it where your reminders are"), "{no}");
    k.cancel_wake(&e.id, &w.id, "operator").unwrap();
    assert_eq!(line(), "Kept: nothing is said of it");
    his(&r, at_its_date).await;
    assert_eq!(reminders(&r), ["⚑ A call"]);
}

/// KEY (review 7): the dentist stands on his list, and the turn set his reminder for it: it is there once, and he is reminded
/// once, whichever of the two the call names; and one that is to take a turn stays, with no second one at the date.
#[tokio::test(flavor = "multi_thread")]
async fn a_reminder_set_for_a_task_on_his_list_makes_no_second_task() {
    for (there, only_says, name, says_the_date) in [
        ("D1", true, "Dentist", true),
        ("T1", true, "Dentist", true),
        ("D1", false, "Dentist", true),
        // A title with no long word in it is the same thing all the same (review 8).
        ("D1", true, "PT", true),
        ("T1", true, "PT", true),
        // Nor does he have to say its date again (review 12).
        ("D1", true, "Dentist", false),
        ("T1", true, "Dentist", false),
        ("D1", false, "Dentist", false),
        ("T1", false, "Dentist", false),
    ] {
        let day = |n: u64| {
            let l = crate::wake::local(theseus_protocol::now_unix_ms() + n * 86_400_000);
            format!("{}-{:02}-{:02}", l.year, l.month, l.day)
        };
        let j = jev();
        j.script("same", Jev::Noul(0.95));
        j.script("reminded", Jev::Noul(0.95));
        let (when, remind) = match says_the_date {
            true => (format!("{} 23:00", day(4)), String::new()),
            false => (String::new(), format!("{} 10:00", day(3))),
        };
        let one = json!({"piece": name, "title": name, "when": when,
                         "remind": remind, "there": there, "kind": "appointments"});
        let r = rig_judged(
            &j,
            move |req| {
                if asks_for_the_form(req) {
                    let things = json!({"things": [one]});
                    return Scripted::tools("", &[("t_form", heard::words::TOOL, things)]);
                }
                if answers_a_call(req) {
                    return Scripted::text("Done.");
                }
                let wake = json!({"after": "72h", "note": "Dentist at three.", "for": "owner", "say_only": only_says});
                Scripted::tools("", &[("t_wake", "wake_at", wake)])
            },
            |_| {},
        );
        let s = parent_session(&r.core);
        let due = format!("{} 23:00", day(4));
        let add = json!({"do": "add", "to": "inbox", "title": name, "owner": "owner", "due": due});
        his(&r, add).await;
        assert_eq!(reminders(&r), [format!("⚑ {name}")]);
        let says = format!("I still have {name}, remind me the day before");
        he_says(&r, &s, &says).await;
        until(&r, "it was looked at", || worked_through(&r)).await;
        let wants = match only_says {
            true => format!("⚑ {name}: Dentist at three."),
            false => "Dentist at three.".into(),
        };
        until(&r, "one reminder", || reminders(&r) == [wants.as_str()]).await;
        let all = planned(&r);
        assert_eq!(all.len(), 1, "{there} {only_says} {name}");
        // What stays the conversation's is known on the task, which promises no silence then.
        let help = crate::project::more::get(&r.core.store, &all[0].id).unwrap();
        assert_eq!(help.help.unwrap().apart.is_some(), !only_says);
    }
}

/// KEY (a note of build 299's): a check that the turn sets for itself reminds him of nothing: the task's own reminder stays,
/// and the task shows no other.
#[tokio::test(flavor = "multi_thread")]
async fn a_check_of_the_models_own_is_no_reminder_of_his() {
    let l = crate::wake::local(theseus_protocol::now_unix_ms() + 4 * 86_400_000);
    let due = format!("{}-{:02}-{:02} 23:00", l.year, l.month, l.day);
    let j = jev();
    j.script("same", Jev::Noul(0.95));
    let one = json!({"piece": "the dentist", "title": "the dentist", "when": due, "remind": "",
                     "there": "D1", "kind": "appointments"});
    let r = rig_judged(
        &j,
        move |req| {
            if asks_for_the_form(req) {
                let things = json!({"things": [one]});
                return Scripted::tools("", &[("t_form", heard::words::TOOL, things)]);
            }
            if answers_a_call(req) {
                return Scripted::text("Done.");
            }
            let wake = json!({"after": "72h", "note": "See if it went well."});
            Scripted::tools("", &[("t_wake", "wake_at", wake)])
        },
        |_| {},
    );
    let s = parent_session(&r.core);
    let add = json!({"do": "add", "to": "inbox", "title": "Dentist", "owner": "owner", "due": due});
    his(&r, add).await;
    he_says(&r, &s, "I still have the dentist").await;
    until(&r, "it was looked at", || worked_through(&r)).await;
    let all = planned(&r);
    assert_eq!(all.len(), 1);
    assert_eq!(reminders(&r), ["See if it went well.", "⚑ Dentist"]);
    let more = crate::project::more::get(&r.core.store, &all[0].id).unwrap();
    assert!(more.help.is_none_or(|h| h.apart.is_none()));
}

/// KEY (review 10): he asks to be reminded of what stands on his list, and names no time: at its date where it has one ahead;
/// else the turn's own answer asks him when, and nothing asks him a second time.
#[tokio::test(flavor = "multi_thread")]
async fn to_be_reminded_of_a_task_on_his_list_needs_no_time() {
    for dated in [true, false] {
        let l = crate::wake::local(theseus_protocol::now_unix_ms() + 4 * 86_400_000);
        let day = format!("{}-{:02}-{:02} 15:00", l.year, l.month, l.day);
        let j = jev();
        j.script("same", Jev::Noul(0.95));
        let wants = Jev::Choice {
            option: "remind".into(),
            confidence: 0.95,
        };
        j.script("said", wants);
        let mut one = thing("the dentist", "the dentist", "appointments");
        one["there"] = json!("T1");
        if dated {
            one["when"] = json!(day);
        }
        let r = mentions(&j, form(&[one]), false);
        let s = parent_session(&r.core);
        let mut add = json!({"do": "add", "to": "inbox", "title": "Dentist", "owner": "owner"});
        if dated {
            add["due"] = json!(day);
        }
        his(&r, add).await;
        let id = planned(&r).remove(0).id;
        let keep = json!({"do": "edit", "id": id, "patch": {"help": "keep"}});
        his(&r, keep).await;
        assert!(reminders(&r).is_empty());
        he_says(&r, &s, "I still have the dentist. Please remind me.").await;
        until(&r, "it was looked at", || worked_through(&r)).await;
        assert_eq!(planned(&r).len(), 1);
        if dated {
            until(&r, "its reminder", || reminders(&r) == ["⚑ Dentist"]).await;
            let more = crate::project::more::get(&r.core.store, &id).unwrap();
            let at = more.help.unwrap().remind;
            assert_eq!(at, Some(theseus_protocol::help::RemindAt::Due));
            continue;
        }
        assert!(reminders(&r).is_empty());
        assert!(told(&r).iter().all(|c| c.asks.is_empty()));
    }
}

/// KEY (review 8): “at its time”, out of what he always answers, goes with the date where he moves it; so do
/// an hour and the evening before it (review 19). A time that he names stays.
#[tokio::test(flavor = "multi_thread")]
async fn a_reminder_at_its_time_goes_with_the_date() {
    let day = |n: u64| {
        let l = crate::wake::local(theseus_protocol::now_unix_ms() + n * 86_400_000);
        format!("{}-{:02}-{:02} 15:00", l.year, l.month, l.day)
    };
    use theseus_protocol::help::Slot;
    for slot in [Slot::Then, Slot::HourBefore, Slot::EveningBefore] {
        let j = jev();
        let k0 = Jev::Choice {
            option: "k0".into(),
            confidence: 0.95,
        };
        j.script("kind", k0);
        let mut one = thing("the dentist", "the dentist", "appointments");
        one["when"] = json!(day(4));
        let r = mentions(&j, form(&[one]), false);
        let mut all = vec![];
        let always = theseus_protocol::help::HabitAnswer {
            how: HelpHow::Remind,
            slot: Some(slot),
        };
        for t in ["a", "b", "c"] {
            habits::answered(&mut all, "appointments", t, always, 1);
        }
        let all = habits::record(&all).unwrap();
        r.core.store.append(&[all]).unwrap();
        let s = parent_session(&r.core);
        he_says(&r, &s, "I have the dentist on that day at three").await;
        until(&r, "it is written down", || planned(&r).len() == 1).await;
        let t = planned(&r).remove(0);
        his(
            &r,
            json!({"do": "edit", "id": t.id, "patch": {"due": day(5)}}),
        )
        .await;
        let due = planned(&r).remove(0).due_at_ms;
        assert!(due > t.due_at_ms);
        let (l, due) = (crate::wake::local, due.unwrap());
        let set = || {
            let all = r.core.kernel.pending_wakes().unwrap();
            assert_eq!(all.len(), 1, "{slot:?}");
            all[0].1.due_at_ms
        };
        match slot {
            Slot::Then => assert_eq!(set(), due),
            Slot::HourBefore => assert_eq!(set(), due - 3_600_000),
            _ => {
                assert_eq!(l(set()).hm(), "18:00");
                assert_eq!(l(set()).day, l(due - 86_400_000).day);
            }
        }
        // With no date it is no time, and with one again it is there again (review 20).
        let was = set();
        for to in ["none".to_string(), day(5)] {
            let patch = json!({"due": to});
            his(&r, json!({"do": "edit", "id": t.id, "patch": patch})).await;
            let left = r.core.kernel.pending_wakes().unwrap().len();
            assert_eq!(left, usize::from(to != "none"), "{slot:?}");
        }
        assert_eq!(set(), was);
        let named = json!({"help": "remind", "remind": day(2)});
        his(&r, json!({"do": "edit", "id": t.id, "patch": named})).await;
        let at = set();
        let later = json!({"due": day(6)});
        his(&r, json!({"do": "edit", "id": t.id, "patch": later})).await;
        assert_eq!(set(), at);
        let none = json!({"due": "none"});
        his(&r, json!({"do": "edit", "id": t.id, "patch": none})).await;
        assert_eq!(set(), at);
    }
}

/// KEY (review 4): what the answer gave him already is not looked into again, though he always had such things looked into.
#[tokio::test(flavor = "multi_thread")]
async fn what_was_given_is_not_looked_into_by_habit() {
    let j = jev();
    let choice = |o: &str| Jev::Choice {
        option: o.into(),
        confidence: 0.95,
    };
    for (q, a) in [("said", "look"), ("fits", "look"), ("kind", "k0")] {
        j.script(q, choice(a));
    }
    j.script("given", Jev::Noul(0.95));
    let r = mentions(&j, milk(), true);
    let look = theseus_protocol::help::HabitAnswer {
        how: HelpHow::Look,
        slot: None,
    };
    let mut all = vec![];
    for t in ["a", "b", "c"] {
        habits::answered(&mut all, "things to buy", t, look, 1);
    }
    (r.core.store.append(&[habits::record(&all).unwrap()])).unwrap();
    let s = parent_session(&r.core);
    he_says(&r, &s, "I need to buy milk, compare the kinds for me").await;
    until(&r, "it is on his list", || worked_through(&r)).await;
    let (_, a) = asked(&r);
    assert!(a.choices.iter().all(|c| c.how != HelpHow::Look), "{a:?}");
    assert!(look::all(&r.core.store).unwrap().is_empty());
}

/// KEY: his answer in words counts like a press, also as a quick reply, and is taken by the question that was open.
#[tokio::test(flavor = "multi_thread")]
async fn his_answer_in_words_counts_like_a_press() {
    let j = jev();
    let r = rig_judged(
        &j,
        move |req| {
            if asks_for_the_form(req) {
                let things =
                    json!({"things": [thing("I need to buy milk", "buy milk", "things to buy")]});
                return Scripted::tools("", &[("t_form", heard::words::TOOL, things)]);
            }
            let tool = req.tools.iter().find(|t| t["name"] == "chat_task_help");
            match tool {
                Some(t) if !answers_a_call(req) => {
                    let list = t["description"].as_str().unwrap();
                    let id = list
                        .rsplit("\n- `")
                        .next()
                        .unwrap()
                        .split('`')
                        .next()
                        .unwrap();
                    let input =
                        json!({"answers": [{"task": id, "how": "remind", "when": "in 3d"}]});
                    Scripted::tools("", &[("t_help", "chat_task_help", input)])
                }
                _ => Scripted::text("Fine."),
            }
        },
        |_| {},
    );
    let s = parent_session(&r.core);
    he_says(&r, &s, "I need to buy milk").await;
    until(&r, "he is asked", || worked_through(&r)).await;
    j.script("todo", Jev::Noul(0.02));
    he_says(&r, &s, "remind me on sunday").await;
    let (c, a) = asked(&r);
    assert!(!a.open(), "{a:?}");
    assert_eq!(told(&r).len(), 1, "no second message for the answer");
    assert!(c.said().contains("with a reminder on"), "{}", c.said());
    assert_eq!(reminders(&r), ["⚑ Buy milk"]);
    // Answered, the tool is gone from his next turn.
    he_says(&r, &s, "thanks").await;
    let last = r.model.requests.lock().unwrap().last().unwrap().clone();
    assert!(!last.tools.iter().any(|t| t["name"] == "chat_task_help"));
}

/// KEY: looking into it is a run that is offered what reads and nothing else, with its own small budget; the task stays his,
/// and what it found is on it.
#[tokio::test(flavor = "multi_thread")]
async fn a_look_reads_and_puts_what_it_found_on_the_task() {
    let j = jev();
    let r = mentions(
        &j,
        form(&[thing(
            "I want to learn to sail",
            "learn to sail",
            "things to learn",
        )]),
        false,
    );
    let s = parent_session(&r.core);
    he_says(&r, &s, "I want to learn to sail").await;
    until(&r, "he is asked", || worked_through(&r)).await;
    let (c, a) = asked(&r);
    his(&r, answer(&c, &a, HelpHow::Look)).await;
    let found = || more::get(&r.core.store, &a.task).unwrap().found;
    until(&r, "it is looked into", || found().is_some()).await;
    let f = found().unwrap();
    assert!(
        !f.failed && f.text.contains("https://boats.example/may"),
        "{f:?}"
    );
    let t = graph::get(&r.core.store, &a.task).unwrap().unwrap();
    assert_eq!((t.owner.as_str(), t.state), ("owner", TaskState::Accepted));
    let v = stands(&r, &a.task);
    assert_eq!(
        (v.stage, v.helps.as_deref()),
        (Stage::WithYou, Some("Theseus looked into it"))
    );
    assert!(look::all(&r.core.store).unwrap().is_empty());
    let sent = r.model.requests.lock().unwrap();
    let run = sent
        .iter()
        .find(|q| first_user(q).contains("Look into this task"))
        .unwrap();
    for t in &run.tools {
        let name = t["name"].as_str().unwrap().replacen('_', ".", 1);
        assert!(
            look::TOOLS.contains(&name.as_str()),
            "{name} is offered to a look"
        );
    }
    let e = r
        .core
        .kernel
        .execution(
            &graph::execution_of(
                &graph::get(&r.core.store, &graph::of_session(&f.run))
                    .unwrap()
                    .unwrap(),
            )
            .unwrap(),
        )
        .unwrap()
        .unwrap();
    assert!(e.budget.limit_micros <= look::BUDGET, "{:?}", e.budget);
}

/// KEY: his words alone begin no run where he is asked before every start: it is what is offered first. With "auto" they do.
#[tokio::test(flavor = "multi_thread")]
async fn a_look_out_of_his_words_begins_by_itself_only_with_auto() {
    for auto in [false, true] {
        let j = jev();
        let choice = |o: &str| Jev::Choice {
            option: o.into(),
            confidence: 0.95,
        };
        j.script("said", choice("look"));
        j.script("fits", choice("look"));
        let r = mentions(
            &j,
            form(&[thing(
                "a course in sailing",
                "a course in sailing",
                "courses",
            )]),
            auto,
        );
        let s = parent_session(&r.core);
        he_says(
            &r,
            &s,
            "see what there is: a course in sailing, I'll pick one",
        )
        .await;
        until(&r, "it was looked at", || worked_through(&r)).await;
        let c = told(&r).remove(0);
        match auto {
            false => {
                assert_eq!(c.asks[0].question(), "Shall I look into it?");
                assert!(look::all(&r.core.store).unwrap().is_empty());
            }
            true => {
                assert!(c.asks.is_empty(), "{c:?}");
                let id = c.lines[0].ids[0].clone();
                let found = || more::get(&r.core.store, &id).unwrap().found.is_some();
                until(&r, "it is looked into", found).await;
            }
        }
    }
}

/// KEY: the same answer three times for the same kind of thing, and the next is done and told, not asked; an Undo takes the
/// assumption off, also where the task has to stay.
#[tokio::test(flavor = "multi_thread")]
async fn it_learns_what_he_always_answers() {
    let j = jev();
    let things = form(&[]);
    let r = mentions(&j, things.clone(), false);
    let s = parent_session(&r.core);
    for (n, what) in ["milk", "eggs", "rope", "nails"].into_iter().enumerate() {
        *things.lock().unwrap() = vec![thing(what, what, "things to buy")];
        if n > 0 {
            // The judge finds the kind he was asked about before.
            let same = Jev::Choice {
                option: "k0".into(),
                confidence: 0.95,
            };
            j.script("kind", same);
        }
        he_says(&r, &s, &format!("still have to get {what}")).await;
        until(&r, "it is worked through", || {
            worked_through(&r) && noted(&r).len() == n + 1
        })
        .await;
        let c = told(&r).remove(0);
        if n < 3 {
            his(&r, answer(&c, &c.asks[0], HelpHow::Keep)).await;
            continue;
        }
        assert!(c.asks.is_empty(), "he is not asked the fourth time: {c:?}");
        assert!(
            c.said()
                .ends_with(", as you always answered for things to buy."),
            "{}",
            c.said()
        );
        let list = r.core.project_habits().unwrap().habits;
        assert_eq!(
            list[0].line(),
            "things to buy: kept, and nothing said, as you always answered"
        );
        his(&r, json!({"do": "undo", "id": c.undo()})).await;
        let all = habits::all(&r.core.store).unwrap();
        assert_eq!(habits::assumed(&all, "things to buy"), None);
    }
}

/// A message is worked through once, however often it is heard; and one whose turn was lost waits for no end that never comes.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_is_worked_through_once() {
    let j = jev();
    let r = mentions(&j, milk(), false);
    let s = parent_session(&r.core);
    he_says(&r, &s, "I need to buy milk").await;
    until(&r, "it is on his list", || worked_through(&r)).await;
    let (c, _) = asked(&r);
    let nodes = r.core.store.session_nodes(&s).unwrap();
    let said = nodes
        .iter()
        .find(|(_, n)| n.origin == crate::node::Origin::Operator)
        .unwrap();
    let again = heard::Heard {
        session: s.clone(),
        turn: said.1.turn_id.clone().unwrap(),
        node: said.1.id.clone(),
        at_ms: r.core.kernel.now_ms(),
        judgment: "jdg_again".into(),
        ..Default::default()
    };
    // The call finds it there, whatever it calls it.
    j.script("same", Jev::Noul(0.95));
    heard::hear(&r.core.store, again.clone()).unwrap();
    heard::hear(&r.core.store, again).unwrap();
    assert_eq!(heard::waiting(&r.core.store).unwrap().len(), 1);
    r.core.tools.heard.poke();
    until(&r, "it was looked at again", || {
        heard::waiting(&r.core.store).unwrap().is_empty() && noted(&r).len() == 2
    })
    .await;
    assert_eq!(planned(&r).len(), 1);
    assert_eq!(told(&r).len(), 1);
    assert_eq!(told(&r)[0].id, c.id);
}

/// At the day's stop his messages are not read for tasks, and he is told so once; before it, past the line, they are.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_days_stop_of_the_reading_is_told_once() {
    let _clock = crate::test_support::pin_mid_period();
    let jev = jev();
    let r = mentions(&jev, milk(), false);
    let line = r.core.cfg.tasks.notes_usd_per_day;
    let spent = |usd: f64| {
        let data = json!({"cost_usd": usd});
        let kind = theseus_protocol::LedgerKind::TodoNoted;
        let row = crate::ledger::LedgerRow::new(kind, None, None, data);
        r.core.store.append_ledger(&row).unwrap();
    };
    let said = |w: &str| {
        let posts = r.core.outbox.open_for(crate::outbox::OPERATOR_TARGET);
        let texts = posts
            .iter()
            .map(|a| crate::outbox::body_of(a)["text"].to_string());
        texts
            .filter(|t| t.contains("reading of your messages for tasks") && t.contains(w))
            .count()
    };
    spent(line * 1.5);
    let s = parent_session(&r.core);
    he_says(&r, &s, "I need to buy milk").await;
    until(&r, "he is told of the line", || said("and goes on") == 1).await;
    assert_eq!(said("has stopped"), 0);
    spent(r.core.runner.day_stop_usd(line));
    for _ in 0..2 {
        he_says(&r, &s, "I need to buy milk").await;
    }
    until(&r, "he is told of the stop", || said("has stopped") == 1).await;
}
