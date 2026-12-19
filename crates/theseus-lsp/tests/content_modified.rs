//! A server that answers "content modified" (-32801) while it takes in a
//! change, as rust-analyzer does: navigation asks again and gets the answer.

use std::path::Path;
use std::time::Duration;

use theseus_lsp::fake::{Config, Fake};
use theseus_lsp::{locate, Client, Error, Options, Server};

async fn client(cfg: Config, root: &Path) -> Client {
    let (ours, theirs) = tokio::io::duplex(1 << 20);
    let (cr, cw) = tokio::io::split(ours);
    let (sr, sw) = tokio::io::split(theirs);
    tokio::spawn(Fake::serve(cfg, sr, sw));
    let mut opts = Options::new(root);
    opts.request_timeout = Duration::from_secs(10);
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
