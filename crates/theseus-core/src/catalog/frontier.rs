//! The frontier Claude models' rows (issue 149): Opus 5.6 and Sonnet 5.6, which the router's `opus` and `sonnet`
//! options run (`routing::model::OPTIONS`). GPT-6.3 Astra's row is `gpt.rs`'s.

use std::collections::BTreeMap;

use super::{claude, CatalogEntry, ThinkingMode};

/// Opus 5.6 and Sonnet 5.6 (issue 149; the owner, Discord message 1584775152917287036, 2026-12-21 20:30 MST:
/// "please ensure theseus has access to the preferred opus 5.6, sonnet 5.6 and gpt astra 6.3 models"). Every
/// figure from Anthropic's own pages, read 2026-12-21 (`~/reports/theseus-bundle-270/model-facts.md`): the pricing
/// page, context windows, the thinking configuration, the effort-per-message page and each model's what's-new and
/// migration guide. Both always think (adaptive; `disabled`, `enabled` and `between_tools` are a 400, and so is a
/// forced `tool_choice`), take effort low to max with medium the default, and take the per-message effort beta with
/// the cache kept. The server-side refusal fallback is a beta for them, and is left off here as it is for Opus 5.5.
/// **Measured, not on the pages read** (the same day): the minimum cacheable prompt is 512, as the 5.5 models' (a marked
/// prefix of 509 tokens was not written, one of 513 was), and both count tokens exactly as the 5.5 models do (three
/// files on the free counting endpoint), so Claude's rates are kept.
pub(super) fn rows(e: &mut BTreeMap<String, CatalogEntry>) {
    use ThinkingMode::Always;
    let m = 1_000_000;
    let source = |model: &str, prices: &str| {
        format!(
            "Anthropic pricing page, context windows, thinking configuration, effort per message, and the {model} \
             what's-new and migration guide, read 2026-12-21: 1M in, 128k out, {prices}, a 1-hour write at \
             2 × input, no long-prompt price; always thinks (adaptive), effort low to max, default medium. The \
             minimum cacheable prompt is measured: 512"
        )
    };
    e.insert(
        "claude-opus-5-6".into(),
        CatalogEntry {
            source: source(
                "Opus 5.6",
                "$4 in and $20 out a million, reads $0.20, a 5-minute write $5",
            ),
            per_message_effort: true,
            ..claude(m, 128_000, 4.0, 20.0, 0.20, 5.00, Always, false, 512)
        },
    );
    e.insert(
        "claude-sonnet-5-6".into(),
        CatalogEntry {
            source: source(
                "Sonnet 5.6",
                "$2 in and $10 out a million, reads $0.10, a 5-minute write $2.50",
            ),
            per_message_effort: true,
            // A refusal goes once to Sonnet 5, as Sonnet 5.5's does: one of the two fallbacks Anthropic permits for
            // it, the one its own routing sends cyber and frontier-model refusals to, with the same 1M window.
            refusal_fallback_model: Some("claude-sonnet-5".into()),
            ..claude(m, 128_000, 2.0, 10.0, 0.10, 2.50, Always, false, 512)
        },
    );
}

#[cfg(test)]
mod tests {
    use super::super::{Catalog, ThinkingMode};
    use crate::config::Effort;

    /// Each figure Anthropic publishes for the two models (read 2026-12-21), and what Theseus does with them: always
    /// thinking (so no forced tool), effort with medium the default, the per-message effort beta.
    #[test]
    fn the_5_6_rows_are_the_published_figures() {
        let c = Catalog::builtin();
        for (id, input, output, read, write) in [
            ("claude-opus-5-6", 4.0, 20.0, 0.20, 5.00),
            ("claude-sonnet-5-6", 2.0, 10.0, 0.10, 2.50),
        ] {
            let e = c.get(id).expect("a built-in row");
            assert_eq!(e.provider, "anthropic", "{id}");
            assert_eq!(
                (e.context_window, e.max_output_tokens),
                (1_000_000, 128_000),
                "{id}"
            );
            let close = |a: f64, b: f64| (a - b).abs() < 1e-9;
            for (got, want) in [
                (e.input_per_mtok, input),
                (e.output_per_mtok, output),
                (e.cache_read_per_mtok, read),
                (e.cache_write_per_mtok, write),
                (e.cache_write_1h_per_mtok, 2.0 * input),
            ] {
                assert!(close(got, want), "{id}: {got} != {want}");
            }
            assert!(e.long_prompt.is_none(), "{id}");
            assert_eq!(e.thinking, ThinkingMode::Always, "{id}");
            assert!(e.effort && e.per_message_effort, "{id}");
            assert_eq!(e.default_effort, Some(Effort::Medium), "{id}");
            assert!(!c.may_force(id), "{id}: a forced tool is a 400");
            assert!(c.thinking_off(id).is_none(), "{id}: `disabled` is a 400");
        }
        // The 5.5 models stay, for pins and old records.
        for id in ["claude-opus-5-5", "claude-sonnet-5-5"] {
            assert!(c.get(id).is_some(), "{id}");
        }
    }
}
