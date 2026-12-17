//! The context fit as the turn weighs it (issue 131): the profiles it routes among are each weighed against the
//! turn's request, and one whose model's window cannot take it with the profile's output beside it is marked
//! `routing::model::TOO_BIG`, so the floor falls back from a pick of it. A request of 0 (no compile weighed) marks
//! none. Every other profile is as `route_profiles` built it before.

use std::sync::Arc;

use crate::config::Config;
use crate::provider::FakeProvider;
use crate::routing::model::TOO_BIG;
use crate::store::Store;

/// A core whose config is the template's, a quick-reply profile on gpt-oss-120b with its output capped at 8,192
/// added, and every provider's key named.
fn core() -> (Arc<crate::Core>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let text = format!(
        "{}\n\n[profiles.quick]\nprovider = \"anthropic\"\nmodel = \"gpt-oss-120b\"\nmax_output_tokens = 8192\n",
        Config::EXAMPLE_TOML
    );
    let (mut cfg, _) = Config::parse(&text).unwrap();
    cfg.name_every_provider_key();
    cfg.server.state_dir = dir.path().to_string_lossy().into_owned();
    let store = Store::open(&dir.path().join("store")).unwrap();
    let parts = crate::rpc::Parts::for_tests(cfg, Arc::new(FakeProvider::scripted(vec![])), store);
    (crate::Core::build(parts).unwrap(), dir)
}

#[tokio::test]
async fn a_profile_too_small_for_the_request_is_marked_and_no_other_is() {
    let (core, _dir) = core();
    let r = &core.runner;
    let unusable = |n: u64, name: &str| r.route_profiles_for(n)[name].unusable;
    // 131,072 less 8,192, less the compiler's 4,096 of headroom beside the reply (issue 131, part 2): 118,784
    // fits, one more does not.
    assert_eq!(unusable(118_784, "quick"), None);
    assert_eq!(unusable(118_785, "quick"), Some(TOO_BIG));
    // Sonnet's window takes it; nothing is weighed at 0, which is what `route_profiles` builds.
    assert_eq!(unusable(118_785, "sonnet"), None);
    assert_eq!(unusable(0, "quick"), None);
    assert_eq!(r.route_profiles()["quick"].unusable, None);
}
