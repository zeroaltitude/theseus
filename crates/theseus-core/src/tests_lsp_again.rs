//! A server that was not there is asked for again (its service stopped and later started), without a restart of the
//! daemon: from memory within a minute, so a missing service costs one try and not one a call.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;
use theseus_lsp::fake::Config as FakeConfig;
use theseus_tools::{Tool, ToolCtx};

use crate::ledger::LedgerRow;
use crate::lsp::Board;
use crate::tests_lsp::{project, InProcess};
use crate::Config;

/// Time moved on by `by`, then running again, so no bound of the connection's own is skipped over.
async fn later(by: Duration) {
    tokio::time::pause();
    tokio::time::advance(by).await;
    tokio::time::resume();
}

#[tokio::test]
async fn a_server_started_after_it_was_missed_is_used_without_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let work = project(dir.path());
    let mut cfg = Config::example();
    cfg.lsp = toml::from_str(&format!(
        "enabled = true\n[servers.fake]\nextensions = [\"fake\"]\nroot = {:?}\nconnect = \"/nowhere/a.sock\"\n",
        work.display().to_string()
    ))
    .unwrap();
    let board = Board::new(&cfg.lsp, vec![]);
    let spawner = Arc::new(InProcess::default());
    *spawner.cfg.lock().unwrap() = Some(FakeConfig::default());
    board.set_dial(spawner.clone());
    let rows: Arc<Mutex<Vec<LedgerRow>>> = Arc::default();
    let kept = rows.clone();
    board.set_ledger(Arc::new(move |row| kept.lock().unwrap().push(row)));
    let failed = || {
        rows.lock()
            .unwrap()
            .iter()
            .filter(|r| r.kind == "lsp.failed")
            .count()
    };
    let symbols: Arc<dyn Tool> = board
        .tools()
        .into_iter()
        .find(|t| t.name() == "lsp.symbols")
        .unwrap();
    let ctx = ToolCtx::for_tests(&work);
    let input = json!({"path": work.join("a.fake")});
    let call = || async {
        symbols.plan(&input, &ctx)?;
        symbols
            .run_async(&input, &ctx)
            .await
            .map(|(o, _)| o.text)
            .map_err(|f| f.message)
    };

    spawner.down.store(true, Ordering::SeqCst);
    let first = call().await.unwrap_err();
    let since = board.health()[0].since_ms;

    // Still stopped a while later: asked once more, told the same, recorded once, absent since the first time.
    later(Duration::from_secs(120)).await;
    assert_eq!(call().await.unwrap_err(), first);
    assert_eq!(spawner.count(), 2, "asked again");
    assert_eq!(failed(), 1);
    assert_eq!(board.health()[0].since_ms, since);

    // Started: within the minute the answer is still from memory, and after it the server is used.
    spawner.down.store(false, Ordering::SeqCst);
    assert_eq!(call().await.unwrap_err(), first);
    assert_eq!(spawner.count(), 2, "from memory");
    later(Duration::from_secs(120)).await;
    let got = call().await;
    assert!(got.is_ok(), "{got:?}");
    assert_eq!(board.health()[0].state, "ready");
}
