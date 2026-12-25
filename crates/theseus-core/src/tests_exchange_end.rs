//! What is due at a conversation's exchange end (`judge::exchange_end`), the
//! rig its readers' tests share, and the parked-task invariant (M5 step 28b;
//! design §3, "28b"): parked detection on scripted states.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use serde_json::json;
use theseus_judge::fake::FakeJev;
use theseus_kernel::{Execution, PendingWake, Stopped, Wake};
use theseus_protocol::{OntologyCategoryAddParams, SessionKind, TurnSubmitResult};

use crate::bus::EventSink;
use crate::config::{JudgePackConfig, PackMode};
use crate::judge::exchange_end::{due, is_human, Mark, Trigger, EVERY, QUIET_MS};
use crate::node::{Node, Origin as NodeOrigin};
use crate::places::BoundPlace;
use crate::provider::{FakeProvider, Scripted};
use crate::rpc::{Core, Parts};
use crate::secrets::{Secret, SecretBoard};
use crate::session::SessionRecord;
use crate::store::Store;
use crate::turn::TurnRequest;
use crate::Config;

pub(crate) const OWNER: u64 = 271_828_182_845_904_523;
/// A guild channel the bindings file binds, shared.
const LAB: u64 = 314_159_265_358_979_323;

// ---------------------------------------------------------------- the trigger

/// A node of `origin` at minute `min`.
fn at(min: u64, n: Node) -> Node {
    let mut n = n;
    n.created_at_ms = 1_000_000_000 + min * 60_000;
    n
}

fn human(min: u64) -> Node {
    at(
        min,
        Node::user("ses_t", Some("turn_t"), "op", "the tide is high"),
    )
}

fn reply(min: u64) -> Node {
    at(
        min,
        Node::relayed("ses_t", Some("turn_t"), NodeOrigin::Agent, "model", "ok"),
    )
}

/// A message the model reads as the user's that no operator typed: a
/// wake's note, a task's report.
fn relayed(min: u64) -> Node {
    at(
        min,
        Node::relayed(
            "ses_t",
            None,
            NodeOrigin::Harness,
            "harness",
            "a wake came due",
        ),
    )
}

fn numbered(nodes: Vec<Node>) -> Vec<(u64, Node)> {
    nodes
        .into_iter()
        .enumerate()
        .map(|(i, n)| (i as u64 + 1, n))
        .collect()
}

/// Ten human messages since the last judgment bring one; nine do not, and
/// neither do the harness's messages, a task's report, or the replies.
#[test]
fn the_exchange_end_trigger_counts_human_messages_since_the_last() {
    let mut nodes = Vec::new();
    for i in 0..EVERY as u64 - 1 {
        nodes.push(human(i));
        nodes.push(reply(i));
        nodes.push(relayed(i));
    }
    assert_eq!(
        due(&numbered(nodes.clone()), None),
        None,
        "nine human messages"
    );
    assert_eq!(
        nodes.iter().filter(|n| !is_human(n)).count(),
        2 * (EVERY - 1),
        "the replies and the relayed messages are not human"
    );
    nodes.push(human(9));
    assert_eq!(due(&numbered(nodes), None), Some(Trigger::Count));
}

/// The first exchange end after 30 minutes' quiet brings one when anything
/// new arrived: the gap before the exchange's first human message (or the
/// mark's message, when the exchange is the first thing after it); a
/// session's first message is never quiet.
#[test]
fn the_exchange_end_trigger_reads_thirty_minutes_quiet() {
    let quiet = QUIET_MS / 60_000;
    // A reply, then a burst of two messages after the quiet.
    let after = numbered(vec![
        reply(0),
        human(quiet),
        human(quiet + 1),
        reply(quiet + 2),
    ]);
    assert_eq!(due(&after, None), Some(Trigger::Quiet));
    let after = numbered(vec![reply(0), human(quiet - 1), reply(quiet)]);
    assert_eq!(due(&after, None), None, "29 minutes is not quiet");
    // A session's first message: nothing before it.
    assert_eq!(due(&numbered(vec![human(0), reply(1)]), None), None);
    // Right after a judgment, the mark's message is what came before.
    let mark = Mark {
        judgment: "jdg_x".into(),
        through: 0,
        through_ms: 1_000_000_000,
        at_ms: 0,
    };
    let after = numbered(vec![human(quiet), reply(quiet + 1)]);
    assert_eq!(due(&after, Some(&mark)), Some(Trigger::Quiet));
    // Nothing new since the mark: nothing to judge, however quiet.
    assert_eq!(due(&numbered(vec![reply(quiet * 3)]), Some(&mark)), None);
}

// ------------------------------------------------------- through the core

pub(crate) struct Rig {
    pub(crate) core: Arc<Core>,
    pub(crate) fake: Arc<FakeProvider>,
    _dir: tempfile::TempDir,
}

fn board() -> Arc<SecretBoard> {
    let b = SecretBoard::new(["jev_api_key".to_string()], Instant::now());
    b.publish(
        BTreeMap::from([(
            "jev_api_key".to_string(),
            Ok(Secret::new("jev-test-key-0123456789".into())),
        )]),
        "test",
    );
    b
}

fn texts(n: usize) -> Vec<Scripted> {
    (0..n)
        .map(|i| Scripted::text(&format!("Noted {i}.")))
        .collect()
}

/// A core with the judge on (against `jev`), every wired pack off, so each
/// judgment Jev sees is the one a test turns on; the owner named, the owner's
/// DM and a shared channel bound, and the topics `harbor` and `garden`
/// declared.
pub(crate) fn rig(jev: Option<&FakeJev>, turns: usize, tweak: impl FnOnce(&mut Config)) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = Config::example();
    cfg.server.state_dir = dir.path().to_string_lossy().into_owned();
    cfg.tools.roots = vec![];
    cfg.places.owner = Some(vec![format!("discord:{OWNER}")]);
    if let Some(j) = jev {
        // Recall (on by default, theseus-is8t) brings its own judgments and
        // frames: these tests count their own alone.
        cfg.memory.mode = crate::config::MemoryMode::Off;
        cfg.judge.enabled = true;
        cfg.judge.api_base = j.base();
        cfg.judge.connect_secs = 1;
        // `judge.total_secs` bounds a call: at 1 s a loaded host abandoned it
        // before it answered, and a test failed on a count that looked like a
        // product bug (the shape of theseus-2yh04). Raised past any run's
        // work: it times nothing, since a call ends as its verdict lands. A
        // test that wants a short budget sets its own in its tweak.
        cfg.judge.total_secs = 30;
    }
    for pack in crate::judge::WIRED {
        cfg.judge.packs.insert(
            (*pack).into(),
            JudgePackConfig {
                mode: Some(PackMode::Off),
                ..Default::default()
            },
        );
    }
    tweak(&mut cfg);
    cfg.validate().unwrap();
    let store = Store::open(&dir.path().join("store")).unwrap();
    let fake = Arc::new(FakeProvider::scripted(texts(turns)));
    let mut p = Parts::for_tests(cfg, fake.clone(), store);
    p.secrets = board();
    let core = Core::build(p).unwrap();
    crate::tests_judge::warm(&core);
    core.bind_places(vec![
        BoundPlace {
            target: format!("discord:dm:{OWNER}"),
            name: "DM @wren".into(),
            private: false,
            ..Default::default()
        },
        BoundPlace {
            target: format!("discord:channel:{LAB}"),
            name: "#lab".into(),
            private: false,
            ..Default::default()
        },
    ]);
    for (name, desc) in [
        ("harbor", "Tides, moorings, the harbour master."),
        ("garden", "Irrigation, planting plans, seasonal chores."),
    ] {
        core.ontology_category_add(
            &OntologyCategoryAddParams {
                name: name.into(),
                description: Some(desc.into()),
                ..Default::default()
            },
            "the CLI",
        )
        .unwrap();
    }
    Rig {
        core,
        fake,
        _dir: dir,
    }
}

/// A conversation, posting to `place` when given (none: the CLI's).
pub(crate) fn session(core: &Core, place: Option<&str>) -> String {
    let r = SessionRecord::new(SessionKind::Conversation, None);
    core.store.put_session(&r.session_id, &r).unwrap();
    if let Some(p) = place {
        core.outbox.bind_place(p, &r.session_id).unwrap();
    }
    r.session_id
}

pub(crate) async fn turn(core: &Arc<Core>, sid: &str, input: &str) -> TurnSubmitResult {
    let rec = core
        .store
        .get_session::<SessionRecord>(sid)
        .unwrap()
        .unwrap();
    let (live, _) = core.live_profile();
    let target = core.runner.resolve_target(&live, None, None, None).unwrap();
    let sink = EventSink::new(core.bus.clone(), sid, None);
    core.runner
        .run(TurnRequest {
            session: rec,
            input: Some(input.into()),
            target,
            sink,
            author: "op".into(),
            attachments: vec![],
            arrived: None,
            reply_to: None,
            prompt: None,
            answer_at: None,
            surface: None,
        })
        .await
        .unwrap()
}

/// `n` messages about moorings, one turn each; the last turn's result.
pub(crate) async fn moorings(core: &Arc<Core>, sid: &str, n: usize) -> TurnSubmitResult {
    let mut last = None;
    for i in 0..n {
        last = Some(
            turn(
                core,
                sid,
                &format!("Mooring line {i}: is it chafing at low tide?"),
            )
            .await,
        );
    }
    last.unwrap()
}

// --------------------------------------------------------- parked tasks

const H: u64 = 3_600_000;
const NOW: u64 = 100 * H;

fn task(state: &str, wake: Option<Wake>) -> Execution {
    let mut e: Execution = serde_json::from_value(json!({
        "id": "exe_dock", "schema": 2, "session_id": "ses_0000dock01", "kind": "task",
        "state": state, "authority": {"principal": "operator"},
        "budget": theseus_kernel::Budget::new(1_000_000),
        "turns": 1, "interrupted": 0, "created_at_ms": 0, "updated_at_ms": NOW - 2 * H,
    }))
    .unwrap();
    e.wake = wake;
    e
}

fn blocked_by(e: &Execution, asked: Option<u64>) -> Option<&'static str> {
    crate::parked::blocker(e, |_| asked, NOW).map(|(b, _, _)| b)
}

/// Parked detection on scripted states: a task that can progress by itself
/// (a turn, a queue place, a job, a due time, its own wake, a report or a
/// resume for the driver, a question younger than a day) is not listed;
/// one waiting on input, stopped, on a day-old question, blocked, or on
/// nothing is, with its blocker. A conversation is never a parked task.
#[test]
fn parked_tasks_are_detected_on_scripted_states() {
    use theseus_kernel::Wake::*;
    let fresh = Some(NOW - 23 * H);
    let stale = Some(NOW - 25 * H);
    let can = [
        task("running", None),
        task("queued", None),
        task(
            "waiting",
            Some(Actions {
                correlation_ids: vec!["act_job".into()],
            }),
        ),
        task("waiting", Some(DueAt { at_ms: NOW + H })),
        task(
            "waiting",
            Some(Execution {
                execution_id: "exe_other".into(),
            }),
        ),
    ];
    for e in &can {
        assert_eq!(blocked_by(e, None), None, "{:?}", e.state);
    }
    let confirm = task(
        "waiting",
        Some(Confirm {
            confirm_id: "act_ask".into(),
        }),
    );
    assert_eq!(blocked_by(&confirm, fresh), None, "a question 23 h old");
    assert_eq!(blocked_by(&confirm, stale), Some("approval"));
    let (_, detail, since) = crate::parked::blocker(&confirm, |_| stale, NOW).unwrap();
    assert_eq!(detail, "an approval unanswered for 25 h");
    assert_eq!(since, NOW - 25 * H);
    let budget = task(
        "waiting",
        Some(Budget {
            correlation_id: "act_reset".into(),
        }),
    );
    assert_eq!(blocked_by(&budget, fresh), None);
    assert_eq!(blocked_by(&budget, stale), Some("budget"));
    // Unreadable, a question's age is the execution's last change (2 h).
    assert_eq!(blocked_by(&confirm, None), None);

    let mut input = task("waiting", Some(Input));
    assert_eq!(blocked_by(&input, None), Some("input"));
    // Its own pending wake (37b) continues it: not parked.
    input.wakes.push(PendingWake {
        id: "wak_1".into(),
        due_at_ms: NOW + H,
        note: "check the tide".into(),
        set_at_ms: 0,
        by: "act_w".into(),
        target: None,
        repeat: None,
        occurrence: 0,
        ..Default::default()
    });
    assert_eq!(blocked_by(&input, None), None, "its own wake");
    let mut stopped = task("waiting", Some(Input));
    stopped.stopped = Some(Stopped {
        by: "the CLI".into(),
        at_ms: 0,
        turn: 1,
    });
    assert_eq!(blocked_by(&stopped, None), Some("stopped"));
    let mut resumes = task("waiting", Some(Input));
    resumes.resume_pending = true;
    assert_eq!(blocked_by(&resumes, None), None, "the driver resumes it");
    let mut blocked = task("blocked", None);
    blocked.ended_reason = Some("its tool is gone".into());
    assert_eq!(blocked_by(&blocked, None), Some("blocked"));
    assert_eq!(blocked_by(&task("waiting", None), None), Some("nothing"));
    assert_eq!(blocked_by(&task("complete", None), None), None, "ended");
    let mut convo = task("waiting", Some(Input));
    convo.kind = theseus_kernel::SessionKind::Conversation;
    assert_eq!(blocked_by(&convo, None), None, "a conversation");

    let listed = crate::parked::parked(
        &[can[0].clone(), confirm, stopped],
        |_| stale,
        |_| Some("Sweep the dock".into()),
        NOW,
    );
    let got: Vec<(&str, &str)> = listed
        .iter()
        .map(|p| (p.blocker.as_str(), p.short.as_str()))
        .collect();
    assert_eq!(
        got,
        [("approval", "dock01"), ("stopped", "dock01")],
        "oldest first"
    );
    assert_eq!(listed[0].title.as_deref(), Some("Sweep the dock"));
}

/// Health's `tasks.parked` reads the open executions: none on a store with
/// no task, and a conversation parked on input is not listed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn health_lists_no_parked_task_for_a_conversation() {
    let r = rig(None, 1, |_| {});
    let sid = session(&r.core, None);
    turn(&r.core, &sid, "hello").await;
    assert_eq!(r.core.health().tasks.unwrap().parked, vec![]);
}
