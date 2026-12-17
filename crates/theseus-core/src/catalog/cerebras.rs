//! Cerebras's row (issue 131): OpenAI's open-weight `gpt-oss-120b`, served by Cerebras on Chat Completions alone (the
//! third wire protocol, `provider::openai::chat`). Every figure is from Cerebras's own pages, read 2026-12-16:
//!
//! - $0.35 in and $0.75 out a million tokens;
//! - a 131,072-token window and a 40,000-token output cap on the paid tiers (the free trial's are 65,536 and
//!   32,768: an operator on that tier writes them under `[catalog."gpt-oss-120b"]`);
//! - text in and text out: no picture, no PDF;
//! - it reasons whether asked or not, at `reasoning_effort` low, medium (its default) or high, so the row says
//!   [`ThinkingMode::Always`] and `effort`, as OpenAI's GPT rows do: the effort a request names reaches the wire as
//!   it is (`provider::openai::chat` turns `xhigh` and `max` into `high`), where `Implicit`'s three levels would have
//!   sent `medium` as `high`. The `thinking` field an always-thinking row carries is not sent on Chat Completions;
//! - the cache is automatic, in blocks of 128 tokens, and reports its hits (`prompt_tokens_details.cached_tokens`),
//!   but no price is published for a hit: **a cache read is priced as input** here, the safe side, until one is
//!   (and there is no write to pay for).
//!
//! **Its tokenizer, measured** ([`RATES`], issue 131, 2026-12-16): Claude's figures read its requests about twice too
//! large for tool definitions, so a task with the whole tool set looked too big for the free plan when it was not.
//!
//! **Jev may pick it for a quick reply** (route.v20's `gpt_oss`): the owner's call of 2026-12-16 for this one model,
//! which an open-weight host serves, not OpenAI. OpenAI's own models (GPT-6.2 Sol and Astra, `gpt`'s file) stay pins
//! and subagent models, never the router's, and `gpt`'s tests still hold that.

use std::collections::BTreeMap;

use super::{CatalogEntry, ModelOrigin, ThinkingMode, TokenRates};

/// The name Cerebras takes for the model, and the catalog's row.
pub const GPT_OSS: &str = "gpt-oss-120b";

/// The provider the row names: the `[providers.cerebras]` table (`kind = "openai_chat"`).
pub const PROVIDER: &str = "cerebras";

/// gpt-oss-120b's bytes a token (issue 131, measured live 2026-12-16 with three calls on the free trial's credits,
/// `usage.prompt_tokens` less a one-message baseline): twelve of Theseus's own tool definitions, 13,003 bytes, came to
/// 2,570 tokens (5.06 bytes a token; Claude's figure 2.4 counted 5,418, 2.1 times too many), and 6,000 bytes of the
/// repository's own Markdown came to 1,565 (3.83; Claude's 3.3 counted 1,818, 1.16 times). The row takes GPT-6.2's
/// tool-result figure for `json` (3.7, its tokenizer's family: a command's output or a file is denser than a tool's
/// schema, and that is the class's other half), which still reads the schemas about a third high, and 3.8 for text,
/// just under the measured prose: the safe side in both. The compiler's margin (`compiler::MARGIN_PERCENT`) is
/// unchanged.
pub const RATES: TokenRates = TokenRates {
    json: 3.7,
    text: 3.8,
};

/// The row.
pub(super) fn rows(e: &mut BTreeMap<String, CatalogEntry>) {
    e.insert(
        GPT_OSS.into(),
        CatalogEntry {
            provider: PROVIDER.into(),
            context_window: 131_072,
            max_output_tokens: 40_000,
            input_per_mtok: 0.35,
            output_per_mtok: 0.75,
            // No hit price is published: a hit is priced as input, and nothing is written.
            cache_read_per_mtok: 0.35,
            cache_write_per_mtok: 0.35,
            cache_write_1h_per_mtok: 0.35,
            long_prompt: None,
            caches: true,
            thinking: ThinkingMode::Always,
            effort: true,
            per_message_effort: false,
            refusal_fallbacks: false,
            refusal_fallback_model: None,
            cache_min_tokens: 128,
            vision: false,
            pdf: false,
            tool_search: false,
            source: "Cerebras's model page and rate-limit page for gpt-oss-120b, read 2026-12-16: $0.35 in and \
                     $0.75 out a million tokens, a 131,072-token window and a 40,000-token output cap (paid \
                     tiers; the free trial's are 65,536 and 32,768), text only, reasoning_effort low, medium \
                     (default) or high, an automatic cache of 128-token blocks with no published hit price \
                     (priced as input)"
                .into(),
            bytes_per_token: RATES,
            origin: ModelOrigin::Us,
            default_effort: Some(crate::config::Effort::Medium),
            off_peak: None,
        },
    );
}

#[cfg(test)]
mod tests;
