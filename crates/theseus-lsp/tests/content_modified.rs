//! A server that answers "content modified" (-32801) while it takes in a
//! change, as rust-analyzer does: navigation asks again and gets the answer.

use std::path::Path;
use std::time::Duration;

use theseus_lsp::fake::{Config, Fake};
use theseus_lsp::{locate, Client, Error, Options, Server};

async fn client(cfg: Config, root: &Path) -> Client {
    client_within(cfg, root, Duration::from_secs(10)).await
}

/// The client with `limit` as its request timeout.
async fn client_within(cfg: Config, root: &Path, limit: Duration) -> Client {
    let (ours, theirs) = tokio::io::duplex(1 << 20);
    let (cr, cw) = tokio::io::split(ours);
    let (sr, sw) = tokio::io::split(theirs);
    tokio::spawn(Fake::serve(cfg, sr, sw));
    let mut opts = Options::new(root);
    opts.request_timeout = limit;
    Client::start(Server::pipes(cr, cw), opts)
        .await
        .expect("the fake starts")
        .0
}

#[tokio::test]
async fn references_asked_again_after_content_modified() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.fake");
    let text = "def total\nlet x = total\n";
    std::fs::write(&a, text).unwrap();
    let cfg = Config {
        content_modified: 2,
        ..Config::default()
    };
    let c = client(cfg, dir.path()).await;
    let pos = locate(text, 2, "total", None).unwrap();
    let refs = c.references(&a, pos, true).await.unwrap();
    assert_eq!(refs.len(), 2, "{refs:?}");
    let hover = c.hover(&a, pos).await.unwrap();
    assert!(hover.is_some());
}

#[tokio::test]
async fn a_server_that_stays_modified_is_given_up_on() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.fake");
    let text = "def total\nlet x = total\n";
    std::fs::write(&a, text).unwrap();
    let cfg = Config {
        content_modified: u32::MAX,
        ..Config::default()
    };
    let c = client(cfg, dir.path()).await;
    let pos = locate(text, 2, "total", None).unwrap();
    let e = c.references(&a, pos, true).await.unwrap_err();
    assert!(matches!(e, Error::Rpc { code: -32801, .. }), "{e:?}");
}

/// The tries and their waits stay inside the request's own limit (issue 140): with 250 ms, the
/// second wait (200 ms) would pass it, so the server's error is given then, not after the
/// four waits' second.
#[tokio::test]
async fn asking_again_stays_inside_the_requests_own_limit() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.fake");
    let text = "def total\nlet x = total\n";
    std::fs::write(&a, text).unwrap();
    let cfg = Config {
        content_modified: u32::MAX,
        ..Config::default()
    };
    let c = client_within(cfg, dir.path(), Duration::from_millis(250)).await;
    let pos = locate(text, 2, "total", None).unwrap();
    let t0 = std::time::Instant::now();
    let e = c.references(&a, pos, true).await.unwrap_err();
    let took = t0.elapsed();
    assert!(matches!(e, Error::Rpc { code: -32801, .. }), "{e:?}");
    assert!(took < Duration::from_millis(250), "{took:?}");
}

/// A file's symbols and the workspace's are asked again too.
#[tokio::test]
async fn symbols_are_asked_again_after_content_modified() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.fake");
    std::fs::write(&a, "def total\nlet x = total\n").unwrap();
    let cfg = Config {
        content_modified: 2,
        ..Config::default()
    };
    let c = client(cfg, dir.path()).await;
    let outline = c.document_symbols(&a).await.unwrap();
    assert!(format!("{outline:?}").contains("total"), "{outline:?}");
    let cfg = Config {
        content_modified: 2,
        ..Config::default()
    };
    let c = client(cfg, dir.path()).await;
    let found = c.workspace_symbols("tot").await.unwrap();
    assert!(!found.is_empty());
}
