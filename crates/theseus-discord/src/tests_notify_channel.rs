//! The announcement channel made by itself (issue 122), end to end: the forum's
//! rig (a trusted guild, ana its one owner, `#lab` and `#reel` private, `#ops`
//! shared) with `[discord] notify_channel` on, as the config has it by default.

use serde_json::{json, Value};
use theseus_sim::fake_discord::{Overwrite, BOT_ID, DEFAULT_GUILD};

use crate::runtime::default_forum::{BOT_BITS, OWNER_BITS};
use crate::tests_default_forum::{bindings, dm_lines, guild, rig_in, REEL};
use crate::tests_gateway::{Rig, ANA, ANA_DM, BEN, LAB};
use crate::tests_task_threads::until;

mod beside;
mod readers;
mod reports;
mod review;

const NAME: &str = "theseus-notify";

/// The forum's rig with the announcement channel on, `binds` the file, `g` the
/// guild, and `setup` the stand-in's before the start.
async fn rig_with(
    g: theseus_sim::fake_discord::Guild,
    binds: &str,
    setup: impl FnOnce(&theseus_sim::fake_discord::FakeDiscord),
) -> Rig {
    rig_in(
        g,
        vec![],
        |_| vec![],
        binds,
        setup,
        |c| {
            c.discord.notify_channel = NAME.into();
        },
    )
    .await
}

async fn rig() -> Rig {
    rig_with(guild(false), &bindings(true, ""), |_| {}).await
}

/// The channel's id, from its META record.
fn record(r: &Rig) -> Option<u64> {
    let v: Option<Value> = r
        .core
        .store
        .get_meta("discord.notify_channel")
        .ok()
        .flatten();
    v?["channel"].as_u64()
}

/// The channels named `theseus-notify` the bot made.
fn made(r: &Rig) -> Vec<theseus_sim::fake_discord::FakeChannel> {
    r.fake
        .made_channels()
        .into_iter()
        .filter(|c| c.kind == 0 && c.name == NAME)
        .collect()
}

/// The channel stands: recorded, and the binding's state holds it.
async fn up(r: &Rig) -> u64 {
    until(r, "the announcement channel stands", || {
        record(r).is_some_and(|c| {
            crate::runtime::task_home::daemon_for_tests(&r.core)
                .is_some_and(|s| s.task_posts.notify.is_it(c))
        })
    })
    .await;
    record(r).unwrap()
}

/// One operator post, as the core stages it.
fn stage(r: &Rig, body: Value) {
    let (a, frame) = r.core.outbox.stage_to_operator(None, body).unwrap();
    r.core.store.append(&frame).unwrap();
    r.core.outbox.posted(&a);
}

fn carries(r: &Rig, channel: u64, text: &str) -> bool {
    r.posted(channel)
        .iter()
        .any(|m| m.versions[0].contains(text))
}

async fn landed(r: &Rig, channel: u64, text: &str) {
    until(r, &format!("{text:?} in {channel}"), || {
        carries(r, channel, text)
    })
    .await;
}

/// The digest and a needs-you ask, staged: the one announces, the other asks.
fn stage_pair(r: &Rig, digest: &str, ask: &str) {
    stage(r, json!({"kind": "digest", "text": digest, "id": digest}));
    stage(
        r,
        json!({"kind": "needs_you", "text": ask, "prompt": ask, "question": "q1"}),
    );
}

/// Made once, private (`@everyone` denied, the owner and the bot let in), and
/// the announcements go there while the ask stays in the DM. A start on the
/// same store finds it by its record; a record of another guild (a server
/// move) is never used.
#[tokio::test]
async fn the_channel_is_made_once_private_and_takes_the_announcements() {
    let r = rig().await;
    let notify = up(&r).await;
    assert_eq!(made(&r).len(), 1, "{:#?}", made(&r));
    let c = &made(&r)[0];
    assert_eq!(c.id, notify);
    let of = |id: u64| c.overwrites.iter().find(|o| o.id == id).unwrap();
    assert_eq!(c.overwrites.len(), 3, "everyone, the owner, the bot");
    assert_eq!((of(DEFAULT_GUILD).kind, of(DEFAULT_GUILD).deny), (0, 1024));
    assert_eq!(of(ANA).allow, OWNER_BITS);
    assert_eq!(of(BOT_ID).allow, BOT_BITS);
    stage_pair(&r, "digest: the pier held", "needs-you: which buoy?");
    landed(&r, notify, "digest: the pier held").await;
    landed(&r, ANA_DM, "which buoy?").await;
    assert!(!carries(&r, ANA_DM, "digest: the pier held"));
    assert!(!carries(&r, notify, "which buoy?"));
    // A start on the same store finds it by its record, and makes none.
    let guild_id = DEFAULT_GUILD.to_string();
    let again = crate::runtime::shared_for_tests(&r.core);
    again.set_bot_id_for_tests(BOT_ID);
    assert_eq!(
        again.look_for_notify_channel(&guild_id, NAME).await,
        Some(notify)
    );
    // The old guild's record is not this guild's: found again by name here.
    r.core
        .store
        .put_meta(
            "discord.notify_channel",
            &json!({"guild": "100000000000000009", "channel": 7, "wanted": NAME}),
        )
        .unwrap();
    let third = crate::runtime::shared_for_tests(&r.core);
    third.set_bot_id_for_tests(BOT_ID);
    assert_eq!(
        third.look_for_notify_channel(&guild_id, NAME).await,
        Some(notify)
    );
    assert_eq!(made(&r).len(), 1, "no second channel");
    r.stop();
}

/// A channel the bindings mark `notify = true` wins: none is made, and the
/// announcements go there. `notify here` said in another private place wins
/// over the made channel.
#[tokio::test]
async fn the_files_channel_or_notify_here_wins_over_the_made_one() {
    let file = rig_with(guild(false), &bindings(true, "notify = true\n"), |_| {}).await;
    stage(
        &file,
        json!({"kind": "digest", "text": "digest: to the file's", "id": "d1"}),
    );
    landed(&file, LAB, "digest: to the file's").await;
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(made(&file).is_empty(), "none made: {:#?}", made(&file));
    assert_eq!(record(&file), None);
    file.stop();

    let r = rig().await;
    let notify = up(&r).await;
    r.say((ANA, "ana"), Some(REEL), "notify here");
    until(&r, "the word is kept", || {
        r.shared_notify_said() == Some(REEL)
    })
    .await;
    stage(
        &r,
        json!({"kind": "digest", "text": "digest: to reel", "id": "d2"}),
    );
    landed(&r, REEL, "digest: to reel").await;
    assert!(!carries(&r, notify, "digest: to reel"));
    r.stop();
}

/// A server move left `notify here`'s place behind: a channel this daemon does
/// not bind now. It is passed over, never written to, and the made channel
/// takes the announcements; `notify where` says so.
#[tokio::test]
async fn a_notify_here_left_behind_by_a_server_move_is_passed_over() {
    const OLD: u64 = 900_000_000_000_000_031;
    let r = rig_with(
        guild(false).private_channel(OLD, "old-notify", &[ANA]),
        &bindings(true, ""),
        |_| {},
    )
    .await;
    r.core
        .store
        .put_meta("discord.notify_place", &OLD.to_string())
        .unwrap();
    let notify = up(&r).await;
    stage(
        &r,
        json!({"kind": "digest", "text": "digest: after the move", "id": "d3"}),
    );
    landed(&r, notify, "digest: after the move").await;
    assert!(r.posted(OLD).is_empty(), "nothing in the place left behind");
    r.say((ANA, "ana"), None, "notify where");
    landed(&r, ANA_DM, "passed over").await;
    let said = r
        .posted(ANA_DM)
        .into_iter()
        .find(|m| m.content.contains("passed over"))
        .unwrap();
    assert!(
        said.content.contains(&format!("<#{notify}>")),
        "{}",
        said.content
    );
    r.stop();
}

/// A bot that may not make channels: one quiet line to the owner, no record,
/// and the announcements keep the DM.
#[tokio::test]
async fn a_refused_channel_is_one_line_and_the_dm_keeps_the_announcements() {
    let r = rig_with(guild(false), &bindings(true, ""), |f| {
        f.refuse_channels(true)
    })
    .await;
    until(&r, "the owner's line", || {
        dm_lines(&r, "announcement channel") == 1
    })
    .await;
    stage(
        &r,
        json!({"kind": "digest", "text": "digest: kept in the DM", "id": "d4"}),
    );
    landed(&r, ANA_DM, "digest: kept in the DM").await;
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(dm_lines(&r, "announcement channel"), 1, "said once");
    assert_eq!(record(&r), None);
    assert!(made(&r).is_empty());
    r.stop();
}

/// A channel of that name that others can view (here: ben is let in) is said
/// once, in health and to the owner, and nothing is posted there; one only the
/// owner and the bot can view is found and used, and none is made.
#[tokio::test]
async fn a_found_channel_others_can_view_is_said_and_not_used() {
    const OPEN: u64 = 900_000_000_000_000_032;
    let r = rig_with(
        guild(false).private_channel(OPEN, NAME, &[ANA, BEN]),
        &bindings(true, ""),
        |_| {},
    )
    .await;
    until(&r, "the owner's line", || {
        dm_lines(&r, "can be viewed by others") == 1
    })
    .await;
    let health = r.ledger("discord.error");
    assert!(
        health.iter().any(|d| d["op"] == "notify channel"
            && d["error"]
                .as_str()
                .is_some_and(|e| e.contains(&OPEN.to_string()))),
        "{health:#?}"
    );
    stage(
        &r,
        json!({"kind": "digest", "text": "digest: not in the open", "id": "d5"}),
    );
    landed(&r, ANA_DM, "digest: not in the open").await;
    assert!(
        r.posted(OPEN).is_empty(),
        "nothing posted where others can view"
    );
    assert!(made(&r).is_empty(), "no second channel of the name");
    assert_eq!(record(&r), None);
    r.stop();

    const MINE: u64 = 900_000_000_000_000_033;
    let r = rig_with(
        guild(false).private_channel(MINE, NAME, &[ANA]),
        &bindings(true, ""),
        |_| {},
    )
    .await;
    assert_eq!(up(&r).await, MINE, "found by its name");
    assert!(made(&r).is_empty());
    r.stop();
}

/// The channel is heard as the owner's DM place: a message there starts
/// nothing and is answered with one quiet line; `notify where` said there
/// names it; ben, who is not an owner, is not heard.
#[tokio::test]
async fn a_message_in_the_channel_starts_nothing_and_notify_works_there() {
    let r = rig().await;
    let notify = up(&r).await;
    r.say((ANA, "ana"), Some(notify), "what's new?");
    landed(&r, notify, "carries your announcements").await;
    r.say((ANA, "ana"), Some(notify), "notify where");
    landed(&r, notify, "the channel made for them").await;
    r.say((BEN, "ben"), Some(notify), "notify off");
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    assert_eq!(r.shared_notify_said(), None);
    assert!(
        !carries(&r, notify, "go to your DM again"),
        "ben is not heard"
    );
    r.stop();
}

/// The channel refuses a write for good (it was deleted, or the bot lost its
/// rights there): the announcement goes to the owner's DM once instead of
/// being lost.
#[tokio::test]
async fn an_announcement_the_channel_refuses_goes_to_the_dm() {
    let r = rig().await;
    let notify = up(&r).await;
    r.fake.fail_creates_in(notify, Some(403));
    stage(
        &r,
        json!({"kind": "digest", "text": "digest: rescued", "id": "d6"}),
    );
    landed(&r, ANA_DM, "digest: rescued").await;
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let n = r
        .posted(ANA_DM)
        .iter()
        .filter(|m| m.versions[0].contains("digest: rescued"))
        .count();
    assert_eq!(n, 1, "once");
    assert!(!carries(&r, notify, "digest: rescued"));
    r.stop();
}

/// A digest longer than one Discord message holds: its lines, and the text.
fn long_digest() -> (Vec<String>, String) {
    let lines: Vec<String> = (0..70)
        .map(|i| format!("- buoy {i:02}: relit at dusk, its log read and its chain sound ⚓"))
        .collect();
    let text = lines.join("\n");
    assert!(text.encode_utf16().count() > 4_000);
    (lines, text)
}

/// Its lines as `channel`'s messages carry them, each message one Discord takes.
fn digest_lines(r: &Rig, channel: u64) -> Vec<String> {
    let parts: Vec<_> = r
        .posted(channel)
        .into_iter()
        .filter(|m| m.content.contains("- buoy "))
        .collect();
    for m in &parts {
        let n = m.content.encode_utf16().count();
        assert!(
            n <= 2_000,
            "Discord refuses a message of {n}: {}",
            m.content
        );
    }
    parts
        .iter()
        .flat_map(|m| m.content.lines().map(str::to_string))
        .collect()
}

/// A digest of a full hour is longer than one message holds. Sent whole,
/// Discord refused it, and it fell to the owner's DM: it is as many messages
/// as it needs, in the notify place, in order, and nothing of it is in the DM.
#[tokio::test]
async fn a_digest_longer_than_a_message_stays_in_the_channel_in_parts() {
    let r = rig().await;
    let notify = up(&r).await;
    let (lines, text) = long_digest();
    stage(&r, json!({"kind": "digest", "text": text, "id": "long"}));
    landed(&r, notify, "- buoy 69").await;
    assert_eq!(digest_lines(&r, notify), lines);
    assert!(!carries(&r, ANA_DM, "- buoy "));
    r.stop();
}

/// The same where the channel refuses it for good: all of it goes to the DM,
/// once and in order, its later parts with the first.
#[tokio::test]
async fn a_long_digest_the_channel_refuses_goes_to_the_dm_whole() {
    let r = rig().await;
    let notify = up(&r).await;
    r.fake.fail_creates_in(notify, Some(403));
    let (lines, text) = long_digest();
    stage(&r, json!({"kind": "digest", "text": text, "id": "long"}));
    landed(&r, ANA_DM, "- buoy 69").await;
    assert_eq!(digest_lines(&r, ANA_DM), lines);
    assert!(!carries(&r, notify, "- buoy "));
    r.stop();
}

/// The channel refuses it, and the DM is away after its first part: tried again, the rest goes on
/// in the DM. The refused channel was asked for it once more, and the rest was lost.
#[tokio::test]
async fn a_long_digest_that_fell_to_the_dm_goes_on_there_after_an_outage() {
    let r = rig().await;
    let notify = up(&r).await;
    r.fake.fail_creates_in(notify, Some(403));
    // The first part's answer is held until the DM refuses what comes after it.
    r.fake.hold_writes_containing(Some("- buoy 00"));
    let (lines, text) = long_digest();
    stage(&r, json!({"kind": "digest", "text": text, "id": "long"}));
    landed(&r, ANA_DM, "- buoy 00").await;
    r.fake.fail_creates_in(ANA_DM, Some(503));
    r.fake.hold_writes_containing(None);
    until(&r, "a later part refused by the DM", || {
        let dm = format!("/channels/{ANA_DM}/");
        r.fake
            .seen()
            .iter()
            .any(|s| s.method == "POST" && s.path.contains(&dm) && s.outcome == "failed")
    })
    .await;
    assert!(!carries(&r, ANA_DM, "- buoy 69"));
    r.fake.fail_creates_in(ANA_DM, None);
    landed(&r, ANA_DM, "- buoy 69").await;
    assert_eq!(digest_lines(&r, ANA_DM), lines, "all of it, once");
    assert!(!carries(&r, notify, "- buoy "));
    r.stop();
}

/// The standing channel as a CHANNEL_UPDATE carries it, with `extra` let in.
fn channel_update(r: &Rig, id: u64, extra: &[u64]) {
    let mut over = vec![
        json!({"id": DEFAULT_GUILD.to_string(), "type": 0, "allow": "0", "deny": "1024"}),
        json!({"id": ANA.to_string(), "type": 1, "allow": OWNER_BITS.to_string(), "deny": "0"}),
        json!({"id": BOT_ID.to_string(), "type": 1, "allow": BOT_BITS.to_string(), "deny": "0"}),
    ];
    for u in extra {
        over.push(json!({"id": u.to_string(), "type": 1, "allow": "1024", "deny": "0"}));
    }
    let d = json!({"id": id.to_string(), "type": 0, "guild_id": DEFAULT_GUILD.to_string(),
                   "name": NAME, "position": 0, "permission_overwrites": over});
    assert!(r.fake.gateway().unwrap().dispatch("CHANNEL_UPDATE", d));
}

/// Opened to someone else while it stands (review r1): it stands down at once,
/// said once, and the announcements go to the DM; hidden again, it is found and
/// takes them back.
#[tokio::test]
async fn a_channel_opened_while_it_stands_takes_no_more_announcements() {
    let r = rig().await;
    let notify = up(&r).await;
    // Ben is let in, as a person would in Discord's own client: the REST view and the event agree.
    let ben = |allow: u64| Overwrite {
        id: BEN,
        kind: 1,
        allow,
        deny: 0,
    };
    assert!(r.fake.put_overwrite(notify, ben(1024)));
    channel_update(&r, notify, &[BEN]);
    until(&r, "the owner's line", || {
        dm_lines(&r, "can be viewed by others") == 1
    })
    .await;
    let shared = crate::runtime::task_home::daemon_for_tests(&r.core).unwrap();
    assert!(!shared.task_posts.notify.is_it(notify), "stood down");
    stage(
        &r,
        json!({"kind": "digest", "text": "digest: while open", "id": "d7"}),
    );
    landed(&r, ANA_DM, "digest: while open").await;
    assert!(!carries(&r, notify, "digest: while open"));
    assert!(r.fake.put_overwrite(notify, ben(0)));
    channel_update(&r, notify, &[]);
    until(&r, "it stands again", || {
        shared.task_posts.notify.is_it(notify)
    })
    .await;
    stage(
        &r,
        json!({"kind": "digest", "text": "digest: hidden again", "id": "d8"}),
    );
    landed(&r, notify, "digest: hidden again").await;
    assert_eq!(made(&r).len(), 1);
    r.stop();
}

/// `notify here` said in the made channel names no place (review r1): the word
/// said from chat is cleared, so the made channel stays the default, checked at
/// each start, and a server move cannot leave it behind as a chosen place.
#[tokio::test]
async fn notify_here_in_the_made_channel_clears_the_word() {
    let r = rig().await;
    let notify = up(&r).await;
    r.say((ANA, "ana"), Some(REEL), "notify here");
    until(&r, "the word is kept", || {
        r.shared_notify_said() == Some(REEL)
    })
    .await;
    r.say((ANA, "ana"), Some(notify), "notify here");
    landed(&r, notify, "The announcements come here now").await;
    let word: Option<String> = r.core.store.get_meta("discord.notify_place").unwrap();
    assert_eq!(word, None, "cleared, not named");
    stage(
        &r,
        json!({"kind": "digest", "text": "digest: back here", "id": "d9"}),
    );
    landed(&r, notify, "digest: back here").await;
    assert!(!carries(&r, REEL, "digest: back here"));
    r.stop();
}

/// The bindings file stops trusting the guild while it runs (a server move
/// begins): the made channel stands down at once, its route to the DM place
/// goes, and the announcements keep the DM; nothing said there is heard.
#[tokio::test]
async fn a_live_change_of_the_trusted_guild_stands_the_channel_down() {
    let r = rig().await;
    let notify = up(&r).await;
    std::fs::write(r.dir.path().join("bindings.toml"), bindings(false, "")).unwrap();
    let shared = crate::runtime::task_home::daemon_for_tests(&r.core).unwrap();
    until(&r, "it stands down", || {
        !shared.task_posts.notify.is_it(notify)
    })
    .await;
    stage(
        &r,
        json!({"kind": "digest", "text": "digest: after the change", "id": "d10"}),
    );
    landed(&r, ANA_DM, "digest: after the change").await;
    assert!(!carries(&r, notify, "digest: after the change"));
    r.say((ANA, "ana"), Some(notify), "anyone there?");
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert!(
        !carries(&r, notify, "carries your announcements"),
        "not heard"
    );
    r.stop();
}

/// Build 306: the reminders of one question are one message in the notify place, written over; its end says so there too, and
/// another question's is another message.
#[tokio::test]
async fn a_questions_reminders_are_one_message_kept_up_to_date() {
    let r = rig().await;
    let notify = up(&r).await;
    let reminder = |q: &str, purpose: &str, text: &str, before: Option<&str>| {
        let body = json!({"kind": "notice", "text": text, "quiet": true, "announce": true,
            "purpose": purpose, "correlation_id": q, "waits": before});
        r.core
            .outbox
            .to_operator(None, body)
            .unwrap()
            .correlation_id
    };
    let now = |text: &str| r.posted(notify).iter().any(|m| m.content.contains(text));
    let first = reminder("act_a", "question_waiting", "⏳ waited 15 minutes", None);
    until(&r, "waited 15 minutes", || now("waited 15 minutes")).await;
    let second = reminder(
        "act_a",
        "question_waiting",
        "⏳ waited 30 minutes",
        Some(&first),
    );
    until(&r, "waited 30 minutes", || now("waited 30 minutes")).await;
    reminder(
        "act_b",
        "question_waiting",
        "⏳ another waited 15 minutes",
        None,
    );
    until(&r, "another waited", || now("another waited")).await;
    reminder(
        "act_a",
        "question_over",
        "-# No longer waiting",
        Some(&second),
    );
    until(&r, "No longer waiting", || now("No longer waiting")).await;
    let said: Vec<String> = (r.posted(notify).into_iter())
        .map(|m| m.content)
        .filter(|c| c.contains("waited") || c.contains("waiting"))
        .collect();
    assert_eq!(
        said,
        ["-# No longer waiting", "⏳ another waited 15 minutes"],
        "one each"
    );
    assert!(!r
        .posted(ANA_DM)
        .iter()
        .any(|m| m.content.contains("waited")));
    r.stop();
}

/// A notice that takes the place of an earlier one is a new message, and the earlier one goes once it is there: one question
/// whether something shall land stands in his DM, with the newest files. One that names a post that never was takes nothing away.
#[tokio::test]
async fn a_question_asked_anew_takes_the_older_ones_place() {
    let r = rig().await;
    let asks = |text: &str, old: Option<&str>| {
        let body = json!({"kind": "notice", "text": text, theseus_core::outbox::INSTEAD_KEY: old});
        let post = r.core.outbox.to_operator(None, body).unwrap();
        post.correlation_id
    };
    let said = || -> Vec<String> {
        let all = r.posted(ANA_DM).into_iter().map(|m| m.content);
        all.filter(|c| c.contains("Shall")).collect()
    };
    let first = asks("Shall this land? One file.", None);
    until(&r, "the first", || said().len() == 1).await;
    let second = asks("Shall this land? Two files.", Some(&first));
    until(&r, "the second alone", || {
        said() == ["Shall this land? Two files."]
    })
    .await;
    asks("Shall that land?", Some("act_none"));
    until(&r, "another", || said().len() == 2).await;
    asks("Shall this land? Three files.", Some(&second));
    until(&r, "the third in the second's place", || {
        said() == ["Shall that land?", "Shall this land? Three files."]
    })
    .await;
    r.stop();
}
