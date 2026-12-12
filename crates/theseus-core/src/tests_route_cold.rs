//! Issue 106 on the daemon's own turn path: a session whose prompt cache has gone cold is routed as a fresh
//! conversation would be (`routing::model::fresh`, `TurnRunner::cold`). The cold is read off the session's own
//! transcript (its newest reply's age against that model's cache lifetime), the row says `cold`, and pins and warm
//! sessions keep today's rules.

use std::time::Duration;

use theseus_judge::fake::FakeJev;
use theseus_protocol::TurnSubmitResult;

use crate::tests_route::{decided, rig, session, turn};
use crate::tests_route_open::says;

/// The route's reason, as the turn's result says it.
fn reason(res: &TurnSubmitResult) -> &str {
    res.route.as_ref().map_or("", |r| r.reason.as_str())
}

/// Every model's cache lives 1 ms from here, and long enough passes that the session's newest reply is past it.
async fn go_cold(r: &crate::tests_route::Rig) {
    r.core.runner.judge.set_cache_ttl_ms(1);
    tokio::time::sleep(Duration::from_millis(30)).await;
}

/// The case of 2026-12-05 to 2026-12-11: one hard turn moves a conversation to Opus, and a light message after the
/// cache has gone cold gets an answer under the bar. Warm, it stays on Opus (the second turn, as route.v14 has it);
/// cold, it goes back to its own base, Sonnet, the move ends, and the row says `cold` with the idle time and the
/// cache's life in its detail.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_idle_session_moved_to_opus_goes_back_to_its_own_base_on_an_unsure_answer() {
    let jev = FakeJev::start().unwrap();
    let r = rig(Some(&jev), 3, |_| {});
    says(&jev, "opus", "max", 0.95);
    let one = turn(
        &r.core,
        None,
        "Review the segment format for mistakes.",
        None,
    )
    .await;
    assert_eq!(one.profile, "opus", "{:?}", one.route);
    let sid = one.session_id.clone();
    says(&jev, "sonnet", "high", 0.30);
    let two = turn(&r.core, Some(&sid), "Where is that set?", None).await;
    assert_eq!(
        (two.profile.as_str(), reason(&two)),
        ("opus", "unsure"),
        "warm: today's rule"
    );
    go_cold(&r).await;
    let three = turn(&r.core, Some(&sid), "Thanks, and good morning.", None).await;
    assert_eq!(
        (three.profile.as_str(), reason(&three)),
        ("sonnet", "cold"),
        "{:?}",
        three.route
    );
    assert!(
        session(&r.core, &sid).routed.is_none(),
        "back on its own base, the move ends"
    );
    let rows = decided(&r.core.store);
    let row = &rows[2];
    assert_eq!(
        (
            row["reason"].as_str(),
            row["switch"].as_bool(),
            row["profile"].as_str()
        ),
        (Some("cold"), Some(true), Some("sonnet")),
        "{row}"
    );
    assert_eq!(
        row["detail"].as_str(),
        Some("the cache was cold (0 min idle, past its 0 min life): routed fresh, opus to sonnet"),
        "{row}"
    );
    let models: Vec<String> = r
        .claude
        .requests()
        .iter()
        .map(|q| q.model.clone())
        .collect();
    assert_eq!(
        models,
        ["claude-opus-5-5", "claude-opus-5-5", "claude-sonnet-5-5"]
    );
}

/// A cold cache waits for no agreeing turn. Every switch holds here (`cold_switch_tokens = 1`): warm, a pick of
/// Opus is held a turn on Sonnet. Then the cache goes cold, and a pick of Haiku moves at once, the earlier hold for
/// Opus dropped rather than waited on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_confident_pick_on_a_cold_cache_switches_with_no_hold() {
    let jev = FakeJev::start().unwrap();
    let r = rig(Some(&jev), 3, |c| c.routing.cold_switch_tokens = 1);
    says(&jev, "sonnet", "high", 0.95);
    let one = turn(&r.core, None, "What does the manifest hold?", None).await;
    assert_eq!(one.profile, "sonnet");
    let sid = one.session_id.clone();
    says(&jev, "opus", "high", 0.95);
    let two = turn(&r.core, Some(&sid), "Rework the whole manifest.", None).await;
    assert_eq!(
        (two.profile.as_str(), reason(&two)),
        ("sonnet", "cache_hold")
    );
    let hold = session(&r.core, &sid).routed.and_then(|x| x.hold);
    assert_eq!(hold.map(|h| h.profile), Some("opus".to_string()));
    go_cold(&r).await;
    says(&jev, "haiku", "low", 0.95);
    let three = turn(&r.core, Some(&sid), "Thanks. Is that all?", None).await;
    assert_eq!(
        (three.profile.as_str(), reason(&three)),
        ("haiku", "cold"),
        "{:?}",
        three.route
    );
    let routed = session(&r.core, &sid).routed.unwrap();
    assert_eq!(
        (routed.profile.as_deref(), routed.hold),
        (Some("haiku"), None)
    );
}

/// What a cold cache does not change: a pinned turn runs where the owner put it, recorded `pinned`; and a cold
/// cache that would change nothing (a session on its own base, an answer that names no model) says what it always
/// said, never `cold`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pin_and_an_unchanged_decision_are_not_cold() {
    let jev = FakeJev::start().unwrap();
    let r = rig(Some(&jev), 4, |_| {});
    says(&jev, "opus", "max", 0.95);
    let one = turn(
        &r.core,
        None,
        "Review the segment format for mistakes.",
        None,
    )
    .await;
    assert_eq!(one.profile, "opus");
    let sid = one.session_id.clone();
    go_cold(&r).await;
    says(&jev, "sonnet", "high", 0.30);
    let two = turn(&r.core, Some(&sid), "Where is that set?", Some("opus")).await;
    assert_eq!((two.profile.as_str(), reason(&two)), ("opus", "pinned"));
    // A session on its own base: an answer that names no model stays, as it would warm.
    let fresh = turn(&r.core, None, "Hello there.", None).await;
    assert_eq!(fresh.profile, "sonnet");
    tokio::time::sleep(Duration::from_millis(30)).await;
    let again = turn(&r.core, Some(&fresh.session_id), "And again.", None).await;
    assert_eq!(
        (again.profile.as_str(), reason(&again)),
        ("sonnet", "unsure")
    );
}
