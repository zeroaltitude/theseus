//! Chat Completions, the third wire protocol (issue 131). The shapes are pure and read [`chat`] alone; the last
//! tests drive the client over a loopback stand-in. What each pins:
//!
//! - the request: the system as one message, a tool result as a `tool` message ahead of the user's words, a call's
//!   arguments a JSON string, the effort in the protocol's three words, and `max_completion_tokens` always set;
//! - what a session that ran on Claude carries and this side cannot (its thinking and signatures, redacted thinking,
//!   a server tool's blocks, pictures) is left out, so the request is one the far end takes;
//! - the stream's fragments joined into blocks, the usage's cached tokens counted once, the stop reasons;
//! - a call's id and name stored in the characters Anthropic takes, so the session goes back to Claude, and a name
//!   the model invented reaches no tool;
//! - the client on the protocol's path, with the key as a bearer token, timed to its first token.

use std::time::Instant;

use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::super::super::{Delta, Provider, ProviderError, ProviderRequest, Timeouts};
use super::super::{chat, OpenAi};
use crate::secrets::{Secret, SecretBoard};

/// A request past its first loop, on a session that ran on Claude before: two system layers, Claude's thinking with
/// its signature, a redacted block, a server tool's call and result, a picture, a call and its result.
fn from_claude() -> ProviderRequest {
    ProviderRequest {
        model: "gpt-oss-120b".into(),
        max_tokens: 8_192,
        system: vec![
            json!({"type": "text", "text": "the header"}),
            json!({"type": "text", "text": "the place", "cache_control": {"type": "ephemeral"}}),
        ],
        messages: vec![
            json!({"role": "user", "content": [
                {"type": "text", "text": "what is in the crate list?"},
                {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "iVBORw0KGgo="}},
            ]}),
            json!({"role": "assistant", "content": [
                {"type": "thinking", "thinking": "look it up", "signature": "RXJyb3JTaWc="},
                {"type": "redacted_thinking", "data": "b3BhcXVl"},
                {"type": "server_tool_use", "id": "srvtoolu_01", "name": "web_search", "input": {"query": "crates"}},
                {"type": "web_search_tool_result", "tool_use_id": "srvtoolu_01", "content": []},
                {"type": "text", "text": "Reading it."},
                {"type": "tool_use", "id": "toolu_01Xy", "name": "fs_read", "input": {"path": "crates.txt"}},
            ]}),
            json!({"role": "user", "content": [
                {"type": "tool_result", "tool_use_id": "toolu_01Xy", "content": [
                    {"type": "text", "text": "anchor, hull"},
                    {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "iVBO"}},
                ]},
                {"type": "text", "text": "and the third?"},
            ]}),
        ],
        tools: vec![
            json!({"name": "fs_read", "description": "read a file",
                   "input_schema": {"type": "object", "properties": {"path": {"type": "string"}}}}),
            json!({"type": "web_search_20250305", "name": "web_search", "max_uses": 3}),
        ],
        output_config: Some(json!({"effort": "low"})),
        ..Default::default()
    }
}

#[test]
fn the_request_is_the_whole_call_in_the_chat_shape() {
    let b = chat::body(&from_claude());
    assert_eq!(b["model"], "gpt-oss-120b");
    assert_eq!(b["max_completion_tokens"], 8_192);
    assert_eq!(
        (&b["stream"], &b["stream_options"]),
        (&json!(true), &json!({"include_usage": true}))
    );
    assert_eq!(b["reasoning_effort"], "low");
    assert_eq!(b.get("max_tokens"), None, "{b}");
    assert_eq!(
        b["tools"],
        json!([{"type": "function", "function": {"name": "fs_read", "description": "read a file",
               "parameters": {"type": "object", "properties": {"path": {"type": "string"}}}}}]),
        "a server tool of Anthropic's has no function here"
    );
    assert_eq!(
        b["messages"],
        json!([
            {"role": "system", "content": "the header\n\nthe place"},
            {"role": "user", "content": "what is in the crate list?\n\n[an image left out: this model reads text only]"},
            {"role": "assistant", "content": "Reading it.", "tool_calls": [{"id": "toolu_01Xy", "type": "function",
             "function": {"name": "fs_read", "arguments": "{\"path\":\"crates.txt\"}"}}]},
            {"role": "tool", "tool_call_id": "toolu_01Xy",
             "content": "anchor, hull[an image left out: this model reads text only]"},
            {"role": "user", "content": "and the third?"},
        ])
    );
}

/// Nothing a Claude session carries that this side cannot take reaches the wire: no thinking, no signature, no
/// redacted block, no server tool's id, no image data.
#[test]
fn what_only_claude_can_read_is_left_out() {
    let wire = chat::body(&from_claude()).to_string();
    for absent in [
        "RXJyb3JTaWc=",
        "look it up",
        "b3BhcXVl",
        "srvtoolu_01",
        "iVBORw0KGgo=",
        "cache_control",
        "thinking",
    ] {
        assert!(!wire.contains(absent), "{absent} reached the wire: {wire}");
    }
}

/// Theseus's five effort words become the protocol's three, and a request that names none sends none.
#[test]
fn the_effort_is_one_of_three_words() {
    for (ours, theirs) in [
        ("low", "low"),
        ("medium", "medium"),
        ("high", "high"),
        ("xhigh", "high"),
        ("max", "high"),
    ] {
        let r = ProviderRequest {
            output_config: Some(json!({"effort": ours})),
            ..ProviderRequest::simple("gpt-oss-120b", 64, "hi")
        };
        assert_eq!(chat::body(&r)["reasoning_effort"], theirs, "{ours}");
    }
    let plain = chat::body(&ProviderRequest::simple("gpt-oss-120b", 64, "hi"));
    assert_eq!(plain.get("reasoning_effort"), None);
    assert_eq!(plain.get("tools"), None, "no tools offered: no key");
    assert_eq!(
        plain["messages"],
        json!([{"role": "user", "content": "hi"}])
    );
}

/// The chunks of one answer that reasons, says a line and makes a call whose arguments arrive in pieces, then the
/// usage chunk.
fn chunks() -> Vec<Value> {
    vec![
        json!({"id": "chatcmpl-7f", "model": "gpt-oss-120b", "choices": [{"index": 0, "delta": {"role": "assistant"}}]}),
        json!({"id": "chatcmpl-7f", "choices": [{"index": 0, "delta": {"reasoning": "the file "}}]}),
        json!({"id": "chatcmpl-7f", "choices": [{"index": 0, "delta": {"reasoning": "holds it"}}]}),
        json!({"id": "chatcmpl-7f", "choices": [{"index": 0, "delta": {"content": "Reading "}}]}),
        json!({"id": "chatcmpl-7f", "choices": [{"index": 0, "delta": {"content": "it."}}]}),
        json!({"id": "chatcmpl-7f", "choices": [{"index": 0, "delta": {"tool_calls": [
            {"index": 0, "id": "call_a1", "type": "function", "function": {"name": "fs_read", "arguments": "{\"pa"}}]}}]}),
        json!({"id": "chatcmpl-7f", "choices": [{"index": 0, "delta": {"tool_calls": [
            {"index": 0, "function": {"arguments": "th\": \"hulls.txt\"}"}}]}}]}),
        json!({"id": "chatcmpl-7f", "choices": [{"index": 0, "delta": {}, "finish_reason": "tool_calls"}]}),
        json!({"id": "chatcmpl-7f", "choices": [], "usage": {"prompt_tokens": 1_200, "completion_tokens": 40,
               "prompt_tokens_details": {"cached_tokens": 1_024}, "completion_tokens_details": {"reasoning_tokens": 12}}}),
    ]
}

fn run(evs: &[Value]) -> (super::super::super::ModelResponse, chat::End, Vec<String>) {
    let mut s = chat::Stream::default();
    let mut seen = Vec::new();
    let mut sink = |d: Delta<'_>| {
        seen.push(match d {
            Delta::Text(t) => format!("text:{t}"),
            Delta::Thinking(t) => format!("think:{t}"),
            Delta::ToolUseStart { id, name } => format!("call:{id}:{name}"),
            Delta::Usage(u) => format!("usage:{}", u.input_tokens),
        })
    };
    for ev in evs {
        assert_eq!(s.step(ev, &mut sink), s_step_kind(ev), "{ev}");
    }
    let mut out = super::super::super::ModelResponse::default();
    let whole = s.settle(&mut out);
    (out, whole, seen)
}

/// What a chunk is expected to be: output where it carries text, reasoning or a call's name; a piece where it carries
/// only more of a call's arguments (build 260).
fn s_step_kind(ev: &Value) -> chat::Step {
    let d = &ev["choices"][0]["delta"];
    let out = d["content"].as_str().is_some_and(|t| !t.is_empty())
        || d["reasoning"].as_str().is_some_and(|t| !t.is_empty())
        || d["tool_calls"][0]["function"]["name"].is_string();
    let args = d["tool_calls"][0]["function"]["arguments"]
        .as_str()
        .is_some_and(|a| !a.is_empty());
    match (out, args) {
        (true, _) => chat::Step::Output,
        (false, true) => chat::Step::Piece,
        (false, false) => chat::Step::Nothing,
    }
}

#[test]
fn the_stream_is_joined_into_thinking_text_and_a_call() {
    let (out, end, seen) = run(&chunks());
    assert_eq!(end, chat::End::Whole);
    assert_eq!(
        out.content,
        vec![
            json!({"type": "thinking", "thinking": "the file holds it", "signature": chat::SIG}),
            json!({"type": "text", "text": "Reading it."}),
            json!({"type": "tool_use", "id": "call_a1", "name": "fs_read", "input": {"path": "hulls.txt"}}),
        ]
    );
    assert_eq!(out.stop_reason.as_deref(), Some("tool_use"));
    assert_eq!(
        (out.model.as_str(), out.message_id.as_deref()),
        ("gpt-oss-120b", Some("chatcmpl-7f"))
    );
    // The cached tokens are inside `prompt_tokens`: counted once, as reads.
    assert_eq!(
        (
            out.usage.input_tokens,
            out.usage.cache_read_input_tokens,
            out.usage.output_tokens
        ),
        (176, 1_024, 40)
    );
    assert_eq!(
        seen,
        [
            "think:the file ",
            "think:holds it",
            "text:Reading ",
            "text:it.",
            "call:call_a1:fs_read",
            "usage:176"
        ]
    );
    assert!(out.invalid_tool_inputs.is_empty());
}

#[test]
fn the_stop_reason_is_said_in_the_harnesss_own_words() {
    for (finish, calls, want) in [
        ("stop", false, "end_turn"),
        ("stop", true, "tool_use"),
        ("tool_calls", true, "tool_use"),
        ("length", false, "max_tokens"),
        ("content_filter", false, "refusal"),
        ("", false, "end_turn"),
    ] {
        assert_eq!(chat::stop_reason(finish, calls), want, "{finish} {calls}");
    }
}

/// A stream that ends without saying why is truncated: the client refuses it as the other arms do.
#[test]
fn a_stream_with_no_finish_is_not_whole() {
    let mut evs = chunks();
    evs.retain(|e| e["choices"][0]["finish_reason"].is_null());
    let (_, end, _) = run(&evs);
    assert_eq!(end, chat::End::Truncated);
}

/// A stream that says why it ended and never what it used is not a call that cost nothing: its cost is unknown
/// (the first review's finding). The answer's blocks are whole; the client refuses it as a stream error, whose
/// usage is unknown, so its reservation is held until it is reconciled.
#[test]
fn a_stream_with_no_usage_is_not_booked_at_zero() {
    let mut evs = chunks();
    evs.retain(|e| e.get("usage").is_none());
    let (out, end, _) = run(&evs);
    assert_eq!(end, chat::End::NoUsage);
    assert_eq!(out.content.len(), 3);
}

#[test]
fn an_error_inside_the_stream_is_a_failure_with_its_words() {
    let mut s = chat::Stream::default();
    let step = s.step(
        &json!({"error": {"message": "the queue is full", "type": "server_error"}}),
        &mut |_| {},
    );
    assert_eq!(step, chat::Step::Failed("the queue is full".into()));
}

/// The ids and names a session takes back to Claude: an id made of other characters is made safe, a missing id is
/// made from the response's, a name the model invented is marked so no tool answers to it, and arguments that do
/// not parse are recorded by id (the harness answers them with its INVALID_JSON words).
#[test]
fn ids_and_names_are_stored_as_anthropic_takes_them() {
    let call = |index: u64, id: Option<&str>, name: &str, args: &str| {
        let mut c = json!({"index": index, "function": {"name": name, "arguments": args}});
        if let Some(id) = id {
            c["id"] = json!(id);
        }
        json!({"id": "resp.9", "choices": [{"index": 0, "delta": {"tool_calls": [c]}}]})
    };
    let evs = [
        call(0, Some("fc.1:x"), "fs_read", "{}"),
        call(1, None, "browser.search", "{\"q\": \"tide tables\"}"),
        call(2, Some("call_3"), "fs_read", "{not json"),
        json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "tool_calls"}]}),
    ];
    let mut s = chat::Stream::default();
    for ev in &evs {
        s.step(ev, &mut |_| {});
    }
    let mut out = super::super::super::ModelResponse::default();
    assert_eq!(
        s.settle(&mut out),
        chat::End::NoUsage,
        "these chunks carry no usage"
    );
    let uses = super::super::super::tool_uses_in(&out.content);
    let ids: Vec<&str> = uses.iter().map(|u| u.id.as_str()).collect();
    let names: Vec<&str> = uses.iter().map(|u| u.name.as_str()).collect();
    assert_eq!(ids, ["fc_1_x", "call_resp_9_1", "call_3"]);
    assert_eq!(names, ["fs_read", "invalid_name_browser_search", "fs_read"]);
    let safe = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    };
    assert!(
        ids.iter().chain(names.iter()).all(|s| safe(s)),
        "{ids:?} {names:?}"
    );
    assert_eq!(
        out.invalid_tool_inputs.get("call_3").map(String::as_str),
        Some("{not json")
    );
    assert!(!out.invalid_tool_inputs.contains_key("fc_1_x"));
}

/// A name past Anthropic's 64 characters is marked and cut to them.
#[test]
fn a_long_name_is_marked_and_cut() {
    let long = "a".repeat(80);
    let stored = chat::tool_name(&long);
    assert!(
        stored.starts_with(chat::INVALID_NAME) && stored.len() == 64,
        "{stored}"
    );
    assert_eq!(chat::tool_name("fs_read"), "fs_read");
}

/// Both directions of a session that moves between the protocols. Out to Claude: what this arm stored, with its
/// thinking left out as the compiler leaves out any other provider's (`render.rs`), is text and calls whose ids and
/// names Anthropic takes, and no signature of this arm's. Back again: the calls and results Claude made go out here
/// with their ids unchanged, so each `tool` message answers its call.
#[test]
fn a_session_moves_between_claude_and_chat_both_ways() {
    let (out, _, _) = run(&chunks());
    let to_claude: Vec<Value> = (out.content.iter())
        // As `compiler::render::is_thinking` reads a block: the compiler leaves these out for another provider.
        .filter(|b| !matches!(b["type"].as_str(), Some("thinking" | "redacted_thinking")))
        .cloned()
        .collect();
    assert!(!to_claude.iter().any(|b| b.to_string().contains(chat::SIG)));
    for b in &to_claude {
        if b["type"] == "text" {
            assert!(
                !b["text"].as_str().unwrap().is_empty(),
                "an empty text block poisons the next call to Claude"
            );
        }
    }
    let req = ProviderRequest {
        messages: vec![
            json!({"role": "user", "content": [{"type": "text", "text": "read hulls"}]}),
            json!({"role": "assistant", "content": out.content}),
            json!({"role": "user", "content": [{"type": "tool_result", "tool_use_id": "call_a1", "content": "two"}]}),
            json!({"role": "assistant", "content": [{"type": "thinking", "thinking": "now", "signature": "Q2xhdWRl"},
                  {"type": "tool_use", "id": "toolu_02", "name": "fs_read", "input": {"path": "b"}}]}),
            json!({"role": "user", "content": [{"type": "tool_result", "tool_use_id": "toolu_02", "content": "one"}]}),
        ],
        ..ProviderRequest::simple("gpt-oss-120b", 64, "")
    };
    let m = chat::body(&req)["messages"].clone();
    let calls: Vec<&str> = (m.as_array().unwrap().iter())
        .flat_map(|x| x["tool_calls"].as_array().into_iter().flatten())
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    let answers: Vec<&str> = (m.as_array().unwrap().iter())
        .filter(|x| x["role"] == "tool")
        .map(|x| x["tool_call_id"].as_str().unwrap())
        .collect();
    assert_eq!(
        (calls.clone(), answers),
        (vec!["call_a1", "toolu_02"], vec!["call_a1", "toolu_02"])
    );
    assert!(
        !m.to_string().contains("Q2xhdWRl") && !m.to_string().contains(chat::SIG),
        "{m}"
    );
}

#[test]
fn the_rate_limit_headers_are_read_by_either_vendors_names() {
    let mut h = reqwest::header::HeaderMap::new();
    for (k, v) in [
        ("x-ratelimit-limit-requests-day", "14400"),
        ("x-ratelimit-remaining-requests-day", "14399"),
        ("x-ratelimit-limit-tokens-minute", "60000"),
        ("x-ratelimit-remaining-tokens-minute", "59000"),
        ("x-ratelimit-reset-tokens-minute", "33.2"),
    ] {
        h.insert(k, v.parse().unwrap());
    }
    let r = chat::rate_limit(&h);
    assert_eq!(
        (
            r.requests_limit,
            r.requests_remaining,
            r.tokens_limit,
            r.tokens_remaining
        ),
        (Some(14_400), Some(14_399), Some(60_000), Some(59_000))
    );
    assert_eq!(r.tokens_reset.as_deref(), Some("33.2"));
    h.insert("x-ratelimit-limit-tokens", "500000".parse().unwrap());
    assert_eq!(
        chat::rate_limit(&h).tokens_limit,
        Some(500_000),
        "OpenAI's own name, where sent, is read first"
    );
}

/// The error body Cerebras sends (its `message` at the top, not under `error`) is said in its own words.
#[test]
fn a_top_level_error_message_is_said() {
    let e = ProviderError::from_status(
        401,
        r#"{"message":"Wrong API Key","type":"invalid_request_error","param":"api_key","code":"wrong_api_key"}"#,
        &reqwest::header::HeaderMap::new(),
    );
    assert!(e.to_string().contains("Wrong API Key"), "{e}");
}

// ------------------------------------------------------------------ the client, over a loopback stand-in

/// A stand-in that reads one request and answers it with `body`'s chunks as an event stream; the request's head and
/// body come back on the channel.
async fn stand_in(chunks: Vec<Value>) -> (String, tokio::sync::oneshot::Receiver<(String, Value)>) {
    stand_in_lingering(chunks, std::time::Duration::ZERO).await
}

/// [`stand_in`], keeping the connection open for `linger` after its `[DONE]`, as a server may before it closes.
async fn stand_in_lingering(
    chunks: Vec<Value>,
    linger: std::time::Duration,
) -> (String, tokio::sync::oneshot::Receiver<(String, Value)>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let (tx, rx) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let (mut conn, _) = listener.accept().await.unwrap();
        let mut got = Vec::new();
        let mut buf = [0u8; 65536];
        let (head, body) = loop {
            let n = conn.read(&mut buf).await.unwrap();
            got.extend_from_slice(&buf[..n]);
            let Some(end) = got.windows(4).position(|w| w == b"\r\n\r\n") else {
                continue;
            };
            let head = String::from_utf8_lossy(&got[..end]).to_string();
            let len: usize = (head.lines())
                .find_map(|l| {
                    l.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .map(|n| n.trim().parse().unwrap())
                })
                .unwrap_or(0);
            if got.len() >= end + 4 + len {
                break (
                    head,
                    serde_json::from_slice::<Value>(&got[end + 4..end + 4 + len]).unwrap(),
                );
            }
        };
        let _ = tx.send((head, body));
        let mut out = String::from(
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n",
        );
        out.push_str("x-ratelimit-limit-tokens-minute: 60000\r\n\r\n");
        for c in chunks {
            out.push_str(&format!("data: {c}\n\n"));
        }
        out.push_str("data: [DONE]\n\n");
        conn.write_all(out.as_bytes()).await.unwrap();
        tokio::time::sleep(linger).await;
        let _ = conn.shutdown().await;
    });
    (base, rx)
}

fn client(base: &str) -> OpenAi {
    let board = SecretBoard::new(["cerebras_api_key".to_string()], Instant::now());
    board.hold("cerebras_api_key", Secret::new("csk-test-key".into()));
    let timeouts = Timeouts {
        connect_secs: 5,
        first_byte_secs: 5,
        stream_idle_secs: 5,
        total_secs: 10,
    };
    OpenAi::chat(base, board, "cerebras_api_key", timeouts).unwrap()
}

#[tokio::test]
async fn the_client_calls_the_chat_path_and_assembles_the_answer() {
    let (base, rx) = stand_in(chunks()).await;
    let c = client(&base);
    assert_eq!(c.name(), "openai_chat");
    let req = ProviderRequest::simple("gpt-oss-120b", 512, "read hulls");
    let out = c.stream_message(&req, &mut |_| {}).await.unwrap();
    let (head, body) = rx.await.unwrap();
    assert!(head.starts_with("POST /v1/chat/completions "), "{head}");
    assert!(
        head.to_ascii_lowercase()
            .contains("authorization: bearer csk-test-key"),
        "{head}"
    );
    assert_eq!(body["max_completion_tokens"], 512);
    assert_eq!(out.stop_reason.as_deref(), Some("tool_use"));
    assert_eq!(out.text, "Reading it.");
    assert_eq!(out.rate_limit.tokens_limit, Some(60_000));
    assert!(out.timing.first_token_ms.is_some() && out.timing.first_byte_ms.is_some());
    assert_eq!(out.content.len(), 3);
}

/// The call's time ends at the stream's own `[DONE]`, not at the connection's close (issue 133): a server that holds
/// the connection open after it would otherwise count its wait as the model's decoding and understate the rate.
#[tokio::test]
async fn the_calls_time_ends_at_done_not_at_the_connections_close() {
    let (base, _rx) = stand_in_lingering(chunks(), std::time::Duration::from_secs(3)).await;
    let t0 = Instant::now();
    let out = client(&base)
        .stream_message(
            &ProviderRequest::simple("gpt-oss-120b", 512, "read hulls"),
            &mut |_| {},
        )
        .await
        .unwrap();
    assert_eq!(out.text, "Reading it.");
    assert!(out.timing.total_ms < 2_000, "{:?}", out.timing);
    assert!(
        t0.elapsed().as_millis() < 2_000,
        "the call waited for the close"
    );
    assert!(out
        .timing
        .first_token_ms
        .is_some_and(|ft| ft <= out.timing.total_ms));
}

#[tokio::test]
async fn the_client_refuses_a_stream_that_never_finished() {
    let mut cut = chunks();
    cut.truncate(5);
    let (base, _rx) = stand_in(cut).await;
    let e = client(&base)
        .stream_message(
            &ProviderRequest::simple("gpt-oss-120b", 64, "hi"),
            &mut |_| {},
        )
        .await
        .unwrap_err();
    assert!(
        matches!(
            e.downcast_ref::<ProviderError>(),
            Some(ProviderError::Truncated { .. })
        ),
        "{e:#}"
    );
}

#[tokio::test]
async fn the_client_refuses_a_stream_with_no_usage_as_one_whose_cost_is_unknown() {
    let mut cut = chunks();
    cut.retain(|e| e.get("usage").is_none());
    let (base, _rx) = stand_in(cut).await;
    let e = client(&base)
        .stream_message(
            &ProviderRequest::simple("gpt-oss-120b", 64, "hi"),
            &mut |_| {},
        )
        .await
        .unwrap_err();
    let p = e.downcast_ref::<ProviderError>().expect("a provider error");
    assert!(p.usage_unknown(), "{p:?}");
    assert!(
        matches!(p, ProviderError::Stream { kind, .. } if kind == "no_usage"),
        "{p:?}"
    );
}
