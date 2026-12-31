//! The one post that leaves a conversation (`courier/aside.rs`): a task's report that asks nothing goes to the notify
//! channel, only while that is the owner's alone, is never lost on the way, and takes his reply there and nobody else's.

use serde_json::{json, Value};
use theseus_core::provider::Scripted;
use theseus_sim::fake_discord::{FakeDiscord, Guild, Msg, Overwrite, Role, Seen, Typed};

use super::{bindings, carries, guild, landed, rig_in, rig_with, until, up, NAME};
use super::{Rig, ANA, ANA_DM, BEN, LAB, REEL};
use crate::tests_default_forum::{tune, OPS};
use crate::tests_gateway::missed::killed;
use crate::tests_gateway::CY;
use crate::tests_task_threads::{model, start, ASK, REEF};

pub(super) fn post(r: &Rig, channel: Option<u64>, body: Value) {
    let target = match channel {
        None => format!("discord:dm:{ANA}"),
        Some(c) => format!("discord:channel:{c}"),
    };
    r.core.outbox.post("", "", &target, body).unwrap();
}

/// A report as the core writes it; `informs`: with the mark of one that asks nothing.
pub(super) fn report(title: &str, outcome: &str, informs: bool) -> Value {
    let mut b = json!({"kind": "report", "task": format!("ses_{title}"), "short": "abc123", "title": title,
        "execution_id": format!("exe_{title}"), "outcome": outcome, "text": format!("words of {title}"),
        "spent_usd": 0.1, "limit_usd": 1.0, "turns": 1, "elapsed_ms": 5});
    if informs {
        b["announce"] = true.into();
    }
    b
}

/// `#lab` is the notify channel, on `guild`.
pub(super) async fn lab_rig(guild: Guild) -> Rig {
    let r = rig_with(guild, &bindings(true, "notify = true\n"), |_| {}).await;
    connected(&r, 1).await;
    r
}

/// The bot knows itself, for the `n`th time: before that nothing is shown to be his alone.
pub(super) async fn connected(r: &Rig, n: usize) {
    until(r, "the connection is up", || {
        r.ledger("discord.ready").len() >= n
    })
    .await;
}

/// `#lab` seen by ana and the bot alone.
pub(super) fn closed_lab() -> Guild {
    let mut g = guild(false);
    let lab = g.channels.iter_mut().find(|c| c.id == LAB).unwrap();
    lab.overwrites.retain(|o| o.id != BEN && o.id != CY);
    g
}

/// `user` may view `#lab` or not; no event tells the bot.
pub(super) fn lets_in(r: &Rig, user: u64, yes: bool) {
    let allow = if yes { 1024 } else { 0 };
    assert!(r.fake.put_overwrite(
        LAB,
        Overwrite {
            id: user,
            kind: 1,
            allow,
            deny: 0
        }
    ));
}

pub(super) fn seen(r: &Rig, method: &str, outcome: &str) -> Vec<Seen> {
    let all = r.fake.seen().into_iter();
    all.filter(|s| s.method == method && s.outcome == outcome)
        .collect()
}

/// KEY: from his DM and his private channel the report that asks nothing goes to the notify channel, with no control on
/// it. A run that ended well and needs him, a failure, a stop and every other line stay; a shared channel keeps all.
#[tokio::test]
async fn only_a_report_that_asks_nothing_leaves_a_private_place() {
    let r = super::rig().await;
    let notify = up(&r).await;
    for (place, at, tag) in [(None, ANA_DM, "dm"), (Some(REEL), REEL, "reel")] {
        post(&r, place, report(&format!("{tag}-asks"), "complete", false));
        post(&r, place, report(&format!("{tag}-failed"), "failed", false));
        post(
            &r,
            place,
            report(&format!("{tag}-ended"), "cancelled", false),
        );
        let line = format!("{tag} an item is done");
        post(
            &r,
            place,
            json!({"kind": "notice", "text": line, "announce": true, "pursuit": "exe_x", "buttons": ["stop"]}),
        );
        post(&r, place, report(&format!("{tag}-moves"), "complete", true));
        landed(&r, notify, &format!("words of {tag}-moves")).await;
        for stays in ["asks", "failed", "ended"] {
            landed(&r, at, &format!("words of {tag}-{stays}")).await;
        }
        landed(&r, at, &line).await;
        assert!(!carries(&r, at, &format!("{tag}-moves")));
    }
    post(&r, Some(OPS), report("ops-moves", "complete", true));
    landed(&r, OPS, "words of ops-moves").await;
    let there = r.posted(notify);
    assert_eq!(there.len(), 2, "{there:#?}");
    assert!(there.iter().all(|m| m.buttons.is_empty()), "{there:#?}");
    // Under a nonce of its own: Discord could answer the DM's, were it refused later, with the message that is here.
    let own = crate::nonce("report:ses_dm-moves");
    assert!(there
        .iter()
        .all(|m| m.nonce.as_deref() != Some(own.as_str())));
    r.stop();
}

/// KEY: who can view the channel is read for each report, whatever was so a moment ago: another who can view it, or
/// members that cannot be read, keep it in his DM.
#[tokio::test]
async fn a_report_goes_only_where_he_alone_is_shown_to_read() {
    let mut g = closed_lab();
    let r = lab_rig(g.clone()).await;
    let told = async |title: &str, at: u64| {
        post(&r, None, report(title, "complete", true));
        landed(&r, at, &format!("words of {title}")).await;
        assert_eq!(carries(&r, LAB, title), at == LAB, "{title}");
    };
    told("alone", LAB).await;
    lets_in(&r, BEN, true);
    told("watched", ANA_DM).await;
    lets_in(&r, BEN, false);
    told("alone-again", LAB).await;
    // A role that sees everything: who has it is read of the members.
    g.roles.push(Role {
        id: 700,
        name: "keepers".into(),
        permissions: 1 << 3,
    });
    r.fake.set_guild(g.clone());
    told("nobody-has-it", LAB).await;
    r.fake.refuse_members(true);
    told("unread", ANA_DM).await;
    r.fake.refuse_members(false);
    let ben = g.members.iter_mut().find(|m| m.id == BEN).unwrap();
    ben.roles.push(700);
    r.fake.set_guild(g);
    told("ben-has-it", ANA_DM).await;
    r.stop();
}

/// The report's delivery is on the record, which is what a reply and a start go by: a kill before that sends it again.
pub(super) async fn settled(r: &Rig) {
    let done = |a: &theseus_kernel::Action| {
        theseus_core::outbox::kind_of(a) == "report"
            && a.state == theseus_kernel::ActionState::Succeeded
    };
    until(r, "the report settled", || {
        r.core.kernel.outbox_actions().unwrap().iter().any(done)
    })
    .await;
}

pub(super) async fn restarted(
    r: Rig,
    lab: &str,
    notify: &str,
    parent: Vec<Scripted>,
    away: impl FnOnce(&FakeDiscord),
) -> Rig {
    let (dir, fake) = (killed(r.dir.path()), r.fake.clone());
    r.stop();
    for _ in 0..2000 {
        if fake.gateway_state().is_some_and(|g| !g.connected) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    away(&fake);
    Rig::start_seeded_in(
        dir,
        fake,
        |_, _| model(parent, vec![]),
        &bindings(true, lab),
        &[format!("channel:{OPS}"), format!("channel:{REEL}")],
        |c| {
            tune(c);
            c.discord.notify_channel = notify.into();
        },
        |_| {},
    )
    .await
}

/// KEY: one write can be two requests, and the channel is read before each: opened between them, it does not get the
/// second, and his DM has the whole report.
#[tokio::test]
async fn a_channel_opened_between_two_requests_does_not_get_the_second() {
    let r = lab_rig(closed_lab()).await;
    post(&r, None, report("reef", "complete", true));
    landed(&r, LAB, "words of reef").await;
    settled(&r).await;
    // After a start the message is made again under its nonce, and Discord answers with the first, to be edited.
    let r = restarted(r, "notify = true\n", "", vec![], |_| {}).await;
    connected(&r, 2).await;
    r.fake.hold_writes_containing(Some("words of reef"));
    let mut again = report("reef", "complete", true);
    again["text"] = "words of the lighthouse".into();
    post(&r, None, again);
    until(&r, "the create is under way", || {
        seen(&r, "POST", "held").len() == 1
    })
    .await;
    lets_in(&r, BEN, true);
    r.fake.hold_writes_containing(None);
    landed(&r, ANA_DM, "words of the lighthouse").await;
    let any = |m: &Msg| m.versions.iter().any(|v| v.contains("lighthouse"));
    assert!(!r.posted(LAB).iter().any(any), "{:#?}", r.posted(LAB));
    r.stop();
}

/// KEY: refused at once, or refused after an outage in which a send may have landed, the report is in his DM, once.
#[tokio::test]
async fn a_refused_report_is_in_his_dm_once() {
    let r = super::rig().await;
    let notify = up(&r).await;
    r.fake.fail_creates_in(notify, Some(403));
    post(&r, None, report("refused", "complete", true));
    landed(&r, ANA_DM, "words of refused").await;
    r.fake.fail_creates_in(notify, Some(503));
    post(&r, None, report("wrecked", "complete", true));
    let at = format!("/channels/{notify}/messages");
    let there = |r: &Rig| {
        let all = seen(r, "POST", "failed").into_iter();
        all.filter(|s| s.path == at).collect::<Vec<_>>()
    };
    until(&r, "it met the outage", || there(&r).len() >= 2).await;
    // The DM does not wait for it.
    post(&r, None, json!({"kind": "notice", "text": "meanwhile"}));
    landed(&r, ANA_DM, "meanwhile").await;
    r.fake.fail_creates_in(notify, Some(403));
    landed(&r, ANA_DM, "words of wrecked").await;
    for title in ["refused", "wrecked"] {
        let words = format!("words of {title}");
        let dm = r.posted(ANA_DM);
        let n = dm.iter().filter(|m| m.content.contains(&words)).count();
        assert_eq!(n, 1, "{title}");
    }
    r.stop();
}

pub(super) fn typed<'a>(user: (u64, &'static str), channel: u64, content: &'a str) -> Typed<'a> {
    Typed {
        user: user.0,
        name: user.1,
        channel: Some(channel),
        content,
        file: None,
    }
}

/// Everything the conversation of ana's DM holds, as the store has it.
pub(super) fn dm_holds(r: &Rig, words: &str) -> bool {
    let s = r.core.outbox.place_session(&format!("dm:{ANA}"));
    let nodes = r.core.store.transcript(&s.unwrap().unwrap()).unwrap();
    let has = |n: &theseus_core::node::Node| serde_json::to_string(n).unwrap().contains(words);
    nodes.iter().any(|(_, n)| has(&n.node()))
}

/// A task started in his DM, whose report is in the notify channel: that message's id.
pub(super) async fn reported(
    guild: Guild,
    binds: &str,
    name: &str,
    parent: &[&str],
) -> (Rig, u64, String) {
    let mut script = vec![start(&[REEF]), Scripted::text("Started.")];
    script.extend(parent.iter().map(|t| Scripted::text(t)));
    let r = rig_in(
        guild,
        script,
        |_| vec![(REEF, vec![Scripted::text("Reef charted.")])],
        binds,
        |_| {},
        |c| c.discord.notify_channel = name.into(),
    )
    .await;
    let notify = match name {
        "" => LAB,
        _ => up(&r).await,
    };
    let key = format!("discord.heard.{notify}");
    until(&r, "the notify channel is followed", || {
        r.core.store.get_meta::<Value>(&key).unwrap().is_some()
    })
    .await;
    r.say((ANA, "ana"), None, ASK);
    landed(&r, ANA_DM, "Started.").await;
    landed(&r, notify, "Reef charted.").await;
    assert!(!carries(&r, ANA_DM, "Reef charted."));
    settled(&r).await;
    let mut all = r.posted(notify).into_iter();
    let report = all.find(|m| m.content.contains("Reef charted.")).unwrap();
    (r, notify, report.id)
}

/// KEY: his reply to the report reaches the conversation that started the task, which answers in his DM; what is no
/// reply gets the channel's own line.
#[tokio::test]
async fn his_reply_reaches_the_conversation_of_the_task() {
    let heard = ["Heard you about the reef."];
    let (r, notify, report) = reported(guild(false), &bindings(true, ""), NAME, &heard).await;
    r.say((ANA, "ana"), Some(notify), "just chatter");
    landed(&r, notify, "carries your announcements").await;
    let t = typed((ANA, "ana"), notify, "what of the reef?");
    r.fake.say_reply(&t, &report).unwrap();
    landed(&r, ANA_DM, "Heard you about the reef.").await;
    assert!(dm_holds(&r, "what of the reef?") && !dm_holds(&r, "just chatter"));
    r.stop();
}

/// KEY: another who may write in the channel replies to the report: it is an ordinary message there, and his
/// conversation never hears it.
#[tokio::test]
async fn nobody_elses_reply_reaches_it() {
    let binds = bindings(true, "notify = true\n");
    let (r, lab, report) = reported(closed_lab(), &binds, "", &["An answer to somebody."]).await;
    let t = typed((CY, "cy"), lab, "a stranger's words");
    r.fake.say_reply(&t, &report).unwrap();
    landed(&r, lab, "An answer to somebody.").await;
    assert!(!dm_holds(&r, "a stranger's words"));
    r.stop();
}

/// KEY: he replies while the daemon is down: heard after the start, once. What else was written there is not.
#[tokio::test]
async fn his_reply_while_the_daemon_is_down_is_heard_once() {
    let (r, notify, report) = reported(guild(false), &bindings(true, ""), NAME, &[]).await;
    let parent = vec![Scripted::text("Heard you about the reef.")];
    let r = restarted(r, "", NAME, parent, |f| {
        let say = |user, words, to: Option<&str>| {
            f.say_unheard(&typed(user, notify, words), to, false, 0);
        };
        say((ANA, "ana"), "just chatter", None);
        say((CY, "cy"), "a stranger's words", Some(&report));
        say((ANA, "ana"), "what of the reef?", Some(&report));
    })
    .await;
    landed(&r, ANA_DM, "Heard you about the reef.").await;
    assert!(dm_holds(&r, "what of the reef?"));
    assert!(!dm_holds(&r, "just chatter") && !dm_holds(&r, "a stranger's words"));
    assert!(!carries(&r, notify, "carries your announcements"));
    let r = restarted(r, "", NAME, vec![Scripted::text("Once more.")], |_| {}).await;
    assert_eq!(up(&r).await, notify);
    r.say((ANA, "ana"), None, "and now?");
    landed(&r, ANA_DM, "Once more.").await;
    r.stop();
}
