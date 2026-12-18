//! A sure pick of gpt_oss is a one-turn detour whatever the turn's shape (issue 131, build 259), on the daemon's turn
//! path with the owner's settings (the paygo plan, a `gpt_oss` profile at 2,048 of output) and the fake Jev, and every
//! turn's result and row say why the turn ran on its model.
//!
//! The owner's case, 2026-12-17 22:01: a quick message on a long DM warm on Sonnet, Jev answering `model` gpt_oss at
//! 0.96, `tools` no_tools at 0.90 and `history` recent at 0.40, under that question's 0.60 bar. The shape was not
//! quick, so build 256's detour did not apply, and the cache hold kept the turn on Sonnet, waiting one agreeing turn
//! for gpt_oss.

use std::sync::Arc;

use theseus_judge::fake::{FakeJev, Scripted as Jev};

use super::tests::says;
use crate::provider::{FakeProvider, ProviderError, RateLimitInfo, Scripted};
use crate::tests_route::{decided, rig_parts, session, turn, Rig};

/// The owner's Cerebras settings (paygo, the `gpt_oss` profile's output at 2,048), Cerebras answering `cerebras`, and a
/// long DM: every switch past the first message weighs the session's context against a line of one token, as a 65,000
/// token DM's does against the default's 30,000.
fn owners(jev: &FakeJev, cerebras: Vec<Scripted>) -> (Rig, Arc<FakeProvider>) {
    let fake = Arc::new(FakeProvider::scripted(cerebras));
    let f = fake.clone();
    let r = rig_parts(
        Some(jev),
        3,
        |c| {
            c.serve_cerebras(Some("paygo"));
            c.set_max_output("gpt_oss", 2_048);
            c.routing.cold_switch_tokens = 1;
        },
        |p| {
            p.providers.insert("cerebras".into(), f);
        },
    );
    (r, fake)
}

/// Jev's answers of 22:01:46: `model` sure of `pick`, `tools` sure, `history` under its bar.
fn says_unsure_history(jev: &FakeJev, pick: &str, confidence: f64) {
    for (q, option, c) in [
        ("model", pick, confidence),
        ("effort", "low", 0.95),
        ("tools", "no_tools", 0.90),
        ("history", "recent", 0.40),
    ] {
        jev.script(
            q,
            Jev::Choice {
                option: option.into(),
                confidence: c,
            },
        );
    }
}

/// A first turn of work on Sonnet, warming its cache: the session the owner's message came to.
async fn a_long_dm_on_sonnet(r: &Rig, jev: &FakeJev) -> String {
    says(jev, "sonnet", "needs_tools", "much");
    let first = turn(
        &r.core,
        None,
        "Walk me through the harbour survey's export.",
        None,
    )
    .await;
    assert_eq!(first.model, "claude-sonnet-5-5");
    assert_eq!(
        first.route.as_ref().and_then(|t| t.why.as_deref()),
        Some("Jev: stays on sonnet")
    );
    first.session_id
}

/// The owner's case: a 0.96 pick of gpt_oss with `history` under its bar goes to gpt-oss-120b at once, compiled whole
/// (its tools offered, since the shape is not quick), past the cache hold and the warm-cache guard; the session stays
/// on Sonnet, carries no hold, and its next message runs there. The turn says why: `Jev: one turn on gpt_oss`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sure_gpt_oss_pick_goes_at_once_whatever_the_shape_and_the_session_stays() {
    let jev = FakeJev::start().unwrap();
    let (r, cerebras) = owners(&jev, vec![Scripted::text("You're welcome.")]);
    let sid = a_long_dm_on_sonnet(&r, &jev).await;

    says_unsure_history(&jev, "gpt_oss", 0.96);
    let thanks = turn(&r.core, Some(&sid), "thanks", None).await;
    assert_eq!(
        thanks.model, "gpt-oss-120b",
        "it went to gpt-oss-120b at once"
    );
    let sent = cerebras.requests();
    assert_eq!(sent.len(), 1);
    assert!(
        !sent[0].tools.is_empty(),
        "the shape is not quick: compiled whole"
    );
    assert_eq!(r.claude.requests().len(), 1, "Sonnet was not called for it");
    let row = &decided(&r.core.store)[1];
    assert_eq!(
        (&row["reason"], &row["detour"], &row["why"]),
        (
            &serde_json::json!("verdict"),
            &serde_json::json!(true),
            &serde_json::json!("Jev: one turn on gpt_oss")
        ),
        "{row}"
    );
    assert_eq!(
        thanks.route.as_ref().and_then(|t| t.why.as_deref()),
        Some("Jev: one turn on gpt_oss")
    );
    let s = session(&r.core, &sid);
    assert!(s.routed.is_none(), "no move, no hold: {:?}", s.routed);
    assert_eq!(
        s.last_target.as_ref().map(|t| t.model.as_str()),
        Some("claude-sonnet-5-5"),
        "the session's last target is its own"
    );

    says(&jev, "parent", "needs_tools", "much");
    let next = turn(&r.core, Some(&sid), "And who signs the survey?", None).await;
    assert_eq!(
        next.model, "claude-sonnet-5-5",
        "the next message starts on Sonnet"
    );
    assert_eq!(
        next.route.as_ref().and_then(|t| t.why.as_deref()),
        Some("your session's model")
    );
}

/// The other cheap options keep the hold: a sure pick of Haiku on the same long DM waits one agreeing turn, and the
/// turn says so in its phrase.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sure_haiku_pick_on_a_long_dm_still_waits_and_says_so() {
    let jev = FakeJev::start().unwrap();
    let (r, cerebras) = owners(&jev, vec![]);
    let sid = a_long_dm_on_sonnet(&r, &jev).await;
    says_unsure_history(&jev, "haiku", 0.96);
    let held = turn(&r.core, Some(&sid), "thanks", None).await;
    assert_eq!(held.model, "claude-sonnet-5-5");
    assert!(cerebras.requests().is_empty());
    let why = held.route.as_ref().and_then(|t| t.why.clone()).unwrap();
    assert!(
        why == "held one turn to keep the cache" || why == "kept on the warm cache",
        "{why}"
    );
    assert_eq!(decided(&r.core.store)[1]["reason"], "cache_hold");
}

/// A 429 on such a detour is answered on the session's model in the same turn, and the session is left as it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rate_limited_whole_detour_is_answered_on_the_sessions_model() {
    let jev = FakeJev::start().unwrap();
    let limited = Scripted::Fail(ProviderError::RateLimited {
        message: "too many requests".into(),
        retry_after_secs: Some(30),
        rate_limit: RateLimitInfo::default(),
    });
    let (r, cerebras) = owners(&jev, vec![limited]);
    let sid = a_long_dm_on_sonnet(&r, &jev).await;
    says_unsure_history(&jev, "gpt_oss", 0.96);
    let res = turn(&r.core, Some(&sid), "thanks", None).await;
    assert_eq!(cerebras.requests().len(), 1, "gpt-oss-120b was tried once");
    assert_eq!(res.model, "claude-sonnet-5-5", "then Sonnet answered");
    // Its phrase says where it ended, not the detour it left: the result's (Discord's footer, `theseus ask`) and the
    // turn's `turn.ended` row's (the cockpit's turn header), while its `route.decided` row keeps what routing decided.
    let back = "gpt_oss was busy (rate limit): your session's model";
    assert_eq!(
        res.route.as_ref().and_then(|t| t.why.as_deref()),
        Some(back)
    );
    let ended = crate::tests_judge::kinds(&r.core.store, "turn.ended");
    let last = &ended.last().unwrap().data;
    assert_eq!(last["why"], back, "{last}");
    assert!(
        ended[0].data.get("why").is_none(),
        "a turn not sent back writes none"
    );
    assert_eq!(decided(&r.core.store)[1]["why"], "Jev: one turn on gpt_oss");
    let s = session(&r.core, &sid);
    assert!(s.routed.is_none(), "{:?}", s.routed);
    assert_eq!(
        s.last_target.as_ref().map(|t| t.model.as_str()),
        Some("claude-sonnet-5-5")
    );
}

/// The phrase on a pinned turn and on a quick reply's detour, as the result carries it to every surface.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pinned_turn_and_a_quick_detour_each_say_why() {
    let jev = FakeJev::start().unwrap();
    let (r, _) = owners(&jev, vec![Scripted::text("Hello.")]);
    let sid = a_long_dm_on_sonnet(&r, &jev).await;
    says(&jev, "gpt_oss", "no_tools", "none");
    let hi = turn(&r.core, Some(&sid), "hi", None).await;
    assert_eq!(hi.model, "gpt-oss-120b");
    assert_eq!(
        hi.route.as_ref().and_then(|t| t.why.as_deref()),
        Some("Jev: quick reply")
    );
    let pinned = turn(&r.core, Some(&sid), "one more thing", Some("sonnet")).await;
    assert_eq!(
        pinned.route.as_ref().and_then(|t| t.why.as_deref()),
        Some("pinned by you")
    );
    assert_eq!(decided(&r.core.store)[2]["why"], "pinned by you");
}

/// The fit with the owner's own sizes (the review of build 259): such a detour is compiled whole, and the whole request
/// of a 65,000-token DM of prose (its bytes at Claude's figures, its bound with the compiler's margin) is weighed at
/// gpt-oss-120b's own figures: about 79,000 tokens, which the paygo plan's 131,072-token window takes with the 2,048
/// of output and the 4,096 of headroom beside it, and its 500,000 tokens a minute too. The free trial's 65,536 does
/// not, so there the floor refuses the pick and the turn says so ("gpt_oss could not run it").
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_whole_request_of_a_65k_dm_fits_gpt_oss_on_paygo_and_not_on_the_free_trial() {
    let claude = crate::catalog::TokenRates::CLAUDE;
    let census = crate::provider::Census {
        text: 65_000 * 33 / 10,
        ..crate::provider::Census::default()
    };
    assert_eq!(census.tokens(claude), 65_000);
    let w = super::super::Weight {
        upper: 65_000 + 65_000 * crate::compiler::MARGIN_PERCENT / 100,
        plain: 65_000,
        census: Some((census, claude)),
        ..super::super::Weight::default()
    };
    let (upper, _) = w.at(crate::catalog::cerebras::RATES);
    assert!((75_000..85_000).contains(&upper), "{upper}");
    for (plan, fits) in [("paygo", true), ("free", false)] {
        let r = rig_parts(
            None,
            0,
            |c| {
                c.serve_cerebras(Some(plan));
                c.set_max_output("gpt_oss", 2_048);
            },
            |p| {
                let cerebras = Arc::new(FakeProvider::scripted(vec![]));
                p.providers.insert("cerebras".into(), cerebras);
            },
        );
        let unusable = r.core.runner.route_profiles_for(w)["gpt_oss"].unusable;
        assert_eq!(unusable.is_none(), fits, "{plan}: {unusable:?}");
    }
}
