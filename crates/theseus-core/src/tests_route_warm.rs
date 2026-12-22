//! The warm-cache guard (route.v13, `routing::model::warm_guard`) on the
//! daemon's own turn path, against its first review: the warmth it weighs is the
//! session's own last reply within its model's cache lifetime, as the route facts
//! read it (`Answered::warm`), so a changed base and a failed request make none;
//! and it holds only where staying keeps that cache at the effort level staying
//! would send (`TurnRunner::stay_keeps_cache`).
//!
//! Haiku 5.5's long tier starts at one token here, so its input ($0.50 a
//! million) costs more than Sonnet 5.5's or Opus 5.5's warm cache read at any
//! size: the guard's price test passes, and what decides is the warmth.

use theseus_judge::fake::{FakeJev, FakeMode};
use theseus_protocol::{SessionKind, TurnSubmitResult};

use crate::catalog::{CatalogRow, LongPrompt};
use crate::config::{CacheTtl, Effort};
use crate::provider::{ProviderError, ProviderRequest, Scripted};
use crate::routing::model::{OPUS, SONNET};
use crate::session::SessionRecord;
use crate::tests_judge::texts;
use crate::tests_route::{rig, try_turn_attached, turn, until_late};
use crate::tests_route_open::says;
use crate::Config;

/// Haiku 5.5 at its long tier's published prices from the first token.
fn haiku_long(c: &mut Config) {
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
}

/// [`haiku_long`], and an Opus that takes a turn's level at the request's top alone, as Opus 5.5 does: a change of level
/// writes its cache again. The current Opus takes it in a message.
fn opus_level_at_the_top(c: &mut Config) {
    haiku_long(c);
    let row = CatalogRow {
        per_message_effort: Some(false),
        ..Default::default()
    };
    c.catalog.insert(OPUS.into(), row);
}

/// The route's reason, as the turn's result says it.
fn reason(res: &TurnSubmitResult) -> &str {
    res.route.as_ref().map_or("", |r| r.reason.as_str())
}

/// The top-level effort a request carries.
fn top(req: &ProviderRequest) -> Option<&str> {
    req.output_config.as_ref()?.get("effort")?.as_str()
}

/// A warm Opus session at max that Jev moves to Haiku at low moves: an Opus that
/// takes its level at the top, so staying at low would write its cache again, and the
/// read the guard would weigh is not what staying costs (the review's B2).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_warm_opus_session_at_max_moves_to_haiku_at_low() {
    let jev = FakeJev::start().unwrap();
    let r = rig(Some(&jev), 2, opus_level_at_the_top);
    says(&jev, "opus", "max", 0.95);
    let one = turn(
        &r.core,
        None,
        "Review the segment format for mistakes.",
        None,
    )
    .await;
    assert_eq!(one.profile, "opus", "{:?}", one.route);
    says(&jev, "haiku", "low", 0.95);
    let two = turn(&r.core, Some(&one.session_id), "Thanks. Is that all?", None).await;
    assert_eq!(two.profile, "haiku", "{:?}", two.route);
    let reqs = r.claude.requests();
    assert_eq!((reqs[0].model.as_str(), top(&reqs[0])), (OPUS, Some("max")));
    assert_eq!(
        (reqs[1].model.as_str(), top(&reqs[1])),
        ("claude-haiku-5-5", Some("low"))
    );
}

/// The same session at one level: staying keeps Opus's cache, which costs less
/// than Haiku's long input, so the guard holds the turn on Opus and says
/// `cache_hold`, and its request carries the level the cache was written at.
/// (Under the cold line no ordinary cache hold applies: the hold is the guard's.)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_warm_opus_session_at_one_level_stays_on_its_cache() {
    let jev = FakeJev::start().unwrap();
    let r = rig(Some(&jev), 2, opus_level_at_the_top);
    says(&jev, "opus", "high", 0.95);
    let one = turn(
        &r.core,
        None,
        "Review the segment format for mistakes.",
        None,
    )
    .await;
    assert_eq!(one.profile, "opus", "{:?}", one.route);
    says(&jev, "haiku", "high", 0.95);
    let two = turn(&r.core, Some(&one.session_id), "Thanks. Is that all?", None).await;
    assert_eq!(
        (two.profile.as_str(), reason(&two)),
        ("opus", "cache_hold"),
        "{:?}",
        two.route
    );
    let reqs = r.claude.requests();
    assert_eq!(
        (reqs[1].model.as_str(), top(&reqs[1])),
        (OPUS, Some("high"))
    );
}

/// The current Opus takes the turn's level in a message (issue 149), so a warm
/// session of it at max that Jev moves to Haiku at low is held: the cache
/// outlives the change of level, and staying costs less.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_warm_session_on_the_current_opus_keeps_its_cache_across_a_change_of_level() {
    let jev = FakeJev::start().unwrap();
    let r = rig(Some(&jev), 2, haiku_long);
    says(&jev, "opus", "max", 0.95);
    let ask = "Review the segment format for mistakes.";
    let one = turn(&r.core, None, ask, None).await;
    assert_eq!(one.profile, "opus", "{:?}", one.route);
    says(&jev, "haiku", "low", 0.95);
    let two = turn(&r.core, Some(&one.session_id), "Thanks. Is that all?", None).await;
    assert_eq!(
        (two.profile.as_str(), reason(&two)),
        ("opus", "cache_hold"),
        "{:?}",
        two.route
    );
    let reqs = r.claude.requests();
    assert_eq!(reqs[1].model, OPUS);
    assert_eq!(top(&reqs[0]), top(&reqs[1]), "the same bytes at the top");
}

/// Sonnet takes the turn's level in a message, so its cache outlives a
/// change of level: a warm Sonnet session that Jev moves to Haiku at another
/// level is held.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_warm_sonnet_session_keeps_its_cache_across_a_change_of_level() {
    let jev = FakeJev::start().unwrap();
    let r = rig(Some(&jev), 2, haiku_long);
    says(&jev, "sonnet", "high", 0.95);
    let one = turn(&r.core, None, "What does the manifest hold?", None).await;
    assert_eq!(one.profile, "sonnet", "{:?}", one.route);
    says(&jev, "haiku", "low", 0.95);
    let two = turn(&r.core, Some(&one.session_id), "Thanks. Is that all?", None).await;
    assert_eq!(
        (two.profile.as_str(), reason(&two)),
        ("sonnet", "cache_hold"),
        "{:?}",
        two.route
    );
}

/// Staying keeps the cache only at the top-level level its last request
/// carried, on a model that takes the turn's level in a message too: a turn
/// pinned to a second Sonnet profile at max, then an unpinned one on the live
/// Sonnet, which sends its own top-level level. Staying would write the cache
/// again, so the guard does not hold and Haiku moves (the second review's B2).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_change_of_the_top_level_on_the_warm_model_is_not_kept() {
    let jev = FakeJev::start().unwrap();
    let r = rig(Some(&jev), 2, |c| {
        haiku_long(c);
        c.copy_profile("sonnetmax", "sonnet");
        c.set_profile_effort("sonnetmax", Some(Effort::Max));
    });
    says(&jev, "haiku", "low", 0.95);
    let one = turn(
        &r.core,
        None,
        "What does the manifest hold?",
        Some("sonnetmax"),
    )
    .await;
    assert_eq!(one.profile, "sonnetmax");
    let two = turn(&r.core, Some(&one.session_id), "Thanks. Is that all?", None).await;
    assert_eq!(two.profile, "haiku", "{:?}", two.route);
    let reqs = r.claude.requests();
    assert_eq!(
        (reqs[0].model.as_str(), top(&reqs[0])),
        (SONNET, Some("max"))
    );
    assert_eq!(reqs[1].model, "claude-haiku-5-5");
}

/// A verdict carried from an earlier message is weighed against the cache as
/// it is now: a Haiku pick that came late, applied to the next message of a
/// warm Sonnet session, is held. The warmth is read at the decision, not taken
/// from the answer, which a carried verdict never brings (the second review's
/// B5).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_carried_cheap_pick_is_weighed_against_the_warm_cache() {
    let jev = FakeJev::start().unwrap();
    let r = rig(Some(&jev), 3, |c| {
        haiku_long(c);
        c.routing.max_wait_ms = 300;
        c.judge.total_secs = 30;
    });
    says(&jev, "sonnet", "high", 0.95);
    let one = turn(&r.core, None, "What does the manifest hold?", None).await;
    assert_eq!(one.profile, "sonnet", "{:?}", one.route);
    let sid = one.session_id.clone();
    says(&jev, "haiku", "high", 0.95);
    jev.set_mode(FakeMode::Held);
    let two = turn(&r.core, Some(&sid), "And where is it written?", None).await;
    assert_eq!(
        (two.profile.as_str(), reason(&two)),
        ("sonnet", "late"),
        "{:?}",
        two.route
    );
    jev.release();
    until_late(&r.core, &sid).await;
    let three = turn(&r.core, Some(&sid), "Thanks. Is that all?", None).await;
    jev.release();
    assert_eq!(
        (three.profile.as_str(), reason(&three)),
        ("sonnet", "cache_hold"),
        "{:?}",
        three.route
    );
    assert!(r.claude.requests().iter().all(|q| q.model == SONNET));
}

/// The cache is not where the turn's base is: a pinned Opus turn, then an
/// unpinned one on the live Sonnet. The facts say Opus is warm, which is not
/// the base, so the guard has nothing to keep and Haiku moves at once. The
/// session record's target, moved to Sonnet at the turn's start, would have
/// called Sonnet warm though no request had gone to it (the review's B1).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cache_on_another_model_than_the_base_is_not_kept() {
    let jev = FakeJev::start().unwrap();
    let r = rig(Some(&jev), 2, haiku_long);
    says(&jev, "haiku", "high", 0.95);
    let one = turn(
        &r.core,
        None,
        "Review the segment format for mistakes.",
        Some("opus"),
    )
    .await;
    assert_eq!(one.profile, "opus");
    let two = turn(&r.core, Some(&one.session_id), "Thanks. Is that all?", None).await;
    assert_eq!(two.profile, "haiku", "{:?}", two.route);
    assert_eq!(r.claude.requests()[1].model, "claude-haiku-5-5");
}

/// A session whose only request failed is warm on nothing: the failure wrote
/// no reply, so the facts name no warm model and a pick of Haiku moves at once.
/// The session record's books count the failed turn and its time, which is why
/// the warmth is not read from them (the review's B1).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_session_whose_request_failed_is_warm_on_nothing() {
    let jev = FakeJev::start().unwrap();
    let r = rig(Some(&jev), 0, haiku_long);
    r.claude.script.lock().unwrap().extend((0..8).map(|_| {
        Scripted::Fail(ProviderError::Api {
            status: 418,
            message: "refused".into(),
        })
    }));
    let rec = SessionRecord::new(SessionKind::Conversation, None);
    r.core.store.put_session(&rec.session_id, &rec).unwrap();
    let sid = rec.session_id.clone();
    says(&jev, "sonnet", "high", 0.95);
    let failed = try_turn_attached(
        &r.core,
        Some(&sid),
        "What does the manifest hold?",
        None,
        Vec::new(),
    )
    .await;
    assert!(
        !failed.as_ref().is_ok_and(|res| !res.output.is_empty()),
        "the first turn has no reply: {:?}",
        failed.map(|res| res.output)
    );
    let asked = r.claude.requests();
    assert!(
        !asked.is_empty() && asked.iter().all(|q| q.model == SONNET),
        "{:?}",
        asked.iter().map(|q| q.model.clone()).collect::<Vec<_>>()
    );
    {
        let mut script = r.claude.script.lock().unwrap();
        script.clear();
        script.extend(texts(1));
    }
    says(&jev, "haiku", "high", 0.95);
    let two = turn(&r.core, Some(&sid), "And where is it written?", None).await;
    assert_eq!(two.profile, "haiku", "{:?}", two.route);
    assert_eq!(
        r.claude.requests().last().unwrap().model,
        "claude-haiku-5-5"
    );
}

/// The facts' cache lifetime is the model's own profile's, in both directions:
/// a profile's 5m under a 1h `[cache] ttl`, and a profile's 1h under the 5m
/// default (the template's Haiku). A model two profiles run takes the shorter,
/// and one no profile runs takes `[cache]`'s (the review's B3).
#[test]
fn the_facts_read_each_models_own_cache_lifetime() {
    use crate::judge::route_facts::CacheTtls;
    let (five, hour) = (CacheTtl::FiveMinutes.ms(), CacheTtl::OneHour.ms());
    let table = |pairs: &[(&str, &str)]| {
        let mut text = Config::EXAMPLE_TOML.to_string();
        for (from, to) in pairs {
            assert!(text.contains(from), "{from}");
            text = text.replace(from, to);
        }
        CacheTtls::of_config(&Config::parse(&text).unwrap().0)
    };
    let t = table(&[
        ("\n[cache]\n", "\n[cache]\nttl = \"1h\"\n"),
        (
            "[profiles.opus]\nprovider = \"anthropic\"\n",
            "[profiles.opus]\nprovider = \"anthropic\"\ncache_ttl = \"5m\"\n",
        ),
        (
            "[profiles.fable52]\n",
            "[profiles.fable52]\ncache_ttl = \"5m\"\n",
        ),
    ]);
    assert_eq!(t.of(Some(OPUS)), five, "its own 5m under 1h");
    assert_eq!(t.of(Some(SONNET)), hour, "inherited");
    assert_eq!(
        t.of(Some("claude-fable-5-2")),
        five,
        "fable inherits 1h, fable52 says 5m: the shorter"
    );
    assert_eq!(t.of(Some("no-such-model")), hour);
    assert_eq!(t.of(None), hour);
    let t = table(&[]);
    assert_eq!(t.of(Some("claude-haiku-5-5")), hour, "its own 1h under 5m");
    assert_eq!(t.of(Some(OPUS)), five);
}

/// The daemon sets the facts' table from its own config: the template's Haiku
/// says 1h, and Sonnet takes `[cache]`'s 5m default; a task's session reads at
/// most 5m.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_daemon_sets_the_facts_lifetimes_from_its_config() {
    let r = rig(None, 0, |_| {});
    let judge = &r.core.runner.judge;
    assert_eq!(
        judge.cache_ttl_for(Some("claude-haiku-5-5")),
        CacheTtl::OneHour.ms()
    );
    assert_eq!(
        judge.cache_ttl_for(Some(SONNET)),
        CacheTtl::FiveMinutes.ms()
    );
    // A task's conversation is cached for five minutes whatever its profile
    // says, so its warmth lasts no longer (the second review's B3).
    assert_eq!(
        judge.warm_ttl(Some("claude-haiku-5-5"), true),
        CacheTtl::FiveMinutes.ms()
    );
    assert_eq!(
        judge.warm_ttl(Some("claude-haiku-5-5"), false),
        CacheTtl::OneHour.ms()
    );
}
