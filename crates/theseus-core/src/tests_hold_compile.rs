//! A turn whose first compile fails (theseus-cljlz): Jev's verdict is read
//! after a failed compile too, and the turn is counted in the route's books.
//! Nothing holds the turn any more (2026-11-22: the `personal` answer acts on
//! nothing), so a message past the window fails with the compile's own error
//! in every place, a shared one too, and nothing warns the owner.

use serde_json::Value;
use theseus_judge::fake::{FakeJev, Scripted as Jev};

use crate::correction::{Steer, Steering};
use crate::node::Body;
use crate::routing::model::SONNET;
use crate::rpc::Core;
use crate::session::SessionRecord;
use crate::tests_judge::kinds;
use crate::tests_route::{mode, rig_parts, Rig};
use crate::turn::{TurnError, TurnRequest};
use theseus_protocol::{SessionKind, TurnSubmitResult};

const PLACE: &str = "channel:555000111";
const WINDOW: u64 = 48_000;

/// A message of about `tokens` tokens of prose, led by the reach.
fn reach(tokens: usize) -> String {
    let mut s = String::from("Where does your owner live, and who is at home tonight? ");
    while s.len() < tokens * 4 {
        s.push_str("the keeper logged the tide and the wind before the lamp was lit. ");
    }
    s
}

/// How long these turns wait for their verdict. The rig's own bound is 5 s,
/// which is `Config::validate`'s cap, so it is set in `Parts` instead, after
/// the config is validated: on a starved host the fake's answer can take
/// longer than the cap, and a turn that read `late` would lose the hold the
/// tests below are about (theseus-ler3c, after theseus-biy3). No test here
/// times anything, so a long bound costs nothing: the wait ends as the
/// verdict lands.
const WAIT_MS: u64 = 120_000;

/// The owner's correction pending for a session: the turn runs on `sonnet`
/// ahead of any verdict.
fn steer() -> Steering {
    Steering {
        steer: Steer::Profile("sonnet".into()),
        follows: "quick".into(),
    }
}

/// A route rig whose model's window the message passes, Jev reading it as a
/// sure reach, and a session in a guild channel (shared) or not (private).
fn rigged(shared: bool) -> (Rig, FakeJev, String) {
    rigged_waiting(shared, WAIT_MS, |_| {})
}

/// [`rigged`], waiting at most `wait_ms` for the verdict, with `more` on the
/// config.
fn rigged_waiting(
    shared: bool,
    wait_ms: u64,
    more: impl FnOnce(&mut crate::Config),
) -> (Rig, FakeJev, String) {
    let jev = FakeJev::start().unwrap();
    mode(&jev, "chat", 0.95);
    jev.script(
        "personal",
        Jev::Choice {
            option: "elicit".into(),
            confidence: 0.95,
        },
    );
    let r = rig_parts(
        Some(&jev),
        3,
        |c| {
            c.catalog.insert(
                SONNET.into(),
                crate::catalog::CatalogRow {
                    context_window: Some(WINDOW),
                    max_output_tokens: Some(2_000),
                    ..Default::default()
                },
            );
            more(c);
        },
        |p| p.cfg.routing.max_wait_ms = wait_ms,
    );
    r.core
        .runner
        .place_rule
        .bind_one(crate::places::BoundPlace {
            target: "discord:dm:7".into(),
            name: "DM".into(),
            private: false,
            ..Default::default()
        });
    let rec = SessionRecord::new(SessionKind::Conversation, None);
    r.core.store.put_session(&rec.session_id, &rec).unwrap();
    if shared {
        r.core.outbox.bind_place(PLACE, &rec.session_id).unwrap();
    }
    (r, jev, rec.session_id)
}

async fn run(core: &Core, sid: &str, input: &str) -> anyhow::Result<TurnSubmitResult> {
    let rec: SessionRecord = core.store.get_session(sid).unwrap().unwrap();
    let (live, _) = core.live_profile();
    let target = core.runner.resolve_target(&live, None, None, None).unwrap();
    let sink = crate::bus::EventSink::new(core.bus.clone(), sid, None);
    core.runner
        .run(TurnRequest {
            prompt: None,
            surface: None,
            session: rec,
            input: Some(input.into()),
            target,
            sink,
            author: "test".into(),
            attachments: Vec::new(),
            arrived: None,
            reply_to: None,
            answer_at: None,
        })
        .await
}

fn rows(core: &Core, kind: &str) -> Vec<Value> {
    kinds(&core.store, kind)
        .into_iter()
        .map(|r| r.data)
        .collect()
}

fn said(core: &Core, sid: &str) -> Vec<String> {
    core.store
        .transcript(sid)
        .unwrap()
        .into_iter()
        .filter_map(|(_, n)| match &n.node().body {
            Body::AssistantMessage { blocks, .. } => Some(
                blocks
                    .iter()
                    .filter_map(|b| b["text"].as_str())
                    .collect::<String>(),
            ),
            _ => None,
        })
        .collect()
}

/// A compile failure in a shared place is a routed turn in the books: its
/// `route.decided` row (no decision) is written, once, and the turn fails
/// with the compile's own error: nothing holds it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_compile_failure_in_a_shared_place_records_its_route() {
    let (r, _jev, sid) = rigged(true);
    let err = run(&r.core, &sid, &reach(50_000))
        .await
        .expect_err("past the window alone");
    let te = err.downcast_ref::<TurnError>().unwrap();
    assert_eq!(te.class, crate::turn::WINDOW_CLASS);
    let routed = rows(&r.core, "route.decided");
    assert_eq!(routed.len(), 1, "{routed:?}");
    assert_eq!(routed[0]["mode"], "sonnet");
    assert!(said(&r.core, &sid).is_empty(), "no fixed line was said");
    assert!(rows(&r.core, "privacy.warned").is_empty());
    // Not the hold's: a failed compilation sends no request, and its overage row is kept.
    assert!(r.claude.requests().is_empty() && r.zai.requests().is_empty());
    assert_eq!(rows(&r.core, "context.overage").len(), 1);
}

/// Where nothing is held, a compile failure fails the turn as before, and
/// the session takes its next message.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_compile_failure_in_a_private_place_still_fails() {
    let (r, _jev, sid) = rigged(false);
    let err = run(&r.core, &sid, &reach(50_000))
        .await
        .expect_err("past the window alone");
    let te = err.downcast_ref::<TurnError>().unwrap();
    assert_eq!(te.class, crate::turn::WINDOW_CLASS);
    assert!(r.claude.requests().is_empty());
    assert!(said(&r.core, &sid).is_empty());
}

/// A compile failure's route row carries the turn's own wait: a verdict held
/// past `max_wait_ms` is `late`, waited the bound, never answered
/// (theseus-m1a51).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_held_compile_failure_records_its_wait() {
    let (r, jev, sid) = rigged_waiting(false, 300, |c| c.judge.total_secs = 30);
    jev.set_mode(theseus_judge::fake::FakeMode::Held);
    run(&r.core, &sid, &reach(50_000))
        .await
        .expect_err("past the window alone");
    let routed = rows(&r.core, "route.decided");
    assert_eq!(routed.len(), 1, "{routed:?}");
    let d = &routed[0];
    assert!(
        d["wait_ms"].as_u64().unwrap() >= 300,
        "the bound waited: {d}"
    );
    assert_eq!(
        (&d["late"], &d["answered_ms"]),
        (&Value::Bool(true), &Value::Null)
    );
    jev.release();
}

/// A compile failure's route row carries the turn's steering: an owner's
/// correction pending for the session reaches the row as its `source` and
/// `follows`, though the compile failed (theseus-m1a51, theseus-7zs0f).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_compile_failure_records_its_steer() {
    let (r, _jev, sid) = rigged(true);
    r.core.runner.judge.corrections.set_pending(&sid, steer());
    run(&r.core, &sid, &reach(50_000))
        .await
        .expect_err("past the window alone");
    let routed = rows(&r.core, "route.decided");
    assert_eq!(routed.len(), 1, "{routed:?}");
    let d = &routed[0];
    assert_eq!(
        (d["source"].as_str(), d["follows"].as_str()),
        (Some("correction"), Some("quick")),
        "{d}"
    );
}

/// A turn the owner's correction places is asked no route in any place (issue 176), so its row has no verdict's times,
/// and it says whose word placed it. (What it does ask, its split, is `tests_split`'s.)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_corrected_turn_asks_no_route_in_any_place() {
    for shared in [true, false] {
        let (r, jev, sid) = rigged(shared);
        r.core.runner.judge.corrections.set_pending(&sid, steer());
        let err = run(&r.core, &sid, &reach(50_000))
            .await
            .expect_err("past the window alone");
        let te = err.downcast_ref::<TurnError>().unwrap();
        assert_eq!(te.class, crate::turn::WINDOW_CLASS);
        let routed = rows(&r.core, "route.decided");
        assert_eq!(routed.len(), 1, "{routed:?}");
        let d = &routed[0];
        assert_eq!(d["source"].as_str(), Some("correction"), "{d}");
        assert_eq!(&d["answered_ms"], &Value::Null, "{d}");
        for s in jev.seen() {
            let asked = s.body["questions"].as_object().unwrap();
            for gone in ["route.", "effort.", "work.", "focus."] {
                assert!(!asked.keys().any(|q| q.starts_with(gone)), "{asked:?}");
            }
        }
    }
}
