//! A Google result is a label source (theseus-gyjyo.5): a result raises
//! `confidential` (a sensitive calendar's raises `personal`) where it is
//! written, on that item, with source `google.<tool>`, and the owner clears it like
//! any other.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use serde_json::json;
use theseus_google::fake::{Fake, REFRESH_TOKEN};
use theseus_judge::fake::FakeJev;
use theseus_protocol::SessionKind;

use super::tests::{call, config, CLIENT};
use crate::bus::EventSink;
use crate::provider::{FakeProvider, Scripted};
use crate::secrets::{Secret, SecretBoard};
use crate::session::SessionRecord;
use crate::tests_route::{rig_parts, Rig as RouteRig};
use crate::turn::TurnRequest;

/// `[google]` bound to an account (nothing is ever called), the default
/// provider as it is: for the rigs that only need the config to bind one.
pub(crate) fn google_on(c: &mut crate::Config) {
    c.google = crate::config::GoogleConfig {
        account: super::tests::ACCOUNT.into(),
        credentials: crate::config::GoogleCredentialNames::default(),
        ..Default::default()
    };
    c.secrets.insert(
        "google_client".into(),
        "op://vault/google client/notesPlain".into(),
    );
    c.secrets.insert(
        "google_refresh_token".into(),
        "file:/tmp/unused-google-refresh-token".into(),
    );
}

fn board() -> Arc<SecretBoard> {
    let b = SecretBoard::new(
        ["jev_api_key", "google_client", "google_refresh_token"].map(String::from),
        Instant::now(),
    );
    b.publish(
        BTreeMap::from([
            (
                "jev_api_key".to_string(),
                Ok(Secret::new("jev-test-key-0123456789".into())),
            ),
            ("google_client".to_string(), Ok(Secret::new(CLIENT.into()))),
            (
                "google_refresh_token".to_string(),
                Ok(Secret::new(REFRESH_TOKEN.into())),
            ),
        ]),
        "test",
    );
    b
}

/// The route rig of `tests_route` (`anthropic` and `zai`, the latter a
/// China-origin endpoint), with `[google]` pointed at `fake`, and the
/// Anthropic fake scripted by `script`.
fn rig(jev: Option<&FakeJev>, fake: &Fake, script: Vec<Scripted>) -> (RouteRig, Arc<FakeProvider>) {
    rig_on(jev, fake, script, false)
}

/// [`rig`], with `zai`'s `glm53` a Claude served from a host vouched EU when
/// `eu`: of no restricted origin, so only the floor for private content
/// keeps a turn off it (theseus-a1wvq.3 keeps every request off GLM itself).
fn rig_on(
    jev: Option<&FakeJev>,
    fake: &Fake,
    script: Vec<Scripted>,
    eu: bool,
) -> (RouteRig, Arc<FakeProvider>) {
    rig_tweaked(jev, fake, script, eu, |_| {})
}

/// [`rig_on`], with `tweak` applied to its config last.
pub(super) fn rig_tweaked(
    jev: Option<&FakeJev>,
    fake: &Fake,
    script: Vec<Scripted>,
    eu: bool,
    tweak: impl FnOnce(&mut crate::Config) + 'static,
) -> (RouteRig, Arc<FakeProvider>) {
    let claude = Arc::new(FakeProvider::scripted(script));
    let dir = tempfile::tempdir().unwrap();
    let google = config(dir.path(), fake, "file:/tmp/unused-google-refresh-token").google;
    let (c2, url) = (claude.clone(), fake.url());
    let r = rig_parts(
        jev,
        0,
        move |c| {
            c.google = google;
            c.google.endpoint = Some(url);
            c.secrets.insert(
                "google_client".into(),
                "op://vault/google client/notesPlain".into(),
            );
            c.secrets.insert(
                "google_refresh_token".into(),
                "file:/tmp/unused-google-refresh-token".into(),
            );
            if eu {
                c.serve_glm_unrestricted();
                c.vouch_zai(crate::catalog::ModelOrigin::Eu);
            }
            tweak(c);
        },
        move |p| {
            // After the load's check, which refuses a restricted profile in a
            // mode's list (theseus-a1wvq.4): the floor holds on one anyway.
            p.secrets = board();
            p.providers.insert("anthropic".into(), c2);
        },
    );
    (r, claude)
}

pub(super) async fn run_on(
    core: &Arc<crate::Core>,
    sid: &str,
    input: &str,
    profile: Option<&str>,
) -> anyhow::Result<theseus_protocol::TurnSubmitResult> {
    let rec: SessionRecord = core.store.get_session(sid).unwrap().unwrap();
    let (live, _) = core.live_profile();
    let target = core
        .runner
        .resolve_target(&live, profile, None, None)
        .unwrap();
    let sink = EventSink::new(core.bus.clone(), sid, None);
    core.runner
        .run(TurnRequest {
            prompt: None,
            session: rec,
            input: Some(input.into()),
            target,
            sink,
            author: "test".into(),
            attachments: vec![],
            arrived: None,
            reply_to: None,
            answer_at: None,
        })
        .await
}

pub(super) fn new_session(core: &crate::Core) -> String {
    let rec = SessionRecord::new(SessionKind::Conversation, None);
    core.store.put_session(&rec.session_id, &rec).unwrap();
    rec.session_id
}

use super::tests_calendar_cache::{ev, install, two, NOON, PERSONAL};
use crate::approval::{Answerer, Surface};
use crate::content::{Flag, ItemKind};
use crate::node::Node;

fn cli() -> Answerer {
    Answerer {
        label: "the CLI".into(),
        surface: Surface::Cli,
        discord: None,
        agent: None,
    }
}

/// The labels on the items of `sid`: the item, the flag, its source.
fn flags(core: &crate::Core, sid: &str) -> Vec<(String, String, String)> {
    crate::test_support::item_flags(core, sid)
}

/// The last tool result `tool` wrote in `sid`.
fn result_of(core: &crate::Core, sid: &str, tool: &str) -> Node {
    core.store
        .session_nodes(sid)
        .unwrap()
        .into_iter()
        .map(|(_, n)| n)
        .rfind(|n| matches!(&n.body, crate::node::Body::ToolResult { tool: t, .. } if t == tool))
        .unwrap_or_else(|| panic!("no {tool} result in {sid}"))
}

fn read_files() -> Vec<Scripted> {
    vec![
        call("c1", json!({"method": "drive.files.list"})),
        Scripted::text("Done."),
    ]
}

fn files(fake: &Fake) {
    fake.json(
        "GET",
        "/drive/v3/files",
        json!({"files": [{"id": "f1", "name": "Quarterly plan"}]}),
    );
}

fn read_calendar(id: &str, which: &str) -> Scripted {
    Scripted::tools("", &[(id, "calendar_events", json!({"calendar": which}))])
}

/// Test 1. A Google result raises `confidential`, where it is written, on
/// its own item, from the tool that made it: no model call (the rig has no
/// Jev), one label, its source `google.<tool>`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_google_result_raises_confidential_from_its_tool() {
    let fake = Fake::start().await;
    files(&fake);
    let (r, _) = rig(None, &fake, read_files());
    let sid = new_session(&r.core);
    assert!(flags(&r.core, &sid).is_empty());
    run_on(&r.core, &sid, "list my files", None).await.unwrap();
    let node = result_of(&r.core, &sid, "google.call");
    let named = |node: &str, flag: &str, source: &str| {
        (node.to_string(), flag.to_string(), source.to_string())
    };
    assert_eq!(
        flags(&r.core, &sid),
        [named(&node.id, "confidential", "google.call")]
    );
    let item = crate::item_labels::read(&r.core.store, &node.id)
        .unwrap()
        .expect("the item's record");
    assert_eq!(item.kind, ItemKind::ToolResult);
    assert_eq!(item.raised[0].flag, Flag::Confidential);
    assert!(item.raised[0].judgment.is_empty(), "no model raised it");
    assert!(
        r.core
            .store
            .get_meta::<String>(&format!("google.private.{sid}"))
            .unwrap()
            .is_none(),
        "the old marker writes no record"
    );
    // `theseus content` lists the item with its source; the conversation's own record holds nothing.
    let listed: theseus_protocol::ContentListResult = serde_json::from_value(
        crate::tests_route::call(&r.core, "content.list", json!({"session_id": sid})).await,
    )
    .unwrap();
    assert_eq!(listed.items.len(), 1, "{listed:?}");
    assert_eq!(listed.items[0].node, node.id);
    assert_eq!(listed.items[0].flags[0].source, "google.call");
    let rec: SessionRecord = r.core.store.get_session(&sid).unwrap().unwrap();
    assert!(rec.data.is_none());
    // A session that read nothing carries nothing.
    let other = new_session(&r.core);
    assert!(flags(&r.core, &other).is_empty());
}

/// Test 3. A sensitive calendar's read raises `personal`, an ordinary one's
/// `confidential`; the source is the tool's, the calendar named nowhere.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sensitive_calendar_raises_personal_and_an_ordinary_one_confidential() {
    let fake = Fake::start().await;
    let cals = install(&fake);
    cals.work.lock().unwrap().items = vec![ev("w1", "Board prep", NOON.0, NOON.1)];
    cals.personal.lock().unwrap().items = vec![ev("p1", "Dentist", NOON.0, NOON.1)];
    let (r, _) = rig_tweaked(
        None,
        &fake,
        vec![
            read_calendar("c1", "Work"),
            Scripted::text("Done."),
            read_calendar("c2", PERSONAL),
            Scripted::text("Done."),
        ],
        false,
        two,
    );
    let sensitive = new_session(&r.core);
    run_on(&r.core, &sensitive, "what is on my work calendar?", None)
        .await
        .unwrap();
    let f = flags(&r.core, &sensitive);
    assert_eq!(f.len(), 1, "{f:?}");
    assert_eq!(
        (f[0].1.as_str(), f[0].2.as_str()),
        ("personal", "google.calendar.events")
    );
    let plain = new_session(&r.core);
    run_on(&r.core, &plain, "what is on my personal calendar?", None)
        .await
        .unwrap();
    let f = flags(&r.core, &plain);
    assert_eq!(f.len(), 1, "{f:?}");
    assert_eq!(
        (f[0].1.as_str(), f[0].2.as_str()),
        ("confidential", "google.calendar.events")
    );
}

/// Test 5. A cleared label stays cleared on its item, and a result written after it raises its own, as any item does.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cleared_google_label_returns_only_with_a_later_result() {
    let fake = Fake::start().await;
    files(&fake);
    let (r, _) = rig(
        None,
        &fake,
        vec![
            call("c1", json!({"method": "drive.files.list"})),
            Scripted::text("Done."),
            Scripted::text("Nothing more to read."),
            call("c2", json!({"method": "drive.files.list"})),
            Scripted::text("Read again."),
        ],
    );
    let sid = new_session(&r.core);
    run_on(&r.core, &sid, "list my files", None).await.unwrap();
    let first = flags(&r.core, &sid)[0].0.clone();
    r.core.clear_label(&first, "confidential", cli()).unwrap();
    assert!(flags(&r.core, &sid).is_empty());
    // A turn that reads nothing raises nothing.
    run_on(&r.core, &sid, "thanks", None).await.unwrap();
    assert!(flags(&r.core, &sid).is_empty(), "the clearing sticks");
    // A later read raises it again, from the new result.
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    run_on(&r.core, &sid, "list them again", None)
        .await
        .unwrap();
    let f = flags(&r.core, &sid);
    assert_eq!(f.len(), 1, "{f:?}");
    assert_ne!(f[0].0, first, "from the later result");
}

/// Test 6. With `[content_based_security] session_flags = false` the source is
/// off with the mechanism: a Google read raises nothing, writes no marker and
/// tells the operator nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn with_session_flags_off_a_google_read_raises_nothing() {
    let fake = Fake::start().await;
    files(&fake);
    let (r, _) = rig_tweaked(
        None,
        &fake,
        vec![
            call("c1", json!({"method": "drive.files.list"})),
            Scripted::text("Done."),
        ],
        false,
        |c| {
            c.content_based_security.session_flags = false;
        },
    );
    let sid = new_session(&r.core);
    run_on(&r.core, &sid, "list my files", None).await.unwrap();
    assert!(flags(&r.core, &sid).is_empty());
    assert!(r
        .core
        .store
        .get_meta::<String>(&format!("google.private.{sid}"))
        .unwrap()
        .is_none());
}

/// Test 7. The label's entry time is the result node's, not the moment it lands; the label itself is stamped when it
/// was raised.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_labels_entry_time_is_the_result_nodes_and_not_when_it_lands() {
    let fake = Fake::start().await;
    files(&fake);
    let (r, _) = rig(None, &fake, read_files());
    let sid = new_session(&r.core);
    run_on(&r.core, &sid, "list my files", None).await.unwrap();
    let node = result_of(&r.core, &sid, "google.call");
    let later = node.created_at_ms + 60_000;
    let (label, entered_ms) = super::private::label(&node, later).expect("a Google result");
    assert_eq!(entered_ms, node.created_at_ms, "the node's entry time");
    assert_eq!(
        label.at_ms, later,
        "the label's own stamp is when it landed"
    );
    // A result that is no Google result raises nothing.
    let plain = Node::user(&sid, None, "test", "hello");
    assert!(super::private::label(&plain, later).is_none());
}

/// Test 8. A clearing sticks against the pack's verdict on the same Google result, which is both a deterministic label
/// source and an item the pack judges. The pack is held until the owner has cleared the label; its verdict is
/// `confidential: yes`; it lands, and the flag stays off.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_clearing_sticks_against_the_packs_verdict_on_the_same_google_result() {
    use theseus_judge::fake::Scripted as Jev;
    let jev = FakeJev::start().unwrap();
    for q in ["injection", "secret", "confidential", "personal"] {
        jev.script(
            q,
            Jev::Choice {
                option: "no".into(),
                confidence: 0.95,
            },
        );
    }
    crate::tests_route::mode(&jev, "trivial", 0.95);
    // Only the call that reads the Google result's own text is held, and it
    // finds the result confidential.
    jev.script_when(
        "Quarterly plan",
        None,
        "confidential",
        Jev::Choice {
            option: "yes".into(),
            confidence: 0.95,
        },
    );
    jev.hold_when("Quarterly plan");
    let fake = Fake::start().await;
    files(&fake);
    let (r, _) = rig_tweaked(Some(&jev), &fake, read_files(), false, |c| {
        // content.v2 live (the rigs turn it off), the rest as it is.
        c.judge.packs.remove(crate::judge::content::PACK);
        c.judge.total_secs = 10;
    });
    let sid = new_session(&r.core);
    run_on(&r.core, &sid, "list my files", None).await.unwrap();
    let google = result_of(&r.core, &sid, "google.call").id;
    // The pack's verdict on the Google result. The operator's own message is
    // judged too, and since theseus-gyjyo.7 its row lands at once (there is no
    // park between turns), so only the Google node's row says the hold ended.
    let landed = |core: &crate::Core| {
        super::tests::ledgered(core, "content.judged")
            .iter()
            .any(|j| j["node"] == google.as_str())
    };
    // The write site raised it; the pack's verdict is still held.
    assert_eq!(flags(&r.core, &sid).len(), 1);
    assert!(!landed(&r.core));
    r.core.clear_label(&google, "confidential", cli()).unwrap();
    let start = Instant::now();
    while !landed(&r.core) {
        // The ask reaches Jev off the turn's path, some time after the turn:
        // release whatever is held until it has landed.
        jev.release();
        assert!(
            start.elapsed() < std::time::Duration::from_secs(20),
            "the pack never landed"
        );
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let f = flags(&r.core, &sid);
    assert!(f.is_empty(), "the cleared flag came back: {f:?}");
    let item = crate::item_labels::read(&r.core.store, &google)
        .unwrap()
        .unwrap();
    assert_eq!((item.raised.len(), item.removed.len()), (1, 1), "{item:?}");
}
