//! What an unsure answer of Jev does to a conversation, and the floor under what answers there (`routing::model::floor`,
//! build 325), on the daemon's own turn path, through the TurnRunner and the config.

use theseus_judge::fake::FakeJev;
use theseus_protocol::TurnSubmitResult;

use crate::tests_route::{decided, rig, session, turn};
use crate::tests_route_open::says;

/// The route's reason, as the turn's result says it.
fn reason(res: &TurnSubmitResult) -> &str {
    res.route.as_ref().map_or("", |r| r.reason.as_str())
}

/// Opus is never moved down by an unsure answer: under the bar or Jev's own `parent`, the session stays on Opus.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unsure_answer_never_moves_opus_down() {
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
    says(&jev, "sonnet", "high", 0.30);
    let two = turn(&r.core, Some(&one.session_id), "Where is that set?", None).await;
    // Build 325: an unsure answer means the floor for this turn; the session stays on Opus.
    assert_eq!((two.profile.as_str(), reason(&two)), ("sonnet", "unsure"));
    says(&jev, "parent", "high", 0.92);
    let three = turn(&r.core, Some(&one.session_id), "Thanks.", None).await;
    assert_eq!(
        (three.profile.as_str(), reason(&three)),
        ("opus", "verdict")
    );
    assert_eq!(
        session(&r.core, &one.session_id)
            .routed
            .unwrap()
            .profile
            .as_deref(),
        Some("opus")
    );
}

/// The edge: a session whose own base is itself below Sonnet (here the live profile, Haiku) keeps route.v13's
/// rule. An unsure answer stays on Haiku; the gravitation undoes routing's moves, not the operator's choice.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_session_whose_own_base_is_haiku_stays_there_on_an_unsure_answer() {
    let jev = FakeJev::start().unwrap();
    let r = rig(Some(&jev), 2, |c| c.model.live = "haiku".into());
    says(&jev, "opus", "high", 0.30);
    let one = turn(&r.core, None, "Can you look at the release notes?", None).await;
    assert_eq!((one.profile.as_str(), reason(&one)), ("haiku", "unsure"));
    says(&jev, "parent", "high", 0.92);
    let two = turn(&r.core, Some(&one.session_id), "And the next one?", None).await;
    assert_eq!((two.profile.as_str(), reason(&two)), ("haiku", "verdict"));
    assert!(session(&r.core, &one.session_id).routed.is_none());
}

/// Jev's answer about the message itself: a greeting or thanks, or work.
fn kind(jev: &FakeJev, kind: &str) {
    for (q, option) in [("kind", kind), ("tools", "no_tools"), ("history", "none")] {
        jev.script(
            q,
            theseus_judge::fake::Scripted::Choice {
                option: option.into(),
                confidence: 0.95,
            },
        );
    }
}

/// Build 325: a small model answers small talk, for that turn, and nothing else, however sure Jev is of it and however short
/// the answer: a question is answered on the floor at medium effort or more.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_small_talk_is_answered_by_a_small_model() {
    let jev = FakeJev::start().unwrap();
    let r = rig(Some(&jev), 3, |_| {});
    says(&jev, "opus", "max", 0.95);
    kind(&jev, "new_ask");
    let one = turn(&r.core, None, "Review the segment format.", None).await;
    let sid = one.session_id.clone();
    says(&jev, "haiku", "low", 0.97);
    let two = turn(&r.core, Some(&sid), "What is going on?", None).await;
    assert_eq!(two.profile, "sonnet", "{:?}", two.route);
    assert_eq!(decided(&r.core.store)[1]["effort_ran"], "medium");
    kind(&jev, "social");
    let three = turn(&r.core, Some(&sid), "Thanks!", None).await;
    assert_eq!(three.profile, "haiku", "{:?}", three.route);
    let routed = session(&r.core, &sid).routed.unwrap();
    assert_eq!(
        routed.profile.as_deref(),
        Some("opus"),
        "neither moved the session"
    );
}

/// Seen live on 2026-12-31: Jev was late in 11 of 28 decisions, and each time the model before it answered. Late means the
/// floor, for that turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_late_answer_means_the_floor_and_not_the_model_before_it() {
    let jev = FakeJev::start().unwrap();
    let r = rig(Some(&jev), 2, |_| {});
    says(&jev, "opus", "max", 0.95);
    let one = turn(&r.core, None, "Review the segment format.", None).await;
    let sid = one.session_id.clone();
    jev.set_mode(theseus_judge::fake::FakeMode::Held);
    let two = turn(&r.core, Some(&sid), "What runs now?", None).await;
    jev.release();
    assert_eq!((two.profile.as_str(), reason(&two)), ("sonnet", "late"));
    let why = two.route.as_ref().and_then(|t| t.why.as_deref());
    assert_eq!(why, Some("Jev was late: this turn on sonnet"));
    let routed = session(&r.core, &sid).routed.unwrap();
    assert_eq!(
        routed.profile.as_deref(),
        Some("opus"),
        "his next message is weighed by itself"
    );
}
