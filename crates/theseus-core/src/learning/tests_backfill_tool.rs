//! `judge.backfill` through the whole core (issue 125): the model calls it in the owner's DM; the card says what goes
//! to the judge (the turns, the sessions, the text, the estimate); only his own press runs it, exactly the turns the
//! card counted and none recorded after it, once, in the existing `judge.backfill` row whose `consent` names the call;
//! an agent's process, a channel and a yes in words send nothing; a shared place gets no card; and it is deferred.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use theseus_judge::fake::FakeJev;
use theseus_protocol::{ConfirmPreview, SessionKind, TurnSubmitResult};

use super::backfill_tool::{first_run, TOOL, WIRE};
use crate::provider::Scripted;
use crate::session::SessionRecord;
use crate::turn::TurnRequest;
use crate::Core;

/// The owner's Discord id, as `[places] owner` names it.
const OWNER: u64 = 900_000_000_000_000_011;

/// A daemon started from a settings file (so the tool is registered), whose owner is [`OWNER`], every pack off but
/// as the backfill reads them, answered by `script`.
fn rig(dir: &std::path::Path, script: Vec<Scripted>, jev: &FakeJev) -> crate::tests_judge::Rig {
    let file = dir.join("theseus.toml");
    crate::tests_replay::rig(script, jev, move |c| {
        c.places.owner = Some(vec![format!("discord:{OWNER}")]);
        c.config_file = Some(file);
    })
}

fn session(core: &Core, place: &str) -> String {
    let r = SessionRecord::new(SessionKind::Conversation, None);
    core.store.put_session(&r.session_id, &r).unwrap();
    core.outbox.bind_place(place, &r.session_id).unwrap();
    r.session_id
}

/// The owner's own turn in `sid`, typed in person.
async fn owners_turn(core: &Arc<Core>, sid: &str, input: &str) -> TurnSubmitResult {
    let mark = crate::view_gate::test_mark(&core.runner, sid, true);
    let rec: SessionRecord = core.store.get_session(sid).unwrap().unwrap();
    let (live, _) = core.live_profile();
    let target = core.runner.resolve_target(&live, None, None, None).unwrap();
    let sink = crate::bus::EventSink::new(core.bus.clone(), sid, None)
        .with_arrival(Some(mark))
        .from_owner(true);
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

fn call() -> Scripted {
    let since = crate::judge::spend::local_day(theseus_protocol::now_unix_ms());
    Scripted::tools(
        "I'll ask you first.",
        &[(
            "t1",
            WIRE,
            json!({"classification": "loop.v3", "since": since}),
        )],
    )
}

fn rows(core: &Core, kind: &str) -> Vec<Value> {
    crate::test_support::rows(core, kind)
}

/// Wait until a `judge.backfill` row is written.
async fn until_backfilled(core: &Core) -> Vec<Value> {
    let t0 = Instant::now();
    loop {
        let r = rows(core, "judge.backfill");
        if !r.is_empty() {
            return r;
        }
        assert!(
            t0.elapsed() < Duration::from_secs(20),
            "no judge.backfill row"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The card says what goes to the judge; an agent's process, a channel and a yes in words send nothing; the owner's
/// press runs exactly the turns the card counted, once, and not a turn recorded after the card.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_owners_press_sends_exactly_what_the_card_counted() {
    let _clock = crate::test_support::pin_mid_period();
    let jev = FakeJev::start().unwrap();
    let dir = crate::scratch::tempdir();
    let script = vec![
        Scripted::text("Done: the herons."),
        Scripted::text("Done: the wrens."),
        call(),
        Scripted::text("Done: the gulls."),
        Scripted::text("Asked."),
    ];
    let r = rig(dir.path(), script, &jev);
    let core = &r.core;
    crate::tests_judge::turn(core, None, "Count the herons.").await;
    crate::tests_judge::turn(core, None, "Count the wrens.").await;
    let sid = session(core, &format!("dm:{OWNER}"));
    let res = owners_turn(core, &sid, "judge my history with the loop classification").await;
    assert_eq!(res.stop_reason, "awaiting_confirm", "{res:?}");
    let q = core.pending_confirms(&sid).unwrap().remove(0);
    assert_eq!(q.tool, TOOL);
    let p = q.preview.clone().expect("the card says what is sent");
    assert_eq!(p.kind, ConfirmPreview::POST, "a post: no surface cuts it");
    for want in [
        "loop.v3",
        "2 recorded turns from 2 sessions",
        "of text in all",
        "Estimated cost:",
        "replay_limit_usd",
        "Approve runs exactly these 2, once",
    ] {
        assert!(p.body.contains(want), "{want}: {}", p.body);
    }
    // A turn recorded after the card: the press does not cover it.
    crate::tests_judge::turn(core, None, "Count the gulls.").await;

    // Not the owner's hand: an agent's process, a channel, a yes in words. Nothing is sent.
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
    assert!(rows(core, "judge.backfill").is_empty());
    assert!(jev.seen().is_empty(), "nothing went to Jev");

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
    let done = until_backfilled(core).await;
    assert_eq!(done.len(), 1, "{done:?}");
    assert_eq!(done[0]["judged"], 2, "exactly the card's two: {done:?}");
    assert_eq!(
        done[0]["consent"],
        format!("press:{}", q.correlation_id),
        "the row names the call it ran on"
    );
    assert_eq!(
        jev.seen().len(),
        2,
        "two states sent, the gulls' not among them"
    );
    // Once: the call's run is marked, and a second start is refused.
    assert!(!first_run(&core.store, &q.correlation_id));
}

/// Decline sends nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn decline_sends_nothing() {
    let _clock = crate::test_support::pin_mid_period();
    let jev = FakeJev::start().unwrap();
    let dir = crate::scratch::tempdir();
    let r = rig(
        dir.path(),
        vec![Scripted::text("Done."), call(), Scripted::text("Fine.")],
        &jev,
    );
    let core = &r.core;
    crate::tests_judge::turn(core, None, "Count the herons.").await;
    let sid = session(core, &format!("dm:{OWNER}"));
    let res = owners_turn(core, &sid, "judge my history").await;
    let q = core.pending_confirms(&sid).unwrap().remove(0);
    core.confirm_action(&q.correlation_id, false, Some("not now"), "test")
        .unwrap();
    core.continue_execution(&res.execution_id.unwrap())
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(rows(core, "judge.backfill").is_empty());
    assert!(jev.seen().is_empty());
}

/// A shared place is not offered it: the call is refused and no card is made.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shared_place_gets_no_card() {
    let jev = FakeJev::start().unwrap();
    let dir = crate::scratch::tempdir();
    let r = rig(dir.path(), vec![call(), Scripted::text("Refused.")], &jev);
    let core = &r.core;
    let sid = session(core, "channel:555000111");
    let res = owners_turn(core, &sid, "judge my history").await;
    assert_ne!(res.stop_reason, "awaiting_confirm", "{res:?}");
    assert!(core.pending_confirms(&sid).unwrap().is_empty());
    assert!(jev.seen().is_empty());
}

/// Deferred everywhere, in its own family.
#[test]
fn it_is_deferred_in_its_own_family() {
    assert_eq!(crate::tools_defer::family::of_wire(WIRE), "owner-runs");
    let (started, _dir) =
        crate::tests_first_request::rig_started(crate::tests_first_request::OWNER_SHAPE);
    assert!(started.tools.registry.get(TOOL).is_some());
    for kind in crate::tools_defer::PlaceKind::ALL {
        let loaded = started.first_request(kind.as_str()).unwrap().loaded;
        assert!(!loaded.iter().any(|t| t == WIRE), "{kind:?}: {loaded:?}");
    }
}

/// A turn in `sid` whose input arrives as `sink` says.
async fn turn_as(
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

fn refused_here(core: &Core, sid: &str, res: &TurnSubmitResult, says: &str, who: &str) {
    assert_ne!(res.stop_reason, "awaiting_confirm", "{who}: {res:?}");
    assert!(
        core.pending_confirms(sid).unwrap().is_empty(),
        "{who}: a card was raised"
    );
    let results: Vec<String> = core
        .store
        .session_nodes(sid)
        .unwrap()
        .into_iter()
        .filter_map(|(_, n)| match n.body {
            crate::node::Body::ToolResult { content, .. } => Some(content),
            _ => None,
        })
        .collect();
    assert_eq!(results.len(), 1, "{who}: {results:?}");
    assert!(results[0].contains(says), "{who}: {}", results[0]);
    assert!(rows(core, "judge.backfill").is_empty(), "{who}: it ran");
}

/// The wall, as `defcon.ack`'s (`config_change::tests_wall`'s cases): the owner's own turn in a private place may call
/// it, a guild channel he trusts included, and nobody else's. Another person's turn in that channel, a task and a
/// shared channel are each refused before any card; his DM and the terminal ask.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_owners_own_private_turn_may_call_it() {
    let trusted = "channel:900000000000000078";
    let jev = FakeJev::start().unwrap();
    let fresh = || {
        let dir = crate::scratch::tempdir();
        let r = rig(dir.path(), vec![call(), Scripted::text("Fine.")], &jev);
        r.core.bind_places(vec![crate::places::BoundPlace {
            target: format!("discord:{trusted}"),
            name: "#lab".into(),
            private: true,
            ..Default::default()
        }]);
        (r, dir)
    };
    // His own turn in the channel he trusts asks, as in his DM.
    let (r, _d) = fresh();
    let sid = session(&r.core, trusted);
    let mark = crate::config_change::tests_wall::mark_of(OWNER, true);
    let res = turn_as(&r.core, &sid, "judge my history", |s| {
        s.with_arrival(Some(mark)).from_owner(true)
    })
    .await;
    assert_eq!(res.stop_reason, "awaiting_confirm", "{res:?}");
    // Another person's turn in it.
    let (r, _d) = fresh();
    let sid = session(&r.core, trusted);
    let guest = crate::config_change::tests_wall::mark_of(OWNER + 404, false);
    let res = turn_as(&r.core, &sid, "judge my history", |s| {
        s.with_arrival(Some(guest))
    })
    .await;
    refused_here(
        &r.core,
        &sid,
        &res,
        crate::config_change::wall::OTHERS_TAIL,
        "a guest",
    );
    // A shared channel.
    let (r, _d) = fresh();
    let place = "channel:900000000000000077";
    let sid = session(&r.core, place);
    let res = owners_turn(&r.core, &sid, "judge my history").await;
    refused_here(&r.core, &sid, &res, "not offered in a shared one", place);
    // A task's session.
    let (r, _d) = fresh();
    let parent = session(&r.core, "dm:1");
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
    r.core.store.put_session(&rec.session_id, &rec).unwrap();
    let res = owners_turn(&r.core, &rec.session_id, "judge my history").await;
    refused_here(
        &r.core,
        &rec.session_id,
        &res,
        "not for a task's session",
        "a task",
    );
    // His DM and his terminal ask.
    for place in [Some(format!("dm:{OWNER}")), None] {
        let (r, _d) = fresh();
        let sid = match &place {
            Some(p) => session(&r.core, p),
            None => {
                let s = SessionRecord::new(SessionKind::Conversation, None);
                r.core.store.put_session(&s.session_id, &s).unwrap();
                s.session_id
            }
        };
        let res = owners_turn(&r.core, &sid, "judge my history").await;
        assert_eq!(res.stop_reason, "awaiting_confirm", "{place:?}: {res:?}");
    }
}
