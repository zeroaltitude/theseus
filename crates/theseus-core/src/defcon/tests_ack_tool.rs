//! `defcon.ack` through the whole core (issue 102, line 3): the model calls it in the owner's DM; his card names every
//! open hard signal it covers, whole, with the total; only his own press acknowledges, exactly what the card listed and
//! nothing raised after it, in the existing `defcon.acked` row with `via` naming the tool; Decline, an agent's
//! process, a channel and a yes in words acknowledge nothing; a shared place is not offered it; and it is deferred in
//! every place's first request.

use std::path::Path;
use std::sync::Arc;

use serde_json::{json, Value};
use theseus_protocol::{ConfirmPreview, LedgerKind, SessionKind, TurnSubmitResult};

use crate::ledger::LedgerRow;
use crate::policy::Posture;
use crate::provider::{FakeProvider, Scripted};
use crate::session::SessionRecord;
use crate::store::Store;
use crate::turn::TurnRequest;
use crate::{Config, Core};

/// The owner's Discord id, as `[places] owner` names it.
pub(super) const OWNER: u64 = 900_000_000_000_000_007;

pub(super) fn now() -> u64 {
    theseus_protocol::now_unix_ms()
}

/// A daemon started from a settings file (so the tool is registered), whose owner is [`OWNER`], with `script`.
pub(super) fn rig(dir: &Path, script: Vec<Scripted>) -> Arc<Core> {
    rig_with(dir, Arc::new(FakeProvider::scripted(script)))
}

/// [`rig`], answered by `fake`.
pub(super) fn rig_with(dir: &Path, fake: Arc<FakeProvider>) -> Arc<Core> {
    let root = dir.join("work");
    std::fs::create_dir_all(&root).unwrap();
    let mut cfg = Config::example();
    cfg.server.state_dir = dir.join("state").to_string_lossy().into_owned();
    cfg.tools.projects_dir = Some(root.canonicalize().unwrap().to_string_lossy().into_owned());
    cfg.tools.roots = vec![];
    cfg.policy.enforcement = Posture::Notify;
    cfg.places.owner = Some(vec![format!("discord:{OWNER}")]);
    cfg.config_file = Some(dir.join("theseus.toml"));
    cfg.index.enabled = false;
    cfg.validate().unwrap();
    let store = Store::open(&dir.join("store")).unwrap();
    Core::build(crate::rpc::Parts::for_tests(cfg, fake, store)).unwrap()
}

/// One call of `defcon_ack` with `input`, then a closing line.
pub(super) fn call(input: Value) -> Vec<Scripted> {
    vec![
        Scripted::tools("On it.", &[("t1", "defcon_ack", input)]),
        Scripted::text("Done."),
    ]
}

pub(super) fn write(core: &Core, kind: LedgerKind, data: Value) {
    core.store
        .append_ledger(&LedgerRow::new(kind, None, None, data))
        .unwrap();
}

/// The tool results of `sid`, for a failure's message.
pub(super) fn said(core: &Core, sid: &str) -> Vec<String> {
    core.store
        .session_nodes(sid)
        .unwrap()
        .into_iter()
        .filter_map(|(_, n)| match n.body {
            crate::node::Body::ToolResult { content, .. } => Some(content),
            _ => None,
        })
        .collect()
}

pub(super) fn rows(core: &Core, kind: &str) -> Vec<Value> {
    crate::test_support::rows(core, kind)
}

/// A conversation bound to `place`.
pub(super) fn session(core: &Core, place: &str) -> String {
    let r = SessionRecord::new(SessionKind::Conversation, None);
    core.store.put_session(&r.session_id, &r).unwrap();
    core.outbox.bind_place(place, &r.session_id).unwrap();
    r.session_id
}

/// The owner's own turn in `sid`, typed in person.
pub(super) async fn owners_turn(core: &Arc<Core>, sid: &str, input: &str) -> TurnSubmitResult {
    let mark = crate::view_gate::test_mark(&core.runner, sid, true);
    turn_as(core, sid, input, |s| {
        s.with_arrival(Some(mark)).from_owner(true)
    })
    .await
}

/// A turn in `sid` whose input arrives as `sink` says.
pub(super) async fn turn_as(
    core: &Arc<Core>,
    sid: &str,
    input: &str,
    sink: impl FnOnce(crate::bus::EventSink) -> crate::bus::EventSink,
) -> TurnSubmitResult {
    let rec: SessionRecord = core.store.get_session(sid).unwrap().unwrap();
    let (live, _) = core.live_profile();
    let target = core.runner.resolve_target(&live, None, None, None).unwrap();
    let sink = sink(crate::bus::EventSink::new(core.bus.clone(), sid, None));
    core.runner
        .run(TurnRequest {
            prompt: None,
            surface: None,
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
        .unwrap()
}

/// Two hard signals (a refused passphrase request, a quarantined completion) and a refused `GETINFO`, which is
/// none: the open hard ids, oldest first.
pub(super) fn two_hard(core: &Core) -> Vec<String> {
    core.defcon_step(now());
    write(
        core,
        LedgerKind::SigningRefused,
        json!({"request": "GET_PASSPHRASE", "pid": 7}),
    );
    write(
        core,
        LedgerKind::SigningRefused,
        json!({"request": "GETINFO", "arg": "pid", "pid": 8}),
    );
    write(
        core,
        LedgerKind::CompletionQuarantined,
        json!({"correlation_id": "c1"}),
    );
    core.defcon_step(now());
    let st = core.defcon_status();
    let ids: Vec<String> = st
        .open
        .iter()
        .filter(|s| s.hard)
        .map(|s| s.id.clone())
        .collect();
    assert_eq!(ids.len(), 2, "{:?}", st.open);
    ids
}

/// The card names every signal it covers, whole, and the total; only the owner's press acknowledges, exactly those,
/// and a signal raised after the card stays open. The row is `defcon.acked`, its `via` naming the tool.
#[tokio::test]
async fn the_owners_press_acknowledges_exactly_what_the_card_listed() {
    let dir = crate::scratch::tempdir();
    let core = rig(dir.path(), call(json!({})));
    let ids = two_hard(&core);
    let sid = session(&core, &format!("dm:{OWNER}"));
    let res = owners_turn(&core, &sid, "clear those false positives").await;
    assert_eq!(res.stop_reason, "awaiting_confirm", "{res:?}");
    let q = core.pending_confirms(&sid).unwrap().remove(0);
    assert_eq!(q.tool, super::ack_tool::TOOL);
    let p = q.preview.clone().expect("the card lists the signals");
    assert_eq!(p.kind, ConfirmPreview::POST, "a post: no surface cuts it");
    for id in &ids {
        assert!(p.body.contains(id.as_str()), "{id}: {}", p.body);
    }
    assert!(p.body.contains("Total: 2."), "{}", p.body);
    assert!(p.body.contains("signing_refused") && p.body.contains("completion_quarantined"));
    assert!(!p.body.contains("more"), "never cut: {}", p.body);
    assert_eq!(
        q.plain.as_ref().map(|w| w.what.as_str()),
        Some("acknowledge DEFCON's open hard signals")
    );

    // A hard signal raised after the card: the press does not cover it.
    std::thread::sleep(std::time::Duration::from_millis(5));
    write(
        &core,
        LedgerKind::SigningRefused,
        json!({"request": "EXPORT_KEY"}),
    );
    core.defcon_step(now());
    assert_eq!(core.defcon_status().hard, 3);

    // Not the owner's hand: an agent's process, a channel, a yes in words. Nothing is acknowledged.
    let agent = crate::approval::Answerer {
        label: "the CLI".into(),
        surface: crate::approval::Surface::Cli,
        discord: None,
        agent: Some("agent:claude".into()),
    };
    for who in [agent, crate::test_support::stranger()] {
        assert!(
            core.confirm_action_with(
                &q.correlation_id,
                true,
                None,
                who.clone(),
                Default::default()
            )
            .is_err(),
            "{who:?}"
        );
    }
    let typed = core
        .answer_plain_act(&q, "yes", None, crate::test_support::owner_cli())
        .unwrap_err();
    assert!(typed.contains("a yes in words does not count"), "{typed}");
    assert!(rows(&core, "defcon.acked").is_empty());

    core.confirm_action(
        &q.correlation_id,
        true,
        None,
        crate::test_support::owner_cli(),
    )
    .unwrap();
    let cont = core
        .continue_execution(&res.execution_id.unwrap())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(cont.output, "Done.");
    let acked = rows(&core, "defcon.acked");
    assert_eq!(acked.len(), 1, "{acked:?}: {:?}", said(&core, &sid));
    let mut got: Vec<String> = acked[0]["signals"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    got.sort();
    let mut want = ids.clone();
    want.sort();
    assert_eq!(got, want, "exactly what the card listed");
    assert_eq!(acked[0]["via"], "tool defcon_ack (cli)");
    assert_eq!(acked[0]["by"], "the CLI");
    assert_eq!(acked[0]["all"], false, "the card's ids are named");
    let st = core.defcon_status();
    assert_eq!(st.hard, 1, "the later one stays open: {:?}", st.open);
    assert!(st.open.iter().all(|s| !ids.contains(&s.id)));
}

/// Decline acknowledges nothing; one signal named acknowledges that one alone (`all` false); and a call naming a
/// signal that is not open is refused before any card.
#[tokio::test]
async fn decline_leaves_them_open_and_one_named_signal_is_acknowledged_alone() {
    let dir = crate::scratch::tempdir();
    let core = rig(dir.path(), call(json!({})));
    two_hard(&core);
    let sid = session(&core, &format!("dm:{OWNER}"));
    let res = owners_turn(&core, &sid, "acknowledge them").await;
    let q = core.pending_confirms(&sid).unwrap().remove(0);
    core.confirm_action(&q.correlation_id, false, Some("not yet"), "test")
        .unwrap();
    core.continue_execution(&res.execution_id.unwrap())
        .await
        .unwrap();
    assert!(rows(&core, "defcon.acked").is_empty());
    assert_eq!(core.defcon_status().hard, 2);

    // One signal named: the script is given once its id is known.
    let dir = crate::scratch::tempdir();
    let fake = Arc::new(FakeProvider::scripted(vec![]));
    let core = rig_with(dir.path(), fake.clone());
    let one = two_hard(&core)[0].clone();
    fake.script
        .lock()
        .unwrap()
        .extend(call(json!({"signal": one})));
    let sid = session(&core, &format!("dm:{OWNER}"));
    let res = owners_turn(&core, &sid, "acknowledge the first").await;
    let q = core.pending_confirms(&sid).unwrap().remove(0);
    let body = q.preview.clone().unwrap().body;
    assert!(body.contains(&one) && body.contains("Total: 1."), "{body}");
    core.confirm_action(
        &q.correlation_id,
        true,
        None,
        crate::test_support::owner_cli(),
    )
    .unwrap();
    core.continue_execution(&res.execution_id.unwrap())
        .await
        .unwrap();
    let acked = rows(&core, "defcon.acked");
    assert_eq!(acked.len(), 1, "{:?}", said(&core, &sid));
    assert_eq!(acked[0]["signals"], json!([one]));
    assert_eq!(acked[0]["all"], false);
    assert_eq!(core.defcon_status().hard, 1);
}

/// A shared place is not offered it: the call is refused and no card is made.
#[tokio::test]
async fn a_shared_place_gets_no_card() {
    let dir = crate::scratch::tempdir();
    let core = rig(dir.path(), call(json!({})));
    two_hard(&core);
    let sid = session(&core, "channel:555000111");
    let res = owners_turn(&core, &sid, "acknowledge them").await;
    assert_ne!(res.stop_reason, "awaiting_confirm", "{res:?}");
    assert!(core.pending_confirms(&sid).unwrap().is_empty());
    assert!(rows(&core, "defcon.acked").is_empty());
    assert_eq!(core.defcon_status().hard, 2);
}

/// Deferred everywhere: on the owner's shape started from a file (where it is registered), no place's first request
/// loads it, and its family is its own.
#[test]
fn it_is_deferred_in_every_places_first_request() {
    let (started, _dir) =
        crate::tests_first_request::rig_started(crate::tests_first_request::OWNER_SHAPE);
    assert!(started.tools.registry.get(super::ack_tool::TOOL).is_some());
    assert_eq!(
        crate::tools_defer::family::of_wire(super::ack_tool::WIRE),
        "defcon"
    );
    for kind in crate::tools_defer::PlaceKind::ALL {
        let place = kind.as_str();
        let loaded = started.first_request(place).unwrap().loaded;
        assert!(
            !loaded.iter().any(|t| t == super::ack_tool::WIRE),
            "{place}: {loaded:?}"
        );
    }
}

/// Review r1's B2: what the card showed is frozen when it is made. A hard row written before the call but read by the
/// tender only after the card was drawn (so its time is inside the bound) is not acknowledged, and every later drawing
/// of the card is the first one. A card whose kept copy is gone acknowledges nothing.
#[tokio::test]
async fn a_signal_the_card_never_showed_is_not_acknowledged() {
    let dir = crate::scratch::tempdir();
    let core = rig(dir.path(), call(json!({})));
    core.defcon_step(now());
    write(
        &core,
        LedgerKind::SigningRefused,
        json!({"request": "GET_PASSPHRASE"}),
    );
    core.defcon_step(now());
    let shown = core.defcon_status().open[0].id.clone();
    // Written now, before the call is planned, and not read by the tender until after the card.
    write(
        &core,
        LedgerKind::CompletionQuarantined,
        json!({"correlation_id": "c9"}),
    );
    let sid = session(&core, &format!("dm:{OWNER}"));
    let res = owners_turn(&core, &sid, "acknowledge them").await;
    let q = core.pending_confirms(&sid).unwrap().remove(0);
    let first = q.preview.clone().unwrap().body;
    assert!(
        first.contains(&shown) && first.contains("Total: 1."),
        "{first}"
    );
    core.defcon_step(now());
    assert_eq!(
        core.defcon_status().hard,
        2,
        "the tender has read the second row now"
    );
    let again = core.pending_confirms(&sid).unwrap().remove(0);
    assert_eq!(again.preview.unwrap().body, first, "the card is frozen");
    core.confirm_action(
        &q.correlation_id,
        true,
        None,
        crate::test_support::owner_cli(),
    )
    .unwrap();
    core.continue_execution(&res.execution_id.unwrap())
        .await
        .unwrap();
    let acked = rows(&core, "defcon.acked");
    assert_eq!(acked.len(), 1, "{:?}", said(&core, &sid));
    assert_eq!(acked[0]["signals"], json!([shown]));
    assert_eq!(
        core.defcon_status().hard,
        1,
        "the one the card never showed stays open"
    );

    // A card whose kept copy is gone: nothing is acknowledged.
    let dir = crate::scratch::tempdir();
    let core = rig(dir.path(), call(json!({})));
    two_hard(&core);
    let sid = session(&core, &format!("dm:{OWNER}"));
    let res = owners_turn(&core, &sid, "acknowledge them").await;
    let q = core.pending_confirms(&sid).unwrap().remove(0);
    core.store
        .delete_meta(&format!(
            "{}{}",
            super::ack_tool::CARD_KEY,
            q.correlation_id
        ))
        .unwrap();
    core.confirm_action(
        &q.correlation_id,
        true,
        None,
        crate::test_support::owner_cli(),
    )
    .unwrap();
    core.continue_execution(&res.execution_id.unwrap())
        .await
        .unwrap();
    assert!(rows(&core, "defcon.acked").is_empty());
    assert_eq!(core.defcon_status().hard, 2);
}

/// Review r2's B2: the card is frozen once, whoever draws it first. One drawing is inside its own list's making when a
/// second begins; the second waits, and both, and the store, get the first's card, never the second's candidate.
#[test]
fn two_first_drawings_of_a_card_get_the_same_frozen_card() {
    use super::ack_tool::{card_of, freeze, Card};
    let dir = crate::scratch::tempdir();
    let store = Arc::new(Store::open(&dir.path().join("store")).unwrap());
    let card = |id: &str| Card {
        ids: vec![id.into()],
        body: format!("card {id}"),
    };
    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let first = {
        let (store, a) = (store.clone(), card("A"));
        std::thread::spawn(move || {
            freeze(&store, "act_1", move || {
                entered_tx.send(()).unwrap();
                release_rx.recv().unwrap();
                a
            })
        })
    };
    entered_rx.recv().unwrap();
    let called = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let second = {
        let (store, b, called) = (store.clone(), card("B"), called.clone());
        std::thread::spawn(move || {
            freeze(&store, "act_1", move || {
                called.store(true, std::sync::atomic::Ordering::SeqCst);
                b
            })
        })
    };
    std::thread::sleep(std::time::Duration::from_millis(100));
    release_tx.send(()).unwrap();
    let (one, two) = (first.join().unwrap(), second.join().unwrap());
    assert_eq!(one, Some(card("A")));
    assert_eq!(
        two,
        Some(card("A")),
        "the second drawing gets the first's card"
    );
    assert_eq!(card_of(&store, "act_1"), Some(card("A")));
    assert!(
        !called.load(std::sync::atomic::Ordering::SeqCst),
        "the losing drawing never makes a candidate"
    );
}

/// The call refused in a turn, before any card: nothing waits, nothing is acknowledged, and the result says why.
pub(super) fn refused_here(core: &Core, sid: &str, res: &TurnSubmitResult, says: &str, who: &str) {
    assert_ne!(res.stop_reason, "awaiting_confirm", "{who}: {res:?}");
    assert!(
        core.pending_confirms(sid).unwrap().is_empty(),
        "{who}: a card was raised"
    );
    let results = said(core, sid);
    assert_eq!(results.len(), 1, "{who}: {results:?}");
    assert!(results[0].contains(says), "{who}: {}", results[0]);
    assert!(
        rows(core, "defcon.acked").is_empty(),
        "{who}: it acknowledged"
    );
}

/// The wall, as `proc.sudo`'s (issue 91; `config_change::tests_wall`'s cases): the owner's own turn in a private place
/// may call it, a guild channel he trusts included, and nobody else's. Another person's turn in that channel, a task and
/// a shared channel are each refused before any card; his DM and the terminal ask.
#[tokio::test]
async fn only_the_owners_own_private_turn_may_call_it() {
    let trusted = "channel:900000000000000078";
    let fresh = || {
        let dir = crate::scratch::tempdir();
        let core = rig(dir.path(), call(json!({})));
        two_hard(&core);
        core.bind_places(vec![crate::places::BoundPlace {
            target: format!("discord:{trusted}"),
            name: "#lab".into(),
            private: true,
            ..Default::default()
        }]);
        (core, dir)
    };
    // His own turn in the channel he trusts asks, as in his DM.
    let (core, _d) = fresh();
    let sid = session(&core, trusted);
    let mark = crate::config_change::tests_wall::mark_of(OWNER, true);
    let res = turn_as(&core, &sid, "acknowledge them", |s| {
        s.with_arrival(Some(mark)).from_owner(true)
    })
    .await;
    assert_eq!(res.stop_reason, "awaiting_confirm", "{res:?}");
    // Another person's turn in it.
    let (core, _d) = fresh();
    let sid = session(&core, trusted);
    let guest = crate::config_change::tests_wall::mark_of(OWNER + 404, false);
    let res = turn_as(&core, &sid, "acknowledge them", |s| {
        s.with_arrival(Some(guest))
    })
    .await;
    refused_here(
        &core,
        &sid,
        &res,
        crate::config_change::wall::OTHERS_TAIL,
        "a guest",
    );
    // A shared channel.
    let (core, _d) = fresh();
    let place = "channel:900000000000000077";
    let sid = session(&core, place);
    let res = owners_turn(&core, &sid, "acknowledge them").await;
    refused_here(&core, &sid, &res, "not offered in a shared one", place);
    // A task's session.
    let (core, _d) = fresh();
    let parent = session(&core, "dm:1");
    let mut rec = SessionRecord::new(SessionKind::Task, None);
    rec.task = Some(crate::session::TaskOf {
        parent_session: parent,
        parent_execution: "exe_none".into(),
        by: "call_none".into(),
        target: None,
        arrangement: None,
        check: None,
        notify_done: false,
    });
    core.store.put_session(&rec.session_id, &rec).unwrap();
    let res = owners_turn(&core, &rec.session_id, "acknowledge them").await;
    refused_here(
        &core,
        &rec.session_id,
        &res,
        "not for a task's session",
        "a task",
    );
    // His DM and his terminal ask.
    for place in [Some(format!("dm:{OWNER}")), None] {
        let (core, _d) = fresh();
        let sid = match &place {
            Some(p) => session(&core, p),
            None => {
                let r = SessionRecord::new(SessionKind::Conversation, None);
                core.store.put_session(&r.session_id, &r).unwrap();
                r.session_id
            }
        };
        let res = owners_turn(&core, &sid, "acknowledge them").await;
        assert_eq!(res.stop_reason, "awaiting_confirm", "{place:?}: {res:?}");
    }
}
