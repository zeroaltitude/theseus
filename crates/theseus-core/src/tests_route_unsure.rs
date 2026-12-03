//! route.v14's unsure rule and warm return (`routing::model::unsure_up`, `warm_return`; the owner's decision of
//! 2026-12-02 15:43, "unsure would bias towards a higher model, so i'd have it gravitate to the mode-model,
//! sonnet") on the daemon's own turn path, through the TurnRunner and the config: the rule reads the session's own
//! base off its routed record, the warmth off its transcript, and the row says why the turn moved.

use theseus_judge::fake::FakeJev;
use theseus_protocol::TurnSubmitResult;

use crate::tests_route::{decided, rig, session, turn};
use crate::tests_route_open::says;

/// The route's reason, as the turn's result says it.
fn reason(res: &TurnSubmitResult) -> &str {
    res.route.as_ref().map_or("", |r| r.reason.as_str())
}

/// The C2 trace's scenario (the offline replay of 2026-12-02): a trivial turn moves the owner's session to Haiku,
/// and the ordinary turns after it get answers that name no model. Under route.v13 each of them stayed on Haiku
/// (about twenty turns in the trace: vault keeps, reminders, runs); now the first goes back up to Sonnet, the
/// session's own base and the mode model, the move ends, and the row says the unsure answer moved it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unsure_answer_after_a_trivial_move_to_haiku_goes_back_up_to_sonnet() {
    let jev = FakeJev::start().unwrap();
    let r = rig(Some(&jev), 3, |_| {});
    says(&jev, "haiku", "low", 0.95);
    let one = turn(&r.core, None, "Use the mythos profile to say hello", None).await;
    assert_eq!(one.profile, "haiku", "{:?}", one.route);
    let moved = session(&r.core, &one.session_id).routed.unwrap();
    assert_eq!(
        (moved.profile.as_deref(), moved.from.as_deref()),
        (Some("haiku"), Some("sonnet"))
    );
    // Under the bar: the question's no-match, `parent`.
    says(&jev, "haiku", "high", 0.31);
    let two = turn(
        &r.core,
        Some(&one.session_id),
        "Keep a new secret in the vault: item keep-test, field credential.",
        None,
    )
    .await;
    assert_eq!(
        (two.profile.as_str(), reason(&two)),
        ("sonnet", "unsure"),
        "{:?}",
        two.route
    );
    assert!(
        session(&r.core, &one.session_id).routed.is_none(),
        "back on its own base, the move ends"
    );
    let rows = decided(&r.core.store);
    let row = &rows[1];
    assert_eq!(
        (row["reason"].as_str(), row["switch"].as_bool()),
        (Some("unsure"), Some(true))
    );
    assert_eq!(
        row["detail"].as_str(),
        Some("an unsure answer leans up: haiku to sonnet, the mode model"),
        "{row}"
    );
    // Jev's own `parent` on Sonnet: Sonnet stays.
    says(&jev, "parent", "high", 0.9);
    let three = turn(
        &r.core,
        Some(&one.session_id),
        "Please remind me in 5 minutes to stretch.",
        None,
    )
    .await;
    assert_eq!(
        (three.profile.as_str(), reason(&three)),
        ("sonnet", "verdict")
    );
    let reqs = r.claude.requests();
    assert_eq!(
        reqs.iter().map(|q| q.model.as_str()).collect::<Vec<_>>(),
        ["claude-haiku-5-5", "claude-sonnet-5-5", "claude-sonnet-5-5"]
    );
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
    assert_eq!((two.profile.as_str(), reason(&two)), ("opus", "unsure"));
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

/// The warm return: on a session moved to Haiku with Sonnet's cache still warm, a pick of Sonnet over the cold
/// line goes at once instead of waiting a turn on Haiku. Every switch holds here (`cold_switch_tokens = 1`), so
/// the move to Haiku itself takes two agreeing turns, each still answered on Sonnet.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pick_of_sonnet_is_not_held_on_haiku_while_sonnets_cache_lives() {
    let jev = FakeJev::start().unwrap();
    let r = rig(Some(&jev), 4, |c| c.routing.cold_switch_tokens = 1);
    says(&jev, "sonnet", "high", 0.95);
    let one = turn(&r.core, None, "What does the manifest hold?", None).await;
    assert_eq!(one.profile, "sonnet");
    says(&jev, "haiku", "low", 0.95);
    let sid = one.session_id.clone();
    let two = turn(&r.core, Some(&sid), "Thanks. Is that all?", None).await;
    assert_eq!(
        (two.profile.as_str(), reason(&two)),
        ("sonnet", "cache_hold")
    );
    let three = turn(&r.core, Some(&sid), "And the rest of it?", None).await;
    assert_eq!(
        (three.profile.as_str(), reason(&three)),
        ("haiku", "verdict")
    );
    says(&jev, "sonnet", "high", 0.95);
    let four = turn(&r.core, Some(&sid), "Explain the manifest's layout.", None).await;
    assert_eq!(
        (four.profile.as_str(), reason(&four)),
        ("sonnet", "verdict"),
        "Sonnet's cache lives: no hold"
    );
    assert!(session(&r.core, &sid).routed.is_none());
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

/// The first review's B2: at a conversation's checkpoint the session's own base is read as on a message (its
/// `routed.from`), not as the profile the turn began on. A conversation whose own base is Sonnet, put on Haiku by its
/// message's verdict, whose loops keep failing, gets a checkpoint answer that names no model: it goes up to Sonnet for
/// the loops that remain, and the checkpoint's row says `unsure`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unsure_checkpoint_takes_a_conversation_moved_to_haiku_up_to_its_own_sonnet() {
    use std::sync::Arc;
    use theseus_judge::fake::Scripted as Jev;

    use crate::provider::FakeProvider;
    use crate::tests_route::rig_parts;
    use crate::tests_turn_checkpoint::{checkpoints, loops, ASK};

    let jev = FakeJev::start().unwrap();
    says(&jev, "haiku", "low", 0.95);
    jev.script_when(
        "failing: 3 failed",
        None,
        "model",
        Jev::Choice {
            option: "parent".into(),
            confidence: 0.30,
        },
    );
    let claude = Arc::new(FakeProvider {
        delay_ms: 60,
        ..FakeProvider::scripted(loops(8))
    });
    let provider = claude.clone();
    let rig = rig_parts(
        Some(&jev),
        4,
        |_| {},
        move |p| {
            p.providers.insert("anthropic".into(), provider);
        },
    );
    turn(&rig.core, None, ASK, None).await;
    // The turn starts on Haiku and goes up to Sonnet at the unsure checkpoint. (A later checkpoint on another
    // trigger gets this rig's default answer, a confident Haiku, which may move it back: that is a named model.)
    let models: Vec<String> = claude.requests().iter().map(|r| r.model.clone()).collect();
    let up = models.iter().position(|m| m == "claude-sonnet-5-5");
    assert!(
        up.is_some_and(|i| i > 0 && models[..i].iter().all(|m| m == "claude-haiku-5-5")),
        "{models:?}"
    );
    let cps = checkpoints(&rig);
    assert!(
        cps.iter()
            .any(|c| c["reason"] == "unsure" && c["switch"] == true && c["profile"] == "sonnet"),
        "{cps:?}"
    );
}

/// The first review's B3: a session whose own base is Haiku, moved up to Sonnet, whose Haiku cache still lives, goes
/// back to Haiku when Jev picks it, on a long prompt where the warm-cache guard would price Haiku as a cold switch
/// ($0.50 a million against Sonnet's $0.10 cache read) and keep it on Sonnet. Every switch holds here, so the move up
/// takes two agreeing turns and the move back is the warm return's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_warm_return_to_a_haiku_own_base_is_not_held_by_the_guard() {
    use crate::catalog::{CatalogRow, LongPrompt};

    let jev = FakeJev::start().unwrap();
    let r = rig(Some(&jev), 4, |c| {
        c.model.live = "haiku".into();
        c.routing.cold_switch_tokens = 1;
        let tier = LongPrompt {
            above_tokens: 1,
            input_per_mtok: 0.50,
            output_per_mtok: 2.50,
            cache_read_per_mtok: 0.05,
            cache_write_per_mtok: 0.625,
            cache_write_1h_per_mtok: 1.00,
        };
        let row = CatalogRow {
            long_prompt: Some(tier),
            ..Default::default()
        };
        c.catalog.insert("claude-haiku-5-5".into(), row);
    });
    says(&jev, "sonnet", "high", 0.95);
    let one = turn(&r.core, None, "Explain the manifest's layout.", None).await;
    assert_eq!(
        (one.profile.as_str(), reason(&one)),
        ("haiku", "cache_hold")
    );
    let sid = one.session_id.clone();
    let two = turn(&r.core, Some(&sid), "And its index?", None).await;
    assert_eq!((two.profile.as_str(), reason(&two)), ("sonnet", "verdict"));
    says(&jev, "haiku", "high", 0.95);
    let three = turn(&r.core, Some(&sid), "Thanks. Is that all?", None).await;
    assert_eq!(
        (three.profile.as_str(), reason(&three)),
        ("haiku", "verdict"),
        "{:?}",
        three.route
    );
    assert!(
        session(&r.core, &sid).routed.is_none(),
        "back on its own base"
    );
}
