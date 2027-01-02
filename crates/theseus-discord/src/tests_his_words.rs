//! What the owner writes into a channel from the web UI is posted there too (issue 361), through the binding: a real
//! core, the lane, and the stand-in for Discord's REST API.

use std::sync::Arc;

use theseus_core::approval::{Client, Surface};
use theseus_core::provider::Scripted;
use theseus_core::Core;
use theseus_sim::fake_discord::{FakeDiscord, Guild, Mode};

use super::tests_outbox::{
    bind, core_at, dm_only, pending, session, until, CHANNEL, DM, GUILD, USER,
};
use crate::rpc_client::RpcClient;

/// What he sends from a box that says that others read it.
async fn write(web: &RpcClient, sid: &str, input: &str) -> theseus_protocol::TurnSubmitResult {
    let p = theseus_protocol::TurnSubmitParams {
        session_id: Some(sid.into()),
        input: input.into(),
        via: Some(theseus_protocol::OTHERS_TOLD.into()),
        ..Default::default()
    };
    web.call(theseus_protocol::method::TURN_SUBMIT, p)
        .await
        .unwrap()
}

/// A server where the owner has a name of his own, a channel others read, and his web UI.
async fn rig(
    dir: &std::path::Path,
    fake: &Arc<FakeDiscord>,
    says: &[&str],
) -> (Arc<Core>, Arc<RpcClient>, String) {
    let mut guild =
        Guild::new(GUILD.parse().unwrap(), (USER, "zeroaltitude")).channel(CHANNEL, "general");
    guild.members[0].nick = Some("Cap*tain".into());
    fake.set_guild(guild);
    let core = core_at(
        dir,
        fake,
        says.iter().map(|t| Scripted::text(t)).collect(),
        |_| {},
    );
    let bindings = format!(
        "{}[[channel]]\nid = \"{CHANNEL}\"\nname = \"general\"\nusers = [\"{USER}\"]\nmention_only = false\n",
        dm_only()
    );
    bind(&core, dir, &bindings).await;
    let place = format!("channel:{CHANNEL}");
    let c = core.clone();
    until("the channel is bound", 10, || {
        c.outbox.place_session(&place).unwrap().is_some()
    })
    .await;
    let sid = core.outbox.place_session(&place).unwrap().unwrap();
    let web = RpcClient::connect(core.clone(), Client::new("web#1", Surface::Web)).0;
    (core, web, sid)
}

fn said(fake: &FakeDiscord, channel: u64) -> Vec<String> {
    let heads = |m: theseus_sim::fake_discord::Msg| m.content;
    fake.messages(channel).into_iter().map(heads).collect()
}

/// His words, masked and under his name there, then the answer; nothing of it in his DM; and a reading of it finds them
/// once, though Discord was away in between.
#[tokio::test]
async fn his_words_then_the_answer_once_each_through_an_outage() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let (core, web, sid) = rig(d.path(), &fake, &["High at six.", "In the DM."]).await;
    let c = core.clone();
    until("nothing waits", 10, || pending(&c) == 0).await;
    let before = said(&fake, CHANNEL).len();
    fake.set_mode(Mode::Down);
    let r = write(
        &web,
        &sid,
        "@everyone when is high water? fake-token-not-a-secret",
    )
    .await;
    assert_eq!(
        r.words_unseen, None,
        "it waits for Discord, and is no refusal"
    );
    fake.set_mode(Mode::Up);
    until("both delivered", 30, || pending(&c) == 0).await;
    let got = &said(&fake, CHANNEL)[before..];
    assert_eq!(got.len(), 2, "{got:?}");
    assert!(
        got[0].starts_with("**Captain**\n@everyone when is high water? "),
        "{}",
        got[0]
    );
    assert!(
        got[0].ends_with("\n-# from the web") && !got[0].contains("fake-token"),
        "{}",
        got[0]
    );
    assert!(got[1].starts_with("High at six."), "{}", got[1]);

    let dm = said(&fake, DM).len();
    write(&web, &session(&core), "only for you").await;
    until("the DM's answer", 10, || pending(&c) == 0).await;
    let got = &said(&fake, DM)[dm..];
    assert!(
        got.len() == 1 && got[0].starts_with("In the DM."),
        "{got:?}"
    );
}

/// Discord refuses the post: the turn goes on, and its result says that others there did not see his words.
#[tokio::test]
async fn a_refused_post_is_told_and_the_turn_goes_on() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let (_core, web, sid) = rig(d.path(), &fake, &["High at six."]).await;
    fake.fail_creates_in(CHANNEL, Some(403));
    let r = write(&web, &sid, "when is high water?").await;
    assert_eq!(
        (r.output.as_str(), r.words_unseen),
        ("High at six.", Some(true))
    );
}
