//! A failure told inside a 200 stream is the stream's, and passes with time, or it is the provider's policy declining what
//! was sent, and the same request would be declined again. To a caller that is no turn, either is a call that failed: the
//! provider's words are never a model's answer.

use std::time::Instant;

use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::super::{Provider, ProviderError, ProviderRequest, Timeouts};
use super::OpenAi;
use crate::secrets::{Secret, SecretBoard};

/// A made-up reason that does not say it is a policy's: only its code does.
const NO: &str = "No answers about harbour gates.";

/// A stand-in that reads one whole request and answers it with a stream of `event` alone.
async fn stand_in(event: &Value) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let answer = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\ndata: {event}\n\n"
    );
    tokio::spawn(async move {
        let (mut conn, _) = listener.accept().await.unwrap();
        let mut got = Vec::new();
        let mut buf = [0u8; 65536];
        loop {
            let n = conn.read(&mut buf).await.unwrap();
            got.extend_from_slice(&buf[..n]);
            let Some(end) = got.windows(4).position(|w| w == b"\r\n\r\n") else {
                continue;
            };
            let head = String::from_utf8_lossy(&got[..end]).to_ascii_lowercase();
            let len: usize = head
                .lines()
                .find_map(|l| l.strip_prefix("content-length:"))
                .map_or(0, |n| n.trim().parse().unwrap());
            if got.len() >= end + 4 + len {
                break;
            }
        }
        conn.write_all(answer.as_bytes()).await.unwrap();
        let _ = conn.shutdown().await;
    });
    base
}

/// The error a call ends with when `event` is all its stream says, on Chat Completions or on the Responses API.
async fn error_of(event: &Value, chat: bool) -> ProviderError {
    let base = stand_in(event).await;
    let board = SecretBoard::new(["k".to_string()], Instant::now());
    board.hold("k", Secret::new("sk-test-key".into()));
    let make = if chat { OpenAi::chat } else { OpenAi::new };
    let client = make(&base, board, "k", Timeouts::default()).unwrap();
    let req = ProviderRequest::simple("gpt-harbour", 64, "is the gate locked?");
    let answered = client.stream_message(&req, &mut |_| {}).await;
    let e = answered.expect_err("a declined or failed call has no answer");
    e.downcast_ref::<ProviderError>().expect("classed").clone()
}

/// A failed response, as the Responses API's stream ends with one.
fn failed(error: Value) -> Value {
    json!({"type": "response.failed", "response": {"status": "failed", "error": error}})
}

/// The Responses API's `error` event, whose code and words are at its top.
fn error_event(code: &str, message: &str) -> Value {
    json!({"type": "error", "code": code, "message": message, "param": null, "sequence_number": 3})
}

#[tokio::test]
async fn a_policys_decline_is_not_a_stream_that_broke() {
    let (was, been) = ("The tide table was flagged.", "Your map has been flagged.");
    for (event, chat, words) in [
        (
            failed(json!({"code": "cyber_policy", "message": NO})),
            false,
            NO,
        ),
        (
            failed(json!({"code": "bio_policy", "message": NO})),
            false,
            NO,
        ),
        (
            failed(json!({"code": "misalignment_policy_violation", "message": NO})),
            false,
            NO,
        ),
        // Its words alone, with no code and with one that has two meanings.
        (failed(json!({"message": was})), false, was),
        (
            failed(json!({"code": "invalid_prompt", "message": been})),
            false,
            been,
        ),
        (error_event("cyber_policy", NO), false, NO),
        (
            json!({"error": {"code": "cyber_policy", "message": NO}}),
            true,
            NO,
        ),
    ] {
        let e = error_of(&event, chat).await;
        assert_eq!(e.class(), "declined", "{event}");
        assert!(!e.is_transient(), "{event}");
        // The provider does not say whether a declined call is billed.
        assert!(e.usage_unknown(), "{event}");
        assert!(e.to_string().contains(words), "{event}: {e}");
    }
}

#[tokio::test]
async fn any_other_failure_is_still_the_streams_and_keeps_its_words() {
    let busy = "the model is overloaded";
    for (event, chat, words) in [
        (
            failed(json!({"code": "server_error", "message": busy})),
            false,
            busy,
        ),
        (
            failed(json!({"code": "invalid_prompt", "message": "the input is empty"})),
            false,
            "the input is empty",
        ),
        (error_event("server_error", busy), false, busy),
        (
            json!({"error": {"code": "server_error", "message": busy}}),
            true,
            busy,
        ),
    ] {
        let e = error_of(&event, chat).await;
        assert_eq!(e.class(), "stream", "{event}");
        assert!(e.is_transient(), "{event}");
        assert!(e.to_string().contains(words), "{event}: {e}");
    }
}
