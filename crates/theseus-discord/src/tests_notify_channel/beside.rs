//! What a task says of itself, and what was changed of his tasks, beside the conversation (`courier/aside.rs`): plain, only
//! where he alone reads, never lost, and his reply to it reaches the task or the conversation it is about.

use serde_json::{json, Value};
use theseus_core::provider::Scripted;
use theseus_sim::fake_discord::{Msg, DEFAULT_GUILD};

use super::reports::{closed_lab, connected, dm_holds, lab_rig, lets_in, post, restarted, typed};
use super::{bindings, carries, guild, landed, rig_in, stage, until, up, NAME};
use super::{Rig, ANA, ANA_DM, BEN, LAB, REEL};
use crate::tests_gateway::CY;
use crate::tests_task_threads::{bound, gate, open_gate, start, threads, ASK, REEF};

/// A pursuit's line as the core writes it (`pursuit_lines::body`).
pub(super) fn line(text: &str, beside: bool) -> Value {
    let mut b = json!({"kind": "notice", "text": text, "quiet": true, "pursuit": "exe_tide", "buttons": ["pause", "stop"]});
    if beside {
        b["beside"] = "exe_tide".into();
    }
    b
}

pub(super) fn found(r: &Rig, channel: u64, text: &str) -> Msg {
    let mut all = r.posted(channel).into_iter();
    all.find(|m| m.content.contains(text)).unwrap()
}

/// KEY: from his DM and his private channel a line that only tells him goes to the notify channel, plain. One that waits
/// on him stays, with its buttons; and so does one that cannot be shown there, with the buttons it always had.
#[tokio::test]
async fn a_line_that_only_tells_leaves_plain_and_comes_back_whole() {
    let r = super::rig().await;
    let notify = up(&r).await;
    connected(&r, 1).await;
    for (place, at, tag) in [(None, ANA_DM, "dm"), (Some(REEL), REEL, "reel")] {
        let mut began = line(&format!("{tag} began"), true);
        began["beside"] = format!("exe_{tag}").into();
        post(&r, place, began);
        landed(&r, notify, &format!("{tag} began")).await;
        post(&r, place, line(&format!("{tag} waits on you"), false));
        landed(&r, at, &format!("{tag} waits on you")).await;
        assert!(!carries(&r, at, &format!("{tag} began")));
        assert!(found(&r, notify, "began").buttons.is_empty());
        assert_eq!(found(&r, at, "waits on you").buttons.len(), 2);
    }
    // To be read, and nothing else: his 🛑 on it stops nothing, and one line says so.
    let moved = found(&r, notify, "dm began").id;
    r.fake.react(ANA, notify, &moved, "\u{1f6d1}").unwrap();
    landed(&r, notify, "Nothing here is a control").await;
    r.fake.fail_creates_in(notify, Some(403));
    post(&r, None, line("refused began", true));
    landed(&r, ANA_DM, "refused began").await;
    assert_eq!(found(&r, ANA_DM, "refused began").buttons.len(), 2);
    r.stop();
}

/// KEY: who can view the channel is read for each line. A task's note on the operator's lane goes the same way.
#[tokio::test]
async fn each_line_goes_only_where_he_alone_reads() {
    let r = lab_rig(closed_lab()).await;
    let note = |text: &str| json!({"kind": "notice", "text": text, "beside": "exe_ebb"});
    post(&r, None, line("the first line", true));
    landed(&r, LAB, "the first line").await;
    stage(&r, note("the first note"));
    landed(&r, LAB, "the first note").await;
    lets_in(&r, BEN, true);
    post(&r, None, line("the second line", true));
    landed(&r, ANA_DM, "the second line").await;
    stage(&r, note("the second note"));
    landed(&r, ANA_DM, "the second note").await;
    assert!(!carries(&r, LAB, "the second"), "{:#?}", r.posted(LAB));
    r.stop();
}

/// A task that works in its thread, started in `#lab`, which he alone reads; `#reel` is the notify channel.
async fn working(answer: &str) -> (Rig, u64, u64) {
    let answer = answer.to_string();
    let reel = format!("id = \"{REEL}\"\n");
    let binds = bindings(false, "").replace(&reel, &format!("{reel}notify = true\n"));
    let r = rig_in(
        closed_lab(),
        vec![
            Scripted::text("Good morning."),
            start(&[REEF]),
            Scripted::text("Started."),
            Scripted::text("Taken in the DM."),
        ],
        |dir| {
            let say = || Scripted::text(&answer);
            vec![(REEF, vec![gate(dir), say(), say()])]
        },
        &binds,
        |_| {},
        |_| {},
    )
    .await;
    let notify = REEL;
    connected(&r, 1).await;
    super::readers::greeted(&r).await;
    r.say((ANA, "ana"), Some(LAB), ASK);
    until(&r, "a thread for the task", || !threads(&r).is_empty()).await;
    let thread = threads(&r).remove(0).id;
    bound(&r, thread).await;
    (r, notify, thread)
}

/// KEY: that the task began, and a guest's comment on it, are told in the notify channel and not in `#lab`. His reply to
/// either reaches the task while it works; nobody else's does, and none of his once another reads where it answers.
#[tokio::test]
async fn a_start_and_a_comment_leave_and_his_reply_reaches_the_task() {
    let (r, notify, thread) = working("Heard you about the north.").await;
    let link = format!("<#{thread}>");
    landed(&r, notify, &link).await;
    lets_in(&r, CY, true);
    r.say((CY, "cy"), Some(thread), "a guest was here");
    landed(&r, notify, "a guest was here").await;
    lets_in(&r, CY, false);
    assert!(!carries(&r, LAB, &link) && !carries(&r, LAB, "a guest was here"));
    let begun = found(&r, notify, &link).id;
    r.fake
        .say_reply(&typed((BEN, "ben"), notify, "a stranger's words"), &begun)
        .unwrap();
    r.fake
        .say_reply(&typed((ANA, "ana"), notify, "chart the north too"), &begun)
        .unwrap();
    let task = r.core.kernel.tasks(None).unwrap().remove(0).session_id;
    let held = |words: &str| {
        let all = r.core.store.session_nodes(&task).unwrap();
        all.iter()
            .any(|(_, n)| format!("{:?}", n.body).contains(words))
    };
    until(&r, "it is with the running turn", || {
        let steers = &r.core.runner.tools.job_waits.steers;
        steers.get(&task).is_some_and(|s| s.pending())
    })
    .await;
    // The channel it works under is opened to ben: what he writes now is his DM's.
    lets_in(&r, BEN, true);
    r.fake
        .say_reply(&typed((ANA, "ana"), notify, "leave the wreck out"), &begun)
        .unwrap();
    landed(&r, ANA_DM, "Taken in the DM.").await;
    assert!(dm_holds(&r, "leave the wreck out"));
    open_gate(&r);
    until(&r, "the task has his words", || held("chart the north too")).await;
    landed(&r, thread, "Heard you about the north.").await;
    assert!(!held("leave the wreck out") && !carries(&r, thread, "Taken in the DM."));
    let lab = r.core.outbox.place_session(&format!("channel:{LAB}"));
    let lab = r.core.store.session_nodes(&lab.unwrap().unwrap()).unwrap();
    let theirs = |(_, n): &(_, theseus_core::node::Node)| format!("{:?}", n.body);
    assert!(!lab
        .iter()
        .map(theirs)
        .any(|b| b.contains("chart the north too")));
    assert!(!held("a stranger's words"));
    r.stop();
}

/// His DM's change to his tasks, made by a turn of Theseus's: `script` runs after it.
async fn changed(more: Vec<Scripted>) -> (Rig, u64) {
    let it = json!({"title": "Count the oars", "owner": "owner", "parent": "inbox"});
    let mut script = vec![
        Scripted::tools("", &[("t_oars", "task_create", it)]),
        Scripted::text("It is on your list."),
    ];
    script.extend(more);
    let r = rig_in(
        guild(false),
        script,
        |_| vec![],
        &bindings(true, ""),
        |_| {},
        |c| c.discord.notify_channel = NAME.into(),
    )
    .await;
    let notify = up(&r).await;
    connected(&r, 1).await;
    let key = format!("discord.heard.{notify}");
    until(&r, "the notify channel is followed", || {
        r.core.store.get_meta::<Value>(&key).unwrap().is_some()
    })
    .await;
    (r, notify)
}

/// The change's own message, not the one of the turn's that names the call.
pub(super) fn told(r: &Rig, channel: u64) -> Option<Msg> {
    r.posted(channel)
        .into_iter()
        .find(|m| m.content.starts_with("✏️"))
}

/// KEY: what was changed is told in the notify channel, plain; his DM keeps one short line with the Undo, which works and
/// brings both up to date.
#[tokio::test]
async fn a_change_keeps_one_line_with_its_undo_in_his_dm() {
    let (r, notify) = changed(vec![]).await;
    r.say((ANA, "ana"), None, "put the oars on my list");
    until(&r, "both are told", || {
        told(&r, notify).is_some() && told(&r, ANA_DM).is_some()
    })
    .await;
    let (detail, line) = (told(&r, notify).unwrap(), told(&r, ANA_DM).unwrap());
    assert!(
        detail.content.contains("Count the oars") && detail.buttons.is_empty(),
        "{detail:#?}"
    );
    let its = format!("/{DEFAULT_GUILD}/{notify}/{}", detail.id);
    assert!(
        !line.content.contains("Count the oars") && !line.content.contains('\n'),
        "{line:#?}"
    );
    assert!(line.content.ends_with(&its) && line.silent());
    let undo = line
        .buttons
        .iter()
        .find(|b| b.custom_id.contains("undo:"))
        .unwrap()
        .custom_id
        .clone();
    r.press(&line.id, &undo, (ANA, "ana"));
    until(&r, "it is taken back", || {
        let all = theseus_core::task_graph::all(&r.core.store).unwrap();
        !all.iter()
            .any(|t| t.title == "Count the oars" && !t.state.is_closed())
    })
    .await;
    until(&r, "both say so", || {
        let now = |c| told(&r, c).unwrap();
        now(notify).content != detail.content && now(ANA_DM).buttons.is_empty()
    })
    .await;
    r.stop();
}

/// KEY: where another reads, or Discord refuses it, the change is told whole in his DM with its Undo, as it always was.
#[tokio::test]
async fn a_change_that_cannot_leave_is_whole_in_his_dm() {
    let (r, notify) = changed(vec![]).await;
    r.fake.fail_creates_in(notify, Some(403));
    r.say((ANA, "ana"), None, "put the oars on my list");
    until(&r, "it is told", || told(&r, ANA_DM).is_some()).await;
    let whole = told(&r, ANA_DM).unwrap();
    assert!(
        whole.content.contains("Count the oars") && !whole.buttons.is_empty(),
        "{whole:#?}"
    );
    assert!(told(&r, notify).is_none());
    r.stop();
}

/// KEY: his reply to what was changed reaches the conversation it was changed in, one from while the daemon was down too.
#[tokio::test]
async fn his_reply_to_a_change_reaches_its_conversation() {
    let (r, notify) = changed(vec![]).await;
    r.say((ANA, "ana"), None, "put the oars on my list");
    until(&r, "both are told", || {
        told(&r, notify).is_some() && told(&r, ANA_DM).is_some()
    })
    .await;
    until(&r, "it is on the record", || {
        let all = r.core.kernel.outbox_actions().unwrap();
        all.iter().any(|a| {
            theseus_core::outbox::kind_of(a) == "plan_told"
                && a.state == theseus_kernel::ActionState::Succeeded
        })
    })
    .await;
    let detail = told(&r, notify).unwrap().id;
    let r = restarted(
        r,
        "",
        NAME,
        vec![Scripted::text("The oars are twelve.")],
        |f| {
            let t = typed((ANA, "ana"), notify, "make it the twelve oars");
            f.say_unheard(&t, Some(&detail), false, 0);
        },
    )
    .await;
    landed(&r, ANA_DM, "The oars are twelve.").await;
    assert!(dm_holds(&r, "make it the twelve oars"));
    r.stop();
}

/// Build 325: what is told of one piece of work is one message, written over, whichever lane tells it; it never pings. What
/// waits on him is a message of its own.
#[tokio::test]
async fn a_piece_of_work_has_one_message() {
    let r = super::rig().await;
    let notify = up(&r).await;
    connected(&r, 1).await;
    let now = |text: &str| r.posted(notify).iter().any(|m| m.content.contains(text));
    post(&r, None, line("the tide began", true));
    landed(&r, notify, "the tide began").await;
    let first = found(&r, notify, "the tide began");
    assert!(first.silent(), "{first:?}");
    post(&r, None, line("two of five charted", true));
    until(&r, "the second word", || now("two of five charted")).await;
    stage(
        &r,
        json!({"kind": "notice", "text": "three of five charted", "quiet": true, "beside": "exe_tide"}),
    );
    until(&r, "the third word", || now("three of five charted")).await;
    assert_eq!(
        found(&r, notify, "three of five charted").id,
        first.id,
        "one message"
    );
    assert!(!now("the tide began"));
    // What he is told of for his safety is not passing: it stays, and pings.
    stage(
        &r,
        json!({"kind": "notice", "text": "it used a key", "beside": "exe_tide"}),
    );
    landed(&r, notify, "it used a key").await;
    assert!(!found(&r, notify, "it used a key").silent() && now("three of five charted"));
    r.stop();
}
