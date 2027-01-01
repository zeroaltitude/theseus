//! How long each model's prompt cache lives, as the route facts read it (`judge::route_facts::CacheTtls`), set from the
//! daemon's own config.

use crate::config::CacheTtl;
use crate::routing::model::{OPUS, SONNET};
use crate::tests_route::rig;
use crate::Config;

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
