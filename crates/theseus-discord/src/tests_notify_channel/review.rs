//! What the independent review of the first report that left his conversation found (2026-12-30): his reply
//! never reaches a shared conversation or a task that is over, and is never dropped in silence.

use serde_json::{json, Value};
use theseus_core::provider::Scripted;
use theseus_core::session::SessionRecord;
use theseus_protocol::SessionKind;

use super::reports::{closed_lab, dm_holds, lab_rig, reported, restarted, typed};
use super::{bindings, carries, guild, landed, until, NAME};
use super::{Rig, ANA, ANA_DM, BEN, REEL};
use crate::tests_default_forum::OPS;

/// The task's record says that `parent` started it.
fn started_by(r: &Rig, parent: &str) {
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
