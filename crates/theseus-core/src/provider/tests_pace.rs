//! A call's writing window, read from a real stream (issue 133, build 260): a loopback stand-in sends its events with
//! the pauses a provider's stream has, and the call's `timing.window` says what a rate may be made from. The shapes are
//! the ones measured on 2026-12-18: Claude's thinking (its block starts with the headers, its summary and the first
//! text arrive in one burst when it ends, then the text is paced), a reply a server held whole, and a Chat Completions
//! host's paced pieces, with and without its reasoning and its `[DONE]`.

use std::time::{Duration, Instant};

use theseus_protocol::Decode;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::openai::OpenAi;
use super::{Anthropic, ModelResponse, Provider, ProviderRequest, Timeouts};
use crate::secrets::{Secret, SecretBoard};

/// A stand-in that answers one request with an event stream written in parts, each after its pause (ms). The head
/// goes with the first part, so a part written at once with it arrives with the headers.
async fn timed(parts: Vec<(u64, String)>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let Ok((mut conn, _)) = listener.accept().await else {
            return;
        };
        conn.set_nodelay(true).unwrap();
        let mut buf = [0u8; 65536];
        let mut got = Vec::new();
        loop {
            let n = conn.read(&mut buf).await.unwrap();
            got.extend_from_slice(&buf[..n]);
            let Some(end) = got.windows(4).position(|w| w == b"\r\n\r\n") else {
                continue;
            };
            let head = String::from_utf8_lossy(&got[..end]).to_ascii_lowercase();
            let len: usize = (head.lines())
                .find_map(|l| {
                    l.strip_prefix("content-length:")
                        .map(|n| n.trim().parse().unwrap())
                })
                .unwrap_or(0);
            if got.len() >= end + 4 + len {
                break;
            }
        }
        let mut head = String::from(
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n",
        );
        for (pause, part) in parts {
            tokio::time::sleep(Duration::from_millis(pause)).await;
            let bytes = std::mem::take(&mut head) + &part;
            conn.write_all(bytes.as_bytes()).await.unwrap();
            conn.flush().await.unwrap();
        }
        let _ = conn.shutdown().await;
    });
    base
}

/// SSE `data:` lines for the parts.
fn sse(events: &[&str]) -> String {
    events.iter().map(|e| format!("data: {e}\n\n")).collect()
}

fn board() -> std::sync::Arc<SecretBoard> {
    let board = SecretBoard::new(["k".to_string()], Instant::now());
    board.hold("k", Secret::new("sk-test-key".into()));
    board
}

async fn claude(parts: Vec<(u64, String)>) -> ModelResponse {
    let base = timed(parts).await;
    let client = Anthropic::new(&base, board(), "k", Timeouts::default()).unwrap();
    let req = ProviderRequest::simple("claude-sonnet-5-5", 2_000, "a ferry timetable");
    client.stream_message(&req, &mut |_| {}).await.unwrap()
}

const START: &str = r#"{"type":"message_start","message":{"model":"claude-sonnet-5-5","usage":{"input_tokens":71}}}"#;
const THINKING: &str =
    r#"{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}"#;
const TEXT: &str =
    r#"{"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}"#;

fn text(t: &str) -> String {
    format!(
        r#"{{"type":"content_block_delta","index":1,"delta":{{"type":"text_delta","text":"{t}"}}}}"#
    )
}

fn end(output_tokens: u64) -> String {
    sse(&[
        r#"{"type":"content_block_stop","index":1}"#,
        &format!(
            r#"{{"type":"message_delta","delta":{{"stop_reason":"end_turn"}},"usage":{{"output_tokens":{output_tokens}}}}}"#
        ),
        r#"{"type":"message_stop"}"#,
    ])
}

/// The thinking's summary and the first text arrive in one burst when the thinking ends, then the text is paced.
/// Timed from the first delta (builds 257 to 259), the hidden thinking's tokens fell outside the window and the rate
/// read several times too high; the window runs from the thinking block's start, so every token is in it.
#[tokio::test]
async fn a_claude_stream_with_thinking_is_timed_from_its_first_block() {
    let burst = sse(&[
        r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"Count the departures."}}"#,
        r#"{"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"c2ln"}}"#,
        r#"{"type":"content_block_stop","index":0}"#,
        TEXT,
        &text("There are "),
        &text("twenty-nine "),
    ]);
    let out = claude(vec![
        (0, sse(&[START, THINKING])),
        (300, burst),
        (60, sse(&[&text("ferries; ")])),
        (60, sse(&[&text("the last ")])),
        (60, sse(&[&text("at 22:26.")])),
        (5, end(240)),
    ])
    .await;
    let w = out.timing.window.expect("a window");
    assert!(w.ended && !w.hidden && w.supports(), "{w:?}");
    assert_eq!(
        (w.pieces, w.first),
        (6, 0),
        "the signature is no piece: {w:?}"
    );
    assert!(w.ms() >= 480, "{w:?}");
    let mut d = Decode::default();
    out.add_decode(&mut d);
    assert_eq!(d.written_tokens, Some(240));
    // From the first delta to the end, the old window held a third of the time.
    let old_ms = out.timing.total_ms - out.timing.first_token_ms.unwrap();
    assert!(old_ms * 2 < w.ms(), "old {old_ms} ms, window {w:?}");
}

/// A reply the server held whole: the headers come with every event and the end (the owner's ledger, 2026-12-18
/// 20:55: 680 tokens in 5 ms, which read as 136,000 tok/s). One burst: no rate.
#[tokio::test]
async fn a_reply_held_whole_is_one_burst_and_says_no_rate() {
    let mut all = sse(&[START, TEXT]);
    for w in ["One ", "burst ", "of ", "a ", "reply."] {
        all += &sse(&[&text(w)]);
    }
    all += &end(680);
    let out = claude(vec![(250, all)]).await;
    let w = out.timing.window.expect("a window");
    assert!(w.ended && w.pieces == w.first && !w.supports(), "{w:?}");
    let mut d = Decode::default();
    out.add_decode(&mut d);
    assert_eq!(d, Decode::default());
}

fn chat_piece(delta: &str) -> String {
    sse(&[&format!(
        r#"{{"id":"chatcmpl-9","choices":[{{"index":0,"delta":{delta}}}]}}"#
    )])
}

fn chat_end(reasoning_tokens: u64, done: bool) -> String {
    let mut s = sse(&[
        r#"{"id":"chatcmpl-9","choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}"#,
        &format!(
            r#"{{"id":"chatcmpl-9","choices":[],"usage":{{"prompt_tokens":90,"completion_tokens":60,"completion_tokens_details":{{"reasoning_tokens":{reasoning_tokens}}}}}}}"#
        ),
    ]);
    if done {
        s += "data: [DONE]\n\n";
    }
    s
}

async fn chat(parts: Vec<(u64, String)>) -> ModelResponse {
    let base = timed(parts).await;
    let timeouts = Timeouts {
        connect_secs: 5,
        first_byte_secs: 5,
        stream_idle_secs: 5,
        total_secs: 10,
    };
    let c = OpenAi::chat(&format!("{base}/v1"), board(), "k", timeouts).unwrap();
    let req = ProviderRequest::simple("gpt-oss-120b", 512, "thanks");
    c.stream_message(&req, &mut |_| {}).await.unwrap()
}

/// A Chat Completions host's paced pieces (gpt-oss-120b's, a few ms apart): the window opens at the first piece and
/// takes its share of the tokens off. Without its `[DONE]`, or with reasoning it was billed for and never streamed,
/// the same stream says no rate.
#[tokio::test]
async fn a_chat_stream_needs_its_done_and_its_reasoning_to_carry_a_rate() {
    let paced = |reasoning: bool, reasoning_tokens: u64, done: bool| {
        let first = match reasoning {
            true => r#"{"reasoning":"a thanks"}"#,
            false => r#"{"content":"You're "}"#,
        };
        vec![
            (0, String::new()),
            (40, chat_piece(first)),
            (30, chat_piece(r#"{"content":"very "}"#)),
            (30, chat_piece(r#"{"content":"welcome."}"#)),
            (5, chat_end(reasoning_tokens, done)),
        ]
    };
    let out = chat(paced(true, 20, true)).await;
    let w = out.timing.window.expect("a window");
    assert!(w.supports() && (w.pieces, w.first) == (3, 1), "{w:?}");
    let mut d = Decode::default();
    out.add_decode(&mut d);
    assert_eq!(d.written_tokens, Some(40));

    let undone = chat(paced(true, 20, false)).await.timing.window.unwrap();
    assert!(!undone.ended && !undone.supports(), "{undone:?}");
    let hidden = chat(paced(false, 20, true)).await.timing.window.unwrap();
    assert!(hidden.hidden && !hidden.supports(), "{hidden:?}");
    let plain = chat(paced(false, 0, true)).await.timing.window.unwrap();
    assert!(plain.supports(), "{plain:?}");
}
