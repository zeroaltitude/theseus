//! What the closing review of the notify move found (2026-12-30): a report whose words ask, or tell of a failure, stays; his
//! private reply goes only where a read of Discord shows him alone; what is said of it goes to no DM but an owner's; and
//! nothing leaves for a channel that does not take his replies.

use serde_json::{json, Value};
use theseus_core::places::PlaceClass;
use theseus_core::provider::Scripted;
use theseus_core::session::SessionRecord;
use theseus_protocol::SessionKind;
use theseus_sim::fake_discord::{FakeChannel, Overwrite};

use super::beside::{found, line, told};
use super::reports::{closed_lab, connected, dm_holds, lets_in, post, restarted, settled, typed};
use super::review::started_by;
use super::{bindings, carries, guild, landed, rig_in, until, up, NAME};
use super::{Rig, ANA, ANA_DM, BEN, LAB, REEL};
use crate::tests_default_forum::OPS;
use crate::tests_gateway::CY;
use crate::tests_task_threads::{
    bound, gate, held, open_gate, start, task_session, threads, ASK, QUOTE, REEF,
};

/// The DM of ben, who is no owner.
const BEN_DM: u64 = BEN + 1;

/// The bindings with `#reel` as the notify channel, in a guild that is not trusted: a task has a thread of its own.
fn to_reel() -> String {
    let reel = format!("id = \"{REEL}\"\n");
    bindings(false, "").replace(&reel, &format!("{reel}notify = true\n"))
}

fn holds(r: &Rig, place: &str, words: &str) -> bool {
    let session = r.core.outbox.place_session(place).unwrap();
    session.is_some_and(|s| held(r, &s).iter().any(|b| b.contains(words)))
}

/// What stands in `channel`, the line that it is bound aside.
fn words_in(r: &Rig, channel: u64) -> Vec<String> {
    let all = r.posted(channel).into_iter().map(|m| m.content);
    all.filter(|c| !c.contains("is bound here")).collect()
}

/// A word of his in his DM, which has a conversation from then on.
pub(super) async fn greeted(r: &Rig) {
    r.say((ANA, "ana"), None, "good morning");
    landed(r, ANA_DM, "Good morning.").await;
}

fn reply(r: &Rig, channel: u64, to: &str, words: &str) {
    let t = typed((ANA, "ana"), channel, words);
    r.fake.say_reply(&t, to).unwrap();
}

/// KEY (blocker 1): the task's run ends well, and its last words ask him, or tell of work that failed: they are in his DM.
/// Words that only name an address, a question mark in it, leave.
#[tokio::test]
async fn words_that_ask_or_tell_of_a_failure_stay_in_his_dm() {
    for (words, stays) in [
        ("Merge [this](https://example.org/pull/17)?", true),
        ("Deployment failed. Sign in again and retry.", true),
        ("The chart is at https://example.org/chart?q=1 now.", false),
    ] {
        let r = rig_in(
            guild(false),
            vec![start(&[REEF]), Scripted::text("Started.")],
            |_| vec![(REEF, vec![Scripted::text(words)])],
            &bindings(true, ""),
            |_| {},
            |c| c.discord.notify_channel = NAME.into(),
        )
        .await;
        let notify = up(&r).await;
        connected(&r, 1).await;
        r.say((ANA, "ana"), None, ASK);
        let (at, not) = match stays {
            true => (ANA_DM, notify),
            false => (notify, ANA_DM),
        };
        landed(&r, at, words).await;
        assert!(!carries(&r, not, words), "{words}");
        r.stop();
    }
}

/// KEY (blocker 2): `#lab` is bound private and ben and cy read it. A task started there is over, and its report stood in
/// the notify channel: his reply to it is his DM's, and neither `#lab` nor its conversation has a word of it.
#[tokio::test]
async fn a_private_reply_never_enters_a_place_that_others_are_let_into() {
    let r = rig_in(
        guild(false),
        vec![
            Scripted::text("Good morning."),
            start(&[REEF]),
            Scripted::text("Started."),
            Scripted::text("Heard you about the reef."),
        ],
        |_| vec![(REEF, vec![Scripted::text("Reef charted.")])],
        &to_reel(),
        |_| {},
        |_| {},
    )
    .await;
    connected(&r, 1).await;
    greeted(&r).await;
    r.say((ANA, "ana"), Some(LAB), ASK);
    landed(&r, REEL, "Reef charted.").await;
    settled(&r).await;
    let report = found(&r, REEL, "Reef charted.").id;
    reply(&r, REEL, &report, "what of the reef?");
    landed(&r, ANA_DM, "Heard you about the reef.").await;
    landed(&r, ANA_DM, "not shown to be yours alone").await;
    assert!(dm_holds(&r, "what of the reef?"));
    assert!(!holds(&r, &format!("channel:{LAB}"), "what of the reef?"));
    assert!(!carries(&r, LAB, "Heard you"), "{:#?}", r.posted(LAB));
    r.stop();
}

/// KEY (blocker 2): a guest he let into a live task's own channel leaves its class private and reads what it answers. His
/// private reply does not steer that task.
#[tokio::test]
async fn a_private_reply_never_enters_a_task_a_guest_watches() {
    let long = json!({"brief": REEF, "expect": "long",
        "arrangement": {"pieces": [{"quote": QUOTE, "role": "objective"}]}});
    let r = rig_in(
        guild(false),
        vec![
            Scripted::tools("Starting.", &[("t_reef", "task_create", long)]),
            Scripted::text("Started."),
            Scripted::text("Taken in the DM."),
        ],
        |dir| vec![(REEF, vec![gate(dir), Scripted::text("Reef charted.")])],
        &bindings(true, "").replace("name = \"reel\"\n", "name = \"reel\"\nnotify = true\n"),
        |_| {},
        |c| c.discord.forum = false,
    )
    .await;
    connected(&r, 1).await;
    r.say((ANA, "ana"), None, ASK);
    let made = |r: &Rig| -> Vec<FakeChannel> {
        let all = r.fake.made_channels().into_iter();
        all.filter(|c| c.kind == 0 && !c.deleted).collect()
    };
    until(&r, "a channel for the task", || made(&r).len() == 1).await;
    let c = made(&r).remove(0).id;
    bound(&r, c).await;
    let link = format!("<#{c}>");
    landed(&r, REEL, &link).await;
    let begun = found(&r, REEL, &link).id;
    let task = task_session(&r);
    let has = |words: &str| held(&r, &task).iter().any(|b| b.contains(words));

    let id = r.core.kernel.tasks(None).unwrap()[0].id.clone();
    let guests = format!("discord.task_guests.{id}");
    r.core.store.put_meta(&guests, &vec![BEN]).unwrap();
    let sees = Overwrite {
        id: BEN,
        kind: 1,
        allow: 1024,
        deny: 0,
    };
    assert!(r.fake.put_overwrite(c, sees));
    let class = |r: &Rig| {
        let rule = &r.core.runner.place_rule;
        rule.class(&r.core.cfg, Some(&format!("discord:channel:{c}")))
    };
    assert_eq!(class(&r), PlaceClass::Private, "its class is only a word");
    reply(&r, REEL, &begun, "keep the wreck to yourself");
    landed(&r, ANA_DM, "Taken in the DM.").await;
    assert!(dm_holds(&r, "keep the wreck to yourself"));
    open_gate(&r);
    landed(&r, REEL, "Reef charted.").await;
    assert!(!has("keep the wreck to yourself"));
    assert!(!carries(&r, c, "Taken in the DM."));
    r.stop();
}

/// The bindings with `#lab` as the notify channel, and ben's DM the only one: ana, the owner, has none.
fn bens_dm() -> String {
    let binds = bindings(false, "notify = true\n");
    binds.replace(
        &format!("user = \"{ANA}\"\nname = \"ana\""),
        &format!("user = \"{BEN}\"\nname = \"ben\""),
    )
}

/// KEY (blocker 3): the owner has no DM bound and ben has. What is said of a reply that went elsewhere, or that no
/// conversation took, is said in the notify channel while he alone reads it. Once another reads it, only that there is
/// something to say. Ben's DM has none of it.
#[tokio::test]
async fn what_is_said_of_his_reply_goes_to_no_dm_but_an_owners() {
    let r = rig_in(
        closed_lab(),
        vec![
            start(&[REEF]),
            Scripted::text("Started."),
            Scripted::text("Heard you about the reef."),
        ],
        |_| vec![(REEF, vec![Scripted::text("Reef charted.")])],
        &bens_dm(),
        |_| {},
        |_| {},
    )
    .await;
    connected(&r, 1).await;
    r.say((ANA, "ana"), Some(REEL), ASK);
    landed(&r, LAB, "Reef charted.").await;
    settled(&r).await;
    let report = found(&r, LAB, "Reef charted.").id;
    // Its conversation answers where others read: the reply is the report's own place's.
    let shared = SessionRecord::new(SessionKind::Conversation, None);
    let sid = &shared.session_id;
    r.core.store.put_session(sid, &shared).unwrap();
    let ops = format!("channel:{OPS}");
    r.core.outbox.bind_place(&ops, sid).unwrap();
    started_by(&r, sid);
    reply(&r, LAB, &report, "what of the reef?");
    landed(&r, REEL, "Heard you about the reef.").await;
    landed(&r, LAB, "was answered in another conversation").await;
    // The conversation there is gone: the submission is refused.
    let reel = format!("channel:{REEL}");
    r.core.outbox.bind_place(&reel, "ses_gone").unwrap();
    reply(&r, LAB, &report, "and the wreck?");
    landed(&r, LAB, "got no answer").await;
    let before = r.posted(LAB).len();
    lets_in(&r, BEN, true);
    reply(&r, LAB, &report, "is it deep?");
    landed(&r, LAB, "something to tell the owner").await;
    let after = r.posted(LAB).split_off(before);
    let quiet = |m: &theseus_sim::fake_discord::Msg| {
        !["Reef", "ses_gone", "no answer"]
            .iter()
            .any(|w| m.content.contains(w))
    };
    assert!(after.iter().all(quiet), "{after:#?}");
    assert_eq!(words_in(&r, BEN_DM), Vec::<String>::new());
    r.stop();
}

/// KEY (blocker 3): the same of what a live task that took his reply waits for.
#[tokio::test]
async fn what_a_task_waits_for_is_told_in_no_dm_but_an_owners() {
    let r = rig_in(
        closed_lab(),
        vec![start(&[REEF]), Scripted::text("Started.")],
        |dir| vec![(REEF, vec![gate(dir), Scripted::text("Reef charted.")])],
        &bens_dm(),
        |_| {},
        |_| {},
    )
    .await;
    connected(&r, 1).await;
    r.say((ANA, "ana"), Some(REEL), ASK);
    let of = |r: &Rig| {
        let all = r.fake.threads().into_iter();
        all.filter(|t| t.parent == REEL).collect::<Vec<_>>()
    };
    until(&r, "a thread for the task", || !of(&r).is_empty()).await;
    let thread = of(&r).remove(0).id;
    bound(&r, thread).await;
    let link = format!("<#{thread}>");
    landed(&r, LAB, &link).await;
    let begun = found(&r, LAB, &link).id;
    let task = task_session(&r);
    let sum = theseus_core::named_sum::set(&r.core.store, &task, 1).unwrap();
    r.core.store.append(&sum).unwrap();
    open_gate(&r);
    until(&r, "it asks about the sum", || {
        let run = r.core.kernel.tasks(None).unwrap().remove(0);
        run.budget.question.is_some()
    })
    .await;
    reply(&r, LAB, &begun, "is this still going?");
    landed(&r, LAB, "I have your message").await;
    let words = "is this still going?";
    assert!(held(&r, &task).iter().any(|b| b.contains(words)));
    assert_eq!(words_in(&r, BEN_DM), Vec::<String>::new());
    r.stop();
}

/// KEY (blocker 4): he can view and type in the notify channel, and its `users` leave him out, so what he writes there is
/// refused: the report, a task's note and a change of his tasks stay whole in his DM. With him in `users` the report
/// leaves, and a reply to it, one from while the daemon was down too, reaches his conversation once.
#[tokio::test]
async fn nothing_leaves_for_a_channel_that_does_not_take_his_replies() {
    let it = json!({"title": "Count the oars", "owner": "owner", "parent": "inbox"});
    let again = json!({"brief": REEF,
        "arrangement": {"pieces": [{"quote": "chart it once more, all of it", "role": "objective"}]}});
    let with = bindings(true, "notify = true\n");
    let both =
        format!("[\"{ANA}\", \"{CY}\"]\nmention_only = false\nprivate = true\nnotify = true");
    assert!(with.contains(&both));
    let without = with.replace(&both, &both.replace(&format!("\"{ANA}\", "), ""));
    let r = rig_in(
        closed_lab(),
        vec![
            start(&[REEF]),
            Scripted::text("Started."),
            Scripted::tools("", &[("t_oars", "task_create", it)]),
            Scripted::text("It is on your list."),
            Scripted::tools("", &[("t_again", "task_create", again)]),
            Scripted::text("Started again."),
            Scripted::text("Heard you live."),
        ],
        |_| {
            let both = ["Reef charted.", "Reef charted twice."];
            vec![(REEF, both.map(Scripted::text).to_vec())]
        },
        &without,
        |_| {},
        |_| {},
    )
    .await;
    connected(&r, 1).await;
    r.say((ANA, "ana"), None, ASK);
    landed(&r, ANA_DM, "Reef charted.").await;
    post(&r, None, line("the pursuit began", true));
    landed(&r, ANA_DM, "the pursuit began").await;
    assert_eq!(found(&r, ANA_DM, "the pursuit began").buttons.len(), 2);
    r.say((ANA, "ana"), None, "put the oars on my list");
    until(&r, "the change is told", || told(&r, ANA_DM).is_some()).await;
    let whole = told(&r, ANA_DM).unwrap();
    let undo = |b: &theseus_sim::fake_discord::Button| b.custom_id.contains("undo:");
    assert!(whole.content.contains("Count the oars"), "{whole:#?}");
    assert!(whole.buttons.iter().any(undo), "{whole:#?}");
    assert_eq!(words_in(&r, LAB), Vec::<String>::new());

    std::fs::write(r.dir.path().join("bindings.toml"), &with).unwrap();
    let shared = crate::runtime::task_home::daemon_for_tests(&r.core).unwrap();
    until(&r, "he is heard there", || shared.is_heard(LAB)).await;
    let key = format!("discord.heard.{LAB}");
    until(&r, "the notify channel is followed", || {
        r.core.store.get_meta::<Value>(&key).unwrap().is_some()
    })
    .await;
    r.say((ANA, "ana"), None, "please chart it once more, all of it");
    landed(&r, LAB, "Reef charted twice.").await;
    until(&r, "its delivery is on the record", || {
        let all = r.core.kernel.outbox_actions().unwrap();
        let done = |a: &&theseus_kernel::Action| {
            theseus_core::outbox::kind_of(a) == "report"
                && a.state == theseus_kernel::ActionState::Succeeded
        };
        all.iter().filter(done).count() == 2
    })
    .await;
    let id = found(&r, LAB, "Reef charted twice.").id;
    reply(&r, LAB, &id, "the live reply");
    landed(&r, ANA_DM, "Heard you live.").await;
    let missed = vec![Scripted::text("Heard what I missed.")];
    let r = restarted(r, "notify = true\n", "", missed, |f| {
        let t = typed((ANA, "ana"), LAB, "the missed reply");
        f.say_unheard(&t, Some(&id), false, 0);
    })
    .await;
    landed(&r, ANA_DM, "Heard what I missed.").await;
    let dm = r.core.outbox.place_session(&format!("dm:{ANA}"));
    let all = held(&r, &dm.unwrap().unwrap());
    for words in ["the live reply", "the missed reply"] {
        // The harness quotes it in lines of its own.
        let his = |b: &&String| b.contains(words) && !b.contains("[The harness:");
        let n = all.iter().filter(his).count();
        assert_eq!(n, 1, "{words}: {all:#?}");
    }
    r.stop();
}

/// A task's own thread is read by the channel it is in, and only while that can be read.
#[tokio::test]
async fn a_thread_is_his_alone_while_its_channel_is() {
    let r = rig_in(
        closed_lab(),
        vec![start(&[REEF]), Scripted::text("Started.")],
        |dir| vec![(REEF, vec![gate(dir), Scripted::text("Reef charted.")])],
        &to_reel(),
        |_| {},
        |_| {},
    )
    .await;
    connected(&r, 1).await;
    r.say((ANA, "ana"), Some(LAB), ASK);
    until(&r, "a thread for the task", || !threads(&r).is_empty()).await;
    let thread = threads(&r).remove(0).id;
    bound(&r, thread).await;
    let shared = crate::runtime::task_home::daemon_for_tests(&r.core).unwrap();
    let alone = async |target: String| shared.is_his_alone(&target).await;
    let at = format!("discord:channel:{thread}");
    assert!(alone(at.clone()).await);
    assert!(alone(format!("discord:dm:{ANA}")).await);
    lets_in(&r, BEN, true);
    assert!(!alone(at.clone()).await, "ben reads its channel");
    r.fake.refuse_members(true);
    assert!(!alone(at.clone()).await, "who reads it is not known");
    r.fake.refuse_members(false);
    lets_in(&r, BEN, false);
    assert!(alone(at).await);
    for other in [
        format!("discord:dm:{BEN}"),
        format!("discord:channel:{OPS}"),
        "discord:channel:900000000000000999".into(),
        "discord:thread:reef".into(),
    ] {
        assert!(!alone(other.clone()).await, "{other}");
    }
    open_gate(&r);
    r.stop();
}
