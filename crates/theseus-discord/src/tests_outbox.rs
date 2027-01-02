//! Durable delivery end to end, in process (theseus-q4v): a real core over a
//! scratch store, the binding, and a stand-in for Discord's REST API
//! (`theseus_sim::fake_discord`), with the gateway pointed at a port nothing
//! listens on. Turns come in over a protocol connection of their own, as a
//! CLI's would: the gateway, and so a Discord message, cannot be faked here.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use theseus_core::approval::{Client, Surface};
use theseus_core::config::discord::Category;
use theseus_core::policy::Posture;
use theseus_core::provider::{FakeProvider, Provider, Scripted};
use theseus_core::secrets::{Secret, SecretBoard};
use theseus_core::{Config, Core};
use theseus_protocol::{TurnSubmitParams, TurnSubmitResult};
use theseus_sim::fake_discord::{FakeDiscord, Mode, Msg};

use crate::rpc_client::RpcClient;

pub(super) const USER: u64 = 271_828_182_845_904_523;
/// The fake's DM channel with `USER`.
pub(super) const DM: u64 = USER + 1;
pub(super) const CHANNEL: u64 = 900_000_000_000_000_001;
pub(super) const GUILD: &str = "314159265358979323";

/// The DM shows a turn's steps open, a message a loop, as these tests read
/// them (issue 56: a place folds them unless it says `steps = "open"`).
pub(super) fn dm_only() -> String {
    format!("guild_id = \"{GUILD}\"\n[[dm]]\nuser = \"{USER}\"\nname = \"zeroaltitude\"\nsteps = \"open\"\n")
}

/// A core over `dir`, whose binding talks to `fake` and never to Discord.
pub(super) fn core_at(
    dir: &Path,
    fake: &FakeDiscord,
    script: Vec<Scripted>,
    tweak: impl FnOnce(&mut Config),
) -> Arc<Core> {
    let mut cfg = Config::example();
    // These scripts call `task_create` in a DM, which defers the tasks by default (theseus-rwpbg.3).
    cfg.tools.defer.always_loaded.push("tasks".into());
    // And `wake_at` and `http_fetch` in a shared channel, which since issue 137 loads neither by default (no place
    // has a standing set: the menu names them).
    cfg.tools.defer.always_loaded.push("reminders".into());
    cfg.tools.defer.always_loaded.push("web".into());
    cfg.discord.digest_at = vec![];
    cfg.discord.app_emojis = false;
    cfg.server.state_dir = dir.to_string_lossy().into_owned();
    let work = dir.join("work");
    std::fs::create_dir_all(&work).unwrap();
    cfg.tools.projects_dir = Some(work.to_string_lossy().into_owned());
    cfg.tools.roots = vec![];
    cfg.policy.enforcement = Posture::Approve;
    cfg.discord.rest_proxy = Some(fake.addr.clone());
    cfg.discord.gateway_proxy = Some("ws://127.0.0.1:9".into());
    cfg.discord.edit_interval_ms = 250;
    tweak(&mut cfg);
    let name = cfg.discord.token_secret.clone();
    let secrets = SecretBoard::new([name.clone()], Instant::now());
    secrets.publish(
        [(name, Ok(Secret::new("fake-token-not-a-secret".into())))].into(),
        "test",
    );
    let store = theseus_core::store::Store::open(&dir.join("store")).unwrap();
    let model: Arc<dyn Provider> = Arc::new(FakeProvider::scripted(script));
    let providers = [(cfg.model.provider.clone(), model)].into_iter().collect();
    Core::build(theseus_core::rpc::Parts {
        cfg,
        providers,
        store,
        secrets,
        startup_log: Arc::default(),
        telemetry: Some(theseus_core::telemetry::Telemetry::disabled()),
        scrubber: Arc::new(theseus_core::scrub::Scrubber::default()),
        launcher: Arc::new(theseus_core::toolrun::InlineLauncher),
        config_gate: theseus_core::config_gate::ConfigGate::file("test"),
        toollets: vec![],
        cpu_cores: None,
        ladder_writer: false,
    })
    .unwrap()
}

/// Start the binding on `core` with `bindings`, and wait for its places to
/// be bound. Returns a protocol connection of the test's own.
pub(super) async fn bind(core: &Arc<Core>, dir: &Path, bindings: &str) -> Arc<RpcClient> {
    let path = dir.join("bindings.toml");
    std::fs::write(&path, bindings).unwrap();
    open_at_bind(core);
    tokio::spawn(crate::run(core.clone(), core.cfg.discord.clone(), path));
    let t0 = Instant::now();
    while core
        .outbox
        .place_session(&format!("dm:{USER}"))
        .unwrap()
        .is_none()
    {
        assert!(
            t0.elapsed() < Duration::from_secs(10),
            "the DM place was never bound: {:?}",
            core.bindings.all()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    RpcClient::connect(core.clone(), Client::new("test", Surface::Cli)).0
}

/// These tests submit to a place's session by hand, before any message: the
/// places they bind open it at the bind (theseus-emqx; `runtime::succession`).
fn open_at_bind(core: &Arc<Core>) {
    crate::runtime::open_at_bind(core);
}

pub(super) async fn until(what: &str, secs: u64, f: impl Fn() -> bool) {
    let t0 = Instant::now();
    while !f() {
        assert!(
            t0.elapsed() < Duration::from_secs(secs),
            "timed out: {what}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

pub(super) fn session(core: &Core) -> String {
    core.outbox
        .place_session(&format!("dm:{USER}"))
        .unwrap()
        .unwrap()
}

pub(super) async fn ask(rpc: &RpcClient, sid: &str, input: &str) -> TurnSubmitResult {
    rpc.call(
        theseus_protocol::method::TURN_SUBMIT,
        TurnSubmitParams {
            surface: None,
            dir: None,
            carried: false,
            prompt: None,
            session_id: Some(sid.into()),
            input: input.into(),
            profile: None,
            provider: None,
            model: None,
            author: Some("test".into()),
            attachments: vec![],
            reply_to: None,
            opened_from: None,
            thread: None,
            speaking: None,
            in_reply_to: None,
            route_at_ms: None,
            deadline_secs: None,
            via: None,
            messages: vec![],
        },
    )
    .await
    .unwrap()
}

pub(super) fn pending(core: &Core) -> u64 {
    core.outbox.status("discord").pending
}

/// The kind and target of each unsettled post, for a count's message.
fn pending_kinds(core: &Core) -> Vec<(String, String)> {
    use theseus_core::outbox::{kind_of, target_of};
    core.kernel
        .outbox_actions()
        .unwrap()
        .iter()
        .filter(|a| !a.state.is_settled())
        .map(|a| (kind_of(a).to_string(), target_of(a).to_string()))
        .collect()
}

/// The id of the message the only settled `card` post made.
fn card_message_id(core: &Core) -> String {
    use theseus_core::outbox::kind_of;
    let cards: Vec<_> = core
        .kernel
        .outbox_actions()
        .unwrap()
        .into_iter()
        .filter(|a| kind_of(a) == "card")
        .collect();
    assert_eq!(cards.len(), 1, "one card post: {cards:?}");
    let d = cards[0].detail.as_ref().expect("the card's settle detail");
    d["messages"][0]["id"].as_str().expect("its message").into()
}

/// The DM's messages that are not the bind notice.
fn replies(fake: &FakeDiscord) -> Vec<Msg> {
    fake.messages(DM)
        .into_iter()
        .filter(|m| !m.content.starts_with("🔗 Theseus is bound here"))
        .collect()
}

/// Discord away during a turn: its reply waits in the outbox, and is posted
/// once, whole, when Discord is back; the stream's live edits were dropped,
/// never replayed.
#[tokio::test]
async fn a_reply_that_ends_while_discord_is_away_is_posted_once_when_it_is_back() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let core = core_at(
        d.path(),
        &fake,
        vec![Scripted::text("The answer is 42.")],
        |_| {},
    );
    let rpc = bind(&core, d.path(), &dm_only()).await;
    let f = fake.clone();
    until("the bind notice", 10, move || f.messages(DM).len() == 1).await;
    fake.set_mode(Mode::Down);
    let r = ask(&rpc, &session(&core), "what is the answer?").await;
    assert_eq!(r.output, "The answer is 42.");
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(
        replies(&fake).is_empty(),
        "nothing reached Discord while it was away"
    );
    assert_eq!(pending(&core), 1, "the reply waits in the outbox");
    fake.set_mode(Mode::Up);
    let c = core.clone();
    until("the reply is delivered", 20, move || pending(&c) == 0).await;
    let got = replies(&fake);
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(
        got[0].content.starts_with("The answer is 42.\n-# "),
        "{}",
        got[0].content
    );
    // One create for it, and its nonce is its key's.
    let key = format!("{}:L0:p0", r.turn_id);
    let creates: Vec<_> = fake
        .seen()
        .into_iter()
        .filter(|s| {
            s.outcome == "created" && s.nonce.as_deref() == Some(crate::nonce(&key).as_str())
        })
        .collect();
    assert_eq!(creates.len(), 1, "{creates:?}");
    let st = core.outbox.status("discord");
    assert!(st.sent >= 2 && st.last_error.is_some(), "{st:?}");
    // Each of those settles says its delivery receipt, and this lane
    // delivered every one of them (theseus-vug).
    let settles = settle_receipts(&core);
    assert!(settles.len() >= 2, "{settles:?}");
    assert!(
        settles.iter().all(|(_, r)| r == "posted"),
        "the lane that sent them says so: {settles:?}"
    );
}

/// Three replies written while Discord is away go out in the order they
/// were written.
#[tokio::test]
async fn replies_queued_while_away_are_posted_in_order() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let script = vec![
        Scripted::text("one"),
        Scripted::text("two"),
        Scripted::text("three"),
    ];
    let core = core_at(d.path(), &fake, script, |_| {});
    let rpc = bind(&core, d.path(), &dm_only()).await;
    let f = fake.clone();
    until("the bind notice", 10, move || f.messages(DM).len() == 1).await;
    fake.set_mode(Mode::Down);
    let sid = session(&core);
    for q in ["first?", "second?", "third?"] {
        ask(&rpc, &sid, q).await;
    }
    assert_eq!(pending(&core), 3);
    fake.set_mode(Mode::Up);
    let c = core.clone();
    until("three replies delivered", 20, move || pending(&c) == 0).await;
    let got: Vec<String> = replies(&fake)
        .iter()
        .map(|m| m.content.lines().next().unwrap_or("").to_string())
        .collect();
    assert_eq!(got, ["one", "two", "three"]);
}

/// Wait until a first life's core, and with it its store, is gone, before
/// the second life opens the store: under load a task of the first life's
/// runtime (the gateway's connect, seen) can still be mid-poll when its
/// `shutdown_timeout` is up, and the store is then still open.
fn until_dropped(first: &std::sync::Weak<Core>) {
    let t0 = Instant::now();
    while first.strong_count() > 0 {
        assert!(
            t0.elapsed() < Duration::from_secs(30),
            "the first life's core outlived its runtime by 30 s"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A crash between the send and the settle: the create reached Discord and
/// its answer was lost with the process. After a restart the post goes again
/// with the same nonce, and Discord (the fake enforcing it) returns the first
/// message: the channel holds one.
#[test]
fn a_crash_between_send_and_settle_leaves_one_message() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    // The first life: the reply's create lands and hangs; the process dies.
    let (first, life) = {
        let (dir, fake) = (d.path().to_path_buf(), fake.clone());
        std::thread::spawn(move || {
            let rt = tokio::runtime::Runtime::new().unwrap();
            let (turn_id, life) = rt.block_on(async {
                let core = core_at(&dir, &fake, vec![Scripted::text("Done, once.")], |_| {});
                let rpc = bind(&core, &dir, &dm_only()).await;
                let f = fake.clone();
                until("the bind notice", 10, move || f.messages(DM).len() == 1).await;
                fake.set_mode(Mode::HangCreates);
                let r = ask(&rpc, &session(&core), "go").await;
                let f = fake.clone();
                until("the create reached Discord", 10, move || {
                    f.seen().iter().any(|s| s.outcome == "hung")
                })
                .await;
                (r.turn_id, Arc::downgrade(&core))
            });
            // Every task, and with them the core and its store, dies here.
            rt.shutdown_timeout(Duration::from_secs(2));
            (turn_id, life)
        })
        .join()
        .unwrap()
    };
    until_dropped(&life);
    fake.set_mode(Mode::Up);
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let core = core_at(d.path(), &fake, vec![], |_| {});
        // As the daemon does once it serves.
        core.outbox.warm();
        assert_eq!(pending(&core), 1, "the post is still dispatched");
        let _rpc = bind(&core, d.path(), &dm_only()).await;
        let c = core.clone();
        until("the retry settles", 20, move || pending(&c) == 0).await;
    });
    let got = replies(&fake);
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(
        got[0].content.starts_with("Done, once."),
        "{}",
        got[0].content
    );
    let nonce = crate::nonce(&format!("{first}:L0:p0"));
    let tries: Vec<String> = fake
        .seen()
        .into_iter()
        .filter(|s| s.nonce.as_deref() == Some(nonce.as_str()))
        .map(|s| s.outcome)
        .collect();
    assert_eq!(tries, ["hung", "deduped"]);
}

/// The ledger's `action.failed` rows for posts, by post.
/// Every outbox settle in the ledger, as `(outbox target, receipt)`
/// (theseus-vug): what the lane recorded, read back from the row the
/// surfaces read.
fn settle_receipts(core: &Core) -> Vec<(String, String)> {
    let rows: Vec<(u64, theseus_core::ledger::LedgerRow)> = core.store.ledger_tail(500).unwrap();
    rows.into_iter()
        .filter(|(_, r)| {
            matches!(r.kind.as_str(), "action.succeeded" | "action.failed")
                && r.data["outbox"].is_string()
        })
        .map(|(_, r)| {
            (
                r.data["outbox"].as_str().unwrap_or("").to_string(),
                r.data["receipt"].as_str().unwrap_or("(none)").to_string(),
            )
        })
        .collect()
}

fn refused_rows(core: &Core) -> Vec<serde_json::Value> {
    // A binding's rows ride the next frame, or the store's own within a
    // second (theseus-ht8b): this reader wants them now.
    core.store.flush_waiting();
    let rows: Vec<(u64, theseus_core::ledger::LedgerRow)> = core.store.ledger_tail(500).unwrap();
    rows.into_iter()
        .filter(|(_, r)| r.kind == "action.failed" && r.data["outbox"].is_string())
        .map(|(_, r)| r.data)
        .collect()
}

/// theseus-l3m: a place taken out of the bindings file while a post for it
/// waits. At the next start the post is settled as refused, with the
/// reason, ledgered and counted in health's refused, no longer pending, and
/// nothing reaches the place. A post written for it later is refused too.
#[test]
fn a_post_for_a_place_no_longer_bound_is_refused_at_the_next_start() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let place = format!("channel:{CHANNEL}");
    let with_channel = format!(
        "{}[[channel]]\nid = \"{CHANNEL}\"\nname = \"harbor\"\nusers = [\"{USER}\"]\nmention_only = false\n",
        dm_only()
    );
    // The first life: the channel is bound, and its reply waits while
    // Discord is away.
    let (sid, first) = {
        let (dir, fake, place) = (d.path().to_path_buf(), fake.clone(), place.clone());
        std::thread::spawn(move || {
            let rt = tokio::runtime::Runtime::new().unwrap();
            let (sid, first) = rt.block_on(async {
                let script = vec![Scripted::text("The tide turns at six.")];
                let core = core_at(&dir, &fake, script, |_| {});
                let rpc = bind(&core, &dir, &with_channel).await;
                let (c, p) = (core.clone(), place.clone());
                until("the channel is bound", 10, move || {
                    c.outbox.place_session(&p).unwrap().is_some()
                })
                .await;
                let f = fake.clone();
                until("both bind notices", 10, move || {
                    f.messages(DM).len() == 1 && f.messages(CHANNEL).len() == 1
                })
                .await;
                fake.set_mode(Mode::Down);
                let sid = core.outbox.place_session(&place).unwrap().unwrap();
                ask(&rpc, &sid, "when does the tide turn?").await;
                assert_eq!(pending(&core), 1, "the reply waits");
                (sid, Arc::downgrade(&core))
            });
            rt.shutdown_timeout(Duration::from_secs(2));
            (sid, first)
        })
        .join()
        .unwrap()
    };
    until_dropped(&first);
    // The second life: the channel is gone from the bindings file.
    fake.set_mode(Mode::Up);
    let before = fake.seen().len();
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let core = core_at(d.path(), &fake, vec![Scripted::text("Still six.")], |_| {});
        core.outbox.warm();
        assert_eq!(pending(&core), 1, "still waiting before the binding starts");
        let rpc = bind(&core, d.path(), &dm_only()).await;
        let c = core.clone();
        until("the post is refused", 10, move || pending(&c) == 0).await;
        let why = format!("not bound here any more ({place})");
        // Since theseus-vug the line leads with the post's delivery
        // receipt: nothing was sent, so it is `never posted`.
        let said = format!("never posted: {why}");
        let st = core.outbox.status("discord");
        assert_eq!(
            (st.failed, st.oldest_pending_ms, st.last_error.as_deref()),
            (1, 0, Some(said.as_str())),
            "{st:?}"
        );
        let rows = refused_rows(&core);
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0]["outbox"], format!("discord:{place}"));
        assert_eq!(rows[0]["detail"]["error"], why.as_str());
        // The row the ledger carries says which of the three it was, so no
        // surface rebuilds delivery from the outcome (theseus-vug).
        assert_eq!(rows[0]["receipt"], "never_posted");
        assert_eq!(rows[0]["detail"]["receipt"], "never_posted");
        // A post written for that place later is refused at once.
        ask(&rpc, &sid, "and tomorrow?").await;
        let c = core.clone();
        until("the later post is refused", 10, move || {
            c.outbox.status("discord").failed == 2
        })
        .await;
        assert_eq!(pending(&core), 0);
    });
    // Nothing went to the channel after the restart: its one message is the
    // first life's bind notice.
    assert_eq!(fake.messages(CHANNEL).len(), 1);
    let to_channel: Vec<_> = fake.seen()[before..]
        .iter()
        .filter(|s| s.path.contains(&CHANNEL.to_string()))
        .map(|s| (s.method.clone(), s.path.clone()))
        .collect();
    assert!(to_channel.is_empty(), "{to_channel:?}");
}

/// A card and how its question closed, both written while Discord is away:
/// when it is back, the card is written once, already saying how it closed,
/// with no buttons (theseus-l1y1: not a live card and then its settle); the
/// settle finds nothing to edit. The name is from before
/// theseus-l1y1, when the settle edited the card it waited for.
#[tokio::test]
async fn a_cards_settle_waits_for_its_create_and_edits_it_by_id() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let script = vec![Scripted::tools(
        "",
        &[(
            "t1",
            "fs_write",
            serde_json::json!({"path": "a.txt", "content": "x"}),
        )],
    )];
    let core = core_at(d.path(), &fake, script, |_| {});
    let rpc = bind(&core, d.path(), &dm_only()).await;
    let f = fake.clone();
    until("the bind notice", 10, move || f.messages(DM).len() == 1).await;
    // The notice is on Discord before its settle is in the store (theseus-0bq1:
    // the fourth pending post the count once saw, by this reading): wait for
    // the settle, so the count below is the scenario's posts alone.
    let c = core.clone();
    until("the bind notice settles", 10, move || pending(&c) == 0).await;
    fake.set_mode(Mode::Down);
    let r = ask(&rpc, &session(&core), "write a").await;
    let q = r.awaiting_confirm.clone().expect("the write waits");
    // Answered from the CLI while Discord is away.
    let cli = theseus_core::approval::Answerer {
        label: "cli#1".into(),
        surface: Surface::Cli,
        discord: None,
        agent: None,
    };
    core.confirm_action(&q, false, Some("not now"), cli)
        .unwrap();
    // The reply (its footer), the card, and the card's settle wait.
    assert_eq!(pending(&core), 3, "{:?}", pending_kinds(&core));
    fake.set_mode(Mode::Up);
    let c = core.clone();
    until("all three delivered", 20, move || pending(&c) == 0).await;
    // The card is found by its post's message id: the call's tool line names
    // `fs.write` too, and which of the two lands first is timing.
    let card_id = card_message_id(&core);
    let card = fake
        .messages(DM)
        .into_iter()
        .find(|m| m.id == card_id)
        .expect("the card");
    assert!(
        card.content
            .starts_with("❎ **Declined** by cli#1 · *write a* wants to **write** `a.txt`"),
        "{}",
        card.content
    );
    assert_eq!(
        (card.edits, card.components, card.versions.len()),
        (0, 0, 1),
        "written once, settled: {card:?}"
    );
    assert!(
        card.silent(),
        "a closed card never pings: nothing to answer: {card:?}"
    );
    let seen = fake.seen();
    let writes: Vec<&str> = seen
        .iter()
        .filter(|s| s.message_id.as_deref() == Some(card.id.as_str()))
        .map(|s| s.outcome.as_str())
        .collect();
    assert_eq!(writes, ["created"], "no live card, then no settle's edit");
}

/// A glide (38b) out of the owner's DM into a channel bound shared asks
/// first, and nothing reaches the channel until the owner answers. Approved
/// from the CLI, its post rides the channel's lane: one message there, made
/// by one create under its call's key, ending with the line that names its
/// session.
#[tokio::test]
async fn an_approved_glide_posts_once_in_the_other_places_lane() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let post = serde_json::json!({"to": "#harbor", "text": "The tide turns at six."});
    let script = vec![
        Scripted::tools("", &[("g1", "channel_post", post)]),
        Scripted::text("Posted it."),
    ];
    // The rule alone makes it ask: the tool's own posture runs it.
    let core = core_at(d.path(), &fake, script, |c| {
        c.policy
            .tools
            .insert("channel.post".into(), Posture::Notify);
        // The glide is the subject here, not the DM's deferral of the channels family (theseus-to0xw).
        c.tools.defer.always_loaded.push("channels".into());
    });
    tokio::spawn(theseus_core::harness::drive(core.clone()));
    let bindings = format!(
        "{}[[channel]]\nid = \"{CHANNEL}\"\nname = \"harbor\"\nusers = [\"{USER}\"]\nmention_only = false\n",
        dm_only()
    );
    let rpc = bind(&core, d.path(), &bindings).await;
    let c = core.clone();
    until("the channel is bound", 10, move || {
        c.outbox
            .place_session(&format!("channel:{CHANNEL}"))
            .unwrap()
            .is_some()
    })
    .await;
    let sid = session(&core);
    let q = ask(&rpc, &sid, "post the tide to #harbor")
        .await
        .awaiting_confirm
        .expect("a post out of the DM into a shared channel asks first");
    let said = |f: &FakeDiscord| -> Vec<Msg> {
        f.messages(CHANNEL)
            .into_iter()
            .filter(|m| m.content.contains("The tide turns"))
            .collect()
    };
    let c = core.clone();
    until("the card delivered", 10, move || pending(&c) == 0).await;
    assert!(said(&fake).is_empty(), "nothing before the answer");
    let cli = theseus_core::approval::Answerer {
        label: "cli#1".into(),
        surface: Surface::Cli,
        discord: None,
        agent: None,
    };
    core.confirm_action(&q, true, None, cli).unwrap();
    let f = fake.clone();
    until("the glide reached the channel", 20, move || {
        !said(&f).is_empty()
    })
    .await;
    let c = core.clone();
    until("everything delivered", 20, move || pending(&c) == 0).await;
    let got = said(&fake);
    assert_eq!(got.len(), 1, "{got:?}");
    let short: String = sid.chars().skip(sid.chars().count() - 6).collect();
    assert_eq!(
        got[0].content,
        format!("The tide turns at six.\n-# ↪ posted from another conversation, `{short}`")
    );
    let nonce = crate::nonce(&format!("glide:{q}"));
    let creates: Vec<String> = fake
        .seen()
        .into_iter()
        .filter(|s| s.nonce.as_deref() == Some(nonce.as_str()))
        .map(|s| s.outcome)
        .collect();
    assert_eq!(creates, ["created"]);
}

/// A call that asks, as a shared place may make one: a wake (public by
/// nature), set to ask first.
fn wake_call(text: &str) -> Scripted {
    Scripted::tools(
        text,
        &[(
            "t1",
            "wake_at",
            serde_json::json!({"after": "10m", "note": "check the build"}),
        )],
    )
}

/// How a card names `wake_call`'s call.
/// The approval card's words for the call (theseus-ono8g).
const WAKE: &str = "*remind me* wants to wake.at {\"after\":\"10m\",\"note\":\"check the build\"}";

/// 2b's approval route through the lanes, under the place rule
/// (theseus-zmgb): a card for a shared channel goes to the owner's DM, with
/// a note in the channel; how its question closed edits both, the card's
/// buttons gone.
#[tokio::test]
async fn a_card_for_a_shared_channel_goes_to_the_dm_and_its_settle_edits_both() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let core = core_at(d.path(), &fake, vec![wake_call("")], |c| {
        c.policy.tools.insert("wake.at".into(), Posture::Approve);
    });
    let bindings = format!(
        "{}[[channel]]\nid = \"{CHANNEL}\"\nname = \"general\"\nusers = [\"{USER}\"]\nmention_only = false\n",
        dm_only()
    );
    let rpc = bind(&core, d.path(), &bindings).await;
    let c = core.clone();
    until("the channel is bound", 10, move || {
        c.outbox
            .place_session(&format!("channel:{CHANNEL}"))
            .unwrap()
            .is_some()
    })
    .await;
    let sid = core
        .outbox
        .place_session(&format!("channel:{CHANNEL}"))
        .unwrap()
        .unwrap();
    let q = ask(&rpc, &sid, "remind me")
        .await
        .awaiting_confirm
        .expect("the wake waits");
    let c = core.clone();
    until("the card and the reply delivered", 10, move || {
        pending(&c) == 0
    })
    .await;
    let card = fake
        .messages(DM)
        .into_iter()
        .find(|m| m.content.starts_with("✋ **Approve?** "))
        .expect("the card in the DM");
    // A `wake.at` call's question is held until it is answered, so the footer
    // says how long it has waited and not a deadline (theseus-lrc3m, surface 3).
    assert!(
        card.content.contains("-# for #general · held since <t:")
            && card.content.contains(":R> · still waiting"),
        "{}",
        card.content
    );
    assert!(!card.content.contains("expires"), "{}", card.content);
    assert_eq!(card.components, 1, "its buttons");
    let note = fake
        .messages(CHANNEL)
        .into_iter()
        .find(|m| m.content.starts_with("🔐"))
        .expect("the note in the channel");
    assert_eq!(
        note.content,
        format!(
            "🔐 Approval for {WAKE} was asked in DM @zeroaltitude: this channel is shared, and an \
             answer counts only from a private place."
        )
    );
    // Closed with no event that says so; the reconcile finds it.
    core.kernel
        .decline_action(&q, "operator", "closed elsewhere")
        .unwrap();
    assert_eq!(core.outbox.reconcile_cards().unwrap(), 1);
    let c = core.clone();
    until("the settle delivered", 10, move || pending(&c) == 0).await;
    let card = fake
        .messages(DM)
        .into_iter()
        .find(|m| m.id == card.id)
        .unwrap();
    assert_eq!(
        card.content,
        format!("❎ **Declined** by operator · {WAKE}")
    );
    assert_eq!(card.components, 0, "its buttons are gone");
    let note = fake
        .messages(CHANNEL)
        .into_iter()
        .find(|m| m.id == note.id)
        .unwrap();
    assert_eq!(
        note.content,
        format!("🔐 ❎ **Declined** by operator · {WAKE} (in DM @zeroaltitude)")
    );
}

/// theseus-94a6 through the binding: a fetch of a private address, asked in a
/// shared channel, posts a card whose reason says that the page would join a
/// conversation others can read. The card goes to the owner's DM, as any
/// card for a shared place does (theseus-zmgb). Nothing connects: the
/// question is never answered.
#[tokio::test]
async fn a_private_address_card_from_a_shared_channel_says_where_the_page_goes() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let url = "http://127.0.0.1:7455/notes";
    let script = vec![Scripted::tools(
        "",
        &[("t1", "http_fetch", serde_json::json!({ "url": url }))],
    )];
    let core = core_at(d.path(), &fake, script, |_| {});
    let bindings = format!(
        "{}[[channel]]\nid = \"{CHANNEL}\"\nname = \"general\"\nusers = [\"{USER}\"]\nmention_only = false\nprivate = false\n",
        dm_only()
    );
    let rpc = bind(&core, d.path(), &bindings).await;
    let c = core.clone();
    until("the channel is bound", 10, move || {
        c.outbox
            .place_session(&format!("channel:{CHANNEL}"))
            .unwrap()
            .is_some()
    })
    .await;
    let sid = core
        .outbox
        .place_session(&format!("channel:{CHANNEL}"))
        .unwrap()
        .unwrap();
    ask(&rpc, &sid, "fetch the notes")
        .await
        .awaiting_confirm
        .expect("the fetch waits");
    let c = core.clone();
    until("the card delivered", 10, move || pending(&c) == 0).await;
    let card = fake
        .messages(DM)
        .into_iter()
        .find(|m| m.content.starts_with("✋ **Approve?** "))
        .expect("the card in the DM");
    assert!(
        card.content.contains(&format!(
            "wants to **fetch** `{url}`\nrisk: network · why it asks: "
        )),
        "{}",
        card.content
    );
    assert!(
        card.content
            .contains("this is a shared place, so the page joins a conversation others can read"),
        "the card says where the page goes: {}",
        card.content
    );
    assert!(
        !card
            .content
            .contains("you set this kind of call to ask first"),
        "a private address is not the owner's posture: {}",
        card.content
    );
}

/// Pending live edits of one message collapse into the last: a burst of
/// updates to a slow Discord costs a handful of edits, not one per update.
#[tokio::test]
async fn live_edits_of_one_message_coalesce_into_the_last() {
    use crate::courier::{Lane, LaneMsg};
    use crate::render::{Buttons, Op};
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let core = core_at(d.path(), &fake, vec![], |_| {});
    let _rpc = bind(&core, d.path(), &dm_only()).await;
    let shared = crate::runtime::shared_for_tests(&core);
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let lane = Lane::new(
        shared,
        "discord:test".into(),
        "channel",
        "#test".into(),
        Some(CHANNEL),
        None,
    );
    tokio::spawn(lane.run(rx));
    fake.set_delay_ms(150);
    for i in 0..60 {
        let _ = tx.send(LaneMsg::Live(Op::Upsert {
            key: "t1:L0:p0".into(),
            content: format!("update {i}"),
            buttons: Buttons::Keep,
        }));
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let f = fake.clone();
    until("the last state arrives", 10, move || {
        f.messages(CHANNEL)
            .first()
            .is_some_and(|m| m.content == "update 59")
    })
    .await;
    let m = &fake.messages(CHANNEL)[0];
    assert!(m.edits < 10, "60 updates cost {} edits", m.edits);
    assert_eq!(fake.messages(CHANNEL).len(), 1);
}

/// A second user the channel below is bound to (an invented id).
const OTHER: u64 = 300_000_000_000_000_003;

/// The ledger's `discord.message.out` rows: what Discord said each create
/// mentioned, by its message id.
fn mentioned_out(core: &Core) -> Vec<(String, serde_json::Value)> {
    // A binding's rows ride the next frame, or the store's own within a
    // second (theseus-ht8b): this reader wants them now.
    core.store.flush_waiting();
    let rows: Vec<(u64, theseus_core::ledger::LedgerRow)> = core.store.ledger_tail(500).unwrap();
    rows.into_iter()
        .filter(|(_, r)| r.kind == "discord.message.out")
        .map(|(_, r)| {
            (
                r.data["message_id"].as_str().unwrap_or("").to_string(),
                r.data["mentions"].clone(),
            )
        })
        .collect()
}

/// theseus-9j9, under the place rule (theseus-zmgb): a shared channel
/// answers nothing, so its card goes to the owner's DM, which needs no
/// mention, and the channel gets the note. No message mentions anyone: the
/// bind notice, the turn's tool line, its reply (whose text names a user),
/// the note, or the card. (A card that stays in a private channel names its
/// answerers: `courier::answerers` and `mentioning`.)
#[tokio::test]
async fn a_shared_channels_card_goes_to_the_dm_and_nothing_mentions_anyone() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let script = vec![wake_call(&format!("Asking <@{USER}> about it."))];
    let core = core_at(d.path(), &fake, script, |c| {
        c.policy.tools.insert("wake.at".into(), Posture::Approve);
    });
    let bindings = format!(
        "{}[[channel]]\nid = \"{CHANNEL}\"\nname = \"lighthouse\"\nusers = [\"{USER}\", \"{OTHER}\"]\nmention_only = false\nsteps = \"open\"\n",
        dm_only()
    );
    let rpc = bind(&core, d.path(), &bindings).await;
    let c = core.clone();
    until("the channel is bound", 10, move || {
        c.outbox
            .place_session(&format!("channel:{CHANNEL}"))
            .unwrap()
            .is_some()
    })
    .await;
    let sid = core
        .outbox
        .place_session(&format!("channel:{CHANNEL}"))
        .unwrap()
        .unwrap();
    ask(&rpc, &sid, "remind me")
        .await
        .awaiting_confirm
        .expect("the wake waits");
    // Live progress can come after the outbox first drains, so wait for every
    // message the test reads, not only for an empty outbox.
    let c = core.clone();
    let expected = ["🔗 Theseus is bound here", "Asking <@", "`wake.at`", "🔐"];
    until(
        "the card, the tool line, the reply, and the note delivered",
        10,
        || {
            let msgs = fake.messages(CHANNEL);
            pending(&c) == 0
                && fake.messages(DM).iter().any(|m| m.components > 0)
                && expected.iter().all(|w| {
                    msgs.iter()
                        .any(|m| m.components == 0 && m.content.contains(w))
                })
        },
    )
    .await;
    let msgs = fake.messages(CHANNEL);
    assert!(
        msgs.iter().all(|m| m.components == 0),
        "no card in the channel: {msgs:#?}"
    );
    // The channel reads the turn in its order (theseus-50p): its text, the
    // call's tool line, then the note where the card would be.
    let at = |what: &str, is: &dyn Fn(&Msg) -> bool| {
        msgs.iter()
            .position(is)
            .unwrap_or_else(|| panic!("no {what}: {msgs:#?}"))
    };
    let text = at("text", &|m| m.content.contains("Asking <@"));
    let line = at("tool line", &|m| m.content.contains("`wake.at`"));
    let note_at = at("note", &|m| m.content.starts_with("🔐"));
    assert!(
        text < line && line < note_at,
        "text {text}, tool line {line}, note {note_at}: {msgs:#?}"
    );
    let note = &msgs[note_at];
    assert_eq!(
        note.content,
        format!(
            "🔐 Approval for {WAKE} was asked in DM @zeroaltitude: this channel is shared, and an \
             answer counts only from a private place."
        )
    );
    let card = fake
        .messages(DM)
        .into_iter()
        .find(|m| m.components > 0)
        .expect("the card in the DM");
    assert!(
        card.content.starts_with("✋ **Approve?** "),
        "{}",
        card.content
    );
    let out = mentioned_out(&core);
    let others: Vec<Msg> = msgs.into_iter().chain([card]).collect();
    for what in expected {
        assert!(
            others.iter().any(|m| m.content.contains(what)),
            "no message with {what:?}: {others:?}"
        );
    }
    for m in &others {
        assert!(m.mentions.is_empty(), "{m:?}");
        assert_eq!(m.allowed_mentions["parse"], serde_json::json!([]), "{m:?}");
        assert!(m.allowed_mentions.get("users").is_none(), "{m:?}");
        let row = out.iter().find(|(id, _)| *id == m.id).expect("its row");
        assert_eq!(row.1, serde_json::json!([]), "{m:?}");
    }
}

/// theseus-9j9: a card in a DM reaches its one user anyway, and names no one.
#[tokio::test]
async fn a_card_in_a_dm_mentions_no_one() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let script = vec![Scripted::tools(
        "",
        &[(
            "t1",
            "fs_write",
            serde_json::json!({"path": "a.txt", "content": "x"}),
        )],
    )];
    let core = core_at(d.path(), &fake, script, |_| {});
    let rpc = bind(&core, d.path(), &dm_only()).await;
    ask(&rpc, &session(&core), "write a")
        .await
        .awaiting_confirm
        .expect("the write waits");
    let c = core.clone();
    until("the card delivered", 10, move || pending(&c) == 0).await;
    let card = fake
        .messages(DM)
        .into_iter()
        .find(|m| m.components > 0)
        .expect("the card");
    assert!(
        card.content
            .starts_with("✋ **Approve?** *write a* wants to **write** `a.txt`"),
        "{}",
        card.content
    );
    assert!(card.mentions.is_empty(), "{card:?}");
    assert!(card.allowed_mentions.get("users").is_none(), "{card:?}");
}

/// theseus-j7xi: `events.lost` and `execution.changed` reach the binding over
/// its own connection, as the session's bus delivers them to every watcher,
/// and the binding posts nothing for them: no message, edit, or typing at
/// Discord. Its outbox posts still go: the next turn's reply is delivered.
#[tokio::test]
async fn events_lost_and_execution_changed_post_nothing_and_replies_still_go() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let core = core_at(
        d.path(),
        &fake,
        vec![Scripted::text("First."), Scripted::text("Second.")],
        |_| {},
    );
    let rpc = bind(&core, d.path(), &dm_only()).await;
    let sid = session(&core);
    ask(&rpc, &sid, "one").await;
    until("the first reply", 10, || {
        replies(&fake)
            .iter()
            .any(|m| m.content.starts_with("First."))
    })
    .await;
    until("the outbox to drain", 10, || pending(&core) == 0).await;
    // Quiet: no request at Discord for three edit intervals.
    let mut seen = fake.seen().len();
    let mut quiet_since = Instant::now();
    while quiet_since.elapsed() < Duration::from_millis(750) {
        tokio::time::sleep(Duration::from_millis(50)).await;
        let now = fake.seen().len();
        if now != seen {
            (seen, quiet_since) = (now, Instant::now());
        }
    }
    let view: theseus_protocol::ExecutionView = serde_json::from_value(serde_json::json!({
        "position": 1_000_000, "at_ms": 1, "execution_id": "exec_j7xi", "session_id": sid,
        "kind": "conversation", "state": "waiting", "previous": "running",
        "attention": {"level": "ready", "label": "ready", "since_ms": 1}
    }))
    .unwrap();
    let sink = theseus_core::bus::EventSink::new(core.bus.clone(), &sid, None);
    sink.send(theseus_protocol::Event::EventsLost(
        theseus_protocol::EventsLost {
            dropped: 865,
            streams: vec!["executions".into(), format!("session:{sid}")],
        },
    ));
    sink.send(theseus_protocol::Event::ExecutionChanged(view));
    tokio::time::sleep(Duration::from_millis(1_000)).await;
    let after = fake.seen();
    assert_eq!(
        after.len(),
        seen,
        "the binding posted for them: {:?}",
        &after[seen.min(after.len())..]
    );
    // Its posts still go.
    ask(&rpc, &sid, "two").await;
    until("the second reply", 10, || {
        replies(&fake)
            .iter()
            .any(|m| m.content.starts_with("Second."))
    })
    .await;
}

/// theseus-c3e: with no DM taking approvals, an operator's notice falls back
/// to the place of the session it concerns only when this daemon binds that
/// place. Sessions whose places the bindings file does not name (as a store
/// copied from another daemon's has, or a place since removed) get nothing
/// there: no DM is opened with the user, nothing is posted to the channel,
/// and each notice is refused with the reason. A bound place still gets its
/// notice. Before, the first opened a DM with the stranger and the second
/// posted to the unbound channel.
#[tokio::test]
async fn an_operators_notice_falls_back_only_to_a_place_this_daemon_binds() {
    const STRANGER: u64 = 500_000_000_000_000_505;
    const ELSEWHERE: u64 = 900_000_000_000_000_009;
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let core = core_at(d.path(), &fake, vec![], |c| c.discord.live_board = false);
    // What a copied store names: a DM and a channel this daemon does not bind.
    let placed = |place: &str| {
        let r = theseus_core::session::SessionRecord::new(
            theseus_protocol::SessionKind::Conversation,
            None,
        );
        core.store.put_session(&r.session_id, &r).unwrap();
        core.outbox.bind_place(place, &r.session_id).unwrap();
        r.session_id
    };
    let stranger = placed(&format!("dm:{STRANGER}"));
    let elsewhere = placed(&format!("channel:{ELSEWHERE}"));
    let path = d.path().join("bindings.toml");
    std::fs::write(
        &path,
        format!(
            "guild_id = \"{GUILD}\"\n[[channel]]\nid = \"{CHANNEL}\"\nname = \"harbor\"\n\
             users = [\"{USER}\"]\nmention_only = false\n"
        ),
    )
    .unwrap();
    open_at_bind(&core);
    tokio::spawn(crate::run(core.clone(), core.cfg.discord.clone(), path));
    let f = fake.clone();
    until("the channel's bind notice", 10, move || {
        f.messages(CHANNEL).len() == 1
    })
    .await;
    let before = fake.seen().len();
    let notice = |sid: &str| {
        core.outbox
            .to_operator(
                Some(sid),
                serde_json::json!({"kind": "restarted", "at_unix_ms": 1, "tables": ["model"]}),
            )
            .unwrap()
    };
    notice(&stranger);
    notice(&elsewhere);
    let c = core.clone();
    until("both notices are refused", 10, move || {
        c.outbox.status("discord").failed == 2 && pending(&c) == 0
    })
    .await;
    let mut why: Vec<String> = refused_rows(&core)
        .iter()
        .map(|r| r["detail"]["error"].as_str().unwrap_or("").to_string())
        .collect();
    why.sort();
    assert_eq!(
        why,
        [
            format!(
                "no DM takes approvals, and the notice's place, discord:channel:{ELSEWHERE}, \
                 is not one this daemon's bindings file names"
            ),
            format!(
                "no DM takes approvals, and the notice's place, discord:dm:{STRANGER}, is not \
                 one this daemon's bindings file names"
            ),
        ]
    );
    let reached: Vec<(String, String)> = fake.seen()[before..]
        .iter()
        .map(|s| (s.method.clone(), s.path.clone()))
        .collect();
    assert!(reached.is_empty(), "{reached:?}");
    assert!(fake.messages(ELSEWHERE).is_empty());
    // The bound channel's own session still gets its notice there.
    let bound = core
        .outbox
        .place_session(&format!("channel:{CHANNEL}"))
        .unwrap()
        .unwrap();
    notice(&bound);
    let f = fake.clone();
    until("the bound channel's notice", 10, move || {
        f.messages(CHANNEL).len() == 2
    })
    .await;
}

/// A post for the owner's DM alone (a key made ready from the vault): with no DM that takes
/// approvals it is refused, and its session's own channel, which this daemon binds and others read,
/// does not get it, where another notice of the same session does.
#[tokio::test]
async fn a_notice_for_the_dm_alone_never_falls_back_to_a_channel() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let core = core_at(d.path(), &fake, vec![], |c| c.discord.live_board = false);
    let path = d.path().join("bindings.toml");
    let bindings = format!(
        "guild_id = \"{GUILD}\"\n[[channel]]\nid = \"{CHANNEL}\"\nname = \"harbor\"\n\
         users = [\"{USER}\"]\nmention_only = false\n"
    );
    std::fs::write(&path, bindings).unwrap();
    open_at_bind(&core);
    tokio::spawn(crate::run(core.clone(), core.cfg.discord.clone(), path));
    let f = fake.clone();
    until("the channel's bind notice", 10, move || {
        f.messages(CHANNEL).len() == 1
    })
    .await;
    let place = format!("channel:{CHANNEL}");
    let bound = core.outbox.place_session(&place).unwrap().unwrap();
    let notice = |body| core.outbox.to_operator(Some(&bound), body).unwrap();
    notice(
        serde_json::json!({"kind": "notice", "text": "a key was made ready",
        theseus_core::outbox::DM_ALONE_KEY: true}),
    );
    notice(serde_json::json!({"kind": "notice", "text": "another notice"}));
    let f = fake.clone();
    until("the other notice", 10, move || {
        f.messages(CHANNEL).len() == 2
    })
    .await;
    assert_eq!(core.outbox.status("discord").failed, 1);
    let why = refused_rows(&core)[0]["detail"]["error"].to_string();
    assert!(why.contains("goes nowhere else"), "{why}");
    let said = fake.messages(CHANNEL);
    assert!(said.iter().all(|m| !m.content.contains("made ready")));
}

/// A hands group's one line (step 40 part 2): each `hands` post of a group
/// is under its group's key, so its later states edit the one message,
/// never a line per hand; another group gets a message of its own.
#[tokio::test]
async fn a_hands_groups_line_is_one_message_edited_in_place() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let core = core_at(d.path(), &fake, vec![], |_| {});
    let _rpc = bind(&core, d.path(), &dm_only()).await;
    let sid = session(&core);
    let target = format!("discord:dm:{USER}");
    let post = |group: &str, text: &str| {
        core.outbox
            .post(
                &sid,
                "",
                &target,
                serde_json::json!({"kind": "hands", "group": group, "text": text}),
            )
            .unwrap();
    };
    post(
        "act_example_a",
        "🖐️ 0/3 done, 0 failed, 3 running, $0.00 of $5",
    );
    let c = core.clone();
    until("the first line", 10, move || pending(&c) == 0).await;
    post(
        "act_example_a",
        "🖐️ 2/3 done, 1 failed, 1 running, $0.02 of $5",
    );
    post(
        "act_example_a",
        "🖐️ 3/3 done, 1 failed, $0.03 of $5 · done, until met",
    );
    post(
        "act_example_b",
        "🖐️ 0/1 done, 0 failed, 1 running, $0.00 of $1",
    );
    let c = core.clone();
    until("every line delivered", 10, move || pending(&c) == 0).await;
    let lines: Vec<Msg> = replies(&fake)
        .into_iter()
        .filter(|m| m.content.starts_with("🖐️"))
        .collect();
    assert_eq!(lines.len(), 2, "one message a group: {lines:?}");
    let a = lines.iter().find(|m| m.content.contains("of $5")).unwrap();
    assert_eq!(
        a.content,
        "🖐️ 3/3 done, 1 failed, $0.03 of $5 · done, until met"
    );
    assert!(a.edits >= 1, "{a:?}");
}

/// A reply its model's fallback answered after a refusal says so above its
/// footer (theseus-7gir.18), in the line every surface shows.
#[test]
fn a_reply_a_fallback_answered_says_so_above_its_footer() {
    let mut result = TurnSubmitResult {
        turn_id: "t1".into(),
        loops: 2,
        stop_reason: "no_tool_calls".into(),
        model: "claude-sonnet-5".into(),
        provider: "anthropic".into(),
        profile: "sonnet".into(),
        elapsed_ms: 4200,
        ..Default::default()
    };
    let plain = crate::render::reply_parts("t1", &[(1, "Four.".into())], Some(&result));
    assert_eq!(
        plain[0].1,
        "Four.\n-# sonnet · claude-sonnet-5 · 2 loops · 4.2 s"
    );
    result.fallback = Some(theseus_protocol::route::TurnFallback {
        from: "claude-sonnet-5-5".into(),
        to: "claude-sonnet-5".into(),
        category: Some("cyber".into()),
        answered: true,
        ..Default::default()
    });
    let parts = crate::render::reply_parts("t1", &[(1, "Four.".into())], Some(&result));
    assert_eq!(
        parts[0].1,
        "Four.\n-# Sonnet 5.5 declined (cyber); Sonnet 5 answered.\n-# sonnet · claude-sonnet-5 · 2 loops · 4.2 s"
    );
}
// ---------------------------------------------------------------- the task board (39b)

use crate::render::{BOARD_HEAD, BOARD_KEY};

/// The board messages in a channel (M7 39b, theseus-ext.14).
fn boards(fake: &FakeDiscord, channel: u64) -> Vec<Msg> {
    fake.messages(channel)
        .into_iter()
        .filter(|m| m.content.starts_with(BOARD_HEAD))
        .collect()
}

fn plan(id: &str, title: &str) -> Scripted {
    Scripted::tools(
        "On it.",
        &[(id, "task_create", serde_json::json!({"title": title}))],
    )
}

/// The design's 39b test: the board renders and edits. Two plan items, then
/// a split and a claim: one board message in the DM, made at the first
/// change and edited at each later one, its last state the whole tree with
/// the claim, and pinned.
#[tokio::test]
async fn the_board_is_one_message_edited_in_place_and_pinned() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let script = vec![
        plan("t_reef", "Chart the reef"),
        Scripted::text("Recorded."),
        plan("t_buoy", "Paint the buoy"),
        Scripted::text("Recorded."),
    ];
    let core = core_at(d.path(), &fake, script, |c| {
        c.policy.enforcement = Posture::Open;
        c.discord.live_board = false;
    });
    let rpc = bind(&core, d.path(), &dm_only()).await;
    let sid = session(&core);
    ask(&rpc, &sid, "plan the reef").await;
    let f = fake.clone();
    until("the board", 10, move || boards(&f, DM).len() == 1).await;
    ask(&rpc, &sid, "and the buoy").await;
    let f = fake.clone();
    until("the board's second task", 10, move || {
        boards(&f, DM)
            .first()
            .is_some_and(|m| m.content.contains("Paint the buoy"))
    })
    .await;
    let b = &boards(&fake, DM)[0];
    assert_eq!(boards(&fake, DM).len(), 1, "one board a place");
    assert!(b.edits >= 1, "edited in place: {b:?}");
    assert!(
        b.silent(),
        "the board is status, and never pings (theseus-l1y1)"
    );
    assert!(b.content.contains("Chart the reef"), "{}", b.content);
    assert!(
        b.content
            .starts_with(&format!("{BOARD_HEAD} · 2 open, 0 closed")),
        "{}",
        b.content
    );
    let f = fake.clone();
    until("the board pinned", 10, move || boards(&f, DM)[0].pinned).await;
}

/// A bot that may not pin: the board is made and edited all the same, and
/// stays unpinned.
#[tokio::test]
async fn a_refused_pin_leaves_the_board_unpinned_and_edited() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    fake.refuse_pins(true);
    let core = core_at(
        d.path(),
        &fake,
        vec![
            plan("t_reef", "Chart the reef"),
            Scripted::text("Recorded."),
        ],
        |c| {
            c.policy.enforcement = Posture::Open;
            c.discord.live_board = false;
        },
    );
    let rpc = bind(&core, d.path(), &dm_only()).await;
    let sid = session(&core);
    ask(&rpc, &sid, "plan the reef").await;
    let f = fake.clone();
    until("the board", 10, move || boards(&f, DM).len() == 1).await;
    // The pin is the lane's next call after the board's create, and under
    // load it comes late: wait for the refused PUT, not a fixed time.
    let f = fake.clone();
    until("the pin was asked for and refused", 10, move || {
        f.seen()
            .iter()
            .any(|s| s.method == "PUT" && s.outcome == "refused")
    })
    .await;
    assert!(!boards(&fake, DM)[0].pinned);
}

/// A courier lane of the channel, named `n`: the one before a restart, or the one after.
fn board_lane(
    shared: &std::sync::Arc<crate::runtime::Shared>,
    n: &str,
) -> tokio::sync::mpsc::UnboundedSender<crate::courier::LaneMsg> {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let lane = crate::courier::Lane::new(
        shared.clone(),
        "discord:test".into(),
        "channel",
        format!("#test-{n}"),
        Some(CHANNEL),
        None,
    );
    tokio::spawn(lane.run(rx));
    tx
}

/// The board, saying `text`.
fn board_says(text: &str) -> crate::courier::LaneMsg {
    crate::courier::LaneMsg::Live(crate::render::Op::Upsert {
        key: BOARD_KEY.into(),
        content: format!("{BOARD_HEAD} · {text}"),
        buttons: crate::render::Buttons::Keep,
    })
}

/// After a restart the lane's map is empty: its first board write finds the
/// pinned board among the channel's pins and edits it, and makes no second.
#[tokio::test]
async fn a_lane_after_a_restart_finds_the_pinned_board() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let core = core_at(d.path(), &fake, vec![], |_| {});
    let _rpc = bind(&core, d.path(), &dm_only()).await;
    let shared = crate::runtime::shared_for_tests(&core);
    let first = board_lane(&shared, "before");
    let _ = first.send(board_says("1 open, 0 closed"));
    let f = fake.clone();
    until("the board pinned", 10, move || {
        boards(&f, CHANNEL).first().is_some_and(|m| m.pinned)
    })
    .await;
    drop(first);
    // A restart, past the nonce's window: only the pins can find it.
    fake.set_nonce_window_ms(0);
    let creates = || {
        fake.seen()
            .iter()
            .filter(|s| s.method == "POST" && s.path == format!("/channels/{CHANNEL}/messages"))
            .count()
    };
    let before = creates();
    let second = board_lane(&shared, "after");
    let _ = second.send(board_says("2 open, 0 closed"));
    let f = fake.clone();
    until("the board edited", 10, move || {
        boards(&f, CHANNEL)
            .first()
            .is_some_and(|m| m.content.ends_with("2 open, 0 closed"))
    })
    .await;
    assert_eq!(boards(&fake, CHANNEL).len(), 1, "found, not made again");
    assert_eq!(creates(), before, "no create after the restart");
}

/// Where the bot may not pin, the board is unpinned and the pins cannot find
/// it after a restart: the lane finds it by the id it recorded when it made it,
/// and edits it (issue 30).
#[tokio::test]
async fn a_lane_after_a_restart_finds_an_unpinned_board() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    fake.refuse_pins(true);
    let core = core_at(d.path(), &fake, vec![], |_| {});
    let _rpc = bind(&core, d.path(), &dm_only()).await;
    let shared = crate::runtime::shared_for_tests(&core);
    let first = board_lane(&shared, "before");
    let _ = first.send(board_says("1 open, 0 closed"));
    let f = fake.clone();
    // The lane records the board's id when Discord answers the create, and only then tries the
    // pin: the pin's request is the sign the record is kept, which the restart below finds it by.
    until(
        "the board made, recorded and its pin tried",
        10,
        move || {
            !boards(&f, CHANNEL).is_empty()
                && f.seen()
                    .iter()
                    .any(|s| s.method == "PUT" && s.path.contains("/pins/"))
        },
    )
    .await;
    assert!(!boards(&fake, CHANNEL)[0].pinned, "the pin was refused");
    drop(first);
    fake.set_nonce_window_ms(0);
    let second = board_lane(&shared, "after");
    let _ = second.send(board_says("2 open, 0 closed"));
    let f = fake.clone();
    until("the board edited", 10, move || {
        boards(&f, CHANNEL)
            .first()
            .is_some_and(|m| m.content.ends_with("2 open, 0 closed"))
    })
    .await;
    assert_eq!(boards(&fake, CHANNEL).len(), 1, "found, not made again");
}

/// A change made by a session the binding does not watch (here a CLI
/// session's, its notification published as the core publishes one) still
/// reaches the board of the task's home: the binding hears every
/// task.changed, and routes it by the task's root origin.
#[tokio::test]
async fn a_change_from_an_unwatched_session_reaches_its_homes_board() {
    use theseus_core::task_graph::{written, NewTask, TaskOrigin, TaskState};
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let core = core_at(d.path(), &fake, vec![], |c| c.discord.live_board = false);
    let _rpc = bind(&core, d.path(), &dm_only()).await;
    let sid = session(&core);
    let t = NewTask {
        id: "tsk_00000000000000000000000000lagoon".into(),
        title: "Chart the lagoon",
        objective: "chart the lagoon".into(),
        acceptance: vec![],
        parent: None,
        deps: vec![],
        session: None,
        origin: TaskOrigin {
            session: sid.clone(),
            principal: "operator".into(),
            by_model: true,
            ..Default::default()
        },
        state: TaskState::Accepted,
    }
    .build(theseus_protocol::now_unix_ms());
    core.store
        .append(&[written(&core.store, &t).unwrap()])
        .unwrap();
    let changed = theseus_protocol::Event::TaskChanged(theseus_protocol::tasks::TaskChanged {
        session_id: "ses_0000000000000000000000terminal".into(),
        verb: "created".into(),
        task: t,
        turn_id: None,
    });
    // The binding's watch of every session is a task of its start's.
    let c = core.clone();
    until("the binding hears every session", 10, move || {
        c.bus.watchers("ses_0000000000000000000000terminal") == 0 && c.bus.watching_all() > 0
    })
    .await;
    core.bus.publish(
        "ses_0000000000000000000000terminal",
        &theseus_protocol::Message::from(changed),
        None,
    );
    let f = fake.clone();
    until("the DM's board", 10, move || {
        boards(&f, DM)
            .first()
            .is_some_and(|m| m.content.contains("Chart the lagoon"))
    })
    .await;
}

/// theseus-8phq: a disk crossing's operator notice reaches Discord. With a
/// DM that takes approvals (its user an owner), each crossing (low from ok,
/// below the floor, low again from below the floor, back to ok) is told
/// in that DM, `disk_note`'s words for its body, under the key `disk`:
/// each that is worse in a message of its own.
#[tokio::test]
async fn each_disk_crossing_posts_one_note_in_the_dm_approvals_go_to() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let core = core_at(d.path(), &fake, vec![], |c| {
        c.places.owner = Some(vec![format!("discord:{USER}")]);
    });
    bind(&core, d.path(), &dm_only()).await;
    let f = fake.clone();
    until("the bind notice", 10, move || f.messages(DM).len() == 1).await;
    let crossings = [
        ("low", serde_json::json!("ok")),
        ("below_floor", serde_json::json!("low")),
        ("low", serde_json::json!("below_floor")),
        ("ok", serde_json::json!("low")),
    ];
    for (i, (state, left)) in crossings.into_iter().enumerate() {
        let body = serde_json::json!({"kind": "disk", "state": state, "left": left,
            "free_mb": 900 + i, "total_mb": 100_000, "warn_mb": 5120, "floor_mb": 1024});
        let post = core.outbox.to_operator(None, body.clone()).unwrap();
        let corr = post.correlation_id.clone();
        let c = core.clone();
        let id = corr.clone();
        until("the disk note settles", 10, move || {
            c.kernel
                .outbox_action(&id)
                .unwrap()
                .is_some_and(|a| a.state == theseus_kernel::ActionState::Succeeded)
        })
        .await;
        let got = replies(&fake);
        // Worse is a message of its own, and notifies; room again is written over the warning, which goes with it (build 325).
        let worse = i < 2;
        let m = got.last().unwrap();
        assert_eq!(got.len(), if worse { i + 1 } else { 2 }, "{got:?}");
        assert_eq!(m.content, crate::diskwords::disk_note(&body));
        assert!(!m.silent(), "{state}: {m:?}");
        let settled = core.kernel.outbox_action(&corr).unwrap().unwrap();
        let messages = settled.detail.unwrap()["messages"].clone();
        assert_eq!(messages.as_array().map(Vec::len), Some(1), "{messages}");
        assert_eq!(messages[0]["key"], "disk");
        assert_eq!(messages[0]["channel"], DM.to_string());
        assert_eq!(messages[0]["id"].as_str(), Some(m.id.as_str()));
        if worse {
            let nonce = crate::nonce(&format!("disk@{corr}"));
            assert_eq!(m.nonce.as_deref(), Some(nonce.as_str()));
        }
    }
    assert_eq!(pending(&core), 0);
}
/// theseus-9ggu: the gateway loop ends when the daemon's stop begins, as a
/// signal raises it (`stopping_on`), not when its stream does (a stand-in
/// gateway nobody listens on never ends one). The binding's `run` returns,
/// and when the runtime is shut down the core, and with it the store, is
/// gone at once: nothing of the binding is still mid-poll to hold it.
#[test]
fn the_gateway_loop_ends_at_the_daemons_stop_and_leaves_no_core_behind() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let life = rt.block_on(async {
        let core = core_at(d.path(), &fake, vec![], |_| {});
        let path = d.path().join("bindings.toml");
        std::fs::write(&path, dm_only()).unwrap();
        open_at_bind(&core);
        let run = tokio::spawn(crate::run(core.clone(), core.cfg.discord.clone(), path));
        let c = core.clone();
        until("the DM place is bound", 10, move || {
            c.outbox
                .place_session(&format!("dm:{USER}"))
                .unwrap()
                .is_some()
        })
        .await;
        // Past a few of the gateway's failed connects.
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!run.is_finished(), "the loop runs until the stop");
        core.stopping_on("SIGTERM");
        tokio::time::timeout(Duration::from_secs(10), run)
            .await
            .expect("the binding's run ends at the stop")
            .unwrap();
        Arc::downgrade(&core)
    });
    // It returns when the workers are done, so the bound is generous: a
    // starved machine takes seconds to wind a runtime down.
    rt.shutdown_timeout(Duration::from_secs(30));
    assert_eq!(
        life.strong_count(),
        0,
        "the core outlived its runtime: a task of the binding still holds it"
    );
}

/// theseus-yduk: a place taken out of the bindings file and put back, each
/// waited for in health. Its new post is sent and settled as sent, never
/// refused as "not bound here any more": the refusal and a lane's start are
/// ordered by the lanes' lock.
#[tokio::test]
async fn a_place_removed_live_and_put_back_has_its_new_post_sent_not_refused() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let place = format!("channel:{CHANNEL}");
    let with_channel = format!(
        "{}[[channel]]\nid = \"{CHANNEL}\"\nname = \"harbor\"\nusers = [\"{USER}\"]\nmention_only = false\n",
        dm_only()
    );
    let core = core_at(d.path(), &fake, vec![], |_| {});
    let _rpc = bind(&core, d.path(), &with_channel).await;
    let labels = |c: &Core| -> Vec<String> {
        c.bindings
            .all()
            .iter()
            .flat_map(|b| b.places.iter().map(|p| p.label.clone()))
            .collect()
    };
    let c = core.clone();
    until("the channel is bound", 10, move || {
        c.outbox.place_session(&place).unwrap().is_some()
    })
    .await;
    let path = d.path().join("bindings.toml");
    std::fs::write(&path, dm_only()).unwrap();
    let c = core.clone();
    until("the channel leaves health", 20, move || {
        !labels(&c).contains(&"#harbor".to_string())
    })
    .await;
    std::fs::write(&path, &with_channel).unwrap();
    let c = core.clone();
    until("the channel is back in health", 20, move || {
        labels(&c).contains(&"#harbor".to_string())
    })
    .await;
    let sid = core
        .outbox
        .place_session(&format!("channel:{CHANNEL}"))
        .unwrap()
        .unwrap();
    let target = format!("discord:channel:{CHANNEL}");
    let body = serde_json::json!({"kind": "notice", "text": "back at the harbor"});
    let post = core.outbox.post(&sid, "", &target, body).unwrap();
    let c = core.clone();
    let id = post.correlation_id.clone();
    until("the post settles", 20, move || {
        c.kernel
            .outbox_action(&id)
            .unwrap()
            .is_some_and(|a| a.state.is_settled())
    })
    .await;
    let state = core
        .kernel
        .outbox_action(&post.correlation_id)
        .unwrap()
        .unwrap()
        .state;
    assert_eq!(state, theseus_kernel::ActionState::Succeeded);
    assert!(refused_rows(&core).is_empty(), "{:?}", refused_rows(&core));
    assert!(
        fake.messages(CHANNEL)
            .iter()
            .any(|m| m.content.contains("back at the harbor")),
        "{:?}",
        fake.messages(CHANNEL)
    );
}

/// A post written straight to the DM's outbox, as the core writes it.
fn post_to_dm(core: &Core, body: serde_json::Value) -> String {
    let sid = session(core);
    core.outbox
        .post(&sid, "", &format!("discord:dm:{USER}"), body)
        .unwrap()
        .correlation_id
}

/// The message the settled post `corr` made.
async fn posted(core: &Arc<Core>, fake: &FakeDiscord, corr: &str) -> Msg {
    let c = core.clone();
    let id = corr.to_string();
    until("the post settles", 10, move || {
        c.kernel
            .outbox_action(&id)
            .unwrap()
            .is_some_and(|a| a.state == theseus_kernel::ActionState::Succeeded)
    })
    .await;
    let a = core.kernel.outbox_action(corr).unwrap().unwrap();
    let m = a.detail.unwrap()["messages"][0]["id"]
        .as_str()
        .expect("its message")
        .to_string();
    fake.messages(DM)
        .into_iter()
        .find(|x| x.id == m)
        .expect("on the fake")
}

fn report(outcome: &str) -> serde_json::Value {
    serde_json::json!({"kind": "report", "task": format!("ses_tidepool_{outcome}"),
        "short": "c0ffee", "execution_id": "exe_tidepool", "title": "chart the tide pools",
        "outcome": outcome, "node": null, "reason": "the probe broke",
        "spent_usd": 0.01, "limit_usd": 1.0, "turns": 2, "elapsed_ms": 4000})
}

/// Each kind of post the outbox holds, as the core writes it: a notice, a
/// task's report (finished, cancelled, failed), a failed turn, the restart
/// notice, an MCP notice, a hands line, and a disk crossing: each to the DM,
/// or to the operator, whose notices go to the DM approvals go to.
fn every_kind() -> Vec<(&'static str, &'static str, serde_json::Value)> {
    use serde_json::json;
    vec![
        ("note", "dm", json!({"kind": "notice", "text": "📎 a note"})),
        ("finished task", "dm", report("complete")),
        ("cancelled task", "dm", report("cancelled")),
        ("failed task", "dm", report("failed")),
        (
            "failed turn",
            "dm",
            json!({"kind": "failed", "class": "overloaded", "error": "the model is busy", "turns": 1}),
        ),
        (
            "restart",
            "operator",
            json!({"kind": "restarted", "at_unix_ms": 1_700_000_000_000_u64, "tables": []}),
        ),
        (
            "mcp",
            "operator",
            json!({"kind": "mcp_changed", "server": "tides", "summary": "+1 tool"}),
        ),
        (
            "hands",
            "dm",
            json!({"kind": "hands", "group": "grp_tidepool", "text": "🖐️ 3 hands running"}),
        ),
        (
            "disk",
            "operator",
            json!({"kind": "disk", "state": "below_floor", "left": "low", "free_mb": 900,
                "total_mb": 100_000, "warn_mb": 5120, "floor_mb": 1024}),
        ),
        (
            "low disk",
            "operator",
            json!({"kind": "disk", "state": "low", "left": "ok", "free_mb": 4000,
                "total_mb": 100_000, "warn_mb": 5120, "floor_mb": 1024}),
        ),
    ]
}

/// Which of `every_kind`'s posts went out silent, with `silent` set, and
/// whether the bind notice did.
async fn silenced(silent: &[Category]) -> (bool, Vec<(&'static str, bool)>) {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let silent = silent.to_vec();
    let core = core_at(d.path(), &fake, vec![], move |c| c.discord.silent = silent);
    bind(&core, d.path(), &dm_only()).await;
    let f = fake.clone();
    until("the bind notice", 10, move || f.messages(DM).len() == 1).await;
    let bound = fake.messages(DM)[0].silent();
    let mut got = Vec::new();
    for (what, to, body) in every_kind() {
        let corr = match to {
            "dm" => post_to_dm(&core, body),
            _ => {
                core.outbox
                    .to_operator(Some(&session(&core)), body)
                    .unwrap()
                    .correlation_id
            }
        };
        got.push((what, posted(&core, &fake, &corr).await.silent()));
    }
    (bound, got)
}

/// theseus-l1y1, redirected: with no config every kind of post notifies, as
/// it always has; with its category in `[discord] silent` each goes out
/// silent, and only it.
#[tokio::test]
async fn every_post_notifies_by_default_and_each_category_silences_only_its_own() {
    let (bound, got) = silenced(&[]).await;
    assert!(!bound, "the bind notice notifies");
    assert!(got.iter().all(|(_, s)| !s), "nothing is silent: {got:?}");
    let (bound, got) = silenced(&[Category::Reports]).await;
    assert!(!bound, "a notice is not a report");
    let quiet: Vec<&str> = got.iter().filter(|(_, s)| *s).map(|(w, _)| *w).collect();
    assert_eq!(
        quiet,
        ["finished task", "cancelled task", "hands"],
        "{got:?}"
    );
    let (bound, got) = silenced(&[Category::Failures]).await;
    assert!(!bound);
    let quiet: Vec<&str> = got.iter().filter(|(_, s)| *s).map(|(w, _)| *w).collect();
    assert_eq!(quiet, ["failed task", "failed turn", "disk"], "{got:?}");
    let (bound, got) = silenced(&[Category::Notices]).await;
    assert!(bound, "the bind notice is a notice");
    let quiet: Vec<&str> = got.iter().filter(|(_, s)| *s).map(|(w, _)| *w).collect();
    assert_eq!(quiet, ["note"], "{got:?}");
    let (bound, got) = silenced(&[Category::Ops]).await;
    assert!(!bound);
    let quiet: Vec<&str> = got.iter().filter(|(_, s)| *s).map(|(w, _)| *w).collect();
    assert_eq!(quiet, ["restart", "mcp", "low disk"], "{got:?}");
}

/// theseus-l1y1: a reply to no message of the owner's (a turn the CLI sent
/// here) is one of `later_parts`, never the `answer`: it notifies by
/// default, and only `later_parts` silences it.
#[tokio::test]
async fn a_reply_to_no_owners_message_is_a_reply_not_the_answer() {
    for (silent, quiet) in [
        (vec![], false),
        (vec![Category::Answer], false),
        (vec![Category::LaterParts], true),
    ] {
        let d = tempfile::tempdir().unwrap();
        let fake = FakeDiscord::start();
        let set = silent.clone();
        let core = core_at(
            d.path(),
            &fake,
            vec![Scripted::text("Low tide at six.")],
            move |c| c.discord.silent = set,
        );
        let rpc = bind(&core, d.path(), &dm_only()).await;
        let f = fake.clone();
        until("the bind notice", 10, move || f.messages(DM).len() == 1).await;
        ask(&rpc, &session(&core), "when is low tide?").await;
        let c = core.clone();
        until("the reply is delivered", 20, move || pending(&c) == 0).await;
        let got = replies(&fake);
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(got[0].silent(), quiet, "{silent:?}: {:?}", got[0]);
    }
}

/// theseus-l1y1: the reply of a turn a wake started pings by default, and
/// only `woken` silences it. The woken post is the asked turn's own reply,
/// held while Discord is away, written again as a wake's turn would be.
#[tokio::test]
async fn a_woken_turns_reply_pings_unless_woken_is_silent() {
    use theseus_core::outbox::{body_of, kind_of};
    for (silent, quiet) in [
        (vec![], false),
        (vec![Category::LaterParts, Category::Answer], false),
        (vec![Category::Woken], true),
    ] {
        let d = tempfile::tempdir().unwrap();
        let fake = FakeDiscord::start();
        let set = silent.clone();
        let core = core_at(
            d.path(),
            &fake,
            vec![Scripted::text("Low tide at six.")],
            move |c| c.discord.silent = set,
        );
        let rpc = bind(&core, d.path(), &dm_only()).await;
        let f = fake.clone();
        until("the bind notice", 10, move || f.messages(DM).len() == 1).await;
        fake.set_mode(Mode::Down);
        ask(&rpc, &session(&core), "when is low tide?").await;
        let reply = core
            .outbox
            .open_for(&format!("discord:dm:{USER}"))
            .into_iter()
            .find(|a| kind_of(a) == "reply")
            .expect("the reply waits");
        let mut body = body_of(&reply).clone();
        body["turn_id"] = serde_json::json!("turn_woken_tide");
        body["wakes"] = serde_json::json!([{"text": "⏰ wake: check the tide"}]);
        let corr = post_to_dm(&core, body);
        fake.set_mode(Mode::Up);
        let m = posted(&core, &fake, &corr).await;
        assert!(m.content.starts_with("-# ⏰ wake"), "{m:?}");
        assert_eq!(m.silent(), quiet, "{silent:?}: {m:?}");
    }
}

/// theseus-l1y1: a call's notice embed is a tool line: it pings by default,
/// a place's `tool_lines` silences it, and a place's window holds the second
/// of two, as it holds any create.
#[tokio::test]
async fn a_notice_embed_is_a_tool_line_and_keeps_the_window() {
    use crate::courier::{Lane, LaneMsg};
    use crate::policy::PlacePings;
    use crate::render::{NoticeCard, Op};
    let tool_lines = PlacePings {
        silent: Some(vec![Category::ToolLines]),
        window_secs: None,
    };
    let window = PlacePings {
        silent: None,
        window_secs: Some(30),
    };
    for (words, want) in [
        (PlacePings::default(), [false, false]),
        (tool_lines, [true, true]),
        (window, [false, true]),
    ] {
        let d = tempfile::tempdir().unwrap();
        let fake = FakeDiscord::start();
        let core = core_at(d.path(), &fake, vec![], |_| {});
        let _rpc = bind(&core, d.path(), &dm_only()).await;
        let shared = crate::runtime::shared_for_tests(&core);
        shared.pings.set("discord:test", words.clone());
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let lane = Lane::new(
            shared,
            "discord:test".into(),
            "channel",
            "#test".into(),
            Some(CHANNEL),
            None,
        );
        tokio::spawn(lane.run(rx));
        for i in 0..2 {
            let card = NoticeCard {
                title: "🔔 notified".into(),
                color: 0,
                description: format!("`fs.write` tide{i}.txt"),
                fields: vec![],
                ask: None,
            };
            let key = format!("turn_tide:notice:tu_{i}");
            let _ = tx.send(LaneMsg::Live(Op::Notice { key, card }));
        }
        let f = fake.clone();
        until("both embeds", 10, move || f.messages(CHANNEL).len() == 2).await;
        let got: Vec<bool> = fake.messages(CHANNEL).iter().map(Msg::silent).collect();
        assert_eq!(got, want, "{words:?}");
    }
}

/// A notice card whose tool name is too long for a button's id is still
/// posted, without the button (Discord refuses a message whose id is past
/// 100 characters); one that fits keeps its button.
#[tokio::test]
async fn a_notice_card_with_a_tool_name_too_long_for_a_button_is_posted_without_it() {
    use crate::courier::{Lane, LaneMsg};
    use crate::render::{Asked, NoticeCard, Op};
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let core = core_at(d.path(), &fake, vec![], |_| {});
    let _rpc = bind(&core, d.path(), &dm_only()).await;
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let lane = Lane::new(
        crate::runtime::shared_for_tests(&core),
        "discord:test".into(),
        "channel",
        "#test".into(),
        Some(CHANNEL),
        None,
    );
    tokio::spawn(lane.run(rx));
    // 92 characters is an id of exactly 100; 93 is one over.
    for (i, n) in [92, 93].into_iter().enumerate() {
        let card = NoticeCard {
            title: "🔔 notified".into(),
            color: 0,
            description: format!("a call {i}"),
            fields: vec![],
            ask: Some(Asked {
                undo: false,
                tool: "t".repeat(n),
                correlation_id: Some("act_001".into()),
            }),
        };
        let key = format!("turn_tide:notice:tu_{i}");
        let _ = tx.send(LaneMsg::Live(Op::Notice { key, card }));
    }
    let f = fake.clone();
    until("both cards", 10, move || f.messages(CHANNEL).len() == 2).await;
    let got: Vec<Vec<usize>> = fake
        .messages(CHANNEL)
        .iter()
        .map(|m| {
            m.buttons
                .iter()
                .map(|b| b.custom_id.chars().count())
                .collect()
        })
        .collect();
    assert_eq!(got, [vec![100], vec![]]);
}
