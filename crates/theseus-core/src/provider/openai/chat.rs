//! OpenAI's Chat Completions as a third wire protocol (issue 131): the translation between Theseus's
//! Anthropic-shaped [`ProviderRequest`] and `POST /chat/completions`, both ways. Cerebras serves its models on this
//! protocol alone (no Messages, no Responses, no token count), and so do most open-weight hosts. Pure: no clock, no
//! network, no secret. The client is [`super::OpenAi`]'s, with this module's body, path and stream.
//!
//! **Where it translates, and why there.** As the Responses arm does ([`super::wire`]), below the compiler: a profile
//! on this protocol is given byte for byte the request an Anthropic profile would be, so the compiler's cache
//! layout and digests hold unchanged.
//!
//! **What crosses, and what is left behind.**
//!
//! | Anthropic block        | Chat Completions                                                       |
//! |------------------------|------------------------------------------------------------------------|
//! | system blocks          | one `system` message, the layers joined in order                        |
//! | `text`                 | the message's `content` string                                          |
//! | `tool_use`             | an assistant `tool_calls` entry (`arguments` a JSON **string**)         |
//! | `tool_result`          | a `tool` message, its content one string, ahead of the user's text      |
//! | `image`, `document`    | a line saying one was there: the models this arm serves read text only |
//! | `thinking`, `redacted_thinking` | dropped: nothing on this side replays reasoning              |
//! | a server tool's blocks | dropped: no host on this protocol runs Anthropic's tools                |
//!
//! The reasoning a model streams (`delta.reasoning`) is stored as a `thinking` block whose signature is [`SIG`]
//! alone. The compiler keeps a thinking block out of any request to another provider or model (`render.rs`), so a
//! session that moves back to Claude never sends it, and this arm drops it on its own requests too.
//!
//! **Tool ids and names.** A call's id and name go back to whichever provider runs the session next, and Anthropic
//! takes only `[A-Za-z0-9_-]`. An id is made of those characters as it arrives (any other becomes `_`; a missing one
//! is made from the response's id and the call's index), so the stored id is the one both sides read. A name outside
//! them (a model inventing `browser.search`, which an open-weight model may) is stored as `invalid_name_<it, made
//! safe>`, which no Theseus tool is called, so the call is refused as an unknown tool and nothing runs.

use std::collections::BTreeMap;

use serde_json::{json, Map, Value};
use theseus_protocol::Usage;

use super::super::{Delta, DeltaSink, ModelResponse, ProviderRequest, RateLimitInfo};

/// The path the protocol answers on, under the provider's `api_base`.
pub const PATH: &str = "/chat/completions";

/// The signature of a thinking block this arm stored: the marker alone. No provider can verify it, and none is
/// sent it (the module's comment).
pub const SIG: &str = "chat:";

/// The prefix of a tool name the model wrote outside the characters a name may hold.
pub const INVALID_NAME: &str = "invalid_name_";

/// The longest tool name Anthropic takes.
const NAME_MAX: usize = 64;

fn safe_char(c: char) -> char {
    if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
        c
    } else {
        '_'
    }
}

/// A call's id as both protocols take it: any other character becomes `_`, and an empty one is `fallback`.
pub fn call_id(id: &str, fallback: impl FnOnce() -> String) -> String {
    match id.is_empty() {
        true => fallback(),
        false => id.chars().map(safe_char).collect(),
    }
}

/// A tool name as stored: a name a tool could have is kept, any other is marked so that no tool answers to it.
pub fn tool_name(name: &str) -> String {
    let fine =
        !name.is_empty() && name.len() <= NAME_MAX && name.chars().all(|c| safe_char(c) == c);
    if fine {
        return name.to_string();
    }
    let safe: String = name.chars().map(safe_char).collect();
    let mut out = format!("{INVALID_NAME}{safe}");
    out.truncate(NAME_MAX);
    out
}

/// The effort a request names (`output_config.effort`), in the three words this protocol's `reasoning_effort`
/// takes. Theseus's `xhigh` and `max` are `high` here, the most there is; a request that names none sends none, and
/// the model runs at its own default.
pub(super) fn effort(req: &ProviderRequest) -> Option<&'static str> {
    let named = req.output_config.as_ref()?.get("effort")?.as_str()?;
    Some(match named {
        "low" => "low",
        "medium" => "medium",
        _ => "high",
    })
}

/// The system layers as one `system` message, in the compiler's order, joined by a blank line.
fn system(req: &ProviderRequest) -> Option<Value> {
    let joined = (req.system.iter())
        .filter_map(|b| b.get("text").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("\n\n");
    (!joined.is_empty()).then(|| json!({"role": "system", "content": joined}))
}

/// What stands for a picture or a document: the models this arm serves read text alone, and a request that carried
/// one would be refused, so a session that holds one still replays.
fn left_out(kind: &str) -> String {
    format!("[{kind} left out: this model reads text only]")
}

/// A tool definition: Anthropic's `input_schema` becomes `parameters`. Not `strict`: a strict schema must close every
/// object, which the harness's tools do not all do. A server tool of Anthropic's (one with a `type` other than
/// `custom`) has no function here and is left out.
fn tool(t: &Value) -> Option<Value> {
    if t.get("type")
        .and_then(Value::as_str)
        .is_some_and(|k| k != "custom")
    {
        return None;
    }
    let name = t.get("name").and_then(Value::as_str)?;
    let mut f = Map::new();
    f.insert("name".into(), json!(name));
    if let Some(d) = t.get("description").and_then(Value::as_str) {
        f.insert("description".into(), json!(d));
    }
    f.insert(
        "parameters".into(),
        (t.get("input_schema").cloned())
            .unwrap_or_else(|| json!({"type": "object", "properties": {}})),
    );
    Some(json!({"type": "function", "function": f}))
}

/// A `tool_result`'s content as one string: its text parts in order, a picture or a document as the line that says
/// it was left out, any other part as its JSON so that nothing the model must read is dropped silently.
fn result_text(b: &Value) -> String {
    match b.get("content") {
        None => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(parts)) => (parts.iter())
            .map(|p| {
                match (
                    p.get("type").and_then(Value::as_str),
                    p.get("text").and_then(Value::as_str),
                ) {
                    (_, Some(t)) => t.to_string(),
                    (Some("image"), None) => left_out("an image"),
                    (Some("document"), None) => left_out("a document"),
                    _ => p.to_string(),
                }
            })
            .collect::<Vec<_>>()
            .join(""),
        Some(other) => other.to_string(),
    }
}

/// A user message's blocks: its tool results as `tool` messages first (they must follow the assistant's calls at
/// once), then its text as one user message.
fn user(blocks: &[Value], out: &mut Vec<Value>) {
    let mut text: Vec<String> = Vec::new();
    for b in blocks {
        match b.get("type").and_then(Value::as_str) {
            Some("tool_result") => {
                // An error's words say it failed ("Not run: …", "Unknown tool …"); the protocol has no flag for it.
                let id = b
                    .get("tool_use_id")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                out.push(json!({"role": "tool", "tool_call_id": call_id(id, String::new), "content": result_text(b)}));
            }
            Some("text") => text.push(
                b.get("text")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
            ),
            Some("image") => text.push(left_out("an image")),
            Some("document") => text.push(left_out("a document")),
            _ => {}
        }
    }
    let text: Vec<String> = text.into_iter().filter(|t| !t.is_empty()).collect();
    if !text.is_empty() {
        out.push(json!({"role": "user", "content": text.join("\n\n")}));
    }
}

/// An assistant message's blocks: its text as `content` and its calls as `tool_calls`. Thinking and a server tool's
/// blocks are left out (the module's comment). A message with neither text nor calls sends nothing.
fn assistant(blocks: &[Value], out: &mut Vec<Value>) {
    let mut text = String::new();
    let mut calls = Vec::new();
    for b in blocks {
        match b.get("type").and_then(Value::as_str) {
            Some("text") => {
                text.push_str(b.get("text").and_then(Value::as_str).unwrap_or_default())
            }
            Some("tool_use") => {
                let id = b.get("id").and_then(Value::as_str).unwrap_or_default();
                let name = b.get("name").and_then(Value::as_str).unwrap_or_default();
                let args = b
                    .get("input")
                    .map_or_else(|| "{}".to_string(), Value::to_string);
                calls.push(json!({"id": call_id(id, String::new), "type": "function",
                                  "function": {"name": tool_name(name), "arguments": args}}));
            }
            _ => {}
        }
    }
    let mut m = Map::new();
    m.insert("role".into(), json!("assistant"));
    if !text.is_empty() {
        m.insert("content".into(), json!(text));
    }
    if !calls.is_empty() {
        m.insert("tool_calls".into(), Value::Array(calls));
    }
    if m.len() > 1 {
        out.push(Value::Object(m));
    }
}

/// Every message, in order.
fn messages(req: &ProviderRequest) -> Vec<Value> {
    let mut out: Vec<Value> = system(req).into_iter().collect();
    for m in &req.messages {
        let blocks = match m.get("content") {
            Some(Value::Array(b)) => b.clone(),
            Some(Value::String(s)) => vec![json!({"type": "text", "text": s})],
            _ => continue,
        };
        match m.get("role").and_then(Value::as_str) {
            Some("assistant") => assistant(&blocks, &mut out),
            _ => user(&blocks, &mut out),
        }
    }
    out
}

/// The body of `POST /chat/completions`, always streamed. `max_completion_tokens` is always set: a host's rate limit
/// reserves it before the call runs (Cerebras's does), so it is the profile's cap and never the model's ceiling by
/// default. `stream_options.include_usage` asks for the usage chunk, without which a call could not be priced.
pub fn body(req: &ProviderRequest) -> Value {
    let mut m = Map::new();
    m.insert("model".into(), json!(req.model));
    m.insert("messages".into(), Value::Array(messages(req)));
    m.insert("max_completion_tokens".into(), json!(req.max_tokens));
    let tools: Vec<Value> = req.tools.iter().filter_map(tool).collect();
    if !tools.is_empty() {
        m.insert("tools".into(), Value::Array(tools));
    }
    if let Some(e) = effort(req) {
        m.insert("reasoning_effort".into(), json!(e));
    }
    m.insert("stream".into(), json!(true));
    m.insert("stream_options".into(), json!({"include_usage": true}));
    Value::Object(m)
}

// ------------------------------------------------------------------ response

/// A chunk's `usage` as the harness's. Cache hits are reported under `prompt_tokens_details.cached_tokens` and are
/// also inside `prompt_tokens`: they are taken off it, so a reader that adds the fields counts them once. Reasoning
/// is inside `completion_tokens`, and is billed as output.
pub fn usage(u: &Value) -> Usage {
    let n = |k: &str| u.get(k).and_then(Value::as_u64).unwrap_or(0);
    let cached = (u
        .get("prompt_tokens_details")
        .and_then(|d| d.get("cached_tokens")))
    .and_then(Value::as_u64)
    .unwrap_or(0);
    Usage {
        input_tokens: n("prompt_tokens").saturating_sub(cached),
        output_tokens: n("completion_tokens"),
        cache_read_input_tokens: cached,
        ..Default::default()
    }
}

/// Why a response ended, in the harness's (Anthropic's) words.
pub fn stop_reason(finish: &str, made_calls: bool) -> String {
    match finish {
        "length" => super::super::HIT_CAP.into(),
        "content_filter" => "refusal".into(),
        "tool_calls" | "function_call" => "tool_use".into(),
        _ if made_calls => "tool_use".into(),
        "stop" | "" => "end_turn".into(),
        other => other.into(),
    }
}

/// One call as it streams in: its fragments joined.
#[derive(Debug, Default)]
struct Call {
    id: String,
    name: String,
    args: String,
    told: bool,
}

/// How a stream ended.
#[derive(Debug, PartialEq, Eq)]
pub enum End {
    /// It said why it ended, and what it used.
    Whole,
    /// It never said why it ended: truncated.
    Truncated,
    /// It said why it ended and never what it used: the answer is whole, but its cost is unknown, and a call
    /// whose cost is unknown is not booked at zero (the money gate's rule). The caller refuses it as a stream
    /// error, which keeps the call's reservation until it is reconciled (`ProviderError::usage_unknown`).
    NoUsage,
}

/// What a chunk did.
#[derive(Debug, PartialEq)]
pub enum Step {
    /// Nothing the caller times or acts on.
    Nothing,
    /// The model's output: text, reasoning or a call began.
    Output,
    /// More of a call's arguments: output for the writing window (issue 133, build 260), not a first token.
    Piece,
    /// The far end reported a failure inside the stream.
    Failed(String),
}

/// A response as its chunks arrive. Chat Completions sends no finished items, unlike the Responses API: the text,
/// the reasoning and each call's arguments arrive as fragments, so they are joined here, and the blocks are made
/// once the stream has ended ([`Stream::settle`]).
#[derive(Debug, Default)]
pub struct Stream {
    text: String,
    reasoning: String,
    calls: BTreeMap<u64, Call>,
    finish: Option<String>,
    usage: Option<Value>,
    model: Option<String>,
    id: Option<String>,
}

impl Stream {
    /// One `data:` payload, applied: live deltas to `on_delta`, the fragments kept.
    pub fn step(&mut self, ev: &Value, on_delta: DeltaSink<'_>) -> Step {
        if let Some(e) = ev.get("error") {
            let m = e
                .get("message")
                .and_then(Value::as_str)
                .or_else(|| e.as_str());
            return Step::Failed(
                m.unwrap_or("the provider reported a failed response")
                    .to_string(),
            );
        }
        if let Some(m) = ev.get("model").and_then(Value::as_str) {
            self.model = Some(m.to_string());
        }
        if let Some(id) = ev.get("id").and_then(Value::as_str) {
            self.id = Some(id.to_string());
        }
        if let Some(u) = ev.get("usage").filter(|u| u.is_object()) {
            self.usage = Some(u.clone());
            on_delta(Delta::Usage(&usage(u)));
        }
        let mut step = Step::Nothing;
        for c in ev
            .get("choices")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(f) = c.get("finish_reason").and_then(Value::as_str) {
                self.finish = Some(f.to_string());
            }
            let Some(d) = c.get("delta") else { continue };
            if let Some(t) = d
                .get("reasoning")
                .and_then(Value::as_str)
                .filter(|t| !t.is_empty())
            {
                self.reasoning.push_str(t);
                on_delta(Delta::Thinking(t));
                step = Step::Output;
            }
            if let Some(t) = d
                .get("content")
                .and_then(Value::as_str)
                .filter(|t| !t.is_empty())
            {
                self.text.push_str(t);
                on_delta(Delta::Text(t));
                step = Step::Output;
            }
            for tc in d
                .get("tool_calls")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let at = tc.get("index").and_then(Value::as_u64).unwrap_or(0);
                let call = self.calls.entry(at).or_default();
                if let Some(id) = tc
                    .get("id")
                    .and_then(Value::as_str)
                    .filter(|i| !i.is_empty())
                {
                    call.id = id.to_string();
                }
                let f = tc.get("function");
                if let Some(n) = f.and_then(|f| f.get("name")).and_then(Value::as_str) {
                    call.name.push_str(n);
                }
                if let Some(a) = f.and_then(|f| f.get("arguments")).and_then(Value::as_str) {
                    call.args.push_str(a);
                    if step == Step::Nothing && !a.is_empty() {
                        step = Step::Piece;
                    }
                }
                if !call.told && !call.name.is_empty() {
                    call.told = true;
                    let (id, name) = (self.call_id(at), tool_name(&self.calls[&at].name));
                    on_delta(Delta::ToolUseStart {
                        id: &id,
                        name: &name,
                    });
                    step = Step::Output;
                }
            }
        }
        step
    }

    /// Whether the usage counts reasoning the stream never carried (issue 133, build 260): such tokens were written
    /// before the first visible output, outside the writing window, so the call can carry no rate.
    pub fn hid_reasoning(&self) -> bool {
        let reasoning = (self.usage.as_ref())
            .and_then(|u| u.pointer("/completion_tokens_details/reasoning_tokens"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        reasoning > 0 && self.reasoning.is_empty()
    }

    /// Whether the far end has said what the call used.
    pub fn counted(&self) -> bool {
        self.usage.is_some()
    }

    /// The stored id of the call at `index`.
    fn call_id(&self, index: u64) -> String {
        let raw = self.calls.get(&index).map_or("", |c| c.id.as_str());
        call_id(raw, || {
            let resp = self.id.as_deref().unwrap_or("response");
            call_id(&format!("call_{resp}_{index}"), String::new)
        })
    }

    /// The finished response on the [`ModelResponse`] being assembled: its blocks (thinking, then text, then the
    /// calls in their order), usage, stop reason, model and id; and how the stream ended ([`End`]).
    pub fn settle(self, out: &mut ModelResponse) -> End {
        if !self.reasoning.is_empty() {
            out.content
                .push(json!({"type": "thinking", "thinking": self.reasoning, "signature": SIG}));
        }
        if !self.text.is_empty() {
            out.content.push(json!({"type": "text", "text": self.text}));
        }
        for (at, call) in &self.calls {
            let id = self.call_id(*at);
            let input = match serde_json::from_str::<Value>(if call.args.trim().is_empty() {
                "{}"
            } else {
                &call.args
            }) {
                Ok(v) if v.is_object() => v,
                _ => {
                    out.invalid_tool_inputs
                        .insert(id.clone(), call.args.clone());
                    json!({})
                }
            };
            out.content.push(json!({"type": "tool_use", "id": id, "name": tool_name(&call.name), "input": input}));
        }
        if let Some(m) = self.model {
            out.model = m;
        }
        out.message_id = self.id;
        if let Some(u) = &self.usage {
            out.usage = usage(u);
        }
        let Some(finish) = self.finish else {
            return End::Truncated;
        };
        out.stop_reason = Some(stop_reason(&finish, !self.calls.is_empty()));
        match self.usage {
            Some(_) => End::Whole,
            None => End::NoUsage,
        }
    }
}

/// The rate-limit headers: OpenAI's names (`x-ratelimit-limit-requests`, …) where a host sends them, else
/// Cerebras's, which name their window (`x-ratelimit-limit-requests-day`, `x-ratelimit-limit-tokens-minute`, …).
pub fn rate_limit(h: &reqwest::header::HeaderMap) -> RateLimitInfo {
    let s = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).map(str::to_string);
    let n = |k: &str| s(k).and_then(|v| v.parse::<u64>().ok());
    let mut r = super::wire::rate_limit(h);
    r.requests_limit = r
        .requests_limit
        .or_else(|| n("x-ratelimit-limit-requests-day"));
    r.requests_remaining = r
        .requests_remaining
        .or_else(|| n("x-ratelimit-remaining-requests-day"));
    r.requests_reset = r
        .requests_reset
        .or_else(|| s("x-ratelimit-reset-requests-day"));
    r.tokens_limit = r
        .tokens_limit
        .or_else(|| n("x-ratelimit-limit-tokens-minute"));
    r.tokens_remaining = r
        .tokens_remaining
        .or_else(|| n("x-ratelimit-remaining-tokens-minute"));
    r.tokens_reset = r
        .tokens_reset
        .or_else(|| s("x-ratelimit-reset-tokens-minute"));
    r
}

#[cfg(test)]
mod tests;
