//! A connection's life (issue 143), against theseus-lsp's fake served in this process behind the board's dial: a
//! server that is not there fails the call once and is remembered for a minute; one that drops is connected to once more;
//! a timeout cancels the request and leaves the server alone; a loading server's answers say so, and the first edit's errors
//! come late rather than never; three code tools at once on a server answering "content modified" (issue 140).

use std::path::PathBuf;
use std::sync::atomic::Ordering;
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

/// The fake as the server `name`.
fn rig_as(name: &str, fake: FakeConfig, tweak: &str) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let work = project(dir.path());
    let mut cfg = Config::example();
    cfg.lsp = toml::from_str(&format!(
        "enabled = true\n{tweak}\n[servers.{name}]\nextensions = [\"fake\"]\nroot = {:?}\nconnect = \"/nowhere/a.sock\"\n",
        work.display().to_string()
    ))
    .unwrap();
    let board = Board::new(&cfg.lsp, vec![]);
    let spawner = Arc::new(InProcess::default());
    *spawner.cfg.lock().unwrap() = Some(fake);
    board.set_dial(spawner.clone());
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
    assert_eq!(r.spawner.count(), 1, "one connection for the three");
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
    let r = rig_as("rust-analyzer", loading, "request_timeout_secs = 1");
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

/// The first edit on a server that still loads its project says so and that
/// the file's diagnostics follow; they arrive on the session's next result.
#[tokio::test]
async fn a_loading_servers_first_edit_says_so_and_its_errors_follow() {
    let cold = FakeConfig {
        diagnostics: Diagnostics::PullAndCheck,
        load_ms: 2_500,
        ..FakeConfig::default()
    };
    let r = rig_as("rust-analyzer", cold, "edit_wait_ms = 300");
    let a = r.work.join("a.fake");
    std::fs::write(&a, "def total\nERROR new\n").unwrap();
    let first = r
        .board
        .after_edit("s1", "tu_1", std::slice::from_ref(&a))
        .await
        .expect("never silently nothing");
    assert!(
        first
            .text
            .contains("pending: rust-analyzer is still loading its project; its diagnostics"),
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

/// A load longer than the request bound (issue 140's last line: about 140 s on a large
/// workspace, against `request_timeout_secs`): the first edit's wait outlives both the edit and
/// that bound, and its errors arrive on a later result rather than never.
#[tokio::test]
async fn a_load_past_the_request_bound_still_brings_the_first_edits_errors() {
    let cold = FakeConfig {
        diagnostics: Diagnostics::PullAndCheck,
        load_ms: 2_500,
        ..FakeConfig::default()
    };
    let r = rig_as(
        "rust-analyzer",
        cold,
        "edit_wait_ms = 300\nrequest_timeout_secs = 1",
    );
    let a = r.work.join("a.fake");
    std::fs::write(&a, "def total\nERROR new\n").unwrap();
    let first = r
        .board
        .after_edit("s1", "tu_1", std::slice::from_ref(&a))
        .await
        .expect("never silently nothing");
    assert!(
        first
            .text
            .contains("pending: rust-analyzer is still loading"),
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
        "ready by then, after the request bound"
    );
}

/// An edit's block is a delta against the file's last (build 263, item 3):
/// the first is a baseline; then only the new errors are listed, the fixed
/// and the still present counted, lines moved by the edit.
#[tokio::test]
async fn an_edits_block_shows_what_changed_since_the_last() {
    let r = rig(FakeConfig::default(), "");
    let a = r.work.join("a.fake");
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

/// Nothing at the address: the call fails with one line that names the server and the address, and that answer is kept
/// for a minute, with no second try within it, even once the service is there (`tests_lsp_again.rs` has the try after
/// it); health says absent, and since when.
#[tokio::test]
async fn a_server_that_is_not_there_fails_the_call_and_is_not_asked_again() {
    let r = rig(FakeConfig::default(), "");
    assert_eq!(r.board.health()[0].state, "not asked");
    r.spawner.down.store(true, Ordering::SeqCst);
    let e = r
        .call("lsp.hover", r.hover("a.fake", "total"))
        .await
        .unwrap_err();
    assert!(
        e.starts_with("the language server fake is not there: /nowhere/a.sock (no such socket)."),
        "{e}"
    );
    assert_eq!(e.lines().count(), 1, "{e}");
    r.spawner.down.store(false, Ordering::SeqCst);
    let again = r
        .call(
            "code.read",
            json!({"path": r.work.join("a.fake"), "symbol": "total"}),
        )
        .await
        .unwrap_err();
    assert_eq!(again, e, "from memory");
    assert_eq!(r.spawner.count(), 1, "one try");
    let h = &r.board.health()[0];
    assert_eq!(
        (h.state.as_str(), h.address.as_str()),
        ("absent", "/nowhere/a.sock")
    );
    assert!(
        h.since_ms > 0 && h.why.as_deref() == Some(e.as_str()),
        "{h:?}"
    );
    let failed = r.rows_of("lsp.failed");
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert_eq!(failed[0]["why"], "no such socket");
    // An edit of a file it would serve still works, and says it once a session.
    let a = r.work.join("a.fake");
    let edit = |s: &'static str| r.board.after_edit(s, "tu", std::slice::from_ref(&a));
    let first = edit("s1").await.expect("said once");
    assert!(first.text.contains("is not there"), "{}", first.text);
    assert!(edit("s1").await.is_none(), "not after every edit");
    assert!(edit("s2").await.is_some(), "another session is told");
}

/// A connection that drops (the service restarted): the next call connects once more, waiting a moment for the socket
/// to be back; when it is not, the server is absent (`conn`).
#[tokio::test]
async fn a_dropped_connection_is_made_again_once() {
    let r = rig(
        FakeConfig {
            crash_after: Some(2),
            ..FakeConfig::default()
        },
        "",
    );
    let at = r.hover("a.fake", "total");
    r.call("lsp.hover", at.clone()).await.unwrap();
    let e = r.call("lsp.hover", at.clone()).await.unwrap_err();
    assert!(
        e.contains("ended") && e.contains("The next call connects once more"),
        "{e}"
    );
    assert_eq!(r.board.health()[0].state, "dropped");
    *r.spawner.cfg.lock().unwrap() = None;
    // The service manager takes a moment.
    r.spawner.down.store(true, Ordering::SeqCst);
    let back = async {
        tokio::time::sleep(Duration::from_millis(400)).await;
        r.spawner.down.store(false, Ordering::SeqCst);
    };
    let (got, ()) = tokio::join!(r.call("lsp.hover", at.clone()), back);
    got.unwrap();
    assert_eq!(r.board.health()[0].state, "ready");
    assert!(r.spawner.count() >= 3, "it was asked until it was back");
    assert_eq!(r.rows_of("lsp.connected").len(), 2);
    assert_eq!(r.rows_of("lsp.failed").len(), 1, "the drop, once");
}

/// A request past its bound is cancelled at the server, which is left alone: it is still connected to after any number
/// of them, and the next request reaches it.
#[tokio::test]
async fn a_timeout_cancels_the_request_and_leaves_the_server_alone() {
    let slow = FakeConfig {
        slow_ms: 60_000,
        ..FakeConfig::default()
    };
    let r = rig(slow, "request_timeout_secs = 1");
    // A first request's own bound (issue 145) is the request timeout here too.
    r.board.set_first_within(Duration::from_secs(1));
    for n in 1..=4u64 {
        let e = r
            .call("lsp.hover", r.hover("a.fake", "total"))
            .await
            .unwrap_err();
        assert!(
            e.contains("got no answer within 1 s, and was cancelled; fake on")
                && e.contains("stays connected"),
            "{n}: {e}"
        );
        assert_eq!(r.board.up()[0].client.cancels_sent(), n);
    }
    assert_eq!(r.rows_of("lsp.timeout").len(), 4);
    assert_eq!(r.spawner.count(), 1, "one connection throughout");
}

/// The first request after a connection may wait past the request timeout, as long as a loading server is waited for
/// (issue 145); once one is answered, the next is bounded by the timeout again.
#[tokio::test]
async fn a_first_request_waits_past_the_request_timeout_and_the_next_does_not() {
    let slow = FakeConfig {
        slow_ms: 3_000, // past the 1 s bound and its 1 s grace
        ..FakeConfig::default()
    };
    let r = rig(slow, "request_timeout_secs = 1");
    r.board.set_first_within(Duration::from_secs(20));
    let first = r.call("lsp.hover", r.hover("a.fake", "total")).await;
    assert!(first.is_ok(), "{first:?}");
    let next = r
        .call("lsp.hover", r.hover("a.fake", "total"))
        .await
        .unwrap_err();
    assert!(next.contains("got no answer within 1 s"), "{next}");
}

/// One question to a slow fake (3 s, past the request timeout of 1 s and its grace), the longer wait 20 s.
fn slow_rig() -> Rig {
    let slow = FakeConfig {
        slow_ms: 3_000,
        ..FakeConfig::default()
    };
    let r = rig(slow, "request_timeout_secs = 1");
    r.board.set_first_within(Duration::from_secs(20));
    r
}

/// The server rests, as its broker says it.
async fn rest(r: &Rig) {
    let c = r.board.up()[0].client.clone();
    let within = Duration::from_secs(10);
    c.request_within("fake/rest", Value::Null, within)
        .await
        .unwrap();
}

/// A server that rested is another one, which has worked nothing out: the first question after it waits as the first after a
/// start does, and the next one does not (issue 159: 54 to 61 s against 30, so each rest failed one question).
#[tokio::test]
async fn the_first_question_after_a_rest_waits_and_the_next_does_not() {
    let r = slow_rig();
    let uses = || r.call("lsp.references", r.hover("a.fake", "total"));
    uses().await.unwrap();
    let e = uses().await.unwrap_err();
    assert!(e.contains("got no answer within 1 s"), "{e}");
    rest(&r).await;
    uses().await.unwrap();
    let e = uses().await.unwrap_err();
    assert!(e.contains("got no answer within 1 s"), "{e}");
}

/// A small answer says nothing of a question about the whole project: that one is still the first of its kind, and waits.
#[tokio::test]
async fn a_small_answer_does_not_use_up_the_longer_wait() {
    let r = slow_rig();
    let at = || r.hover("a.fake", "total");
    r.call("lsp.hover", at()).await.unwrap();
    r.call("lsp.references", at()).await.unwrap();
    r.call("lsp.references", at()).await.unwrap_err();
    r.call("lsp.hover", at()).await.unwrap_err();
}

/// A question under way when the server rests is asked of the new one by the broker, and waits for that one's answer.
#[tokio::test]
async fn a_question_the_rest_met_waits_for_the_new_server() {
    let r = slow_rig();
    let at = || r.hover("a.fake", "total");
    r.call("lsp.references", at()).await.unwrap();
    let rests = async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        rest(&r).await;
    };
    let (got, ()) = tokio::join!(r.call("lsp.references", at()), rests);
    got.unwrap();
    assert!(r.rows_of("lsp.timeout").is_empty());
}

/// A server that hangs costs the longer wait once, not at every question.
#[tokio::test]
async fn a_server_that_hangs_is_waited_for_once() {
    let hangs = FakeConfig {
        stall: true,
        ..FakeConfig::default()
    };
    let r = rig(hangs, "request_timeout_secs = 1");
    r.board.set_first_within(Duration::from_secs(3));
    let mut waited = Vec::new();
    for _ in 0..3 {
        let e = r
            .call("lsp.references", r.hover("a.fake", "total"))
            .await
            .unwrap_err();
        waited.push(e.contains("got no answer within 3 s"));
        assert!(waited[0] || e.contains("got no answer within 1 s"), "{e}");
    }
    assert_eq!(waited, [true, false, false]);
}
