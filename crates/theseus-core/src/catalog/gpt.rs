//! GPT-6.2 Sol and Astra's rows: OpenAI's two models on its Responses API, every figure of them from what OpenAI
//! publishes, as OpenClaw's own OpenAI model docs and manifest record it (read 2026-12-02), and as a live audit of
//! the arm (`provider::openai`) found it the same day.
//!
//! Their own file, beside `fable_rows` and `mythos`: the models are served by the second wire protocol, and what
//! the arm can and cannot do shows in the row. What is published, and where:
//!
//! - the names the provider takes, `gpt-6.2-sol` and `gpt-6.2-astra`;
//! - a 1,050,000-token window and a 128,000-token output cap (922,000 tokens of the window can be input);
//! - Sol's list price is $2 in and $10 out a million tokens, Astra's $8 and $40;
//! - a cache read costs 0.05 × the input price, a 30-minute cache write 1.25 ×, and a 12-hour write 2.5 ×
//!   (`cache_write_1h_per_mtok` carries the 12-hour class, the second write price the ledger knows: the arm reads
//!   `ttl_12h_tokens` into `cache_creation_1h_input_tokens`);
//! - a prompt of more than 272,000 tokens pays double on input and on every cache class, and 1.5 × on output, for
//!   the whole request ([`LongPrompt`]);
//! - reasoning cannot be turned off, and takes `low`, `medium`, `high`, `xhigh` or `max`, so the rows say
//!   [`ThinkingMode::Always`] and `effort`;
//! - text and images in, text out: no PDF block and no provider tool search (`pdf` and `tool_search` stay off).
//!
//! **A pin and a subagent's model, and never Jev's.** No `routing::model::OPTIONS` row names either model and no
//! route pack offers one, so the router can neither pick nor price a switch to it. The owner holds a conversation
//! to a profile on it (`profile.hold`, `sessions model`), or has a conversation hand it a piece of work
//! (`profile.run`) or one question (`profile.ask`). `tests` fails if the router could ever choose one.
//!
//! What the live audit measured, and the rows follow: OpenAI reports a cache hit under
//! `input_tokens_details.cached_tokens` and a write under `cache_write_tokens`, both inside `input_tokens`, and
//! GPT-6.2 reads nothing of the top-level `instructions` field (the arm sends the system text as a `developer`
//! message, `provider::openai::wire::body`). Its tokenizer reads a request in far fewer tokens than Claude's
//! does: see [`RATES`].

use std::collections::BTreeMap;

use super::{CatalogEntry, LongPrompt, ModelOrigin, ThinkingMode, TokenRates};

/// The name the provider takes for GPT-6.2 Sol.
pub const SOL: &str = "gpt-6.2-sol";
/// The name the provider takes for GPT-6.2 Astra.
pub const ASTRA: &str = "gpt-6.2-astra";

/// A prompt of more than this many tokens pays the long tier's prices, for the whole request.
const LONG_ABOVE: u64 = 272_000;

/// GPT-6.x's tokenizer, in bytes a token, for the compiler's estimate (see [`TokenRates`]). Measured on Sol
/// (2026-12-02, a scratch daemon of this build, against the provider's own count of each request): the tool
/// schemas 5.2 bytes a token (OpenAI renders a function's definition more compactly than its JSON), a Rust file
/// read by a tool 3.6, a pretty-printed JSON file 3.9, prose and the system text 4.06. Claude's figures (2.4 and
/// 3.3) read the first request of a session, 25,584 bytes of tools and 6,875 of text, at 12,756 tokens where
/// OpenAI counted 6,655: 1.9 times too many. The row's `json` is the tool results' figure and not the schemas',
/// so a long session's estimate is close and a first request's stays about a third high, the safe side; a denser
/// tool result is what the estimate's margin is for (`compiler::MARGIN_PERCENT`). Astra's tokenizer is Sol's: both
/// are GPT-6.2.
pub(super) const RATES: TokenRates = TokenRates {
    json: 3.7,
    text: 4.0,
};

/// A GPT-6.2 model, from its list prices a million tokens: every other price follows from them as OpenAI publishes
/// it (the module's comment).
fn gpt(input: f64, output: f64) -> CatalogEntry {
    CatalogEntry {
        provider: "openai".into(),
        context_window: 1_050_000,
        max_output_tokens: 128_000,
        input_per_mtok: input,
        output_per_mtok: output,
        cache_read_per_mtok: 0.05 * input,
        cache_write_per_mtok: 1.25 * input,
        cache_write_1h_per_mtok: 2.5 * input,
        long_prompt: Some(LongPrompt {
            above_tokens: LONG_ABOVE,
            input_per_mtok: 2.0 * input,
            output_per_mtok: 1.5 * output,
            cache_read_per_mtok: 0.10 * input,
            cache_write_per_mtok: 2.5 * input,
            cache_write_1h_per_mtok: 5.0 * input,
        }),
        caches: true,
        // Reasoning cannot be turned off (`none` and `minimal` are a 400 on 6.2), and the arm asks for the
        // encrypted reasoning back so that a thinking block can replay.
        thinking: ThinkingMode::Always,
        effort: true,
        // Anthropic's per-message effort and its server-side refusal fallback are Claude's.
        per_message_effort: false,
        refusal_fallbacks: false,
        refusal_fallback_model: None,
        // OpenAI caches a prefix of 1,024 tokens or more, by itself.
        cache_min_tokens: 1024,
        vision: true,
        // The arm has no `document` block, and OpenAI's own tool search is not used.
        pdf: false,
        tool_search: false,
        source: "OpenAI GPT-6.2 prices, window and cache classes as OpenClaw's OpenAI model docs and manifest \
                 record them (read 2026-12-02): $2 and $10 (Sol), $8 and $40 (Astra) a million tokens, reads \
                 at 0.05 × input, a 30-minute write at 1.25 ×, a 12-hour write at 2.5 ×, and double input \
                 and cache prices and 1.5 × output above a 272,000-token prompt; and a live audit of the \
                 Responses arm, 2026-12-02"
            .into(),
        bytes_per_token: RATES,
        origin: ModelOrigin::Us,
        default_effort: None,
        off_peak: None,
    }
}

/// Sol's and Astra's rows.
pub(super) fn rows(e: &mut BTreeMap<String, CatalogEntry>) {
    e.insert(SOL.into(), gpt(2.0, 10.0));
    e.insert(ASTRA.into(), gpt(8.0, 40.0));
}

#[cfg(test)]
mod tests;
