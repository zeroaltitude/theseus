//! Direct Anthropic Messages API client with streaming (spec §3.6).
//!
//! Typed content blocks and stream events, classified errors with the
//! provider's rate-limit headers, and four timeouts (connect, first byte,
//! stream idle, total). No automatic retry: an interrupted or refused call is
//! a classified error the harness ledgers and decides about. The shapes here
//! were checked against the community `claude-sdk` crate's `types` and
//! `streaming` modules and the Messages API reference; nothing is imported.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use theseus_protocol::Usage;

use crate::catalog::TokenRates;
use crate::secrets::{Secret, SecretBoard};

pub const API_VERSION: &str = "2023-06-01";

/// The prefix-drift canary (theseus-ig13o). With it the response carries
/// `input_transformations`, naming each replayed thinking block the provider
/// would not bind to the request it arrived in; `thinking_mismatch_allowed`
/// means the block reached the model anyway, so the entry is a report and
/// not a refusal. `fact::turn` counts those into the `provider.call` row.
///
/// It lives here and not beside the compiler's betas because it is the only
/// one of ours that asks for nothing. `BETA_FALLBACKS` comes with a
/// `fallbacks` field and `BETA_THINKING_UPDATES` with `display: "updates"`;
/// each describes the request, so each belongs to it. This one changes
/// nothing the model is sent -- it only asks the provider to say what it
/// did -- so it is a property of the call, not of the request, and keeping
/// it out of `ProviderRequest` is what lets a fallback's request stay equal
/// to the one it repeats and a recorded request replay byte for byte.
///
/// The field that WOULD change behaviour, `thinking.block_binding`, is never
/// sent on a first call: with the header alone a drifting block is reported
/// and, on the older models, still handed to the model. `claude-fable-5-2`
/// refuses it with a 400 instead, and that refusal alone is answered by one
/// repeat that names `drop_block` (`binding::repeat_for`). A count above
/// zero in the `provider.call` row is a bug to file
/// (`docs/design/thinking-binding.md`).
pub const BETA_THINKING_BINDING: &str = "thinking-binding-controls-2026-08-01";

/// Anthropic's own API, the only endpoint that answers our betas. The
/// compiler asks the same question of a provider's `api_base` when it
/// decides the request's own betas (`turn.rs`, `first_party`); this is the
/// one definition of it.
pub fn is_first_party(api_base: &str) -> bool {
    api_base.contains("api.anthropic.com")
}

/// The `anthropic-beta` header for a call: the request's own betas, plus the
/// canary on every first-party thinking request -- a fallback's and a
/// retry's included, since those replay the same blocks and are exactly
/// where a drifting prefix would show.
fn beta_header(api_base: &str, req: &ProviderRequest) -> Option<String> {
    let mut betas: Vec<&str> = req.betas.iter().map(String::as_str).collect();
    if is_first_party(api_base) && req.thinking.is_some() {
        betas.push(BETA_THINKING_BINDING);
    }
    (!betas.is_empty()).then(|| betas.join(","))
}

// ------------------------------------------------------------------ request

/// One provider call, as the compiler rendered it. Content blocks are JSON
/// values, not a Rust enum: the transcript replays assistant blocks exactly as
/// the provider returned them (thinking blocks and their signatures must come
/// back byte-for-byte, §4.4 and the preserved-thinking rules), and block kinds
/// Theseus does not model yet pass through untouched.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct ProviderRequest {
    pub model: String,
    pub max_tokens: u32,
    /// Top-level system blocks (`{"type":"text","text":…}`, with `cache_control` on the last).
    #[serde(default)]
    pub system: Vec<Value>,
    /// `{"role": "user"|"assistant", "content": [blocks]}`.
    #[serde(default)]
    pub messages: Vec<Value>,
    /// Wire tool definitions, sorted by name.
    #[serde(default)]
    pub tools: Vec<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_config: Option<Value>,
    /// Top-level automatic prompt caching.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_control: Option<Value>,
    /// `anthropic-beta` values.
    #[serde(default)]
    pub betas: Vec<String>,
    /// Other top-level fields (e.g. `fallbacks`).
    #[serde(default)]
    pub extra: BTreeMap<String, Value>,
    /// What the request's images and PDFs are estimated to cost (theseus-9g2,
    /// theseus-c9l6), set by the compiler, which knows their sizes and pages;
    /// never sent.
    #[serde(skip)]
    pub image_tokens: u64,
}

/// Two requests are equal when what they send is.
impl PartialEq for ProviderRequest {
    fn eq(&self, o: &Self) -> bool {
        (
            &self.model,
            self.max_tokens,
            &self.system,
            &self.messages,
            &self.tools,
            &self.thinking,
            &self.output_config,
            &self.cache_control,
            &self.betas,
            &self.extra,
            self.image_tokens,
        ) == (
            &o.model,
            o.max_tokens,
            &o.system,
            &o.messages,
            &o.tools,
            &o.thinking,
            &o.output_config,
            &o.cache_control,
            &o.betas,
            &o.extra,
            o.image_tokens,
        )
    }
}

impl ProviderRequest {
    /// A one-message request (tests, probes).
    pub fn simple(model: &str, max_tokens: u32, user_text: &str) -> Self {
        Self {
            model: model.into(),
            max_tokens,
            messages: vec![serde_json::json!({
                "role": "user",
                "content": [{"type": "text", "text": user_text}],
            })],
            ..Default::default()
        }
    }

    /// The JSON body sent to `/v1/messages`, without the `stream` flag.
    pub fn body(&self) -> Value {
        let mut m = serde_json::Map::new();
        m.insert("model".into(), Value::String(self.model.clone()));
        m.insert("max_tokens".into(), Value::from(self.max_tokens));
        if !self.system.is_empty() {
            m.insert("system".into(), Value::Array(self.system.clone()));
        }
        m.insert("messages".into(), Value::Array(self.messages.clone()));
        if !self.tools.is_empty() {
            m.insert("tools".into(), Value::Array(self.tools.clone()));
        }
        if let Some(t) = &self.thinking {
            m.insert("thinking".into(), t.clone());
        }
        if let Some(o) = &self.output_config {
            m.insert("output_config".into(), o.clone());
        }
        if let Some(c) = &self.cache_control {
            m.insert("cache_control".into(), c.clone());
        }
        for (k, v) in &self.extra {
            m.insert(k.clone(), v.clone());
        }
        Value::Object(m)
    }

    /// sha256 of the body, keys sorted: what a reconstruction must reproduce (§4.4).
    pub fn digest(&self) -> String {
        digest::of(self)
    }

    /// The prompt's size in tokens at its model's built-in figures
    /// ([`TokenRates::of`]), from its bytes by class ([`Census`]), images by
    /// their tiles (theseus-9g2). The compiler estimates with the catalog's
    /// figures, a config's included, and from a compilation's second call
    /// on adds to the provider's own count of the last request instead
    /// (`compiler::Estimate`, theseus-f5hf).
    pub fn estimate_tokens(&self) -> u64 {
        self.census().tokens(TokenRates::of(&self.model)) + self.image_tokens
    }

    /// The request's bytes by class (theseus-f5hf): the tools, the system,
    /// and the messages.
    pub fn census(&self) -> Census {
        let mut c = Census::of_messages(&self.messages);
        // Deferred tools cost a constant, whatever their schemas, and the
        // search tool its own figure (theseus-7m7w.2).
        c.json += crate::tools_defer::tools_bytes(&self.tools);
        for b in &self.system {
            c.messages += 1;
            c.text += str_len(&b["text"]);
        }
        c
    }

    /// The bytes of the system, the tools, and the messages as JSON, base64
    /// image data left out: what the estimate before theseus-f5hf divided by
    /// four, kept so a `context.compiled` row can be read against it.
    pub fn json_bytes(&self) -> u64 {
        let data: usize = self
            .messages
            .iter()
            .map(|m| base64_chars(&m["content"]))
            .sum();
        (json_len(&self.system) + json_len(&self.tools) + json_len(&self.messages))
            .saturating_sub(data as u64)
    }
}

/// Tokens of framing a message costs, its role and turn markers. In the owner's
/// DM an answer and a short message cost 6 more than the answer's output
/// tokens and the message's text (the tokens lane, 2026-10-01).
pub const MESSAGE_TOKENS: u64 = 3;
/// Tokens of framing a content block costs.
pub const BLOCK_TOKENS: u64 = 1;
/// Tokens a tool call's id costs, in its `tool_use` block and again in its
/// `tool_result`: the provider assigns it, so an answer's output tokens
/// leave it out. Fitted to the owner's DM, where each call and result after a
/// counted request cost about 15 tokens more than their content.
pub const ID_TOKENS: u64 = 15;
/// Bytes a token of a thinking block's signature, or of redacted thinking:
/// the provider counts the thinking they carry, not their bytes. A
/// signature runs about 3 to 16 bytes for each token of the thinking it
/// carries (the owner's DM), so a fourth over-counts it, the safe side. Only a
/// request with no counted part estimates thinking at all.
pub const OPAQUE_BYTES_PER_TOKEN: f64 = 4.0;
/// The densest figure a catalog row may set: a config's 0 would divide by
/// nothing.
const DENSEST_BYTES_PER_TOKEN: f64 = 0.5;

/// A request's bytes by how densely a tokenizer reads them (theseus-f5hf).
/// Base64 image data is left out: an image counts by its tiles
/// (`ProviderRequest::image_tokens`, theseus-9g2). JSON's own punctuation is
/// left out too: the provider frames messages and blocks with a few tokens
/// each, whatever their JSON.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Census {
    /// Tool schemas, tool inputs, and tool results, in bytes.
    pub json: u64,
    /// The system's text and the messages' text and thinking, in bytes.
    pub text: u64,
    /// Thinking signatures and redacted thinking, in bytes.
    pub opaque: u64,
    /// Messages, and the system's blocks.
    pub messages: u64,
    /// Content blocks.
    pub blocks: u64,
    /// Tool call ids, in `tool_use` and `tool_result` blocks.
    pub ids: u64,
}

impl Census {
    /// The bytes of `messages`, a request's or the end of one.
    pub fn of_messages(messages: &[Value]) -> Census {
        let mut c = Census::default();
        for m in messages {
            c.messages += 1;
            match &m["content"] {
                Value::String(s) => {
                    c.blocks += 1;
                    c.text += s.len() as u64;
                }
                Value::Array(blocks) => blocks.iter().for_each(|b| c.block(b)),
                _ => {}
            }
        }
        c
    }

    fn block(&mut self, b: &Value) {
        self.blocks += 1;
        match b.get("type").and_then(Value::as_str) {
            Some("text") => self.text += str_len(&b["text"]),
            Some("thinking") => {
                self.text += str_len(&b["thinking"]);
                self.opaque += str_len(&b["signature"]);
            }
            Some("redacted_thinking") => self.opaque += str_len(&b["data"]),
            // Media count by what they show (`ProviderRequest::image_tokens`):
            // an image by its tiles, a PDF by its pages (theseus-c9l6).
            Some("image") | Some("document") => {}
            Some("tool_use") => {
                self.ids += 1;
                self.json += str_len(&b["name"]) + json_len(&b["input"]);
            }
            Some("tool_result") => {
                self.ids += 1;
                match &b["content"] {
                    Value::String(s) => self.json += s.len() as u64,
                    Value::Array(inner) => {
                        for x in inner {
                            self.blocks += 1;
                            match x.get("type").and_then(Value::as_str) {
                                Some("text") => self.json += str_len(&x["text"]),
                                Some("image") | Some("document") => {}
                                _ => self.json += json_len(x),
                            }
                        }
                    }
                    Value::Null => {}
                    other => self.json += json_len(other),
                }
            }
            // A block Theseus does not model: its JSON.
            _ => self.json += json_len(b),
        }
    }

    /// The tokens these bytes come to at `rates`, framing included.
    pub fn tokens(&self, rates: TokenRates) -> u64 {
        let at =
            |bytes: u64, per: f64| (bytes as f64 / per.max(DENSEST_BYTES_PER_TOKEN)).ceil() as u64;
        at(self.json, rates.json)
            + at(self.text, rates.text)
            + at(self.opaque, OPAQUE_BYTES_PER_TOKEN)
            + self.messages * MESSAGE_TOKENS
            + self.blocks * BLOCK_TOKENS
            + self.ids * ID_TOKENS
    }
}

fn str_len(v: &Value) -> u64 {
    v.as_str().map_or(0, |s| s.len() as u64)
}

/// The length of `v` as compact JSON, without building the string.
pub(crate) fn json_len<T: Serialize + ?Sized>(v: &T) -> u64 {
    struct Count(u64);
    impl std::io::Write for Count {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0 += buf.len() as u64;
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut n = Count(0);
    serde_json::to_writer(&mut n, v).map_or(0, |_| n.0)
}

/// Characters of base64 image and PDF data in a message's content, tool
/// results included.
fn base64_chars(content: &Value) -> usize {
    content.as_array().map_or(0, |blocks| {
        blocks
            .iter()
            .map(|b| match b.get("type").and_then(Value::as_str) {
                Some("image") | Some("document") => {
                    b["source"]["data"].as_str().map_or(0, str::len)
                }
                Some("tool_result") => base64_chars(&b["content"]),
                _ => 0,
            })
            .sum()
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Timeouts {
    /// TCP + TLS establishment.
    pub connect_secs: u64,
    /// From request sent to response headers (the model has started).
    pub first_byte_secs: u64,
    /// Longest silence tolerated between stream events.
    pub stream_idle_secs: u64,
    /// The call before its stream begins (connect, send, the response
    /// headers); once events flow, `LIVE_STREAM_TOTALS` times this bounds it
    /// (`whole_call`), as long as they keep arriving within
    /// `stream_idle_secs`.
    pub total_secs: u64,
}

/// How many `total_secs` a live stream may last (theseus-5pg8u). A max-effort
/// call can think for many minutes while the stream shows the provider is
/// working, so `total_secs` alone cut a live call; a stream that trickles
/// events forever must still end, and this is where.
pub const LIVE_STREAM_TOTALS: u32 = 3;

impl Timeouts {
    /// The longest a call may last once its stream began.
    pub fn whole_call(&self) -> Duration {
        Duration::from_secs(
            self.total_secs
                .saturating_mul(u64::from(LIVE_STREAM_TOTALS)),
        )
    }
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            connect_secs: 10,
            first_byte_secs: 60,
            stream_idle_secs: 60,
            total_secs: 600,
        }
    }
}

// ----------------------------------------------------------------- response

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContentDelta {
    TextDelta {
        text: String,
    },
    InputJsonDelta {
        partial_json: String,
    },
    ThinkingDelta {
        thinking: String,
    },
    SignatureDelta {
        signature: String,
    },
    CitationsDelta {
        citation: Value,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StreamErrorBody {
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(default)]
    pub message: String,
}

/// Server-sent events on `/v1/messages` with `stream: true`.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum StreamEvent {
    MessageStart {
        message: Value,
    },
    ContentBlockStart {
        index: usize,
        content_block: Value,
    },
    ContentBlockDelta {
        index: usize,
        delta: ContentDelta,
    },
    ContentBlockStop {
        index: usize,
    },
    MessageDelta {
        #[serde(default)]
        delta: Value,
        #[serde(default)]
        usage: Option<Value>,
    },
    MessageStop,
    Ping,
    Error {
        error: StreamErrorBody,
    },
    #[serde(other)]
    Unknown,
}

/// The rate-limit headers the API returns on every response.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RateLimitInfo {
    pub requests_limit: Option<u64>,
    pub requests_remaining: Option<u64>,
    pub requests_reset: Option<String>,
    pub tokens_limit: Option<u64>,
    pub tokens_remaining: Option<u64>,
    pub tokens_reset: Option<String>,
    pub input_tokens_remaining: Option<u64>,
    pub output_tokens_remaining: Option<u64>,
    pub retry_after_secs: Option<u64>,
}

impl RateLimitInfo {
    pub fn from_headers(h: &reqwest::header::HeaderMap) -> Self {
        let s = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).map(str::to_string);
        let n = |k: &str| s(k).and_then(|v| v.parse::<u64>().ok());
        Self {
            requests_limit: n("anthropic-ratelimit-requests-limit"),
            requests_remaining: n("anthropic-ratelimit-requests-remaining"),
            requests_reset: s("anthropic-ratelimit-requests-reset"),
            tokens_limit: n("anthropic-ratelimit-tokens-limit"),
            tokens_remaining: n("anthropic-ratelimit-tokens-remaining"),
            tokens_reset: s("anthropic-ratelimit-tokens-reset"),
            input_tokens_remaining: n("anthropic-ratelimit-input-tokens-remaining"),
            output_tokens_remaining: n("anthropic-ratelimit-output-tokens-remaining"),
            retry_after_secs: n("retry-after"),
        }
    }
}

/// Timing the ledger wants for every call.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CallTiming {
    pub first_byte_ms: Option<u64>,
    pub first_token_ms: Option<u64>,
    pub total_ms: u64,
    /// The call's writing window, as its stream showed it (issue 133, build 260; `provider/pace.rs`): what its rate
    /// is made from. Absent when the model never began writing, and on a row from before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<theseus_protocol::Window>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModelResponse {
    /// Concatenated text blocks, in order.
    pub text: String,
    /// Every content block exactly as assembled from the stream.
    pub content: Vec<Value>,
    pub stop_reason: Option<String>,
    /// Populated when `stop_reason` is `refusal`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_details: Option<Value>,
    pub usage: Usage,
    /// The model that served the response (differs from the request on a fallback).
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    pub request_id: Option<String>,
    pub rate_limit: RateLimitInfo,
    pub timing: CallTiming,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_transformations: Option<Value>,
    /// The call was refused for a thinking block whose prefix had changed and
    /// was made again with the provider's remedy (`binding::repeat_for`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub prefix_repeated: bool,
    /// tool_use ids whose streamed input did not parse as JSON, with the raw text.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub invalid_tool_inputs: BTreeMap<String, String>,
    /// The thinking level the request that got this answer was sent with (issue 147,
    /// `level::of`), set by the turn as the call settles. Never stored with the answer: its
    /// `provider.call` row and the turn's result carry it.
    #[serde(skip)]
    pub level: Option<String>,
}

/// A `tool_use` block, extracted.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolUse {
    pub id: String,
    pub name: String,
    pub input: Value,
}

/// The `tool_use` blocks in a content list, in order.
pub fn tool_uses_in(blocks: &[Value]) -> Vec<ToolUse> {
    blocks
        .iter()
        .filter(|b| b.get("type").and_then(Value::as_str) == Some("tool_use"))
        .map(|b| ToolUse {
            id: b
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            name: b
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            input: b
                .get("input")
                .cloned()
                .unwrap_or(Value::Object(Default::default())),
        })
        .collect()
}

/// Concatenated `text` blocks.
pub fn text_of(blocks: &[Value]) -> String {
    blocks
        .iter()
        .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
        .filter_map(|b| b.get("text").and_then(Value::as_str))
        .collect()
}

/// Concatenated `thinking` text (summaries or progress updates; empty when omitted).
pub fn thinking_of(blocks: &[Value]) -> String {
    blocks
        .iter()
        .filter(|b| b.get("type").and_then(Value::as_str) == Some("thinking"))
        .filter_map(|b| b.get("thinking").and_then(Value::as_str))
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

impl ModelResponse {
    /// Adds this call to a turn's speed (issue 133), from its own usage and its stream's writing window: its output
    /// tokens, the reasoning included, and the time its stream showed it writing them.
    pub fn add_decode(&self, d: &mut theseus_protocol::Decode) {
        d.add_call(self.usage.output_tokens, self.timing.window.as_ref());
    }

    pub fn tool_uses(&self) -> Vec<ToolUse> {
        tool_uses_in(&self.content)
    }
}

// ------------------------------------------------------------------- errors

/// Where in the call a timeout fired.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimeoutPhase {
    Connect,
    FirstByte,
    StreamIdle,
    Total,
}

/// Classified provider failure. The class is what the ledger records and
/// what the harness reasons about; the message is for humans.
#[derive(Debug, Clone, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "class", rename_all = "snake_case")]
pub enum ProviderError {
    #[error("provider timeout ({phase:?}) after {elapsed_ms} ms")]
    Timeout {
        phase: TimeoutPhase,
        elapsed_ms: u64,
    },
    #[error("network error: {message}")]
    Network { message: String },
    #[error("rate limited (429): {message}")]
    RateLimited {
        message: String,
        retry_after_secs: Option<u64>,
        rate_limit: RateLimitInfo,
    },
    #[error("provider overloaded (529): {message}")]
    Overloaded { message: String },
    #[error("provider server error ({status}): {message}")]
    Server { status: u16, message: String },
    #[error("{} ({status}): {message}", access::auth_head(.status))]
    Auth { status: u16, message: String },
    #[error("invalid request ({status}): {message}")]
    InvalidRequest { status: u16, message: String },
    #[error("api error ({status}): {message}")]
    Api { status: u16, message: String },
    #[error("stream error ({kind}): {message}")]
    Stream { kind: String, message: String },
    #[error("stream ended without message_stop after {elapsed_ms} ms")]
    Truncated { elapsed_ms: u64 },
    /// The provider's own policy declined what was sent. The same call is declined again, so it does not pass with time. A
    /// turn reads it as the model's refusal, which it has rules for ([`ProviderError::refusal`]); to any other caller it is
    /// a call that failed, so the provider's words are never taken for a model's answer.
    #[error("the provider declined the request: {message}")]
    Declined {
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<String>,
        /// The refusal: what the model had written, then why it stopped, and what the call used.
        #[serde(skip)]
        answer: Box<ModelResponse>,
    },
    /// A call the daemon did not send because its stop had begun
    /// (`turn/stopping_step.rs`): no provider's failure, so none of its
    /// counts (theseus-36re). It passes with time: the next start retries.
    #[error("{message}")]
    Stopping { message: String },
}

/// The class of a call not sent for the daemon's stop (theseus-36re).
pub const STOPPING_CLASS: &str = "stopping";

impl ProviderError {
    pub fn class(&self) -> &'static str {
        match self {
            ProviderError::Timeout { .. } => "timeout",
            ProviderError::Network { .. } => "network",
            ProviderError::RateLimited { .. } => "rate_limited",
            ProviderError::Overloaded { .. } => "overloaded",
            ProviderError::Server { .. } => "server",
            ProviderError::Auth { .. } => "auth",
            ProviderError::InvalidRequest { .. } => "invalid_request",
            ProviderError::Api { .. } => "api",
            ProviderError::Stream { .. } => "stream",
            ProviderError::Truncated { .. } => "truncated",
            ProviderError::Declined { .. } => "declined",
            ProviderError::Stopping { .. } => STOPPING_CLASS,
        }
    }

    /// Whether a later identical call could plausibly succeed: the classes
    /// that pass with time, which the driver retries with its backoff for as
    /// long as they last (theseus-ljr). A stream the provider broke off with
    /// an error event (an `overloaded_error` mid-stream) is one. Every other
    /// class gets one retry, then waits on the operator's next message.
    pub fn is_transient(&self) -> bool {
        matches!(
            self,
            ProviderError::Timeout { .. }
                | ProviderError::Network { .. }
                | ProviderError::RateLimited { .. }
                | ProviderError::Overloaded { .. }
                | ProviderError::Server { .. }
                | ProviderError::Stream { .. }
                | ProviderError::Truncated { .. }
                | ProviderError::Stopping { .. }
        )
    }

    /// Whether the provider may have consumed tokens we cannot see. Spec §3.13:
    /// such calls hold their reservation until reconciled.
    pub fn usage_unknown(&self) -> bool {
        matches!(
            self,
            ProviderError::Timeout {
                phase: TimeoutPhase::StreamIdle | TimeoutPhase::Total,
                ..
            } | ProviderError::Truncated { .. }
                | ProviderError::Stream { .. }
                | ProviderError::Declined { .. }
        )
    }

    /// A call that failed, for a turn: one the provider declined is its refusal, which the turn answers as it does any
    /// other, and every other failure is as it was.
    pub fn refusal(e: anyhow::Error) -> anyhow::Result<ModelResponse> {
        match e.downcast_ref::<ProviderError>() {
            Some(ProviderError::Declined { answer, .. }) => Ok(ModelResponse::clone(answer)),
            _ => Err(e),
        }
    }

    /// The provider refused a prompt that alone passes the model's window
    /// (theseus-9p88): a 400 whose message says "prompt is too long", with
    /// its count and the window when it gives them. Any other error is
    /// none, a 400 for another reason included.
    pub fn overflow(&self) -> Option<Overflow> {
        match self {
            ProviderError::InvalidRequest {
                status: 400,
                message,
            } => Overflow::from_message(message),
            _ => None,
        }
    }

    pub fn from_status(status: u16, body: &str, headers: &reqwest::header::HeaderMap) -> Self {
        let message = access::words(status, body).unwrap_or_else(|| api_error_message(body));
        match status {
            429 => ProviderError::RateLimited {
                message,
                retry_after_secs: headers
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.parse().ok()),
                rate_limit: RateLimitInfo::from_headers(headers),
            },
            529 => ProviderError::Overloaded { message },
            401 | 403 => ProviderError::Auth { status, message },
            400 | 404 | 413 | 422 => ProviderError::InvalidRequest { status, message },
            500..=599 => ProviderError::Server { status, message },
            _ => ProviderError::Api { status, message },
        }
    }
}

/// The stop reason of an answer cut at the model's context window, short of
/// its `max_tokens` (theseus-9p88): on Anthropic's 4.5-and-later models a
/// prompt plus `max_tokens` that passes the window is not refused, and the
/// answer stops where the window ends.
pub const WINDOW_EXCEEDED: &str = "model_context_window_exceeded";

/// The stop reason of an answer cut at its own `max_tokens`.
pub const HIT_CAP: &str = "max_tokens";

/// The category of a refusal in which the provider stopped the conversation for what the agent was doing in it, not for
/// what was asked. It asks that nothing more be done there until a person has looked, so no fallback takes the request up
/// (`turn/fallback_step.rs`).
pub const MISALIGNED: &str = "misalignment";

/// Whether an answer stopped at its cap (theseus-2c6iz): the one test every
/// caller of a capped call makes, so a cut answer is never read as a whole
/// one. A cap spent on thinking stops here too, with an empty or partial text.
pub fn hit_cap(stop_reason: Option<&str>) -> bool {
    stop_reason == Some(HIT_CAP)
}

/// What a cut answer says about itself, for a row, a refusal, or a log:
/// "the answer stopped at its cap of 8,192 tokens (max_tokens)".
pub fn cap_phrase(cap: u32) -> String {
    format!(
        "the answer stopped at its cap of {} tokens ({HIT_CAP})",
        crate::narrative::thousands(u64::from(cap))
    )
}

/// What a provider's refusal of a prompt past the window says
/// (theseus-9p88). Anthropic's message is "prompt is too long: 213402
/// tokens > 200000 maximum"; either number may be missing from another
/// provider's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Overflow {
    /// The provider's count of the prompt.
    pub tokens: Option<u64>,
    /// The window it measured the prompt against.
    pub maximum: Option<u64>,
}

impl Overflow {
    const PHRASE: &'static str = "prompt is too long";

    /// The refusal in `message`, or none when it is not one.
    pub fn from_message(message: &str) -> Option<Overflow> {
        let lower = message.to_ascii_lowercase();
        let at = lower.find(Self::PHRASE)?;
        let rest = &lower[at + Self::PHRASE.len()..];
        // "N tokens > M maximum": a number before "tokens", then one after
        // the `>` and before "maximum". Commas are read as separators.
        let number = |s: &str| -> Option<u64> {
            let digits: String = s.chars().filter(|c| *c != ',').collect();
            (!digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()))
                .then(|| digits.parse().ok())
                .flatten()
        };
        let words: Vec<&str> = rest
            .split(|c: char| c.is_whitespace() || c == ':')
            .filter(|w| !w.is_empty())
            .collect();
        let mut tokens = None;
        let mut maximum = None;
        for (i, w) in words.iter().enumerate() {
            let next = words.get(i + 1).copied();
            if tokens.is_none() && next.is_some_and(|n| n.starts_with("token")) {
                tokens = number(w);
            }
            if maximum.is_none() && next.is_some_and(|n| n.starts_with("maximum")) {
                maximum = number(w);
            }
        }
        Some(Overflow { tokens, maximum })
    }
}

/// `{"type":"error","error":{"type":"...","message":"..."}}` → the message.
fn api_error_message(body: &str) -> String {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| {
            // Anthropic and OpenAI nest the error; Cerebras puts its `message` and `type` at the top (issue 131).
            let e = match v.get("error") {
                Some(e) => e,
                None => v.get("message").and_then(Value::as_str).map(|_| &v)?,
            };
            let t = e.get("type").and_then(Value::as_str).unwrap_or("error");
            let m = e.get("message").and_then(Value::as_str).unwrap_or("");
            Some(format!("{t}: {m}"))
        })
        .unwrap_or_else(|| crate::scrub::safe::head(body, 400).0.to_string())
}

// ------------------------------------------------------------------ trait

/// What streams to the caller while a response is generated.
#[derive(Debug, Clone, Copy)]
pub enum Delta<'a> {
    Text(&'a str),
    Thinking(&'a str),
    ToolUseStart {
        id: &'a str,
        name: &'a str,
    },
    /// What the provider has said, in its own usage events, that the call used so
    /// far: the prompt as it counted it (`message_start`) and the output it had
    /// reported (`message_delta`). A call a stop cuts is booked from the last of
    /// these (theseus-k48c); a stream that is never cut ignores them.
    Usage(&'a Usage),
}

pub type DeltaSink<'a> = &'a mut (dyn FnMut(Delta<'_>) + Send);
pub type ProviderFuture<'a> = futures_util::future::BoxFuture<'a, Result<ModelResponse>>;

/// A model provider. The turn runner depends on this, never on Anthropic
/// directly, so tests run against a fake and a second provider is a new impl.
/// Errors are `ProviderError` wrapped in `anyhow`; callers downcast to classify.
pub trait Provider: Send + Sync {
    fn name(&self) -> &str;
    fn stream_message<'a>(
        &'a self,
        req: &'a ProviderRequest,
        on_delta: DeltaSink<'a>,
    ) -> ProviderFuture<'a>;
    /// Open the connection a call will use, if it is cold (theseus-tnky): a
    /// person began to type. Never a model call, and nothing billed. A
    /// provider with no connection to open answers `already` at once.
    ///
    /// `model` is the model the connection is being opened for. No provider
    /// sends it or reads it to open a connection: the floor reads it
    /// (`data_gate.rs`), so a warm-up is refused exactly where a request to
    /// that model would be (theseus-fpwqg).
    fn warm<'a>(&'a self, _model: &'a str) -> WarmFuture<'a> {
        Box::pin(async {
            Ok(Warmed {
                took: Duration::ZERO,
                already: true,
            })
        })
    }
    /// The provider's own count of the request's input tokens, sent and billed as no model call
    /// (`theseus census --exact`, theseus-7m7w.1). A provider with no counter says so.
    fn count_tokens<'a>(&'a self, _req: &'a ProviderRequest) -> CountFuture<'a> {
        Box::pin(async { Err(anyhow::anyhow!("this provider has no token counter")) })
    }
}

pub type CountFuture<'a> = futures_util::future::BoxFuture<'a, Result<u64>>;

// --------------------------------------------------------------- anthropic

mod access;
pub mod binding;
mod count;
mod digest;
pub mod key;
pub mod level;
pub use binding::Binding;
pub mod one_tool;
pub mod openai;
pub mod pace;
#[cfg(test)]
mod tests_count;
#[cfg(test)]
mod tests_pace;
#[cfg(test)]
mod tests_stream_cause;
#[cfg(test)]
mod tests_timeouts;
#[cfg(test)]
mod tests_warm;

/// How long the client keeps an idle connection (theseus-tnky). reqwest's own
/// default is 90 s, so a message after a minute and a half of quiet paid a new
/// connect and TLS (80 to 140 ms) before its request left. The edge closes an
/// idle connection at 200 to 400 s (the judge's note, theseus-ddbi); 300 s
/// keeps one through a person's pauses, and the warm-up on a first keystroke
/// ([`Provider::warm`]) opens one when it has gone anyway.
pub const POOL_IDLE: Duration = Duration::from_secs(300);

/// What a warm-up found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warmed {
    /// How long the call took.
    pub took: Duration,
    /// A connection was already open and answered lately: nothing was sent.
    pub already: bool,
}

pub type WarmFuture<'a> = futures_util::future::BoxFuture<'a, Result<Warmed, String>>;

#[derive(Clone)]
pub struct Anthropic {
    http: reqwest::Client,
    /// When the API last answered on this client (a call or a warm-up).
    heard: Arc<std::sync::Mutex<Option<Instant>>>,
    pool_idle: Duration,
    api_base: String,
    /// The key, read from the board at each call: the daemon serves before
    /// it resolves (theseus-qa0), and a turn waits for it before calling.
    secrets: Arc<SecretBoard>,
    key_secret: String,
    timeouts: Timeouts,
}

impl Anthropic {
    pub fn new(
        api_base: &str,
        secrets: Arc<SecretBoard>,
        key_secret: &str,
        timeouts: Timeouts,
    ) -> Result<Self> {
        Self::with_pool_idle(api_base, secrets, key_secret, timeouts, POOL_IDLE)
    }

    /// [`Anthropic::new`] with the pool's idle time named (a test's seam).
    pub fn with_pool_idle(
        api_base: &str,
        secrets: Arc<SecretBoard>,
        key_secret: &str,
        timeouts: Timeouts,
        pool_idle: Duration,
    ) -> Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(format!("theseus/{}", crate::VERSION))
            .connect_timeout(Duration::from_secs(timeouts.connect_secs))
            .pool_idle_timeout(pool_idle)
            .build()?;
        Ok(Self {
            http,
            heard: Arc::default(),
            pool_idle,
            api_base: api_base.trim_end_matches('/').to_string(),
            secrets,
            key_secret: key_secret.to_string(),
            timeouts,
        })
    }

    /// Whether the API answered within the pool's idle time, less a margin
    /// for a pause that ends as the connection closes: one is likely open.
    fn is_warm(&self) -> bool {
        let margin = Duration::from_secs(10).min(self.pool_idle / 2);
        self.heard
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some_and(|t| t.elapsed() < self.pool_idle - margin)
    }

    fn heard(&self) {
        *self.heard.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    }

    /// Open a connection unless one is warm: a `HEAD` of the messages path
    /// with no key and no body, so it is never a model call and costs
    /// nothing (the edge answers 4xx, and any answer leaves its connection in
    /// the pool). Bounded by the connect timeout and a second more.
    async fn warm_impl(&self) -> Result<Warmed, String> {
        if self.is_warm() {
            return Ok(Warmed {
                took: Duration::ZERO,
                already: true,
            });
        }
        let t0 = Instant::now();
        let bound = Duration::from_secs(self.timeouts.connect_secs + 1);
        let head = self
            .http
            .head(format!("{}/v1/messages", self.api_base))
            .send();
        match tokio::time::timeout(bound, head).await {
            Ok(Ok(_)) => {
                self.heard();
                Ok(Warmed {
                    took: t0.elapsed(),
                    already: false,
                })
            }
            Ok(Err(e)) => Err(e.without_url().to_string()),
            Err(_) => Err(format!("no answer within {} ms", bound.as_millis())),
        }
    }

    /// The key, or why there is none. Fail closed: no call goes out without it.
    fn key(&self) -> Result<Secret> {
        self.secrets.get(&self.key_secret).ok_or_else(|| {
            anyhow::anyhow!(
                "secret {} has not resolved; a turn waits for it before calling",
                self.key_secret
            )
        })
    }

    #[expect(clippy::too_many_lines, reason = "shape budget: split it")]
    async fn stream_message_impl(
        &self,
        req: &ProviderRequest,
        on_delta: DeltaSink<'_>,
    ) -> Result<ModelResponse> {
        let key = self.key()?;
        let started = Instant::now();
        let deadline = started + Duration::from_secs(self.timeouts.total_secs);
        let elapsed = |s: Instant| s.elapsed().as_millis() as u64;

        // The body and the stream flag, written from the request with no
        // copy of it (theseus-0l3g).
        let body = digest::bytes(req, true);
        let mut post = self
            .http
            .post(format!("{}/v1/messages", self.api_base))
            .header("x-api-key", key.expose())
            .header("anthropic-version", API_VERSION)
            .header("content-type", "application/json");
        if let Some(betas) = beta_header(&self.api_base, req) {
            post = post.header("anthropic-beta", betas);
        }
        let send = post.body(body).send();

        // First byte: response headers within the budget.
        let first_byte_budget =
            Duration::from_secs(self.timeouts.first_byte_secs).min(deadline - started);
        let resp = match tokio::time::timeout(first_byte_budget, send).await {
            Ok(Ok(r)) => r,
            Ok(Err(e)) => {
                let phase = if e.is_connect() {
                    Some(TimeoutPhase::Connect)
                } else {
                    None
                };
                return Err(match phase {
                    Some(p) if e.is_timeout() => ProviderError::Timeout {
                        phase: p,
                        elapsed_ms: elapsed(started),
                    },
                    _ => ProviderError::Network {
                        message: e.to_string(),
                    },
                }
                .into());
            }
            Err(_) => {
                return Err(ProviderError::Timeout {
                    phase: TimeoutPhase::FirstByte,
                    elapsed_ms: elapsed(started),
                }
                .into())
            }
        };
        self.heard();
        let first_byte_ms = elapsed(started);
        // The stream began: it may go on while events arrive, to the hard bound.
        let deadline = started + self.timeouts.whole_call();
        let headers = resp.headers().clone();
        let status = resp.status();
        let request_id = headers
            .get("request-id")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        if !status.is_success() {
            let text = error_text(
                resp.bytes_stream(),
                tokio::time::Instant::from_std(deadline),
                Duration::from_secs(self.timeouts.stream_idle_secs),
            )
            .await;
            return Err(ProviderError::from_status(status.as_u16(), &text, &headers).into());
        }

        let mut out = ModelResponse {
            model: req.model.clone(),
            request_id,
            rate_limit: RateLimitInfo::from_headers(&headers),
            timing: CallTiming {
                first_byte_ms: Some(first_byte_ms),
                ..Default::default()
            },
            ..Default::default()
        };
        let mut acc = Accumulator::default();
        let mut lines = SseLines::default();
        let mut stream = resp.bytes_stream();
        let idle = Duration::from_secs(self.timeouts.stream_idle_secs);
        let mut saw_stop = false;
        let mut pace = pace::Pace::default();

        'outer: loop {
            let now = Instant::now();
            if now >= deadline {
                return Err(ProviderError::Timeout {
                    phase: TimeoutPhase::Total,
                    elapsed_ms: elapsed(started),
                }
                .into());
            }
            let budget = idle.min(deadline - now);
            let chunk = match tokio::time::timeout(budget, stream.next()).await {
                Ok(Some(Ok(c))) => c,
                Ok(Some(Err(e))) => {
                    return Err(stream_read_error(&e).into());
                }
                Ok(None) => break,
                Err(_) => {
                    let phase = if Instant::now() >= deadline {
                        TimeoutPhase::Total
                    } else {
                        TimeoutPhase::StreamIdle
                    };
                    return Err(ProviderError::Timeout {
                        phase,
                        elapsed_ms: elapsed(started),
                    }
                    .into());
                }
            };
            pace.read(Instant::now());
            lines.push(&chunk);
            while let Some(line) = lines.next_line() {
                let Some(ev) = parse_sse_line(&line) else {
                    continue;
                };
                if out.timing.first_token_ms.is_none() {
                    if let StreamEvent::ContentBlockDelta { .. } = &ev {
                        out.timing.first_token_ms = Some(elapsed(started));
                    }
                }
                pace::anthropic(&mut pace, &ev);
                match acc.apply(ev, &mut out, on_delta)? {
                    Flow::Continue => {}
                    Flow::Stop => {
                        saw_stop = true;
                        pace.ended();
                        break 'outer;
                    }
                }
            }
        }
        out.timing.window = pace.window();
        let (content, invalid) = acc.finish();
        out.content = content;
        out.invalid_tool_inputs = invalid;
        out.text = text_of(&out.content);
        out.timing.total_ms = elapsed(started);
        if !saw_stop {
            return Err(ProviderError::Truncated {
                elapsed_ms: out.timing.total_ms,
            }
            .into());
        }
        Ok(out)
    }
}

impl Provider for Anthropic {
    fn name(&self) -> &str {
        "anthropic"
    }
    fn stream_message<'a>(
        &'a self,
        req: &'a ProviderRequest,
        on_delta: DeltaSink<'a>,
    ) -> ProviderFuture<'a> {
        Box::pin(self.stream_message_impl(req, on_delta))
    }
    fn warm<'a>(&'a self, _model: &'a str) -> WarmFuture<'a> {
        Box::pin(self.warm_impl())
    }
    fn count_tokens<'a>(&'a self, req: &'a ProviderRequest) -> CountFuture<'a> {
        Box::pin(self.count_impl(req))
    }
}

/// A response body that broke while it was read. reqwest words every such
/// failure (a reset, an h2 `RST_STREAM` or `GOAWAY`, a close before the
/// promised length) as "error decoding response body" and keeps what
/// happened in the error's sources, so the whole chain is written down: the
/// ledger then says which of them it was, and not one line for all.
pub(crate) fn stream_read_error(e: &(dyn std::error::Error + 'static)) -> ProviderError {
    ProviderError::Stream {
        kind: "transport".into(),
        message: format!("reading stream: {}", error_chain(e)),
    }
}

/// An error and its sources, joined by `: `, a source whose words the error
/// before it already holds left out (some wrap theirs into their own).
pub(crate) fn error_chain(e: &(dyn std::error::Error + 'static)) -> String {
    let mut out = e.to_string();
    let mut next = e.source();
    while let Some(s) = next {
        let words = s.to_string();
        if !words.is_empty() && !out.contains(&words) {
            out.push_str(": ");
            out.push_str(&words);
        }
        next = s.source();
    }
    out
}

/// The event stream's lines, from its chunks as they arrive. The network cuts
/// a chunk anywhere, inside a character too, so the bytes wait here until a
/// newline ends their line, and each line is decoded whole (theseus-s68: a
/// chunk decoded on its own turned a character it split into U+FFFDs, found
/// by the property test in `tests_outside_text`).
#[derive(Default)]
pub(crate) struct SseLines {
    buf: Vec<u8>,
}

impl SseLines {
    pub(crate) fn push(&mut self, chunk: &[u8]) {
        self.buf.extend_from_slice(chunk);
    }

    /// The next whole line, without its `\r\n`.
    pub(crate) fn next_line(&mut self) -> Option<String> {
        let pos = self.buf.iter().position(|&b| b == b'\n')?;
        let line = String::from_utf8_lossy(&self.buf[..pos])
            .trim_end_matches('\r')
            .to_string();
        self.buf.drain(..=pos);
        Some(line)
    }
}

/// `data: {...}` → event. `event:` lines and blanks are ignored (the JSON
/// carries its own `type`). Unparseable data is skipped, not fatal.
pub fn parse_sse_line(line: &str) -> Option<StreamEvent> {
    let data = line.strip_prefix("data:")?.trim();
    if data.is_empty() {
        return None;
    }
    serde_json::from_str(data).ok()
}

enum Flow {
    Continue,
    Stop,
}

/// Assembles content blocks from start/delta/stop events, as JSON values in
/// the shape the API would return them non-streamed. Tool input arrives as
/// partial JSON and is parsed once, strictly, at block stop; input that does
/// not parse is recorded (the harness answers it with an `INVALID_JSON` error
/// result) and never dispatched.
#[derive(Default)]
struct Accumulator {
    blocks: BTreeMap<usize, Value>,
    partial_json: BTreeMap<usize, String>,
    invalid: BTreeMap<String, String>,
}

fn push_str(block: &mut Value, key: &str, s: &str) {
    if let Value::Object(m) = block {
        match m.get_mut(key) {
            Some(Value::String(t)) => t.push_str(s),
            _ => {
                m.insert(key.into(), Value::String(s.into()));
            }
        }
    }
}

impl Accumulator {
    #[expect(clippy::too_many_lines, reason = "shape budget: split it")]
    fn apply(
        &mut self,
        ev: StreamEvent,
        out: &mut ModelResponse,
        on_delta: &mut (dyn FnMut(Delta<'_>) + Send),
    ) -> Result<Flow> {
        match ev {
            StreamEvent::MessageStart { message } => {
                if let Some(u) = message.get("usage") {
                    apply_usage(&mut out.usage, u);
                    on_delta(Delta::Usage(&out.usage));
                }
                if let Some(m) = message.get("model").and_then(Value::as_str) {
                    out.model = m.to_string();
                }
                if let Some(id) = message.get("id").and_then(Value::as_str) {
                    out.message_id = Some(id.to_string());
                }
                if let Some(t) = message.get("input_transformations") {
                    out.input_transformations = Some(t.clone());
                }
            }
            StreamEvent::ContentBlockStart {
                index,
                content_block,
            } => {
                if content_block.get("type").and_then(Value::as_str) == Some("tool_use") {
                    let id = content_block
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    let name = content_block
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    on_delta(Delta::ToolUseStart { id, name });
                }
                self.blocks.insert(index, content_block);
            }
            StreamEvent::ContentBlockDelta { index, delta } => {
                let block = self
                    .blocks
                    .entry(index)
                    .or_insert_with(|| serde_json::json!({"type": "text", "text": ""}));
                match delta {
                    ContentDelta::TextDelta { text } => {
                        push_str(block, "text", &text);
                        on_delta(Delta::Text(&text));
                    }
                    ContentDelta::InputJsonDelta { partial_json } => {
                        self.partial_json
                            .entry(index)
                            .or_default()
                            .push_str(&partial_json);
                    }
                    ContentDelta::ThinkingDelta { thinking } => {
                        push_str(block, "thinking", &thinking);
                        on_delta(Delta::Thinking(&thinking));
                    }
                    ContentDelta::SignatureDelta { signature } => {
                        push_str(block, "signature", &signature);
                    }
                    ContentDelta::CitationsDelta { citation } => {
                        if let Value::Object(m) = block {
                            match m.get_mut("citations") {
                                Some(Value::Array(a)) => a.push(citation),
                                _ => {
                                    m.insert("citations".into(), Value::Array(vec![citation]));
                                }
                            }
                        }
                    }
                    ContentDelta::Unknown => {}
                }
            }
            StreamEvent::ContentBlockStop { index } => {
                if let Some(json) = self.partial_json.remove(&index) {
                    if let Some(block @ Value::Object(_)) = self.blocks.get_mut(&index) {
                        // A server tool's input (the tool search's query) streams
                        // the same way; it is the provider's own call, so one that
                        // does not parse is left empty and no call of ours.
                        let server =
                            block.get("type").and_then(Value::as_str) == Some("server_tool_use");
                        if server {
                            if let Ok(v @ Value::Object(_)) = serde_json::from_str::<Value>(&json) {
                                block["input"] = v;
                            }
                        } else if block.get("type").and_then(Value::as_str) == Some("tool_use") {
                            let parsed = if json.trim().is_empty() {
                                Ok(Value::Object(Default::default()))
                            } else {
                                serde_json::from_str::<Value>(&json)
                            };
                            match parsed {
                                Ok(v @ Value::Object(_)) => block["input"] = v,
                                _ => {
                                    let id = block
                                        .get("id")
                                        .and_then(Value::as_str)
                                        .unwrap_or_default()
                                        .to_string();
                                    block["input"] = Value::Object(Default::default());
                                    self.invalid.insert(id, json);
                                }
                            }
                        }
                    }
                }
            }
            StreamEvent::MessageDelta { delta, usage } => {
                if let Some(s) = delta.get("stop_reason").and_then(Value::as_str) {
                    out.stop_reason = Some(s.to_string());
                }
                if let Some(d) = delta.get("stop_details").filter(|d| !d.is_null()) {
                    out.stop_details = Some(d.clone());
                }
                if let Some(u) = usage {
                    apply_usage(&mut out.usage, &u);
                    on_delta(Delta::Usage(&out.usage));
                }
            }
            StreamEvent::MessageStop => return Ok(Flow::Stop),
            StreamEvent::Ping | StreamEvent::Unknown => {}
            StreamEvent::Error { error } => {
                return Err(ProviderError::Stream {
                    kind: error.kind,
                    message: error.message,
                }
                .into())
            }
        }
        Ok(Flow::Continue)
    }

    fn finish(self) -> (Vec<Value>, BTreeMap<String, String>) {
        (self.blocks.into_values().collect(), self.invalid)
    }
}

pub(crate) fn apply_usage(u: &mut Usage, v: &Value) {
    let g = |k: &str| v.get(k).and_then(Value::as_u64);
    if let Some(x) = g("input_tokens") {
        u.input_tokens = x;
    }
    if let Some(x) = g("output_tokens") {
        u.output_tokens = x;
    }
    if let Some(x) = g("cache_read_input_tokens") {
        u.cache_read_input_tokens = x;
    }
    if let Some(x) = g("cache_creation_input_tokens") {
        u.cache_creation_input_tokens = x;
    }
    // The writes split by TTL (theseus-ev1): a 1-hour write is priced apart.
    // Z.ai reports no split, and its writes stay 5-minute ones.
    if let Some(x) = v
        .get("cache_creation")
        .and_then(|c| c.get("ephemeral_1h_input_tokens"))
        .and_then(Value::as_u64)
    {
        u.cache_creation_1h_input_tokens = x;
    }
}

// -------------------------------------------------------------------- fake

/// One scripted provider response.
#[derive(Debug, Clone)]
pub enum Scripted {
    /// Return these blocks (text blocks stream as deltas) with this stop reason.
    Blocks {
        blocks: Vec<Value>,
        stop_reason: String,
    },
    Fail(ProviderError),
    /// `then`, billed with exactly this usage (cache reads and writes too).
    Billed {
        usage: Usage,
        then: Box<Scripted>,
    },
    /// `then`, billed with what `usage` makes of the request it answers.
    BilledBy {
        usage: fn(&ProviderRequest) -> Usage,
        then: Box<Scripted>,
    },
    /// A refusal after these blocks (`stop_reason: refusal`), with the
    /// `stop_details` category the provider names (theseus-7gir.18).
    Refused {
        blocks: Vec<Value>,
        category: Option<String>,
    },
}

impl Scripted {
    pub fn text(t: &str) -> Self {
        Scripted::Blocks {
            blocks: vec![serde_json::json!({"type": "text", "text": t})],
            stop_reason: "end_turn".into(),
        }
    }
    /// One or more tool calls: `(id, wire name, input)`, optionally after some text.
    pub fn tools(text: &str, calls: &[(&str, &str, Value)]) -> Self {
        let mut blocks = Vec::new();
        if !text.is_empty() {
            blocks.push(serde_json::json!({"type": "text", "text": text}));
        }
        for (id, name, input) in calls {
            blocks.push(
                serde_json::json!({"type": "tool_use", "id": id, "name": name, "input": input}),
            );
        }
        Scripted::Blocks {
            blocks,
            stop_reason: "tool_use".into(),
        }
    }
}

/// A response as the wire gave it (`lines`, server-sent events), through the real stream parser
/// ([`Accumulator`]): for a test that wants a call whose input did not parse as the parser finds it, not a
/// string written in its place. A call the parser could not read (its input left empty, its raw text kept)
/// comes back with that raw text as its input, which is how [`Scripted`] carries one ([`unparsed_inputs`]).
#[cfg(test)]
pub(crate) fn scripted_from_sse(lines: &[&str]) -> Scripted {
    let mut out = ModelResponse::default();
    let mut acc = Accumulator::default();
    for l in lines {
        let Some(ev) = parse_sse_line(l) else {
            continue;
        };
        if matches!(
            acc.apply(ev, &mut out, &mut |_: Delta<'_>| {}),
            Ok(Flow::Stop)
        ) {
            break;
        }
    }
    let (content, invalid) = acc.finish();
    let unread = |b: &Value| b["input"] == serde_json::json!({});
    let blocks = (content.into_iter())
        .map(|mut b| {
            let raw = b["id"].as_str().and_then(|id| invalid.get(id));
            if let Some(raw) = raw.filter(|_| unread(&b)) {
                b["input"] = Value::String(raw.clone());
            }
            b
        })
        .collect();
    Scripted::Blocks {
        blocks,
        stop_reason: out.stop_reason.unwrap_or_default(),
    }
}

/// A scripted call whose input is a string is one whose streamed input did
/// not parse: the string is its raw text, and its input is empty.
fn unparsed_inputs(blocks: Vec<Value>) -> (Vec<Value>, BTreeMap<String, String>) {
    let mut invalid = BTreeMap::new();
    let blocks = blocks
        .into_iter()
        .map(|mut b| {
            if let Some(raw) = b.get("input").and_then(Value::as_str).map(str::to_string) {
                let id = b.get("id").and_then(Value::as_str).unwrap_or_default();
                invalid.insert(id.to_string(), raw);
                b["input"] = Value::Object(Default::default());
            }
            b
        })
        .collect();
    (blocks, invalid)
}

/// A provider for tests: scripted responses consumed in order, then `reply`
/// forever; or `fail_with` on every call. Every request is recorded.
///
/// The queue is positional and shared by every call on one instance, and so by
/// every session a rig drives: the request is never consulted, so whichever
/// call comes first takes the next answer, whoever it was scripted for. A rig
/// that drives more than one call, or more than one session, scripts by shape
/// (`when_tool`: the call that carries the tool gets the answer) and not by
/// order. An empty queue answers a plain text reply built from `reply`.
pub struct FakeProvider {
    pub reply: String,
    pub chunk: usize,
    pub stop_reason: String,
    pub fail_with: Option<ProviderError>,
    pub script: std::sync::Mutex<std::collections::VecDeque<Scripted>>,
    /// Answers chosen by the request's shape, tried before `script`'s queue
    /// (`FakeProvider::when_tool`).
    pub shaped: std::sync::Mutex<Vec<(String, Scripted)>>,
    pub requests: std::sync::Mutex<Vec<ProviderRequest>>,
    /// The calls made beside a turn (`turn/beside_step.rs`), kept apart from the turns', and what the next ones say; with
    /// nothing scripted, no words, and the turn answers.
    pub besides: std::sync::Mutex<Vec<ProviderRequest>>,
    pub beside: std::sync::Mutex<std::collections::VecDeque<String>>,
    /// The calls that ask a turn, at its stop, whether a message has had its answer; and what the next are answered with
    /// (else, that there is nothing to add).
    pub checks: std::sync::Mutex<Vec<ProviderRequest>>,
    pub checked: std::sync::Mutex<std::collections::VecDeque<String>>,
    /// Artificial latency before the response, for concurrency tests.
    pub delay_ms: u64,
    /// Warm-ups asked of it (`Provider::warm`), none of them a request.
    pub warms: std::sync::atomic::AtomicU64,
    /// A request it holds until the test opens the gate (theseus-1b2zm).
    pub gate: Option<Arc<RequestGate>>,
    /// The provider's binding of a thinking block to what precedes it
    /// (`binding`): none, and the fake binds nothing.
    pub binding: Option<Binding>,
}

/// Whether the last message of `req` holds `mark`: a call beside a turn, or a turn's check at its stop.
fn ends_on(req: &ProviderRequest, mark: &str) -> bool {
    let last = req.messages.last().map(|m| m["content"].to_string());
    last.is_some_and(|c| c.contains(mark))
}

/// The fake's held request: lateness by order, as `FakeJev`'s `Held` is. The
/// request numbered `at` (from 0) says it has come (`reached`) and waits for
/// `open`; the test awaits the one and calls the other. Each is a permit, so
/// neither is lost when it comes before the other's waiter.
pub struct RequestGate {
    at: usize,
    reached: tokio::sync::Notify,
    opened: tokio::sync::Notify,
}

impl RequestGate {
    pub fn at(at: usize) -> Arc<Self> {
        Arc::new(Self {
            at,
            reached: tokio::sync::Notify::new(),
            opened: tokio::sync::Notify::new(),
        })
    }

    /// Waits until the held request has come.
    pub async fn reached(&self) {
        self.reached.notified().await;
    }

    /// Lets the held request go on.
    pub fn open(&self) {
        self.opened.notify_one();
    }
}

impl Default for FakeProvider {
    fn default() -> Self {
        Self {
            reply: "fake reply".into(),
            chunk: 4,
            stop_reason: "end_turn".into(),
            fail_with: None,
            script: Default::default(),
            shaped: Default::default(),
            requests: Default::default(),
            besides: Default::default(),
            beside: Default::default(),
            checks: Default::default(),
            checked: Default::default(),
            delay_ms: 0,
            warms: Default::default(),
            gate: None,
            binding: None,
        }
    }
}

impl FakeProvider {
    pub fn scripted(script: Vec<Scripted>) -> Self {
        Self {
            script: std::sync::Mutex::new(script.into()),
            ..Default::default()
        }
    }
    pub fn requests(&self) -> Vec<ProviderRequest> {
        self.requests.lock().unwrap().clone()
    }
    /// What holds request `number` before it is answered: the gate, then the delay.
    async fn held(&self, number: usize) {
        if let Some(g) = self.gate.as_ref().filter(|g| g.at == number) {
            g.reached.notify_one();
            g.opened.notified().await;
        }
        if self.delay_ms > 0 {
            tokio::time::sleep(Duration::from_millis(self.delay_ms)).await;
        }
    }
    /// Script `answer` for the request that carries the tool `tool`, whatever
    /// its position among the rig's calls. The answer is used once (as a
    /// queued one is) and the first rule that matches wins; a request no
    /// rule matches takes the next queued answer, as ever.
    pub fn when_tool(&self, tool: &str, answer: Scripted) {
        self.shaped.lock().unwrap().push((tool.to_string(), answer));
    }
    /// A call that is none of a test's script, kept apart from it: one made beside a turn, answered as `beside` says or
    /// with no words, and a turn's check at its stop, answered as `checked` says or with nothing to add.
    fn apart(&self, req: &ProviderRequest) -> Option<ModelResponse> {
        use crate::turn::{beside_step, midturn_step};
        let (kept, texts, or) = if ends_on(req, beside_step::MARK) {
            (&self.besides, &self.beside, "")
        } else if ends_on(req, midturn_step::CHECK_TEXT) {
            (&self.checks, &self.checked, beside_step::NOTHING_TO_ADD)
        } else {
            return None;
        };
        kept.lock().unwrap().push(req.clone());
        let text = texts.lock().unwrap().pop_front();
        let text = text.unwrap_or_else(|| or.into());
        Some(ModelResponse {
            content: vec![serde_json::json!({"type": "text", "text": text})],
            text,
            model: req.model.clone(),
            stop_reason: Some("end_turn".into()),
            ..Default::default()
        })
    }

    /// The answer for `req`: a shaped one when a rule matches, else the queue's next.
    fn next_answer(&self, req: &ProviderRequest) -> Option<Scripted> {
        let mut shaped = self.shaped.lock().unwrap();
        let hit = shaped
            .iter()
            .position(|(tool, _)| req.tools.iter().any(|t| t["name"] == tool.as_str()));
        if let Some(i) = hit {
            return Some(shaped.remove(i).1);
        }
        drop(shaped);
        self.script.lock().unwrap().pop_front()
    }
}

impl Provider for FakeProvider {
    fn name(&self) -> &str {
        "fake"
    }
    fn count_tokens<'a>(&'a self, req: &'a ProviderRequest) -> CountFuture<'a> {
        let n = req.estimate_tokens();
        // As the API's counter: no message is a 400 (theseus-7okz9).
        let none = req.messages.is_empty();
        Box::pin(async move {
            if none {
                anyhow::bail!("count_tokens answered 400 Bad Request: messages: at least one message is required");
            }
            Ok(n)
        })
    }
    fn warm<'a>(&'a self, _model: &'a str) -> WarmFuture<'a> {
        self.warms
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Box::pin(async {
            Ok(Warmed {
                took: Duration::ZERO,
                already: false,
            })
        })
    }
    fn stream_message<'a>(
        &'a self,
        req: &'a ProviderRequest,
        on_delta: DeltaSink<'a>,
    ) -> ProviderFuture<'a> {
        Box::pin(async move {
            if let Some(resp) = self.apart(req) {
                return Ok(resp);
            }
            let number = {
                let mut seen = self.requests.lock().unwrap();
                seen.push(req.clone());
                seen.len() - 1
            };
            self.held(number).await;
            if let Some(e) = &self.fail_with {
                return Err(e.clone().into());
            }
            // What the provider's binding makes of the blocks it replays.
            let (bound_to, transformed) = binding::apply(self.binding, req)?;
            let mut next = self.next_answer(req);
            let mut billed = None;
            match next {
                Some(Scripted::Billed { usage, then }) => {
                    billed = Some(usage);
                    next = Some(*then);
                }
                Some(Scripted::BilledBy { usage, then }) => {
                    billed = Some(usage(req));
                    next = Some(*then);
                }
                _ => {}
            }
            let mut details = None;
            let (blocks, stop_reason) = match next {
                Some(Scripted::Fail(e)) => return Err(e.into()),
                Some(Scripted::Blocks {
                    blocks,
                    stop_reason,
                }) => (blocks, stop_reason),
                Some(Scripted::Refused { blocks, category }) => {
                    details = Some(serde_json::json!({"type": "refusal", "category": category}));
                    (blocks, "refusal".to_string())
                }
                Some(Scripted::Billed { .. } | Scripted::BilledBy { .. }) => {
                    unreachable!("one bill per response")
                }
                None => (
                    vec![serde_json::json!({"type": "text", "text": self.reply})],
                    self.stop_reason.clone(),
                ),
            };
            for b in &blocks {
                match b.get("type").and_then(Value::as_str) {
                    Some("text") => {
                        let t = b.get("text").and_then(Value::as_str).unwrap_or_default();
                        let chars: Vec<char> = t.chars().collect();
                        for piece in chars.chunks(self.chunk.max(1)) {
                            let s: String = piece.iter().collect();
                            on_delta(Delta::Text(&s));
                            tokio::task::yield_now().await;
                        }
                    }
                    Some("tool_use") => {
                        let id = b.get("id").and_then(Value::as_str).unwrap_or_default();
                        let name = b.get("name").and_then(Value::as_str).unwrap_or_default();
                        on_delta(Delta::ToolUseStart { id, name });
                    }
                    // A thinking block streams whole, as its summary.
                    Some("thinking") => {
                        let t = b
                            .get("thinking")
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        on_delta(Delta::Thinking(t));
                        tokio::task::yield_now().await;
                    }
                    _ => {}
                }
            }
            let (mut blocks, invalid_tool_inputs) = unparsed_inputs(blocks);
            binding::stamp(self.binding, &bound_to, &mut blocks);
            let text = text_of(&blocks);
            Ok(ModelResponse {
                input_transformations: transformed,
                invalid_tool_inputs,
                usage: billed.unwrap_or_else(|| Usage {
                    input_tokens: req.estimate_tokens(),
                    output_tokens: (text.split_whitespace().count() as u64).max(1),
                    ..Default::default()
                }),
                text,
                content: blocks,
                stop_reason: Some(stop_reason),
                stop_details: details,
                model: req.model.clone(),
                message_id: Some(crate::new_id("msg_fake")),
                request_id: Some("req_fake".into()),
                timing: CallTiming {
                    first_byte_ms: Some(1),
                    first_token_ms: Some(2),
                    total_ms: 3,
                    window: Some(pace::FAKE),
                },
                ..Default::default()
            })
        })
    }
}

async fn error_text<S, B, E>(
    mut stream: S,
    deadline: tokio::time::Instant,
    idle: Duration,
) -> String
where
    S: futures_util::Stream<Item = std::result::Result<B, E>> + Unpin,
    B: AsRef<[u8]>,
{
    const LIMIT: usize = 65_536;
    let mut bytes = Vec::new();
    let mut idle_until = tokio::time::Instant::now() + idle;
    let incomplete = loop {
        let until = deadline.min(idle_until);
        if tokio::time::Instant::now() >= until {
            break true;
        }
        match tokio::time::timeout_at(until, stream.next()).await {
            Ok(Some(Ok(chunk))) => {
                let chunk = chunk.as_ref();
                let room = LIMIT - bytes.len();
                bytes.extend_from_slice(&chunk[..chunk.len().min(room)]);
                if !chunk.is_empty() {
                    idle_until = tokio::time::Instant::now() + idle;
                }
                if bytes.len() == LIMIT {
                    break true;
                }
            }
            Ok(None) => break false,
            Ok(Some(Err(_))) | Err(_) => break true,
        }
    };
    let mut text = String::from_utf8_lossy(&bytes).into_owned();
    if incomplete {
        text.push_str(" [error body incomplete]");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One call on the fake, with the tools named: its answer's text.
    async fn ask(fake: &FakeProvider, tools: &[&str]) -> String {
        let req = ProviderRequest {
            model: "m".into(),
            messages: vec![serde_json::json!({"role": "user", "content": []})],
            tools: tools
                .iter()
                .map(|t| serde_json::json!({"name": t}))
                .collect(),
            ..Default::default()
        };
        let mut sink = |_: Delta<'_>| {};
        let got = fake.stream_message(&req, &mut sink).await.unwrap();
        // Every block, as a name for a tool call or the text itself.
        got.content
            .iter()
            .map(|b| match b["type"].as_str() {
                Some("tool_use") => format!("call:{}", b["name"].as_str().unwrap_or_default()),
                _ => b["text"].as_str().unwrap_or_default().to_string(),
            })
            .collect::<Vec<_>>()
            .join(",")
    }

    /// The class fix (theseus-core's people rigs): the answer scripted for
    /// the request that carries a tool reaches that request, though another
    /// call came first and was scripted second. Positional, the turn's own
    /// call would take the extraction's answer. Measured at the extraction
    /// cut at its cap, 6 of 40 runs on a starved CPU, and never yet seen at
    /// its siblings (`tests.rs`' unforced-tool test, which an earlier note
    /// put at :705 though the file ends before it, now at :646 of its base).
    #[tokio::test]
    async fn an_answer_scripted_for_a_tool_reaches_the_request_that_carries_it() {
        let fake = FakeProvider::default();
        fake.when_tool("propose_people", Scripted::text("the extraction's answer"));
        fake.script
            .lock()
            .unwrap()
            .push_back(Scripted::text("the turn's answer"));
        // The turn's call comes second to the script and first to the fake.
        let turn = ask(&fake, &["fs.read"]).await;
        let extraction = ask(&fake, &["propose_people"]).await;
        let at = fake
            .requests()
            .iter()
            .position(|q| q.tools.iter().any(|t| t["name"] == "propose_people"));
        assert_eq!(
            at,
            Some(1),
            "the extraction's call was #{at:?}, want #Some(1)"
        );
        assert_eq!(extraction, "the extraction's answer", "turn got {turn:?}");
        assert_eq!(turn, "the turn's answer");
        // A rule answers once: the next call takes the plain reply.
        assert_eq!(ask(&fake, &["propose_people"]).await, "fake reply");
    }

    #[tokio::test]
    async fn without_a_shaped_rule_answers_still_arrive_in_queue_order() {
        let fake = FakeProvider::scripted(vec![Scripted::text("first"), Scripted::text("second")]);
        assert_eq!(ask(&fake, &["propose_people"]).await, "first");
        assert_eq!(ask(&fake, &["fs.read"]).await, "second");
        assert_eq!(ask(&fake, &["fs.read"]).await, "fake reply");
    }

    #[test]
    fn a_cut_answer_is_named_by_one_test_and_one_phrase() {
        assert!(hit_cap(Some("max_tokens")));
        for other in [
            None,
            Some("end_turn"),
            Some("refusal"),
            Some(WINDOW_EXCEEDED),
        ] {
            assert!(!hit_cap(other), "{other:?}");
        }
        assert_eq!(
            cap_phrase(8192),
            "the answer stopped at its cap of 8,192 tokens (max_tokens)"
        );
    }

    fn run(lines: &[&str]) -> (ModelResponse, Vec<String>, Option<ProviderError>) {
        let mut out = ModelResponse::default();
        let mut acc = Accumulator::default();
        let mut deltas = Vec::new();
        let mut sink = |d: Delta<'_>| {
            if let Delta::Text(t) = d {
                deltas.push(t.to_string())
            }
        };
        let mut err = None;
        for l in lines {
            if let Some(ev) = parse_sse_line(l) {
                match acc.apply(ev, &mut out, &mut sink) {
                    Ok(Flow::Stop) => break,
                    Ok(Flow::Continue) => {}
                    Err(e) => {
                        err = e.downcast::<ProviderError>().ok();
                        break;
                    }
                }
            }
        }
        let (content, invalid) = acc.finish();
        out.content = content;
        out.invalid_tool_inputs = invalid;
        (out, deltas, err)
    }

    /// theseus-k48c: a stream tells its caller what the provider says it used,
    /// as the events arrive: the prompt at `message_start` (before any text),
    /// the output at `message_delta`; each is the whole usage so far. A call a
    /// stop cuts is booked from the last of them.
    #[test]
    fn a_stream_tells_its_caller_the_usage_as_its_events_arrive() {
        let lines = [
            r#"data: {"type":"message_start","message":{"model":"claude-x","usage":{"input_tokens":12,"cache_read_input_tokens":4000,"cache_creation_input_tokens":300}}}"#,
            r#"data: {"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#,
            r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Hi"}}"#,
            r#"data: {"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":2}}"#,
        ];
        let mut out = ModelResponse::default();
        let mut acc = Accumulator::default();
        let mut seen: Vec<(&str, Usage)> = Vec::new();
        let mut sink = |d: Delta<'_>| match d {
            Delta::Usage(u) => seen.push(("usage", u.clone())),
            Delta::Text(_) => seen.push(("text", Usage::default())),
            _ => {}
        };
        for l in lines {
            acc.apply(parse_sse_line(l).unwrap(), &mut out, &mut sink)
                .unwrap();
        }
        let order: Vec<&str> = seen.iter().map(|(k, _)| *k).collect();
        assert_eq!(
            order,
            ["usage", "text", "usage"],
            "the prompt comes before the text"
        );
        let first = &seen[0].1;
        assert_eq!(
            (
                first.input_tokens,
                first.cache_read_input_tokens,
                first.cache_creation_input_tokens,
                first.output_tokens
            ),
            (12, 4_000, 300, 0)
        );
        let last = &seen[2].1;
        assert_eq!(
            (last.input_tokens, last.output_tokens),
            (12, 2),
            "the output joins the prompt"
        );
    }

    #[test]
    fn assembles_text_and_usage_from_sse() {
        let (out, deltas, err) = run(&[
            "event: message_start",
            r#"data: {"type":"message_start","message":{"model":"claude-x","usage":{"input_tokens":12,"cache_read_input_tokens":4}}}"#,
            r#"data: {"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#,
            r#"data: {"type":"ping"}"#,
            r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Hel"}}"#,
            r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"lo"}}"#,
            r#"data: {"type":"content_block_stop","index":0}"#,
            r#"data: {"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":2}}"#,
            r#"data: {"type":"message_stop"}"#,
        ]);
        assert!(err.is_none());
        assert_eq!(deltas, vec!["Hel", "lo"]);
        assert_eq!(
            out.content,
            vec![serde_json::json!({"type": "text", "text": "Hello"})]
        );
        assert_eq!(out.model, "claude-x");
        assert_eq!(out.stop_reason.as_deref(), Some("end_turn"));
        assert_eq!(out.usage.input_tokens, 12);
        assert_eq!(out.usage.output_tokens, 2);
        assert_eq!(out.usage.cache_read_input_tokens, 4);
    }

    /// DeepSeek streams `: keep-alive` comment lines while it waits
    /// (theseus-a1wvq.1): a line without `data:` says nothing.
    #[test]
    fn sse_keep_alive_comments_are_skipped() {
        let (out, deltas, err) = run(&[
            ": keep-alive",
            r#"data: {"type":"message_start","message":{"model":"deepseek-flash","usage":{"input_tokens":3}}}"#,
            ": keep-alive",
            r#"data: {"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#,
            ":",
            r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Hi"}}"#,
            ": keep-alive",
            r#"data: {"type":"content_block_stop","index":0}"#,
            r#"data: {"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":1}}"#,
            r#"data: {"type":"message_stop"}"#,
        ]);
        assert!(err.is_none());
        assert_eq!(deltas, vec!["Hi"]);
        assert_eq!(out.model, "deepseek-flash");
        assert_eq!(out.stop_reason.as_deref(), Some("end_turn"));
        assert_eq!(out.usage.output_tokens, 1);
    }

    /// A Kimi stream (theseus-rgbtz): usage with the vendor's extra fields,
    /// a thinking block with its signature kept, and a `refusal` stop.
    #[test]
    fn a_kimi_stream_keeps_its_usage_thinking_signature_and_refusal() {
        let (out, _, err) = run(&[
            r#"data: {"type":"message_start","message":{"model":"kimi-k3.1-pro","usage":{"input_tokens":50,"cache_read_input_tokens":900,"cache_creation_input_tokens":100,"cache_creation":{"ephemeral_5m_input_tokens":40,"ephemeral_1h_input_tokens":60},"service_tier":"standard","inference_geo":"global"}}}"#,
            r#"data: {"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}"#,
            r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"hm"}}"#,
            r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"sig-abc"}}"#,
            r#"data: {"type":"content_block_stop","index":0}"#,
            r#"data: {"type":"message_delta","delta":{"stop_reason":"refusal"},"usage":{"output_tokens":30,"output_tokens_details":{"thinking_tokens":25}}}"#,
            r#"data: {"type":"message_stop"}"#,
        ]);
        assert!(err.is_none());
        assert_eq!(out.stop_reason.as_deref(), Some("refusal"));
        assert_eq!(out.usage.input_tokens, 50);
        assert_eq!(out.usage.output_tokens, 30);
        assert_eq!(out.usage.cache_read_input_tokens, 900);
        assert_eq!(out.usage.cache_creation_input_tokens, 100);
        assert_eq!(out.usage.cache_creation_1h_input_tokens, 60);
        assert_eq!(out.content[0]["signature"], "sig-abc");
        assert_eq!(out.content[0]["thinking"], "hm");
    }

    #[test]
    fn assembles_tool_use_input_from_partial_json() {
        let (out, _, err) = run(&[
            r#"data: {"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"toolu_1","name":"bash","input":{}}}"#,
            r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"cmd\": \"ls"}}"#,
            r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":" -la\"}"}}"#,
            r#"data: {"type":"content_block_stop","index":0}"#,
            r#"data: {"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":9}}"#,
            r#"data: {"type":"message_stop"}"#,
        ]);
        assert!(err.is_none());
        let tu = out.tool_uses();
        assert_eq!(tu.len(), 1);
        assert_eq!(tu[0].name, "bash");
        assert_eq!(tu[0].input["cmd"], "ls -la");
        assert_eq!(out.stop_reason.as_deref(), Some("tool_use"));
    }

    #[test]
    fn thinking_blocks_keep_their_signature_verbatim_and_bad_tool_json_is_recorded() {
        let (out, _, err) = run(&[
            r#"data: {"type":"message_start","message":{"id":"msg_1","model":"claude-y","usage":{"input_tokens":3}}}"#,
            r#"data: {"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"","signature":""}}"#,
            r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"Plan."}}"#,
            r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"c2ln"}}"#,
            r#"data: {"type":"content_block_stop","index":0}"#,
            r#"data: {"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"toolu_9","name":"fs_read","input":{}}}"#,
            r#"data: {"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"path\": \"/x"}}"#,
            r#"data: {"type":"content_block_stop","index":1}"#,
            r#"data: {"type":"message_delta","delta":{"stop_reason":"max_tokens"},"usage":{"output_tokens":7}}"#,
            r#"data: {"type":"message_stop"}"#,
        ]);
        assert!(err.is_none());
        assert_eq!(out.message_id.as_deref(), Some("msg_1"));
        assert_eq!(
            out.content[0],
            serde_json::json!({"type": "thinking", "thinking": "Plan.", "signature": "c2ln"})
        );
        assert_eq!(out.content[1]["input"], serde_json::json!({}));
        assert_eq!(
            out.invalid_tool_inputs.get("toolu_9").map(String::as_str),
            Some("{\"path\": \"/x")
        );
        assert_eq!(thinking_of(&out.content), "Plan.");
    }

    /// The canary's header (theseus-ig13o): on every first-party thinking
    /// call, beside whatever betas the request itself asked for, and off
    /// everywhere it could not be read. It is NOT in `ProviderRequest`, so a
    /// fallback's request still equals the one it repeats (`tests_fallback`)
    /// and a recorded request still replays byte for byte (`own_bench`).
    #[test]
    fn the_binding_beta_rides_every_first_party_thinking_call() {
        let anthropic = "https://api.anthropic.com";
        let thinking = || {
            let mut r = ProviderRequest::simple("claude-sonnet-5-5", 10, "hi");
            r.thinking = Some(serde_json::json!({"type": "adaptive", "display": "summarized"}));
            r
        };

        // Alone on a plain thinking call.
        assert_eq!(
            beta_header(anthropic, &thinking()).as_deref(),
            Some(BETA_THINKING_BINDING)
        );
        // Beside the request's own, and after them.
        let mut with_own = thinking();
        with_own.betas = vec!["server-side-fallback-2026-07-01".into()];
        assert_eq!(
            beta_header(anthropic, &with_own).as_deref(),
            Some("server-side-fallback-2026-07-01,thinking-binding-controls-2026-08-01")
        );
        // Not where the response would never carry the field.
        assert_eq!(
            beta_header("https://api.z.ai/api/anthropic", &thinking()),
            None
        );
        // Not on a call with no thinking to bind, which still sends its own.
        let mut no_thinking = ProviderRequest::simple("m", 10, "hi");
        assert_eq!(beta_header(anthropic, &no_thinking), None);
        no_thinking.betas = vec!["b1".into()];
        assert_eq!(beta_header(anthropic, &no_thinking).as_deref(), Some("b1"));

        // The request itself is untouched: the canary is the call's, not its.
        assert!(thinking().betas.is_empty());
        assert!(is_first_party(anthropic) && !is_first_party("http://127.0.0.1:1"));
    }

    #[test]
    fn request_body_digest_is_stable_and_betas_stay_out_of_the_body() {
        let mut r = ProviderRequest::simple("m", 10, "hi");
        r.betas = vec!["b1".into()];
        r.cache_control = Some(serde_json::json!({"type": "ephemeral"}));
        let b = r.body();
        assert!(b.get("betas").is_none());
        assert_eq!(b["cache_control"]["type"], "ephemeral");
        assert_eq!(r.clone().digest(), r.digest());
        // The digest the replaced sorted-key serializer gave (at 8a1e41d): a
        // stored `request_digest` must still match its reconstruction.
        assert_eq!(
            r.digest(),
            "6af8d83bc2dad527fe40c29da569472410ddfb97c810fc3fdb43dd4c99eba80f"
        );
        let mut r2 = r.clone();
        r2.max_tokens = 11;
        assert_ne!(r.digest(), r2.digest());
    }

    #[test]
    fn stream_error_event_is_classified() {
        let (_, _, err) = run(&[
            r#"data: {"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#,
        ]);
        let e = err.expect("error");
        assert_eq!(e.class(), "stream");
        assert!(e.usage_unknown());
    }

    #[test]
    fn unknown_events_and_blocks_are_tolerated() {
        let (out, _, err) = run(&[
            r#"data: {"type":"some_future_event","x":1}"#,
            r#"data: {"type":"content_block_start","index":0,"content_block":{"type":"server_tool_use","id":"x"}}"#,
            r#"data: {"type":"content_block_start","index":1,"content_block":{"type":"text","text":"ok"}}"#,
            r#"data: {"type":"message_stop"}"#,
        ]);
        assert!(err.is_none());
        assert_eq!(out.content.len(), 2);
        assert_eq!(out.content[0]["type"], "server_tool_use");
    }

    /// The tool search's call streams its query as partial JSON, like any
    /// tool call's input (theseus-7m7w.2): it must land in the block, or the
    /// history sent back would hold an empty query.
    #[test]
    fn a_server_tools_streamed_input_lands_in_its_block() {
        let (out, _, err) = run(&[
            r#"data: {"type":"content_block_start","index":0,"content_block":{"type":"server_tool_use","id":"srvtoolu_1","name":"tool_search_tool_bm25","input":{}}}"#,
            r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"query\":"}}"#,
            r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"\"aws bucket\"}"}}"#,
            r#"data: {"type":"content_block_stop","index":0}"#,
            r#"data: {"type":"content_block_start","index":1,"content_block":{"type":"tool_search_tool_result","tool_use_id":"srvtoolu_1","content":{"type":"tool_search_tool_search_result","tool_references":[{"type":"tool_reference","tool_name":"aws_call"}]}}}"#,
            r#"data: {"type":"content_block_stop","index":1}"#,
            r#"data: {"type":"message_stop"}"#,
        ]);
        assert!(err.is_none());
        assert_eq!(out.content[0]["input"]["query"], "aws bucket");
        let found = crate::tools_defer::scan::searches_in(&out.content);
        assert_eq!(found[0].query, "aws bucket");
        assert_eq!(found[0].tools, ["aws_call"]);
        assert!(out.invalid_tool_inputs.is_empty());
    }

    #[test]
    fn status_classification() {
        let h = reqwest::header::HeaderMap::new();
        let body = r#"{"type":"error","error":{"type":"rate_limit_error","message":"slow down"}}"#;
        let e = ProviderError::from_status(429, body, &h);
        assert_eq!(e.class(), "rate_limited");
        assert!(e.is_transient());
        assert!(!e.usage_unknown());
        assert!(e.to_string().contains("slow down"));
        assert_eq!(
            ProviderError::from_status(529, "", &h).class(),
            "overloaded"
        );
        assert_eq!(ProviderError::from_status(401, "", &h).class(), "auth");
        assert!(!ProviderError::from_status(401, "", &h).is_transient());
        assert_eq!(
            ProviderError::from_status(400, "", &h).class(),
            "invalid_request"
        );
        assert_eq!(ProviderError::from_status(503, "", &h).class(), "server");
        assert_eq!(ProviderError::from_status(418, "", &h).class(), "api");
    }

    /// theseus-9p88: the provider's refusal of a prompt past the window is
    /// read with its count and its maximum, from the body as the API sends
    /// it; any other 400, and the same words in another class, are not one.
    #[test]
    fn a_prompt_past_the_window_is_read_with_its_count_and_maximum() {
        let h = reqwest::header::HeaderMap::new();
        let body = r#"{"type":"error","error":{"type":"invalid_request_error","message":"prompt is too long: 213402 tokens > 200000 maximum"},"request_id":"req_1"}"#;
        let e = ProviderError::from_status(400, body, &h);
        assert_eq!(
            e.overflow(),
            Some(Overflow {
                tokens: Some(213_402),
                maximum: Some(200_000)
            })
        );
        let commas =
            Overflow::from_message("Prompt is too long: 1,048,577 tokens > 1,000,000 maximum");
        assert_eq!(
            commas,
            Some(Overflow {
                tokens: Some(1_048_577),
                maximum: Some(1_000_000)
            })
        );
        // Another wording still overflows, with what it does not say unknown.
        assert_eq!(
            Overflow::from_message("prompt is too long"),
            Some(Overflow {
                tokens: None,
                maximum: None
            })
        );
        let other = ProviderError::from_status(
            400,
            r#"{"type":"error","error":{"type":"invalid_request_error","message":"messages: roles must alternate"}}"#,
            &h,
        );
        assert_eq!(other.overflow(), None, "a 400 for another reason");
        let not_400 = ProviderError::Api {
            status: 418,
            message: "prompt is too long: 3 tokens > 2 maximum".into(),
        };
        assert_eq!(not_400.overflow(), None);
        let large = ProviderError::InvalidRequest {
            status: 413,
            message: "request_too_large: Request exceeds the maximum size".into(),
        };
        assert_eq!(large.overflow(), None, "the body's size is not the window");
    }

    /// theseus-kucs: Z.ai's refusal of a prompt past a GLM model's window,
    /// as its endpoint sent it on 2026-11-14 (a 1.1 million token request to
    /// glm-5.3-flash, streaming or not; only the request id here is
    /// invented): a 400 whose error is `invalid_request_error`, code 1261,
    /// and a message that wraps the words in brackets and gives neither a
    /// count nor a maximum. It is an overflow with both unknown.
    #[test]
    fn z_ais_refusal_of_a_prompt_past_the_window_is_an_overflow_with_no_numbers() {
        let h = reqwest::header::HeaderMap::new();
        let body = r#"{"type":"error","error":{"type":"invalid_request_error","code":"1261","message":"[1261][prompt is too long][20260101000000aaaa0000000000000a]"},"request_id":"20260101000000aaaa0000000000000a"}"#;
        let e = ProviderError::from_status(400, body, &h);
        assert_eq!(e.class(), "invalid_request");
        assert_eq!(
            e.overflow(),
            Some(Overflow {
                tokens: None,
                maximum: None
            })
        );
        // The request id's digits are not read as a count or a maximum.
        let other = ProviderError::from_status(
            400,
            r#"{"type":"error","error":{"type":"invalid_request_error","code":"1210","message":"[1210][invalid parameters][20260101000000aaaa0000000000000a]"}}"#,
            &h,
        );
        assert_eq!(other.overflow(), None, "another Z.ai 400 is not one");
    }

    /// The property test's find (theseus-s68): a character the network cut
    /// between two chunks arrives whole, not as U+FFFDs.
    #[test]
    fn a_character_split_between_chunks_arrives_whole() {
        let body = "data: {\"text\":\"中🌀\"}\r\n\n".as_bytes();
        for at in 1..body.len() {
            let mut r = SseLines::default();
            r.push(&body[..at]);
            r.push(&body[at..]);
            assert_eq!(r.next_line().as_deref(), Some("data: {\"text\":\"中🌀\"}"));
            assert_eq!(r.next_line().as_deref(), Some(""));
            assert_eq!(r.next_line(), None);
        }
    }

    #[test]
    fn timeout_phases_and_usage_knowledge() {
        let t = ProviderError::Timeout {
            phase: TimeoutPhase::FirstByte,
            elapsed_ms: 60_000,
        };
        assert!(t.is_transient());
        assert!(
            !t.usage_unknown(),
            "nothing streamed yet: no tokens consumed"
        );
        let t = ProviderError::Timeout {
            phase: TimeoutPhase::StreamIdle,
            elapsed_ms: 90_000,
        };
        assert!(t.usage_unknown(), "mid-stream: tokens may have been billed");
    }
}
