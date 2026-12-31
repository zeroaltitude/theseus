//! What the independent review of the first report that left his conversation found (2026-12-30): each privacy check is for
//! one request, a message left in the other place is never written over from his own, his reply never reaches a shared
//! conversation or a task that is over, a moved report is no control, and it leaves only where his reply can be heard.

use serde_json::{json, Value};
use theseus_core::provider::Scripted;
use theseus_core::session::SessionRecord;
use theseus_protocol::SessionKind;

use super::reports::{
    closed_lab, connected, dm_holds, lab_rig, lets_in, post, report, reported, restarted, seen,
    settled, typed,
};
use super::{bindings, carries, guild, landed, rig_with, until, up, NAME};
use super::{Rig, ANA, ANA_DM, BEN, LAB, REEL};
use crate::tests_default_forum::OPS;

/// KEY (finding 1): Discord is busy (429), and the channel is opened to another before the request is made again. One
/// check stands for one transmission: the client's own repeat is not made, and his DM has the report.
#[tokio::test]
async fn a_busy_discord_is_asked_again_who_reads_before_the_repeat() {
    let r = lab_rig(closed_lab()).await;
    r.fake.fail_creates_in(LAB, Some(429));
    post(&r, None, report("reef", "complete", true));
    let at = format!("/channels/{LAB}/messages");
    until(&r, "it was busy", || {
        seen(&r, "POST", "failed").iter().any(|s| s.path == at)
    })
    .await;
    opened(&r, "POST", "words of reef").await;
    r.fake.fail_creates_in(LAB, None);
    landed(&r, ANA_DM, "words of reef").await;
    assert!(!carries(&r, LAB, "words of reef"), "{:#?}", r.posted(LAB));
    r.stop();
}

/// `#lab` is opened to ben while writes there still fail. A request whose read came before that may be on its way: it is
/// let fail first, so that any later one follows a read that shows him, or his DM has the `words` already.
async fn opened(r: &Rig, method: &str, words: &str) {
    lets_in(r, BEN, true);
    let at = format!("/channels/{LAB}/messages");
    let failed = || {
        let all = seen(r, method, "failed").into_iter();
        all.filter(|s| s.path.starts_with(&at)).count()
    };
    let before = failed();
    until(r, "no request from before is on its way", || {
        failed() > before || carries(r, ANA_DM, words)
    })
    .await;
}

/// The same of an edit: the first message came back under the nonce, and its new words are not written once another reads.
#[tokio::test]
async fn a_busy_edit_is_asked_again_too() {
    let r = lab_rig(closed_lab()).await;
    let r = second_words(r, 429).await;
    opened(&r, "PATCH", "words of the lighthouse").await;
    r.fake.fail_edits_in(LAB, None);
    landed(&r, ANA_DM, "words of the lighthouse").await;
    assert!(!wrote(&r, LAB, "lighthouse"), "{:#?}", r.posted(LAB));
    r.stop();
}

/// The first report is in `#lab`; after a start a second one of the same task finds it by its nonce, and the edit that
/// would bring it up to date answers `status`.
async fn second_words(r: Rig, status: u16) -> Rig {
    post(&r, None, report("reef", "complete", true));
    landed(&r, LAB, "words of reef").await;
    settled(&r).await;
    let r = restarted(r, "notify = true\n", "", vec![], |_| {}).await;
    connected(&r, 2).await;
    r.fake.fail_edits_in(LAB, Some(status));
    let mut again = report("reef", "complete", true);
    again["text"] = "words of the lighthouse".into();
    post(&r, None, again);
    until(&r, "the edit was tried", || {
        !seen(&r, "PATCH", "failed").is_empty()
    })
    .await;
    r
}

fn wrote(r: &Rig, channel: u64, words: &str) -> bool {
    (r.posted(channel).iter()).any(|m| m.versions.iter().any(|v| v.contains(words)))
}

/// KEY (finding 2): while the edit waits out an outage, the notify channel is turned off and opened. The report is
/// planned for his DM now, and the message that stands in the old place is not written over.
#[tokio::test]
async fn a_message_in_the_place_it_left_is_not_written_over() {
    let r = second_words(lab_rig(closed_lab()).await, 503).await;
    std::fs::write(r.dir.path().join("bindings.toml"), bindings(true, "")).unwrap();
    let shared = crate::runtime::task_home::daemon_for_tests(&r.core).unwrap();
    until(&r, "no notify channel stands", || {
        shared.announcement_place().is_none()
    })
    .await;
    opened(&r, "PATCH", "words of the lighthouse").await;
    r.fake.fail_edits_in(LAB, None);
    landed(&r, ANA_DM, "words of the lighthouse").await;
    assert!(!wrote(&r, LAB, "lighthouse"), "{:#?}", r.posted(LAB));
    r.stop();
}

/// The task's record says that `parent` started it.
pub(super) fn started_by(r: &Rig, parent: &str) {
    let task = r.core.kernel.tasks(None).unwrap().remove(0).session_id;
    let mut rec: SessionRecord = r.core.store.get_session(&task).unwrap().unwrap();
    rec.task.as_mut().unwrap().parent_session = parent.into();
    r.core.store.put_session(&task, &rec).unwrap();
}

/// KEY (finding 3): the task was started where others read. His private reply goes to his DM's conversation, never there.
#[tokio::test]
async fn a_private_reply_never_enters_a_shared_conversation() {
    let heard = ["Heard you about the reef."];
    let (r, notify, report) = reported(guild(false), &bindings(true, ""), NAME, &heard).await;
    let shared = SessionRecord::new(SessionKind::Conversation, None);
    r.core
        .store
        .put_session(&shared.session_id, &shared)
        .unwrap();
    let place = format!("channel:{OPS}");
    r.core
        .outbox
        .bind_place(&place, &shared.session_id)
        .unwrap();
    started_by(&r, &shared.session_id);
    let t = typed((ANA, "ana"), notify, "what of the reef?");
    r.fake.say_reply(&t, &report).unwrap();
    landed(&r, ANA_DM, "Heard you about the reef.").await;
    assert!(dm_holds(&r, "what of the reef?"));
    let there = r.core.store.transcript(&shared.session_id).unwrap();
    assert!(there.is_empty(), "nothing of his is said where others read");
    assert!(!carries(&r, OPS, "Heard you"));
    r.stop();
}

/// KEY (finding 4): a task started the task, and both are over: his reply, also one from while the daemon was down,
/// reaches the conversation above them.
#[tokio::test]
async fn a_reply_to_a_nested_tasks_report_reaches_the_conversation_above() {
    let (r, notify, report) = reported(guild(false), &bindings(true, ""), NAME, &[]).await;
    let dm = r.core.outbox.place_session(&format!("dm:{ANA}"));
    let dm = dm.unwrap().unwrap();
    // A task that is over, started by the conversation, which reported to his DM.
    let mut over = SessionRecord::new(SessionKind::Task, None);
    let task = r.core.kernel.tasks(None).unwrap().remove(0).session_id;
    let first: SessionRecord = r.core.store.get_session(&task).unwrap().unwrap();
    over.task = first.task.clone();
    over.task.as_mut().unwrap().parent_session = dm;
    r.core.store.put_session(&over.session_id, &over).unwrap();
    let target = format!("discord:dm:{ANA}");
    let kept = r
        .core
        .outbox
        .task_place_record(&over.session_id, Some(&target));
    r.core.store.append(&[kept.unwrap()]).unwrap();
    r.core.outbox.task_bound(&over.session_id, &target);
    started_by(&r, &over.session_id);
    let parent = vec![Scripted::text("Heard you about the reef.")];
    let r = restarted(r, "", NAME, parent, |f| {
        let t = typed((ANA, "ana"), notify, "what of the reef?");
        f.say_unheard(&t, Some(&report), false, 0);
    })
    .await;
    landed(&r, ANA_DM, "Heard you about the reef.").await;
    assert!(dm_holds(&r, "what of the reef?"));
    r.stop();
}

/// A report that was moved is no control: his 🔁 on it, after a start too, starts nothing and says so.
#[tokio::test]
async fn a_moved_report_is_no_control() {
    let (r, notify, report) = reported(guild(false), &bindings(true, ""), NAME, &[]).await;
    let none = "Nothing here is a control";
    r.fake.react(ANA, notify, &report, "\u{1f501}").unwrap();
    landed(&r, notify, none).await;
    let r = restarted(r, "", NAME, vec![], |_| {}).await;
    assert_eq!(up(&r).await, notify);
    connected(&r, 2).await;
    r.fake.react(ANA, notify, &report, "\u{1f501}").unwrap();
    let said = || {
        r.posted(notify)
            .iter()
            .filter(|m| m.content.contains(none))
            .count()
    };
    until(&r, "it is said again", || said() == 2).await;
    assert_eq!(r.core.kernel.tasks(None).unwrap().len(), 1, "none started");
    r.stop();
}

/// With no DM bound nobody hears a reply in the channel made for the notices: the report stays.
#[tokio::test]
async fn a_report_stays_where_no_reply_could_be_heard() {
    let binds = bindings(true, "");
    let binds = binds.split("[[dm]]").next().unwrap();
    let r = rig_with(guild(false), binds, |_| {}).await;
    connected(&r, 1).await;
    let notify = up(&r).await;
    post(&r, Some(REEL), report("reef", "complete", true));
    landed(&r, REEL, "words of reef").await;
    assert!(!carries(&r, notify, "words of reef"));
    r.stop();
}

/// Two messages of his in his private channel, the second a reply to somebody, are one turn after a start, as ever.
#[tokio::test]
async fn an_ordinary_reply_still_joins_what_was_missed() {
    let r = lab_rig(closed_lab()).await;
    r.say((ANA, "ana"), Some(REEL), "good morning");
    let key = format!("discord.heard.{REEL}");
    until(&r, "the channel is followed", || {
        r.core.store.get_meta::<Value>(&key).unwrap().is_some()
    })
    .await;
    let r = restarted(r, "notify = true\n", "", vec![], |f| {
        let to = f.say_unheard(&typed((BEN, "ben"), REEL, "the tide is in"), None, false, 0);
        let say = |words, to| {
            f.say_unheard(&typed((ANA, "ana"), REEL, words), to, false, 0);
        };
        say("first words", None);
        say("second words", Some(to.as_str()));
    })
    .await;
    until(&r, "what was missed ran", || {
        !r.ledger("discord.missed").is_empty()
    })
    .await;
    let rows = r.ledger("discord.missed");
    let row = rows
        .iter()
        .find(|d| d["channel"] == REEL.to_string().as_str());
    assert_eq!(row.unwrap()["turns"], 1, "{rows:#?}");
    r.stop();
}

/// The task's record cannot be read: his reply is not passed on, and he is told so, and nothing is dropped in silence.
#[tokio::test]
async fn a_reply_whose_task_cannot_be_read_is_told() {
    let (r, notify, report) = reported(guild(false), &bindings(true, ""), NAME, &[]).await;
    let task = r.core.kernel.tasks(None).unwrap().remove(0).session_id;
    let bad = theseus_store::NewRecord::json(
        theseus_store::kinds::SESSION,
        Some(&task),
        &json!("not a session"),
    );
    r.core.store.append(&[bad.unwrap()]).unwrap();
    let t = typed((ANA, "ana"), notify, "what of the reef?");
    r.fake.say_reply(&t, &report).unwrap();
    landed(&r, ANA_DM, "did not reach").await;
    r.stop();
}
