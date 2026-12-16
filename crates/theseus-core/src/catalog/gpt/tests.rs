//! GPT-6.2 Sol and Astra's rows: each figure is OpenAI's published one, a call is priced at each class and at the
//! long tier, the router cannot choose either model, and a profile that pins one loads and is priced.

use theseus_protocol::Usage;

use super::super::*;
use super::{ASTRA, RATES, SOL};
use crate::config::Config;
use crate::routing::model::{self, OPTIONS};

/// Every figure OpenAI publishes for the two models (OpenClaw's OpenAI docs and manifest, read 2026-12-02): the list
/// prices, the two cache write classes, the long tier above 272,000 tokens, the limits, and what the arm does with
/// the model. A figure here that moved would be one the maker moved.
#[test]
fn the_rows_are_the_published_figures() {
    let c = Catalog::builtin();
    // Input, output, cache read, 30-minute write, 12-hour write: the base tier's, then the long tier's.
    for (id, base, long) in [
        (
            SOL,
            (2.0, 10.0, 0.10, 2.50, 5.0),
            (4.0, 15.0, 0.20, 5.0, 10.0),
        ),
        (
            ASTRA,
            (8.0, 40.0, 0.40, 10.0, 20.0),
            (16.0, 60.0, 0.80, 20.0, 40.0),
        ),
    ] {
        let m = c
            .get(id)
            .unwrap_or_else(|| panic!("{id} is in the model list"));
        assert_eq!(
            (m.context_window, m.max_output_tokens),
            (1_050_000, 128_000),
            "{id}"
        );
        assert_eq!(
            (
                m.input_per_mtok,
                m.output_per_mtok,
                m.cache_read_per_mtok,
                m.cache_write_per_mtok,
                m.cache_write_1h_per_mtok
            ),
            base,
            "{id}"
        );
        let l = m.long_prompt.expect("a second tier above 272,000 tokens");
        assert_eq!(l.above_tokens, 272_000, "{id}");
        assert_eq!(
            (
                l.input_per_mtok,
                l.output_per_mtok,
                l.cache_read_per_mtok,
                l.cache_write_per_mtok,
                l.cache_write_1h_per_mtok
            ),
            long,
            "{id}"
        );
        // OpenAI's own host, its cache and Anthropic's per-message effort, and the refusal fallbacks are Claude's.
        assert_eq!(m.provider, "openai", "{id}");
        assert_eq!(m.origin, ModelOrigin::Us, "{id}");
        assert!(m.caches && m.effort && m.vision, "{id}");
        assert!(!m.per_message_effort && !m.refusal_fallbacks, "{id}");
        assert_eq!(m.refusal_fallback_model, None, "{id}");
        assert!(!m.pdf && !m.tool_search, "{id}");
        assert_eq!(m.default_effort, None, "{id}");
        assert_eq!(m.off_peak, None, "{id}");
        assert_eq!(m.bytes_per_token, RATES, "{id}");
        // Reasoning cannot be turned off: nothing to send to switch it off, and no tool forced through it.
        assert_eq!(m.thinking, ThinkingMode::Always, "{id}");
        assert!(c.thinks_unasked(id), "{id}");
        assert_eq!(c.thinking_off(id), None, "{id}");
        assert!(!c.may_force(id), "{id}");
        for want in ["OpenClaw", "2026-12-02", "272,000", "12-hour"] {
            assert!(m.source.contains(want), "{id}: {want}: {}", m.source);
        }
    }
}

/// The family's tokenizer: a model of the family with no row of its own (a config's new GPT model) gets the same
/// figures, and no other family does.
#[test]
fn the_gpt_family_has_its_own_token_rates() {
    assert_eq!(TokenRates::of(SOL), RATES);
    assert_eq!(TokenRates::of("gpt-6.2-astra"), RATES);
    assert_eq!(TokenRates::of("gpt-6.3-future"), RATES);
    assert_ne!(RATES, TokenRates::CLAUDE);
    assert_eq!(TokenRates::of("claude-sonnet-5-5"), TokenRates::CLAUDE);
}

/// The model's own host does not vouch for its origin: the row says `us`, which stands on OpenAI's host only where
/// the provider says so (`[providers.openai] origin = "us"`).
#[test]
fn the_origin_stands_where_the_provider_vouches() {
    let c = Catalog::builtin();
    let m = c.get(SOL).unwrap();
    let host = "https://api.openai.com/v1";
    assert_eq!(
        origin_of(host, Some(ModelOrigin::Us), Some(m)),
        ModelOrigin::Us
    );
    assert_eq!(origin_of(host, None, Some(m)), ModelOrigin::Unknown);
}

/// A call is priced at each class: its uncached input, output, cache reads, and each of the two write classes (the
/// 12-hour one inside the writes), under the long tier's threshold.
#[test]
fn a_call_is_priced_at_each_class() {
    let c = Catalog::builtin();
    let u = Usage {
        input_tokens: 100_000,
        output_tokens: 10_000,
        cache_read_input_tokens: 100_000,
        cache_creation_input_tokens: 50_000,
        cache_creation_1h_input_tokens: 20_000,
    };
    // Sol: 100,000 × 2 + 10,000 × 10 + 100,000 × 0.10 + 30,000 × 2.50 + 20,000 × 5, a millionth each.
    let sol = c.cost_usd(SOL, &u).unwrap();
    assert!((sol - 0.485).abs() < 1e-9, "{sol}");
    // Astra's prices are Sol's four times over.
    let astra = c.cost_usd(ASTRA, &u).unwrap();
    assert!((astra - 1.94).abs() < 1e-9, "{astra}");
}

/// A first call as the live audit saw it: 6,667 tokens in, 5,275 of them written to the cache at the 30-minute
/// price, counted once (the arm takes them off the input), 5 out. The ledger said 14.3% too little for Sol until
/// the writes were their own class.
#[test]
fn a_first_calls_cache_write_is_priced_once_at_the_write_price() {
    let u = Usage {
        input_tokens: 1_392,
        cache_creation_input_tokens: 5_275,
        output_tokens: 5,
        ..Default::default()
    };
    // 1,392 × 2 + 5,275 × 2.50 + 5 × 10, a millionth each.
    let usd = Catalog::builtin().cost_usd(SOL, &u).unwrap();
    assert!((usd - 0.016_021_5).abs() < 1e-9, "{usd}");
}

/// More than 272,000 tokens of prompt pays the long tier for every class, the output included; 272,000 itself does
/// not (OpenAI: "above 272,000 input tokens"), and the cache reads and writes count toward the threshold.
#[test]
fn a_prompt_over_272k_pays_the_long_tier() {
    let c = Catalog::builtin();
    let at = |prompt: u64| Usage {
        input_tokens: prompt,
        output_tokens: 1_000_000,
        ..Default::default()
    };
    // Sol: 272,000 × 2 + 1M × 10; then 272,001 × 4 + 1M × 15.
    assert!((c.cost_usd(SOL, &at(272_000)).unwrap() - 10.544).abs() < 1e-9);
    assert!((c.cost_usd(SOL, &at(272_001)).unwrap() - 16.088_004).abs() < 1e-9);
    // The same prompt as reads and writes is as long, and pays the long tier's prices for them.
    let cached = Usage {
        cache_read_input_tokens: 200_000,
        cache_creation_input_tokens: 100_000,
        ..Default::default()
    };
    // Sol, long tier: 200,000 × 0.20 + 100,000 × 5, a millionth each.
    assert!((c.cost_usd(SOL, &cached).unwrap() - 0.54).abs() < 1e-9);
}

/// The router does not choose either GPT model by itself: no option of the router's runs one (and so no pick can
/// reach a profile on OpenAI, nor does the switch-cost estimate, which weighs the same table, name one). A profile
/// pins it, and the owner hands work to it. The one `gpt-` model an option runs is gpt-oss-120b, OpenAI's
/// open-weight model, which Cerebras serves and OpenAI does not: the owner put it in Jev's hands for quick replies
/// on 2026-12-16 (issue 131), and the provider check below holds that no option reaches OpenAI.
#[test]
fn the_router_cannot_choose_a_gpt_model() {
    let c = Catalog::builtin();
    for (option, model) in OPTIONS {
        assert!(![SOL, ASTRA].contains(&model), "{option} runs {model}");
        assert!(
            !model.starts_with("gpt-") || model == crate::catalog::cerebras::GPT_OSS,
            "{option} runs {model}"
        );
        assert!(!["sol", "astra"].contains(&option), "option {option}");
        let row = c
            .get(model)
            .expect("an option's model is in the model list");
        assert_ne!(
            row.provider, "openai",
            "{option} runs {model}, which OpenAI serves"
        );
    }
}

/// No route pack offers a GPT model either: every option of every embedded pack is a model the table runs or
/// `parent`, and none is a GPT model's id or a profile named for one. `gpt_oss`, Cerebras's open-weight model (issue
/// 131), is the one option named `gpt`, and the test above holds that it runs no model OpenAI serves.
#[test]
fn no_embedded_pack_offers_a_gpt_model() {
    let packs = theseus_judge::pack::embedded().as_ref().unwrap();
    for p in packs {
        assert_eq!(
            model::unknown_options(p),
            Vec::<String>::new(),
            "{} offers a model the daemon cannot run",
            p.name()
        );
        for q in &p.questions {
            for o in &q.options {
                let id = o.id.as_str();
                assert!(
                    ![SOL, ASTRA, "sol", "astra"].contains(&id)
                        && (!id.starts_with("gpt") || id == "gpt_oss"),
                    "{}: {} offers {id}",
                    p.name(),
                    q.id
                );
            }
        }
    }
}

/// A profile that pins either model loads without a warning, runs the model by its published name on the OpenAI
/// provider, and the model list prices it. The template ships neither.
#[test]
fn a_profile_that_pins_a_gpt_model_loads_and_is_priced() {
    let shipped = Config::example();
    assert!(shipped.all_profiles().get("sol").is_none());
    assert!(shipped.all_profiles().get("astra").is_none());
    let text = "[secrets]\nanthropic_api_key = \"op://v/a/f\"\nopenai_api_key = \"op://v/o/f\"\n\n\
        [providers.openai]\napi_base = \"https://api.openai.com/v1\"\napi_key_secret = \"openai_api_key\"\n\
        kind = \"openai_responses\"\norigin = \"us\"\n\n\
        [profiles.sol]\nprovider = \"openai\"\nmodel = \"gpt-6.2-sol\"\neffort = \"high\"\n\n\
        [profiles.astra]\nprovider = \"openai\"\nmodel = \"gpt-6.2-astra\"\neffort = \"high\"\n";
    let (cfg, warnings) = Config::parse(text).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    for (name, id) in [("sol", SOL), ("astra", ASTRA)] {
        let p = cfg.profile(name).expect("the pin loads");
        assert_eq!(p.model, id);
        assert!(Catalog::builtin()
            .cost_usd(&p.model, &Usage::default())
            .is_some());
    }
    // A pin and no more: no option of the router's is named for either.
    assert!(OPTIONS
        .iter()
        .all(|(option, _)| *option != "sol" && *option != "astra"));
}
