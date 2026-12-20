//! Servers that start and stay usable (build 263, item 1), against
//! theseus-lsp's fake served in this process: a timeout cancels the request
//! and keeps a server that answers a probe, three in a row stop it, a hung
//! server is stopped at its first; a start past `[lsp] max_servers` stops
//! the least recently used idle server (`lru`); a loading server's answers
//! say so; and a cold server's first edit says it is starting, its
//! diagnostics following on a later result, a cold start past the warm
//! bound too. Issue 140: a light server beside a heavy one, each counted
//! under its own cap; three code tools at once on a server answering
//! "content modified".

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use theseus_lsp::fake::{Config as FakeConfig, Diagnostics};
use theseus_tools::{Tool, ToolCtx};

use crate::ledger::LedgerRow;
use crate::lsp::{Board, LOADING};
use crate::tests_lsp::{project, InProcess};
use crate::Config;

struct Rig {
    _dir: tempfile::TempDir,
    work: PathBuf,
    board: Arc<Board>,
    spawner: Arc<InProcess>,
    rows: Arc<Mutex<Vec<LedgerRow>>>,
}

fn rig(fake: FakeConfig, tweak: &str) -> Rig {
    rig_as("fake", fake, tweak)
}

/// The fake as the server `name`: as `rust-analyzer` it takes that preset's
/// options (readiness is its status's `quiescent`).
fn rig_as(name: &str, fake: FakeConfig, tweak: &str) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let work = project(dir.path());
    let mut cfg = Config::example();
    let extra: crate::config::LspConfig = toml::from_str(&format!(
        "enabled = true\n{tweak}\n[servers.{name}]\ncommand = [\"theseus-lsp-fake\"]\nextensions = [\"fake\"]\nroots = [\"fake.toml\"]\nstart_on_edit = true\n"
    ))
    .unwrap();
    cfg.lsp = extra;
    let board = Board::new(&cfg.lsp, vec![work.clone()], vec![], dir.path());
    let spawner = Arc::new(InProcess::default());
    *spawner.cfg.lock().unwrap() = Some(fake);
    board.set_spawner(spawner.clone());
    let rows: Arc<Mutex<Vec<LedgerRow>>> = Arc::default();
    let r = rows.clone();
    board.set_ledger(Arc::new(move |row| r.lock().unwrap().push(row)));
    Rig {
        _dir: dir,
        work,
        board,
        spawner,
        rows,
    }
}

impl Rig {
    fn tool(&self, name: &str) -> Arc<dyn Tool> {
        self.board
            .tools()
            .into_iter()
            .find(|t| t.name() == name)
            .unwrap()
    }

    fn ctx(&self) -> ToolCtx {
        ToolCtx::for_tests(&self.work)
    }

    /// One call, as the runtime runs an async tool: its text and meta.
    async fn call(&self, name: &str, input: Value) -> Result<(String, Value), String> {
        let t = self.tool(name);
        t.plan(&input, &self.ctx())?;
        t.run_async(&input, &self.ctx())
            .await
            .map(|(o, _)| (o.text, o.meta))
            .map_err(|f| f.message)
    }

    fn rows_of(&self, kind: &str) -> Vec<Value> {
        self.rows
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.kind == kind)
            .map(|r| r.data.clone())
            .collect()
    }

    fn hover(&self, file: &str, symbol: &str) -> Value {
        json!({"path": self.work.join(file), "line": 1, "symbol": symbol})
    }
}

/// A request past its bound is cancelled and the server, which answers the
/// probe, stays up (`lsp.timeout`, `cancelled`); the third timeout in a row
/// stops it (`lsp.stopped`, `timeouts`), and the next call starts it again.
#[tokio::test]
async fn a_timeout_cancels_and_keeps_a_live_server_until_three_in_a_row() {
    let slow = FakeConfig {
        slow_ms: 60_000,
        ..FakeConfig::default()
    };
    let r = rig(slow, "request_timeout_secs = 1\ncold_timeout_secs = 1");
    let at = r.hover("a.fake", "total");
    for n in 1..=2u32 {
        let e = r.call("lsp.hover", at.clone()).await.unwrap_err();
        assert!(
            e.contains("got no answer within 1 s, and was cancelled")
                && e.contains("answered a probe and stays up"),
            "{n}: {e}"
        );
        assert_eq!(r.board.up().len(), 1, "still up after timeout {n}");
    }
    let live = r.board.up().pop().unwrap();
    assert!(live.client.cancels_sent() >= 2, "each timeout is cancelled");
    let t = r.rows_of("lsp.timeout");
    assert_eq!(t.len(), 2, "{t:?}");
    assert_eq!(
        (&t[1]["action"], &t[1]["alive"], &t[1]["in_row"]),
        (&json!("cancelled"), &json!(true), &json!(2))
    );
    let e = r.call("lsp.hover", at.clone()).await.unwrap_err();
    assert!(e.contains("3 timeouts in a row, so fake on"), "{e}");
    for _ in 0..100 {
        if !r.rows_of("lsp.stopped").is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(r.rows_of("lsp.stopped")[0]["why"], "timeouts");
    assert_eq!(r.rows_of("lsp.timeout")[2]["action"], "stopped");
    assert!(r.board.up().is_empty());
    *r.spawner.cfg.lock().unwrap() = None;
    r.call("lsp.hover", at).await.unwrap();
    assert_eq!(r.spawner.count(), 2, "started again by the next call");
}

/// A server that answers nothing, not even the probe, is stopped at its
/// first timeout (`unresponsive`).
#[tokio::test]
async fn a_hung_server_is_stopped_at_its_first_timeout() {
    let hung = FakeConfig {
        stall: true,
        ..FakeConfig::default()
    };
    let r = rig(hung, "request_timeout_secs = 1\ncold_timeout_secs = 1");
    let e = r
        .call("lsp.hover", r.hover("a.fake", "total"))
        .await
        .unwrap_err();
    assert!(
        e.contains("did not answer a probe within 5 s: it was stopped"),
        "{e}"
    );
    for _ in 0..100 {
        if !r.rows_of("lsp.stopped").is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(r.rows_of("lsp.stopped")[0]["why"], "unresponsive");
    let t = &r.rows_of("lsp.timeout")[0];
    assert_eq!(
        (&t["alive"], &t["action"]),
        (&json!(false), &json!("stopped"))
    );
}

/// Past `max_servers`, a start stops the least recently used server with no
/// request in flight, recorded `lru`.
#[tokio::test]
async fn a_start_past_max_servers_stops_the_least_recently_used() {
    let r = rig(FakeConfig::default(), "max_servers = 1");
    r.call("lsp.hover", r.hover("a.fake", "total"))
        .await
        .unwrap();
    r.call("lsp.hover", r.hover("sub/c.fake", "other"))
        .await
        .unwrap();
    let up = r.board.up();
    assert_eq!(up.len(), 1);
    assert_eq!(up[0].root(), r.work.join("sub"));
    let stopped = r.rows_of("lsp.stopped");
    assert_eq!(stopped.len(), 1, "{stopped:?}");
    assert_eq!(stopped[0]["why"], "lru");
    assert_eq!(stopped[0]["root"], r.work.display().to_string());
}

/// Two starts at once for different roots under `max_servers = 1`: the first reserves the one
/// place, so exactly one server runs and the other start is refused, saying why (review r1,
/// finding 6: admission counted only the servers up, so both saw room). A start that fails
/// gives its place back.
#[tokio::test]
async fn starts_at_once_stay_within_max_servers_and_a_failed_start_gives_its_place_back() {
    let r = rig(FakeConfig::default(), "max_servers = 1");
    // Both starts are under way before either server is up: each call's start is a task of its
    // own, spawned at its first poll.
    let (sa, ra) = r.board.server_for(&r.work.join("a.fake")).unwrap();
    let (sc, rc) = r.board.server_for(&r.work.join("sub/c.fake")).unwrap();
    let (a, c) = tokio::join!(r.board.live(&sa, &ra), r.board.live(&sc, &rc));
    assert!(a.is_ok() != c.is_ok(), "exactly one runs");
    let refused = a.err().or(c.err()).unwrap();
    assert!(
        refused.contains("1 language servers are up or starting, the most [lsp] max_servers"),
        "{refused}"
    );
    assert_eq!(r.spawner.count(), 1, "one server started");
    assert_eq!(r.board.up().len(), 1);
    // A start that fails at `initialize` gives its place back: the next one starts.
    let r = rig(
        FakeConfig {
            crash_after: Some(0),
            ..FakeConfig::default()
        },
        "max_servers = 1",
    );
    let e = r
        .call("lsp.hover", r.hover("a.fake", "total"))
        .await
        .unwrap_err();
    assert!(e.contains("could not start"), "{e}");
    *r.spawner.cfg.lock().unwrap() = None;
    r.call("lsp.hover", r.hover("sub/c.fake", "other"))
        .await
        .unwrap();
    assert_eq!(r.board.up().len(), 1);
}

/// A server stopped to make room still counts under `max_servers` until its stop has ended: a
/// start that comes while another start's eviction waits on that stop is refused, so the old
/// server and a new one never run beside each other (review r2, finding 6). The fake ignores
/// `exit`, so its stop waits out the exit grace (1 s) before the kill.
#[tokio::test]
async fn a_server_stopping_to_make_room_still_counts_under_max_servers() {
    let r = rig(
        FakeConfig {
            ignore_exit: true,
            ..FakeConfig::default()
        },
        "max_servers = 1",
    );
    let (sa, ra) = r.board.server_for(&r.work.join("a.fake")).unwrap();
    r.board.live(&sa, &ra).await.unwrap();
    let (sb, rb) = r.board.server_for(&r.work.join("sub/c.fake")).unwrap();
    assert_ne!(ra, rb, "two roots");
    let evicts = r.board.live(&sb, &rb);
    let comes_meanwhile = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        r.board.live(&sa, &ra).await
    };
    let (b, c) = tokio::join!(evicts, comes_meanwhile);
    assert!(b.is_ok(), "the start that made room runs: {:?}", b.err());
    let refused = c
        .err()
        .expect("the start that came during the stop is refused");
    assert!(
        refused.contains("1 language servers are up or starting, the most [lsp] max_servers"),
        "{refused}"
    );
    assert_eq!(
        r.spawner.count(),
        2,
        "the first server, then the one that made room"
    );
    assert_eq!(r.board.up().len(), 1);
}

/// A light server beside a heavy one (issue 140): under `max_servers = 1` a light start stops
/// nothing, and past `max_light_servers = 1` a light start stops the least recently used light
/// server, never the heavy one; a heavy start past its cap stops a heavy one, never the light.
#[tokio::test]
async fn a_light_server_starts_beside_a_heavy_one_and_neither_stops_the_other() {
    let r = rig(
        FakeConfig::default(),
        "max_servers = 1\nmax_light_servers = 1\n[servers.ty]\ncommand = [\"theseus-lsp-fake\"]\n\
         extensions = [\"lite\"]\nroots = [\"fake.toml\"]",
    );
    std::fs::write(r.work.join("l.lite"), "def total\n").unwrap();
    std::fs::write(r.work.join("sub/m.lite"), "def other\n").unwrap();
    let up = |r: &Rig| -> Vec<(String, PathBuf)> {
        let mut v: Vec<_> = r
            .board
            .up()
            .iter()
            .map(|l| (l.server().to_string(), l.root().to_path_buf()))
            .collect();
        v.sort();
        v
    };
    let (fake, ty) = ("fake".to_string(), "ty".to_string());
    r.call("lsp.hover", r.hover("a.fake", "total"))
        .await
        .unwrap();
    r.call("lsp.hover", r.hover("l.lite", "total"))
        .await
        .unwrap();
    assert_eq!(
        up(&r),
        [(fake.clone(), r.work.clone()), (ty.clone(), r.work.clone())]
    );
    assert!(
        r.rows_of("lsp.stopped").is_empty(),
        "the light start stopped nothing"
    );
    r.call("lsp.hover", r.hover("sub/m.lite", "other"))
        .await
        .unwrap();
    assert_eq!(
        up(&r),
        [
            (fake.clone(), r.work.clone()),
            (ty.clone(), r.work.join("sub"))
        ]
    );
    let stopped = r.rows_of("lsp.stopped");
    assert_eq!(stopped.len(), 1, "{stopped:?}");
    assert_eq!(
        (&stopped[0]["server"], &stopped[0]["why"]),
        (&json!("ty"), &json!("lru"))
    );
    r.call("lsp.hover", r.hover("sub/c.fake", "other"))
        .await
        .unwrap();
    assert_eq!(
        up(&r),
        [(fake, r.work.join("sub")), (ty, r.work.join("sub"))]
    );
    let stopped = r.rows_of("lsp.stopped");
    assert_eq!(stopped.len(), 2, "{stopped:?}");
    assert_eq!(stopped[1]["server"], "fake");
}

/// Three code tools in one step on a server just started (issue 140): it answers "content
/// modified" while it takes the files in, and each tool asks again and answers.
#[tokio::test]
async fn three_code_tools_in_one_step_on_a_server_just_started_all_answer() {
    let modified = FakeConfig {
        content_modified: 3,
        ..FakeConfig::default()
    };
    let r = rig(modified, "");
    let (refs, hover, def) = tokio::join!(
        r.call("lsp.references", r.hover("a.fake", "total")),
        r.call(
            "lsp.hover",
            json!({"path": r.work.join("a.fake"), "line": 2, "symbol": "total"})
        ),
        r.call(
            "lsp.definition",
            json!({"path": r.work.join("a.fake"), "line": 2, "symbol": "total"})
        ),
    );
    for (name, got) in [("references", refs), ("hover", hover), ("definition", def)] {
        let (text, _) = got.unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(text.contains("total"), "{name}: {text}");
    }
    assert_eq!(r.spawner.count(), 1, "one server for the three");
}

/// A loading server's answer carries the loading line, the same words in
/// every tool; a ready one's carries none.
#[tokio::test]
async fn a_loading_servers_answers_say_so() {
    let loading = FakeConfig {
        diagnostics: Diagnostics::PullAndCheck,
        load_ms: 600_000,
        ..FakeConfig::default()
    };
    let r = rig_as(
        "rust-analyzer",
        loading,
        "request_timeout_secs = 1\ncold_timeout_secs = 30",
    );
    let (_, meta) = r
        .call("lsp.hover", r.hover("a.fake", "total"))
        .await
        .unwrap();
    let a = r
        .board
        .attach("s1", "tu_1", "lsp.hover", true, &meta, &r.ctx())
        .await
        .expect("a loading note");
    assert_eq!(a.text, format!("\nrust-analyzer: {LOADING}"));
    assert_eq!(a.meta["loading"], true);
    assert_eq!(LOADING, "index still loading: answers may be partial");
    let ready = rig(FakeConfig::default(), "");
    let (_, meta) = ready
        .call("lsp.hover", ready.hover("a.fake", "total"))
        .await
        .unwrap();
    for _ in 0..100 {
        if ready.board.up()[0].is_ready() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let none = ready
        .board
        .attach("s1", "tu_1", "lsp.hover", true, &meta, &ready.ctx())
        .await;
    assert!(none.is_none(), "{none:?}");
}

/// The first edit on a cold server says the server is starting and that
/// the file's diagnostics follow; they arrive on the session's next result.
#[tokio::test]
async fn a_cold_servers_first_edit_says_it_is_starting_and_its_errors_follow() {
    let cold = FakeConfig {
        diagnostics: Diagnostics::PullAndCheck,
        load_ms: 2_500,
        ..FakeConfig::default()
    };
    let r = rig_as(
        "rust-analyzer",
        cold,
        "edit_wait_ms = 300\ncold_timeout_secs = 30",
    );
    let a = r.work.join("a.fake");
    std::fs::write(&a, "def total\nERROR new\n").unwrap();
    let first = r
        .board
        .after_edit("s1", "tu_1", std::slice::from_ref(&a))
        .await
        .expect("never silently nothing");
    assert!(
        first.text.contains(&format!(
            "pending: rust-analyzer is starting ({LOADING}); its diagnostics"
        )),
        "{}",
        first.text
    );
    let mut later = None;
    for _ in 0..200 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        later = r
            .board
            .attach("s1", "tu_2", "lsp.symbols", true, &json!({}), &r.ctx())
            .await;
        if later.is_some() {
            break;
        }
    }
    let later = later.expect("the diagnostics arrived on a later result");
    assert!(
        later
            .text
            .contains("Diagnostics that arrived since an earlier edit:")
            && later.text.contains("planted error"),
        "{}",
        later.text
    );
}

/// A cold start longer than the warm request bound (issue 140's last line: about 140 s on a
/// large workspace, against `request_timeout_secs`): the first edit's wait outlives both the
/// edit and the warm bound, under the cold one, and its errors arrive on a later result rather
/// than never.
#[tokio::test]
async fn a_cold_start_past_the_warm_bound_still_brings_the_first_edits_errors() {
    let cold = FakeConfig {
        diagnostics: Diagnostics::PullAndCheck,
        load_ms: 2_500,
        ..FakeConfig::default()
    };
    let r = rig_as(
        "rust-analyzer",
        cold,
        "edit_wait_ms = 300\nrequest_timeout_secs = 1\ncold_timeout_secs = 30",
    );
    let a = r.work.join("a.fake");
    std::fs::write(&a, "def total\nERROR new\n").unwrap();
    let first = r
        .board
        .after_edit("s1", "tu_1", std::slice::from_ref(&a))
        .await
        .expect("never silently nothing");
    assert!(
        first.text.contains("pending: rust-analyzer is starting"),
        "{}",
        first.text
    );
    let mut later = None;
    for _ in 0..200 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        later = r
            .board
            .attach("s1", "tu_2", "lsp.symbols", true, &json!({}), &r.ctx())
            .await;
        if later.is_some() {
            break;
        }
    }
    let later = later.expect("the diagnostics arrived on a later result");
    assert!(later.text.contains("planted error"), "{}", later.text);
    assert!(
        r.board.up()[0].is_ready(),
        "ready by then, after the warm bound"
    );
}

/// `[lsp] warm`: a root's server starts with no call, through the same
/// start; a root inside the self loop's directory, or outside the
/// workspace, is refused and says why.
#[tokio::test]
async fn a_warm_root_starts_its_server_and_a_self_tree_is_refused() {
    let r = crate::tests_lsp_edits::rig(vec![], FakeConfig::default(), |cfg, work| {
        cfg.lsp.warm = vec![work.display().to_string()];
    });
    let rt = &r.core.tools;
    let board = rt.lsp.clone().unwrap();
    let trees = crate::rsi::own_tree::self_dir(rt).join("trees/t1");
    std::fs::create_dir_all(&trees).unwrap();
    std::fs::write(trees.join("fake.toml"), "").unwrap();
    let why = crate::lsp::warm::refused(rt, &board, &trees).unwrap();
    assert!(why.contains("inside the self loop's directory"), "{why}");
    let why = crate::lsp::warm::refused(rt, &board, std::path::Path::new("/")).unwrap();
    assert!(why.contains("outside the workspace roots"), "{why}");
    assert_eq!(r.spawner.count(), 0, "nothing starts before the warm pass");
    r.core.lsp_warm_now().await;
    assert_eq!(r.spawner.count(), 1);
    let up = board.up();
    assert_eq!(up.len(), 1);
    assert_eq!(up[0].root(), r.work);
}

/// An edit's block is a delta against the file's last (build 263, item 3):
/// the first is a baseline; then only the new errors are listed, the fixed
/// and the still present counted, lines moved by the edit.
#[tokio::test]
async fn an_edits_block_shows_what_changed_since_the_last() {
    let r = rig(FakeConfig::default(), "");
    let a = r.work.join("a.fake");
    let (spec, root) = r.board.server_for(&a).unwrap();
    r.board.live(&spec, &root).await.unwrap();
    let edit = |text: &'static str| {
        let (board, a) = (r.board.clone(), a.clone());
        async move {
            std::fs::write(&a, text).unwrap();
            board
                .after_edit("s1", "tu", std::slice::from_ref(&a))
                .await
                .expect("a block")
        }
    };
    let planted = |t: &str| t.lines().filter(|l| l.contains("planted error")).count();
    let first = edit("def total\nERROR one\nlet y\nERROR two\n").await;
    assert!(first.text.contains("(fake): 2 errors"), "{}", first.text);
    assert_eq!(planted(&first.text), 2, "{}", first.text);
    assert!(first.text.contains("(a first block"), "{}", first.text);
    let second = edit("new top\ndef total\nERROR one\nlet y\nERROR two\nERROR three\n").await;
    assert!(
        second
            .text
            .contains("(fake): 3 errors; 1 new, 2 still present"),
        "{}",
        second.text
    );
    assert_eq!(
        planted(&second.text),
        1,
        "only the new one: {}",
        second.text
    );
    assert_eq!(second.meta["files"][0]["new"], 1);
    let third = edit("new top\ndef total\nlet y\nERROR two\nERROR three\n").await;
    assert!(
        third
            .text
            .contains("(fake): 2 errors; 1 fixed, 2 still present"),
        "{}",
        third.text
    );
    assert_eq!(planted(&third.text), 0, "{}", third.text);
    assert!(!third.text.contains("first block"), "{}", third.text);
}
