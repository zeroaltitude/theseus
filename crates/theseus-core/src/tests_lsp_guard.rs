//! The machine's floor for every server (issue 142, line 2; `lsp::guard`): a reading under
//! `[lsp] min_available_mb` stops the largest server with one plain line, in its `lsp.stopped`
//! row and on the next result on its root; no heavy server starts under it; a server that died
//! at its own `memory_mb` says so. Over the fake, in this process, with the reading injected.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use theseus_tools::ToolCtx;

use crate::ledger::LedgerRow;
use crate::lsp::Board;
use crate::tests_lsp::{lsp_config, project, InProcess};
use crate::Config;

struct Rig {
    _dir: tempfile::TempDir,
    work: std::path::PathBuf,
    board: Arc<Board>,
    spawner: Arc<InProcess>,
    rows: Arc<Mutex<Vec<LedgerRow>>>,
    /// The machine's available MiB, as the board reads it.
    available: Arc<AtomicU64>,
}

fn rig(floor: u64) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let work = project(dir.path());
    let mut cfg = Config::example();
    lsp_config(&mut cfg, 10.0);
    cfg.lsp.min_available_mb = floor;
    let board = Board::new(&cfg.lsp, vec![work.clone()], vec![], dir.path());
    let spawner = Arc::new(InProcess::default());
    board.set_spawner(spawner.clone());
    let rows: Arc<Mutex<Vec<LedgerRow>>> = Arc::default();
    let r = rows.clone();
    board.set_ledger(Arc::new(move |row| r.lock().unwrap().push(row)));
    let available = Arc::new(AtomicU64::new(20_000));
    let a = available.clone();
    board.set_meminfo(
        Arc::new(move || Some(a.load(Ordering::SeqCst))),
        Duration::from_millis(50),
    );
    Rig {
        _dir: dir,
        work,
        board,
        spawner,
        rows,
        available,
    }
}

impl Rig {
    async fn hover(&self, file: &Path) -> Result<String, String> {
        let t = self
            .board
            .tools()
            .into_iter()
            .find(|t| t.name() == "lsp.hover")
            .unwrap();
        let input = json!({"path": file, "line": 1, "symbol": "total"});
        let ctx = ToolCtx::for_tests(&self.work);
        t.plan(&input, &ctx)?;
        t.run_async(&input, &ctx)
            .await
            .map(|(o, _)| o.text)
            .map_err(|f| f.message)
    }

    fn rows(&self, kind: &str) -> Vec<Value> {
        self.rows
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.kind == kind)
            .map(|r| r.data.clone())
            .collect()
    }

    fn stopped(&self) -> Vec<Value> {
        self.rows("lsp.stopped")
    }
}

/// Under the floor the server is stopped with its plain line, in its row and on the next result
/// on its root (once); no heavy server starts while the machine stays under it; once the
/// machine has memory again, the next call starts it.
#[tokio::test]
async fn a_reading_under_the_floor_stops_the_largest_server_with_a_plain_line() {
    let r = rig(4096);
    let a = r.work.join("a.fake");
    r.hover(&a).await.unwrap();
    assert_eq!(r.board.up().len(), 1);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(r.board.up().len(), 1, "above the floor it stays");
    r.available.store(3000, Ordering::SeqCst);
    for _ in 0..100 {
        if r.board.up().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(r.board.up().is_empty(), "under the floor it is stopped");
    let line = format!(
        "fake on {} was stopped: the machine had 3000 MB available, under [lsp] \
         min_available_mb = 4096",
        r.work.display()
    );
    let rows = r.stopped();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["why"], "memory");
    assert_eq!(rows[0]["said"], line.as_str());
    // A heavy server does not start while the machine is under the floor.
    let refused = r.hover(&a).await.unwrap_err();
    assert!(
        refused.contains("was not started: the machine had 3000 MB available, under [lsp] min_available_mb = 4096"),
        "{refused}"
    );
    assert!(r.board.up().is_empty());
    // The next result on the root says the stop, once.
    let meta = json!({"path": a});
    let ctx = ToolCtx::for_tests(&r.work);
    let said = r
        .board
        .attach("s1", "c1", "lsp.hover", true, &meta, &ctx)
        .await
        .expect("the stop is said");
    assert!(said.text.contains(&format!("[{line}]")), "{}", said.text);
    assert_eq!(said.meta["stopped"][0], line.as_str());
    let again = r
        .board
        .attach("s1", "c2", "lsp.hover", true, &meta, &ctx)
        .await;
    assert!(again.is_none(), "once: {again:?}");
    // Memory back: the next call starts it again.
    r.available.store(9000, Ordering::SeqCst);
    r.hover(&a).await.unwrap();
    assert_eq!(r.board.up().len(), 1);
}

/// `min_available_mb = 0` turns the guard off: nothing is stopped, whatever the reading.
#[tokio::test]
async fn a_floor_of_zero_stops_nothing() {
    let r = rig(0);
    r.available.store(10, Ordering::SeqCst);
    r.hover(&r.work.join("a.fake")).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(r.board.up().len(), 1);
    assert!(r.stopped().is_empty());
}

/// A server that ended with Rust's allocation failure at the tail of its log reached its own
/// `[lsp] memory_mb` (RLIMIT_DATA): its `lsp.failed` and the next result on its root say so in
/// a plain line, not a bare crash.
#[tokio::test]
async fn a_server_ended_by_its_own_memory_cap_says_so_in_a_plain_line() {
    use sha2::Digest;
    let r = rig(4096);
    *r.spawner.cfg.lock().unwrap() = Some(theseus_lsp::fake::Config {
        crash_after: Some(1),
        ..Default::default()
    });
    let hash = hex::encode(&sha2::Sha256::digest(r.work.as_os_str().as_encoded_bytes())[..6]);
    let logs = r._dir.path().join("lsp");
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::write(
        logs.join(format!("fake-{hash}.log")),
        "loading\nmemory allocation of 1073741824 bytes failed\n",
    )
    .unwrap();
    let a = r.work.join("a.fake");
    r.hover(&a).await.unwrap_err();
    let line = format!(
        "fake on {} was stopped: it reached its memory cap, [lsp] memory_mb = 12288",
        r.work.display()
    );
    let failed = r.rows("lsp.failed");
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert_eq!(failed[0]["why"], line.as_str());
    let ctx = ToolCtx::for_tests(&r.work);
    let said = r
        .board
        .attach("s1", "c1", "fs.edit", true, &json!({"path": a}), &ctx)
        .await
        .expect("the stop is said");
    assert!(said.text.contains(&format!("[{line}]")), "{}", said.text);
}
