//! Cerebras's row (issue 131): each figure is Cerebras's published one, a cache hit is priced as input, the origin
//! stands where the provider vouches for it, and the provider block, the key and the quick-reply profile load and
//! are priced. The template ships them commented out, so the shipped config calls Cerebras nowhere.

use theseus_protocol::Usage;

use super::super::*;
use super::{GPT_OSS, PROVIDER};
use crate::config::{Config, ProviderKind};

/// Every figure Cerebras publishes for the model (read 2026-12-16), and what the arm does with it. The bounds the
/// sanity test holds every other row to are not this row's: it says its own here.
#[test]
fn the_row_is_the_published_figures() {
    let m = Catalog::builtin()
        .get(GPT_OSS)
        .cloned()
        .expect("gpt-oss-120b is in the model list");
    assert_eq!(m.provider, PROVIDER);
    assert_eq!((m.context_window, m.max_output_tokens), (131_072, 40_000));
    assert_eq!((m.input_per_mtok, m.output_per_mtok), (0.35, 0.75));
    // No published hit price: a hit costs what input costs, and nothing is written.
    assert_eq!(
        (
            m.cache_read_per_mtok,
            m.cache_write_per_mtok,
            m.cache_write_1h_per_mtok
        ),
        (0.35, 0.35, 0.35)
    );
    assert!(m.caches && m.effort && !m.vision && !m.pdf && !m.tool_search);
    // It always reasons, and the effort a request names reaches the wire as it is: `medium` stays `medium`.
    assert_eq!(m.thinking, ThinkingMode::Always);
    for e in [
        crate::config::Effort::Low,
        crate::config::Effort::Medium,
        crate::config::Effort::High,
    ] {
        assert_eq!(
            crate::compiler::effort::on_wire(Some(&m), Some(e)),
            Some(e),
            "{e:?}"
        );
    }
    assert_eq!(m.cache_min_tokens, 128);
    assert_eq!(m.origin, ModelOrigin::Us);
    // Measured (issue 131): its own figures, each on the safe side of what it counted (5.06 bytes a token for tool
    // definitions, 3.83 for prose), and less dense than Claude's, which read its tool definitions twice too large.
    assert_eq!(m.bytes_per_token, super::RATES);
    let r = m.bytes_per_token;
    assert!(r.json < 5.06 && r.text < 3.83, "{r:?}");
    assert!(r.json > TokenRates::CLAUDE.json && r.text > TokenRates::CLAUDE.text);
    // The twelve tool definitions measured: 13,003 bytes that gpt-oss-120b counted as 2,570 tokens are now read high
    // by less than half, where Claude's figure read them 2.1 times too large.
    let read = 13_003.0 / r.json;
    assert!(read > 2_570.0 && read < 2_570.0 * 1.5, "{read}");
    assert!(m.output_per_mtok >= m.input_per_mtok && m.long_prompt.is_none());
}

/// A call priced at each class: the hits at the input price, the reasoning inside the output.
#[test]
fn a_call_is_priced_with_its_hits_at_the_input_price() {
    let u = Usage {
        input_tokens: 1_000,
        cache_read_input_tokens: 63_000,
        output_tokens: 200,
        ..Default::default()
    };
    // 64,000 × 0.35 + 200 × 0.75, a millionth each.
    let usd = Catalog::builtin().cost_usd(GPT_OSS, &u).unwrap();
    assert!((usd - 0.02255).abs() < 1e-9, "{usd}");
}

/// The model's host does not vouch for its origin: the row's `us` stands on Cerebras's host where the provider says
/// so, as the template's block does.
#[test]
fn the_origin_stands_where_the_provider_vouches() {
    let c = Catalog::builtin();
    let m = c.get(GPT_OSS).unwrap();
    let host = "https://api.cerebras.ai/v1";
    assert_eq!(
        origin_of(host, Some(ModelOrigin::Us), Some(m)),
        ModelOrigin::Us
    );
    assert_eq!(origin_of(host, None, Some(m)), ModelOrigin::Unknown);
}

/// The provider block, its key and the profile, as the template shows them un-commented, load: the provider speaks
/// Chat Completions, the profile caps its output well under the model's ceiling (a host's rate limit reserves the
/// cap before the call runs), and the model list prices it. The template ships them commented out.
#[test]
fn the_provider_and_its_profile_load_and_are_priced() {
    let shipped = Config::example();
    assert!(shipped.all_providers().get(PROVIDER).is_none());
    assert!(shipped.all_profiles().values().all(|p| p.model != GPT_OSS));
    let text = "[secrets]\nanthropic_api_key = \"op://v/a/f\"\ncerebras_api_key = \"op://v/c/f\"\n\n\
        [providers.cerebras]\napi_base = \"https://api.cerebras.ai/v1\"\napi_key_secret = \"cerebras_api_key\"\n\
        kind = \"openai_chat\"\norigin = \"us\"\n\n\
        [profiles.gpt_oss]\nprovider = \"cerebras\"\nmodel = \"gpt-oss-120b\"\neffort = \"low\"\n\
        max_output_tokens = 8192\nmax_loops = 4\n";
    let (cfg, warnings) = Config::parse(text).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let p = &cfg.all_providers()[PROVIDER];
    assert_eq!(p.kind, ProviderKind::OpenAiChat);
    assert_eq!(p.api_key_secret, "cerebras_api_key");
    let pr = cfg.profile("gpt_oss").expect("the profile loads");
    assert_eq!(
        (
            pr.provider.as_str(),
            pr.model.as_str(),
            pr.max_output_tokens
        ),
        (PROVIDER, GPT_OSS, Some(8_192))
    );
    assert!(Catalog::builtin()
        .cost_usd(&pr.model, &Usage::default())
        .is_some());
    assert_eq!(cfg.provider_without_key(PROVIDER), None);
}

/// The template carries the block, the key and the profile commented out, naming the protocol.
#[test]
fn the_template_declares_cerebras_commented_out() {
    let t = Config::EXAMPLE_TOML;
    for line in [
        "# [providers.cerebras]",
        "# kind = \"openai_chat\"",
        "# cerebras_api_key = ",
        "# [profiles.gpt_oss]",
        "# model = \"gpt-oss-120b\"",
    ] {
        assert!(t.contains(line), "the template has no `{line}`");
    }
}
