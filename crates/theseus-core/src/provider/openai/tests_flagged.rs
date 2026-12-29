//! A safety filter's refusal inside a 200 stream is about what was sent, so
//! it is not a broken stream: the same call would be refused again.

use std::time::Instant;

use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::{OpenAi, Provider, ProviderError, ProviderRequest, Timeouts};
use crate::secrets::{Secret, SecretBoard};

/// A server that answers one call with a stream of the one event.
async fn one_event(event: Value) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let Ok((mut conn, _)) = listener.accept().await else {
            return;
        };
        let mut buf = [0u8; 65536];
        let mut head = Vec::new();
        while !head.windows(4).any(|w| w == b"\r\n\r\n") {
            match conn.read(&mut buf).await {
                Ok(0) | Err(_) => return,
                Ok(n) => head.extend_from_slice(&buf[..n]),
            }
        }
        // The request's body may still be on its way; drain what is ready.
        let _ =
            tokio::time::timeout(std::time::Duration::from_millis(200), conn.read(&mut buf)).await;
        let answer = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\ndata: {event}\n\n"
        );
        let _ = conn.write_all(answer.as_bytes()).await;
        let _ = conn.shutdown().await;
    });
    base
}

async fn error_of(event: Value, chat: bool) -> ProviderError {
    let base = one_event(event).await;
    let board = SecretBoard::new(["k".to_string()], Instant::now());
    board.hold("k", Secret::new("sk-test-key".into()));
    let make = if chat { OpenAi::chat } else { OpenAi::new };
    let client = make(&base, board, "k", Timeouts::default()).unwrap();
    let req = ProviderRequest::simple("gpt-lighthouse", 64, "hello");
    let e = client.stream_message(&req, &mut |_| {}).await.unwrap_err();
    e.downcast_ref::<ProviderError>().expect("classed").clone()
}

fn failed(error: Value) -> Value {
    json!({"type": "response.failed", "response": {"error": error}})
}

#[tokio::test]
async fn a_safety_refusal_is_not_retried_as_a_broken_stream() {
    let words = "This content was flagged for possible risk.";
    for (event, chat) in [
        (
            failed(json!({"code": "cyber_policy", "message": "no"})),
            false,
        ),
        (failed(json!({"message": words})), false),
        (
            json!({"error": {"code": "content_policy_violation", "message": "no"}}),
            true,
        ),
    ] {
        let e = error_of(event.clone(), chat).await;
        assert_eq!(e.class(), "flagged", "{event}");
        assert!(!e.is_transient(), "{event}");
        // Whether the refused call was billed is not said: it stays held.
        assert!(e.usage_unknown(), "{event}");
    }
}

#[tokio::test]
async fn any_other_failed_response_is_still_a_stream_error() {
    let event = failed(json!({"code": "server_error", "message": "the queue is full"}));
    let e = error_of(event, false).await;
    assert_eq!(e.class(), "stream");
    assert!(e.is_transient());
}
