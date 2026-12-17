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
    let unusable =
        |n: u64, name: &str| r.route_profiles_for(super::Weight::counted(n, n))[name].unusable;
    // 131,072 less 8,192, less the compiler's 4,096 of headroom beside the reply (issue 131, part 2): 118,784
    // fits, one more does not.
    assert_eq!(unusable(118_784, "quick"), None);
    assert_eq!(unusable(118_785, "quick"), Some(TOO_BIG));
    // Sonnet's window takes it; nothing is weighed at 0, which is what `route_profiles` builds.
    assert_eq!(unusable(118_785, "sonnet"), None);
    assert_eq!(unusable(0, "quick"), None);
    assert_eq!(r.route_profiles()["quick"].unusable, None);
}

/// A quick reply's weight on a very long conversation (issue 131, part 3; the review of build 256): its compile drops
/// its tools and all its history but the quick room, so the whole of that is credited and its upper bound is what is
/// left with the compiler's margin. A greeting on a conversation of 150,000 tokens weighs its own few thousand, and
/// gpt-oss-120b's free plan takes it, window and minute; the whole request's bound less a credit would not.
#[test]
fn a_quick_replys_weight_is_its_own_small_request_however_long_the_conversation() {
    let claude = crate::catalog::TokenRates::CLAUDE;
    let quick = super::Weight {
        upper: 210_000,
        plain: 150_000,
        cut: (145_000, 145_000),
        quick: true,
        ..super::Weight::default()
    };
    assert_eq!(quick.at(claude), (7_000, 5_000));
    // The same request credited as a whole request's (three quarters, on the upper bound) stays far over a 65,536
    // window: the refusal the review found.
    let whole = super::Weight {
        cut: (145_000 * 3 / 4, 0),
        quick: false,
        ..quick
    };
    assert_eq!(whole.at(claude), (101_250, 150_000));
}

/// At another tokenizer's figures a request is weighed as the pick's own first compile would estimate it: from its
/// bytes at the pick's figures with the compiler's margin, not a provider's count made for another model and scaled
/// (the review of build 256). At the figures it was counted at, the counts stand.
#[test]
fn another_tokenizers_pick_is_weighed_from_the_bytes_not_from_a_scaled_count() {
    let claude = crate::catalog::TokenRates::CLAUDE;
    let gpt_oss = crate::catalog::cerebras::RATES;
    let census = crate::provider::Census {
        json: 24_000,
        text: 33_000,
        ..crate::provider::Census::default()
    };
    // Claude's figures read the bytes as 10,000 + 10,000; the provider's own count said 15,000 (16,000 bound).
    assert_eq!(census.tokens(claude), 20_000);
    let w = super::Weight {
        upper: 16_000,
        plain: 15_000,
        census: Some((census, claude)),
        ..super::Weight::default()
    };
    assert_eq!(
        w.at(claude),
        (16_000, 15_000),
        "its own figures: the count stands"
    );
    let fresh = census.tokens(gpt_oss);
    assert_eq!(fresh, 6_487 + 8_685);
    let margin = fresh + (fresh * crate::compiler::MARGIN_PERCENT).div_ceil(100);
    assert_eq!(w.at(gpt_oss), (margin, fresh), "the pick's: from the bytes");
    // A cut credited in Claude's count is taken off in the pick's.
    let cut = super::Weight {
        cut: (2_000, 2_000),
        ..w
    };
    let scaled = (2_000 * fresh).div_ceil(20_000);
    assert_eq!(cut.at(gpt_oss), (margin - scaled, fresh - scaled));
}
