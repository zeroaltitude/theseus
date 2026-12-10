//! A stream that breaks mid-body says why. reqwest words every body failure
//! "error decoding response body" and keeps the cause in its sources; the
//! ledger's `provider.error:stream:anthropic` rows carried that one phrase
//! and nothing to tell a reset from a short body.

use std::time::Instant;

use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::{error_chain, Anthropic, Provider, ProviderError, ProviderRequest, Timeouts};
use crate::secrets::{Secret, SecretBoard};

#[derive(Debug)]
struct Outer(Inner);
#[derive(Debug)]
struct Inner;
impl std::fmt::Display for Outer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "error decoding response body")
    }
}
impl std::fmt::Display for Inner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "connection reset by peer")
    }
}
impl std::error::Error for Inner {}
impl std::error::Error for Outer {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

#[test]
fn the_chain_holds_each_source_once() {
    assert_eq!(
        error_chain(&Outer(Inner)),
        "error decoding response body: connection reset by peer"
    );
    assert_eq!(error_chain(&Inner), "connection reset by peer");
}

/// A server that promises a long body, sends the stream's head, and closes.
async fn short_body_server() -> String {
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
        let start = concat!(
            "event: message_start\n",
            r#"data: {"type":"message_start","message":{"model":"claude-x","usage":{"input_tokens":1}}}"#,
            "\n\n",
        );
        let ok = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: 100000\r\nconnection: close\r\n\r\n";
        let _ = conn.write_all(format!("{ok}{start}").as_bytes()).await;
        let _ = conn.shutdown().await;
    });
    base
}

#[tokio::test]
async fn a_body_that_ends_short_names_what_broke_it() {
    let base = short_body_server().await;
    let board = SecretBoard::new(["k".to_string()], Instant::now());
    board.hold("k", Secret::new("sk-test-key".into()));
    let client = Anthropic::new(&base, board, "k", Timeouts::default()).unwrap();
    let req = ProviderRequest::simple("claude-sonnet-5-5", 64, "hello");
    let e = client.stream_message(&req, &mut |_| {}).await.unwrap_err();
    let Some(ProviderError::Stream { kind, message }) = e.downcast_ref::<ProviderError>() else {
        panic!("not a stream error: {e:#}");
    };
    assert_eq!(kind, "transport");
    let cause = message.strip_prefix("reading stream: ").unwrap();
    assert!(
        cause.len() > "error decoding response body".len() && cause.contains(": "),
        "the cause is one phrase for every break: {message}"
    );
}
