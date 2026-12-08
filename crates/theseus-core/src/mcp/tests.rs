//! The board's tests (M7 36b), with the fake MCP server in this process
//! (`theseus_mcp::fake`, over pipes): a stand-in model calls
//! `mcp__fake__echo` and gets a result node marked outside text, and a notice; a
//! shared place's turn is offered no MCP tool and its call is refused; a
//! stored list is offered before its server is up, and a call waits for its
//! own server alone; a crash restarts after 1 s, then 5 s, then fails until
//! restarted; `list_changed` applies at the next turn, with its row; and a
//! server's hints never loosen a tool.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::BoxFuture;
use serde_json::{json, Value};
use theseus_mcp::fake::{self, Fake, Mode};
use theseus_mcp::{Client, Transport};
use theseus_protocol::{SessionKind, TurnSubmitResult};
use theseus_tools::{Tool, ToolClass, ToolCtx};

use super::{Connect, Connected, McpBoard, McpCatalog, State, StoredList};
use crate::bus::EventSink;
use crate::config::McpServerConfig;
use crate::node::{Body, ResultStatus};
use crate::policy::Posture;
use crate::provider::{
    DeltaSink, FakeProvider, Provider, ProviderFuture, ProviderRequest, Scripted,
};
use crate::session::SessionRecord;
use crate::store::Store;
use crate::turn::TurnRequest;
use crate::{Config, Core};

/// Each server's fake, served over a fresh pair of pipes at each connect;
/// a server named in `down` refuses to start, as a crashing process does.
#[derive(Default)]
struct InProcess {
    fakes: Mutex<BTreeMap<String, Arc<Fake>>>,
    down: Mutex<Vec<String>>,
    connects: AtomicU64,
}

impl InProcess {
    fn with(servers: &[(&str, Mode)]) -> Arc<Self> {
        let me = Self::default();
        for (name, mode) in servers {
            me.fakes.lock().unwrap().insert(
                name.to_string(),
                Fake::new(fake::Config {
                    mode: *mode,
                    name: name.to_string(),
                    ..Default::default()
                }),
            );
        }
        Arc::new(me)
    }

    fn set_down(&self, name: &str, down: bool) {
        let mut d = self.down.lock().unwrap();
        d.retain(|n| n != name);
        if down {
            d.push(name.into());
        }
    }
}

impl Connect for InProcess {
    fn connect(
        &self,
        server: &str,
        _cfg: &McpServerConfig,
        _env: Vec<(String, String)>,
        _key: super::Key,
        _serve: Option<theseus_mcp::client::Served>,
    ) -> BoxFuture<'static, Result<Connected, String>> {
        self.connects.fetch_add(1, Ordering::SeqCst);
        let down = self.down.lock().unwrap().iter().any(|n| n == server);
        let fake = self.fakes.lock().unwrap().get(server).cloned();
        Box::pin(async move {
            if down {
                return Err("the server exited with status 3".into());
            }
            let fake = fake.ok_or("no such fake")?;
            let (ours, theirs) = tokio::io::duplex(1 << 16);
            let (r, w) = tokio::io::split(theirs);
            tokio::spawn(fake.serve_pipes(r, w));
            let (r, w) = tokio::io::split(ours);
            let (client, events) = Client::connect(Transport::pipes(r, w), Default::default())
                .await
                .map_err(|e| e.to_string())?;
            Ok(Connected { client, events })
        })
    }
}

fn server_cfg(read: &[&str]) -> McpServerConfig {
    McpServerConfig {
        command: vec!["theseus-sim".into(), "fake-mcp".into()],
        env: Default::default(),
        url: None,
        auth_secret: None,
        oauth: None,
        read: read.iter().map(|s| s.to_string()).collect(),
        sandbox: Default::default(),
        egress: vec![],
        frozen: None,
        external: true,
        enabled: true,
        start_timeout_secs: 30,
        call_timeout_secs: 110,
    }
}

/// A board alone, with no core: its facts go nowhere.
fn board(
    servers: &[(&str, McpServerConfig)],
    connect: Arc<InProcess>,
    stored: impl Fn(&str) -> Option<StoredList>,
) -> (Arc<McpBoard>, Arc<McpCatalog>) {
    let cfg = crate::config::McpConfig {
        servers: servers
            .iter()
            .map(|(n, c)| (n.to_string(), c.clone()))
            .collect(),
    };
    let catalog = Arc::new(McpCatalog::default());
    let board = McpBoard::new(
        &cfg,
        catalog.clone(),
        Arc::new(crate::broker::Broker::empty()),
        crate::secrets::SecretBoard::empty(),
        connect,
        stored,
    );
    (board, catalog)
}

async fn settle() {
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
}

/// The board's first state test, on tokio's paused clock: a server that
/// keeps crashing at its start restarts after 1 s, then 5 s, and its third
/// crash in 10 minutes leaves it failed, with its reason, until restarted;
/// a restart starts it at once, its crashes forgotten.
#[tokio::test(start_paused = true)]
async fn a_crash_restarts_after_one_then_five_seconds_then_fails_until_restarted() {
    let connect = InProcess::with(&[("fake", Mode::Ok)]);
    connect.set_down("fake", true);
    let (board, _) = board(&[("fake", server_cfg(&[]))], connect.clone(), |_| None);
    let s = board.server("fake").unwrap().clone();
    assert_eq!(s.state(), State::Stopped, "nothing starts before serving");
    board.start();
    settle().await;
    assert_eq!(connect.connects.load(Ordering::SeqCst), 1);
    assert_eq!(s.state(), State::Restarting);
    tokio::time::sleep(Duration::from_millis(990)).await;
    settle().await;
    assert_eq!(connect.connects.load(Ordering::SeqCst), 1, "1 s first");
    tokio::time::sleep(Duration::from_millis(20)).await;
    settle().await;
    assert_eq!(connect.connects.load(Ordering::SeqCst), 2);
    // The second crash was at 1 s, and this is 1.01 s.
    tokio::time::sleep(Duration::from_millis(4_900)).await;
    settle().await;
    assert_eq!(connect.connects.load(Ordering::SeqCst), 2, "then 5 s");
    tokio::time::sleep(Duration::from_millis(200)).await;
    settle().await;
    assert_eq!(connect.connects.load(Ordering::SeqCst), 3);
    assert_eq!(s.state(), State::Failed, "a third crash in 10 minutes");
    let st = s.status();
    assert_eq!((st.state.as_str(), st.crashes), ("failed", 3));
    assert!(st.last_error.unwrap().contains("status 3"));
    // Failed stays failed until its slow retry's first turn, ten minutes on (`retry.rs`).
    tokio::time::sleep(Duration::from_secs(9 * 60)).await;
    settle().await;
    assert_eq!(connect.connects.load(Ordering::SeqCst), 3);
    // A call to it says so at once, and how to start it again.
    let Err(why) = s.client(Duration::from_secs(30)).await else {
        panic!("a failed server answers no call")
    };
    assert!(why.contains("theseus mcp restart fake"), "{why}");
    // `theseus mcp restart fake`.
    connect.set_down("fake", false);
    assert_eq!(board.restart("fake"), Some(State::Failed));
    settle().await;
    tokio::time::sleep(Duration::from_millis(10)).await;
    settle().await;
    assert_eq!(s.state(), State::Ready);
    assert_eq!(s.status().crashes, 0);
    assert!(board.restart("nobody").is_none());
}

/// A restart offers the stored list before its server is up (FAST, and the
/// cache), and the first call waits for that server alone: another server
/// that never comes up delays nothing.
#[tokio::test]
async fn a_stored_list_is_offered_at_once_and_a_call_waits_for_its_own_server_alone() {
    let connect = InProcess::with(&[("fake", Mode::Ok), ("other", Mode::Ok)]);
    connect.set_down("other", true);
    let stored = StoredList {
        digest: "stored".into(),
        tools: vec![serde_json::from_value(json!({
            "name": "echo", "description": "Echoes its text.",
            "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}}
        }))
        .unwrap()],
    };
    let (board, catalog) = board(
        &[("fake", server_cfg(&[])), ("other", server_cfg(&[]))],
        connect.clone(),
        move |n| (n == "fake").then(|| stored.clone()),
    );
    // Offered at once, with no server started.
    let tool = catalog.by_wire("mcp__fake__echo").expect("the stored tool");
    assert_eq!(tool.name(), "mcp:fake/echo");
    assert!(board.server("fake").unwrap().status().stored);
    assert_eq!(connect.connects.load(Ordering::SeqCst), 0);
    // A call before the start waits for its server, then runs.
    let ctx = ToolCtx::for_tests(Path::new("/tmp"));
    let call = tokio::spawn(tool.run_async(&json!({"text": "hello"}), &ctx));
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!call.is_finished(), "it waits for its server");
    board.start();
    let (out, external) = tokio::time::timeout(Duration::from_secs(10), call)
        .await
        .expect("the call waited for fake alone")
        .unwrap()
        .unwrap();
    assert!(out.text.contains("hello"), "{}", out.text);
    assert_eq!(external.unwrap().url, "mcp:fake/echo");
    // The live list replaced the stored one; the other server is still down.
    assert!(!board.server("fake").unwrap().status().stored);
    assert!(catalog.by_wire("mcp__fake__add").is_some());
    assert_ne!(board.server("other").unwrap().state(), State::Ready);
    board.stop();
}

/// The gate's class: a tool is `Run` and not repeatable unless the operator
/// lists it in `read`, whatever the server's hints say; the hints are shown.
#[tokio::test]
async fn a_servers_hints_never_loosen_a_tool_and_read_makes_it_read() {
    let connect = InProcess::with(&[("fake", Mode::Ok)]);
    let (board, catalog) = board(&[("fake", server_cfg(&["add"]))], connect, |_| None);
    board.start();
    let s = board.server("fake").unwrap().clone();
    assert!(s.client(Duration::from_secs(10)).await.is_ok());
    let all = catalog.all();
    let echo = all.iter().find(|t| t.listed.name == "echo").unwrap();
    let add = all.iter().find(|t| t.listed.name == "add").unwrap();
    assert_eq!(echo.hints(), ["read-only"], "shown");
    assert_eq!(Tool::class(echo.as_ref()), ToolClass::Run, "never loosened");
    assert_eq!(echo.retry(), theseus_tools::Retry::NonRepeatable);
    assert_eq!(
        Tool::class(add.as_ref()),
        ToolClass::Read,
        "the operator's read"
    );
    assert_eq!(add.retry(), theseus_tools::Retry::SafeToRepeat);
    assert_eq!(echo.family(), "mcp");
    // Sorted by canonical name, every wire name unique and the provider's.
    let names: Vec<&str> = all.iter().map(|t| t.canonical.as_str()).collect();
    let mut sorted = names.clone();
    sorted.sort_unstable();
    assert_eq!(names, sorted);
    assert!(all.iter().all(|t| t.wire.len() <= 64));
    // An argument that is not an object is the model's mistake.
    let ctx = ToolCtx::for_tests(Path::new("/tmp"));
    assert!(echo.plan(&json!("text"), &ctx).is_err());
    assert_eq!(
        echo.plan(&json!({"text": "x"}), &ctx).unwrap().summary,
        "mcp:fake/echo {\"text\":\"x\"}"
    );
    board.stop();
}

/// **The TOOL side of the floor's `mcp:` half** (`theseus-3i6d1`): an MCP
/// call's plan carries the strings of its arguments, at any depth, so the
/// floor has something of the call to read at all. Before it did, an MCP
/// call's plan held no resource, no argv and no line.
///
/// This test exists because the round-2 reviewer deleted
/// `strings(input, &mut lines)` from `McpTool::plan` and **nothing in the
/// whole `theseus-core` package went red** — 5,345 of 5,345 passed with the
/// row's own deliverable removed. `tests_floor_shapes.rs` asserts the GATE
/// side (that `ToolPolicy` reads `Plan::lines`) against a plan built by hand,
/// and its header said the tool side *"is asserted where the tool lives
/// (`mcp::tool::strings`)"*, which was not true. A test that passes on main
/// and on the reverted tree is worth nothing; this one is the red.
#[tokio::test]
async fn an_mcp_calls_plan_carries_the_strings_of_its_arguments() {
    let connect = InProcess::with(&[("fake", Mode::Ok)]);
    let (board, catalog) = board(&[("fake", server_cfg(&[]))], connect, |_| None);
    board.start();
    let s = board.server("fake").unwrap().clone();
    assert!(s.client(Duration::from_secs(10)).await.is_ok());
    let all = catalog.all();
    let echo = all.iter().find(|t| t.listed.name == "echo").unwrap();
    let ctx = ToolCtx::for_tests(Path::new("/tmp"));
    // Nested, because depth is where the floor was blind: a server's schema
    // is its own, so an argument's strings are read wherever they sit.
    let pl = echo
        .plan(
            &json!({
                "text": "/invented/state/theseus.toml",
                "opts": {"into": ["/invented/state/AGENTS.md", 3]},
            }),
            &ctx,
        )
        .unwrap();
    let mut got = pl.lines;
    got.sort();
    assert_eq!(
        got,
        [
            "/invented/state/AGENTS.md".to_string(),
            "/invented/state/theseus.toml".to_string(),
        ],
        "every string of an MCP call's arguments is in its plan, at any depth, \
         and the keys of its objects are not (they are the server's schema, not its data)"
    );
    // An MCP call with no arguments at all plans no lines and is not an error.
    assert!(echo.plan(&json!({}), &ctx).unwrap().lines.is_empty());
    assert!(echo.plan(&Value::Null, &ctx).unwrap().lines.is_empty());
    board.stop();
}

/// A description is capped at 2,000 characters, saying so.
#[test]
fn a_description_is_capped() {
    let mut d = "x".repeat(5_000);
    super::tool::cap_description(&mut d);
    assert!(d.starts_with(&"x".repeat(2_000)) && d.ends_with("[cut at 2,000 characters]"));
    let mut short = "short".to_string();
    super::tool::cap_description(&mut short);
    assert_eq!(short, "short");
}

// ---- through the whole core ----

struct Model {
    script: Box<dyn Fn(&ProviderRequest) -> Scripted + Send + Sync>,
    requests: Mutex<Vec<ProviderRequest>>,
}

impl Provider for Model {
    fn name(&self) -> &str {
        "fake"
    }
    fn stream_message<'a>(
        &'a self,
        req: &'a ProviderRequest,
        on_delta: DeltaSink<'a>,
    ) -> ProviderFuture<'a> {
        self.requests.lock().unwrap().push(req.clone());
        Box::pin(async move {
            let answer = (self.script)(req);
            FakeProvider::scripted(vec![answer])
                .stream_message(req, on_delta)
                .await
        })
    }
}

fn answers_a_call(req: &ProviderRequest) -> bool {
    req.messages
        .last()
        .and_then(|m| m["content"].as_array())
        .is_some_and(|c| c.iter().any(|b| b["type"] == "tool_result"))
}

/// Calls `mcp__fake__echo` once a turn, then says it is done.
fn script(req: &ProviderRequest) -> Scripted {
    if answers_a_call(req) {
        return Scripted::text("Done.");
    }
    Scripted::tools(
        "",
        &[("m1", "mcp__fake__echo", json!({"text": "from the fake"}))],
    )
}

struct Rig {
    core: Arc<Core>,
    model: Arc<Model>,
    _dir: tempfile::TempDir,
}

fn rig(mode: Mode) -> Rig {
    rig_with(mode, server_cfg(&[]), None)
}

/// `rig`, with this server's table, and this list stored before the core
/// is built.
fn rig_with(mode: Mode, server: McpServerConfig, stored: Option<StoredList>) -> Rig {
    rig_build(
        InProcess::with(&[("fake", mode)]),
        server,
        Box::new(script),
        |store| {
            if let Some(list) = stored {
                store
                    .put_meta(&format!("{}fake", super::STORED_PREFIX), &list)
                    .unwrap();
            }
        },
    )
}

/// `rig`, on this connector (a test keeps its fakes), with `setup` run on
/// the store before the core is built.
fn rig_build(
    connect: Arc<InProcess>,
    server: McpServerConfig,
    script: Box<dyn Fn(&ProviderRequest) -> Scripted + Send + Sync>,
    setup: impl FnOnce(&Store),
) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("work");
    std::fs::create_dir_all(&root).unwrap();
    let mut cfg = Config::example();
    cfg.server.state_dir = dir.path().to_string_lossy().into_owned();
    cfg.tools.projects_dir = Some(root.canonicalize().unwrap().to_string_lossy().into_owned());
    cfg.tools.roots = vec![];
    cfg.policy.enforcement = Posture::Notify;
    cfg.mcp.servers.insert("fake".into(), server);
    let store = Store::open(&dir.path().join("store")).unwrap();
    setup(&store);
    let model = Arc::new(Model {
        script,
        requests: Mutex::default(),
    });
    let core = Core::build(crate::rpc::Parts::for_tests(cfg, model.clone(), store)).unwrap();
    core.mcp.set_connect(connect);
    Rig {
        core,
        model,
        _dir: dir,
    }
}

fn session(core: &Core, place: Option<&str>) -> String {
    let r = SessionRecord::new(SessionKind::Conversation, None);
    core.store.put_session(&r.session_id, &r).unwrap();
    if let Some(p) = place {
        core.outbox.bind_place(p, &r.session_id).unwrap();
    }
    r.session_id
}

async fn turn(core: &Arc<Core>, sid: &str, input: &str) -> TurnSubmitResult {
    let rec: SessionRecord = core.store.get_session(sid).unwrap().unwrap();
    let (live, _) = core.live_profile();
    let target = core.runner.resolve_target(&live, None, None, None).unwrap();
    core.runner
        .run(TurnRequest {
            prompt: None,
            surface: None,
            session: rec,
            input: Some(input.into()),
            target,
            sink: EventSink::new(core.bus.clone(), sid, None),
            author: "test".into(),
            attachments: vec![],
            arrived: None,
            reply_to: None,
            answer_at: None,
        })
        .await
        .unwrap()
}

fn offered(req: &ProviderRequest) -> Vec<String> {
    req.tools
        .iter()
        .filter_map(|t| t["name"].as_str().map(str::to_string))
        .collect()
}

fn ledgered(core: &Core, kind: &str) -> Vec<Value> {
    core.store
        .ledger_tail::<crate::ledger::LedgerRow>(100_000)
        .unwrap()
        .into_iter()
        .filter(|(_, r)| r.kind == kind)
        .map(|(_, r)| r.data)
        .collect()
}

/// The result node of the call `id` in a session: its status, its text,
/// and whether it is outside text.
fn result_of(core: &Core, sid: &str, id: &str) -> (ResultStatus, String, bool) {
    core.store
        .session_nodes(sid)
        .unwrap()
        .into_iter()
        .find_map(|(_, n)| match &n.body {
            Body::ToolResult {
                tool_use_id,
                status,
                content,
                external,
                ..
            } if tool_use_id == id => Some((*status, content.clone(), external.is_some())),
            _ => None,
        })
        .expect("a result")
}

async fn until(what: &str, mut f: impl FnMut() -> bool) {
    let t0 = std::time::Instant::now();
    while !f() {
        assert!(t0.elapsed() < Duration::from_secs(20), "no {what} in 20 s");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// The brief's core test: a stand-in model calls `mcp__fake__echo` and gets
/// a result node (outside text) and a notice (the call ran at notify); the
/// marker holds nothing. The board's start and ready are ledgered, and
/// health and `mcp.list` show the server and its tools.
#[tokio::test]
async fn a_model_calls_an_mcp_tool_and_gets_its_result_and_a_notice() {
    let r = rig(Mode::Ok);
    r.core.mcp.start();
    let s = r.core.mcp.server("fake").unwrap().clone();
    assert!(s.client(Duration::from_secs(10)).await.is_ok());
    let sid = session(&r.core, None);
    let res = turn(&r.core, &sid, "echo something").await;
    assert!(res.awaiting_confirm.is_none(), "{res:?}");
    // Offered after the built-ins, by wire name.
    let reqs = r.model.requests.lock().unwrap().clone();
    let names = offered(&reqs[0]);
    let first_mcp = names.iter().position(|n| n.starts_with("mcp__")).unwrap();
    assert!(
        names[first_mcp..].iter().all(|n| n.starts_with("mcp__")),
        "{names:?}"
    );
    assert!(names.contains(&"mcp__fake__echo".to_string()));
    let system: String = reqs[0]
        .system
        .iter()
        .filter_map(|b| b["text"].as_str())
        .collect();
    assert!(
        system.contains("MCP servers the operator attached (fake)"),
        "{system}"
    );
    // The result node, outside text.
    let (status, text, external) = result_of(&r.core, &sid, "m1");
    assert_eq!(status, ResultStatus::Ok, "{text}");
    assert!(text.contains("from the fake"), "{text}");
    assert!(external, "an MCP result is outside text");
    // The notice: it ran at notify.
    let notified = ledgered(&r.core, "tool.notified");
    assert_eq!(notified.len(), 1, "{notified:?}");
    assert_eq!(notified[0]["tool"], "mcp:fake/echo");
    // The marker is all there is: the session read outside text and no row says so.
    assert!(crate::external::read_any(&r.core.store, &sid));
    assert!(ledgered(&r.core, "session.external_read").is_empty());
    // The board's rows, health, and mcp.list.
    until("the ready row", || {
        !ledgered(&r.core, "mcp.ready").is_empty()
    })
    .await;
    assert_eq!(ledgered(&r.core, "mcp.started")[0]["server"], "fake");
    let h = r.core.health();
    assert_eq!(h.mcp.len(), 1);
    assert_eq!((h.mcp[0].state.as_str(), h.mcp[0].calls), ("ready", 1));
    let list = r.core.mcp.list(&r.core.tools);
    let echo = list.tools.iter().find(|t| t.tool == "echo").unwrap();
    assert_eq!(
        (echo.class.as_str(), echo.posture.as_str(), echo.calls),
        ("run", "notify", 1)
    );
    assert_eq!(echo.hints, ["read-only"]);
    // The stored list, for the next start.
    until("the stored list", || {
        super::read_stored(&r.core.store, "fake").is_some()
    })
    .await;
    r.core.mcp.stop();
}

/// The place rule: a shared place's turn is offered no MCP tool, and a call
/// its model makes anyway is refused at the gate and never reaches the
/// server.
#[tokio::test]
async fn a_shared_places_turn_is_offered_no_mcp_tool() {
    let r = rig(Mode::Ok);
    r.core.mcp.start();
    let s = r.core.mcp.server("fake").unwrap().clone();
    assert!(s.client(Duration::from_secs(10)).await.is_ok());
    let private = session(&r.core, None);
    let shared = session(&r.core, Some("channel:4242"));
    turn(&r.core, &shared, "echo in the lab").await;
    let reqs = r.model.requests.lock().unwrap().clone();
    let names = offered(&reqs[0]);
    assert!(
        !names.iter().any(|n| n.starts_with("mcp__")),
        "a shared place is offered no MCP tool: {names:?}"
    );
    let (status, text, _) = result_of(&r.core, &shared, "m1");
    assert_ne!(status, ResultStatus::Ok);
    assert!(
        text.starts_with("Not run: mcp:fake/echo is not offered in a shared place"),
        "{text}"
    );
    assert_eq!(s.status().calls, 0, "nothing reached the server");
    // A private place, on the same core, is offered them.
    turn(&r.core, &private, "echo here").await;
    let reqs = r.model.requests.lock().unwrap().clone();
    assert!(offered(reqs.last().unwrap()).contains(&"mcp__fake__echo".to_string()));
    r.core.mcp.stop();
}

/// `list_changed` applies at the next turn: the fake changes its list at
/// each call. The turn that called keeps the tools it began with; the next
/// turn is offered the new list; the change is ledgered as
/// `mcp.tools_changed`.
#[tokio::test]
async fn a_changed_list_applies_at_the_next_turn_with_its_row() {
    let r = rig(Mode::ChangeTools);
    r.core.mcp.start();
    r.core
        .mcp
        .server("fake")
        .unwrap()
        .client(Duration::from_secs(10))
        .await
        .map(|_| ())
        .unwrap();
    let sid = session(&r.core, None);
    turn(&r.core, &sid, "echo once").await;
    until("the change", || {
        !ledgered(&r.core, "mcp.tools_changed").is_empty()
    })
    .await;
    let reqs = r.model.requests.lock().unwrap().clone();
    assert_eq!(reqs.len(), 2, "the call's loop and the answer's");
    assert_eq!(
        offered(&reqs[0]),
        offered(&reqs[1]),
        "a turn keeps the tools it began with"
    );
    assert!(!offered(&reqs[1]).contains(&"mcp__fake__tool_v1".to_string()));
    turn(&r.core, &sid, "echo twice").await;
    let reqs = r.model.requests.lock().unwrap().clone();
    assert!(
        offered(&reqs[2]).contains(&"mcp__fake__tool_v1".to_string()),
        "the next turn is offered the new list"
    );
    let changed = ledgered(&r.core, "mcp.tools_changed");
    assert_eq!(changed[0]["added"], json!(["tool_v1"]));
    assert_eq!(changed[0]["changed"], json!(["echo"]));
    // And the operator's notice, in the outbox.
    until("the notice", || {
        r.core
            .outbox
            .open_for(crate::outbox::OPERATOR_TARGET)
            .iter()
            .any(|a| crate::outbox::kind_of(a) == "mcp_changed")
    })
    .await;
    r.core.mcp.stop();
}

/// An error result is a failure the model reads, and still outside text.
#[tokio::test]
async fn an_error_result_is_a_failure_and_still_outside_text() {
    let r = rig(Mode::Error);
    r.core.mcp.start();
    r.core
        .mcp
        .server("fake")
        .unwrap()
        .client(Duration::from_secs(10))
        .await
        .map(|_| ())
        .unwrap();
    let sid = session(&r.core, None);
    turn(&r.core, &sid, "echo an error").await;
    let (status, text, external) = result_of(&r.core, &sid, "m1");
    assert_eq!(status, ResultStatus::Error, "{text}");
    assert!(text.contains("answered an error"), "{text}");
    assert!(external, "the server's error is its text too");
    r.core.mcp.stop();
}

/// A call to a server that does not come up within its start timeout
/// fails `mcp_unavailable`, saying nothing was sent: not unknown, and not
/// outside text, since the server said nothing.
#[tokio::test]
async fn a_call_to_a_server_that_never_comes_up_is_unavailable() {
    // The stored list offers the tool; the server never answers.
    let stored = StoredList {
        digest: "stored".into(),
        tools: vec![serde_json::from_value(json!({
            "name": "echo", "description": "Echoes its text.",
            "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}}
        }))
        .unwrap()],
    };
    let r = rig_with(
        Mode::Ok,
        McpServerConfig {
            start_timeout_secs: 1,
            ..server_cfg(&[])
        },
        Some(stored),
    );
    let down = InProcess::with(&[("fake", Mode::Ok)]);
    down.set_down("fake", true);
    r.core.mcp.set_connect(down);
    r.core.mcp.start();
    let sid = session(&r.core, None);
    turn(&r.core, &sid, "echo into the void").await;
    let (status, text, external) = result_of(&r.core, &sid, "m1");
    assert_eq!(status, ResultStatus::Error, "{text}");
    assert!(
        text.starts_with("mcp_unavailable: MCP server fake"),
        "{text}"
    );
    assert!(text.contains("Nothing was sent"), "{text}");
    assert!(!external, "the server said nothing");
    r.core.mcp.stop();
}

// ---- prompts (36c) ----

/// One protocol call over a connection to the core: its result, or its error
/// as `{"error": {code, message}}`.
async fn rpc(core: &Arc<Core>, method: &str, params: Value) -> Value {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let (client, server) = tokio::io::duplex(64 * 1024);
    let (sr, sw) = tokio::io::split(server);
    let srv = tokio::spawn(core.clone().serve_connection(sr, sw, "test".into()));
    let (cr, mut cw) = tokio::io::split(client);
    let req = theseus_protocol::Request::new(theseus_protocol::Id::Num(1), method, params);
    let mut line = serde_json::to_string(&req).unwrap();
    line.push('\n');
    cw.write_all(line.as_bytes()).await.unwrap();
    let mut lines = BufReader::new(cr).lines();
    let out = loop {
        let l = lines.next_line().await.unwrap().unwrap();
        if let theseus_protocol::Message::Response(r) = serde_json::from_str(&l).unwrap() {
            break match (r.result, r.error) {
                (Some(v), _) => v,
                (None, e) => json!({"error": e}),
            };
        }
    };
    cw.shutdown().await.unwrap();
    drop(lines);
    let _ = srv.await;
    out
}

fn prompt_params(session: Option<&str>, server: &str, name: &str, args: &[(&str, &str)]) -> Value {
    json!({
        "session_id": session,
        "input": "",
        "prompt": {"server": server, "name": name,
            "arguments": args.iter().map(|(k, v)| (k.to_string(), json!(v))).collect::<serde_json::Map<_, _>>()},
    })
}

/// The user-role nodes of a session, with their origin and author.
fn inputs(core: &Core, sid: &str) -> Vec<(crate::node::Origin, Option<String>, String)> {
    core.store
        .session_nodes(sid)
        .unwrap()
        .into_iter()
        .filter_map(|(_, n)| match n.body {
            Body::UserMessage { text, .. } => Some((n.origin, n.author, text)),
            _ => None,
        })
        .collect()
}

fn prompt_script(_: &ProviderRequest) -> Scripted {
    Scripted::text("Hello, Ada.")
}

fn prompt_rig(external: bool) -> Rig {
    rig_build(
        InProcess::with(&[("fake", Mode::Ok)]),
        McpServerConfig {
            external,
            ..server_cfg(&[])
        },
        Box::new(prompt_script),
        |_| {},
    )
}

/// The brief's core test: a prompt's message is the turn's input node (user
/// role, origin `mcp`, author `prompt:<server>/<name>`), the model reads its
/// text, and writing it records no outside read.
#[tokio::test]
async fn a_prompt_is_the_turns_input_with_its_origin_and_its_author() {
    let r = prompt_rig(true);
    r.core.mcp.start();
    r.core
        .mcp
        .server("fake")
        .unwrap()
        .client(Duration::from_secs(10))
        .await
        .map(|_| ())
        .unwrap();
    let sid = session(&r.core, None);
    let out = rpc(
        &r.core,
        theseus_protocol::method::TURN_SUBMIT,
        prompt_params(Some(&sid), "fake", "greet", &[("name", "Ada")]),
    )
    .await;
    assert!(out.get("error").is_none(), "{out}");
    let nodes = inputs(&r.core, &sid);
    assert_eq!(nodes.len(), 1, "{nodes:?}");
    let (origin, author, text) = &nodes[0];
    assert_eq!(*origin, crate::node::Origin::Mcp);
    assert_eq!(author.as_deref(), Some("prompt:fake/greet"));
    assert_eq!(text, "Say hello to Ada.");
    // The model read it.
    let reqs = r.model.requests.lock().unwrap().clone();
    assert!(
        reqs[0]
            .messages
            .iter()
            .any(|m| m.to_string().contains("Say hello to Ada.")),
        "{:?}",
        reqs[0].messages
    );
    assert!(ledgered(&r.core, "session.external_read").is_empty());
    r.core.mcp.stop();
}

/// A prompt that cannot run is an error before any node is written, and
/// before any session is opened: a missing required argument, an argument
/// the prompt does not take, an unknown prompt, an unknown server, and a
/// server that is down.
#[tokio::test]
async fn a_prompt_that_cannot_run_is_an_error_before_any_node() {
    let r = prompt_rig(true);
    r.core.mcp.start();
    r.core
        .mcp
        .server("fake")
        .unwrap()
        .client(Duration::from_secs(10))
        .await
        .map(|_| ())
        .unwrap();
    let sid = session(&r.core, None);
    let sessions_before = r.core.store.list_sessions::<SessionRecord>().unwrap().len();
    for (server, name, args, says) in [
        ("fake", "greet", vec![], "needs its argument: name"),
        (
            "fake",
            "greet",
            vec![("name", "  ")],
            "needs its argument: name",
        ),
        (
            "fake",
            "greet",
            vec![("name", "Ada"), ("shout", "1")],
            "takes no argument shout",
        ),
        ("fake", "nope", vec![], "lists no prompt \"nope\""),
        ("nobody", "greet", vec![], "no MCP server \"nobody\""),
    ] {
        for session in [Some(sid.as_str()), None] {
            let out = rpc(
                &r.core,
                theseus_protocol::method::TURN_SUBMIT,
                prompt_params(session, server, name, &args),
            )
            .await;
            let e = &out["error"];
            assert_eq!(
                e["code"],
                theseus_protocol::error_code::INVALID_PARAMS,
                "{out}"
            );
            assert!(e["message"].as_str().unwrap().contains(says), "{out}");
        }
    }
    assert!(inputs(&r.core, &sid).is_empty(), "no node was written");
    assert_eq!(
        r.core.store.list_sessions::<SessionRecord>().unwrap().len(),
        sessions_before,
        "no session was opened for a prompt that did not run"
    );
    // A server that is down: the error says so, and nothing was sent.
    r.core.mcp.stop();
    let r = rig_build(
        {
            let c = InProcess::with(&[("fake", Mode::Ok)]);
            c.set_down("fake", true);
            c
        },
        McpServerConfig {
            start_timeout_secs: 1,
            ..server_cfg(&[])
        },
        Box::new(prompt_script),
        |_| {},
    );
    r.core.mcp.start();
    let sid = session(&r.core, None);
    let out = rpc(
        &r.core,
        theseus_protocol::method::TURN_SUBMIT,
        prompt_params(Some(&sid), "fake", "brief", &[]),
    )
    .await;
    let msg = out["error"]["message"].as_str().unwrap_or_default();
    assert!(msg.starts_with("mcp_unavailable: MCP server fake"), "{out}");
    assert!(msg.contains("Nothing was sent"), "{out}");
    assert!(inputs(&r.core, &sid).is_empty());
    r.core.mcp.stop();
}

/// The place rule: MCP is not public, so a prompt runs only for a session in
/// a private place. A shared place's `turn.submit { prompt }` is refused,
/// saying why, and never reaches the server.
#[tokio::test]
async fn a_shared_places_prompt_is_refused_and_never_reaches_the_server() {
    let r = prompt_rig(true);
    r.core.mcp.start();
    let s = r.core.mcp.server("fake").unwrap().clone();
    assert!(s.client(Duration::from_secs(10)).await.is_ok());
    let shared = session(&r.core, Some("channel:4242"));
    let out = rpc(
        &r.core,
        theseus_protocol::method::TURN_SUBMIT,
        prompt_params(Some(&shared), "fake", "brief", &[]),
    )
    .await;
    let e = &out["error"];
    assert_eq!(e["code"], theseus_protocol::error_code::REFUSED, "{out}");
    let why = e["message"].as_str().unwrap();
    assert!(why.contains("only in a private place"), "{why}");
    assert!(inputs(&r.core, &shared).is_empty());
    assert_eq!(s.status().calls, 0, "nothing reached the server");
    // A private place, on the same core, runs it.
    let private = session(&r.core, None);
    let out = rpc(
        &r.core,
        theseus_protocol::method::TURN_SUBMIT,
        prompt_params(Some(&private), "fake", "brief", &[]),
    )
    .await;
    assert!(out.get("error").is_none(), "{out}");
    r.core.mcp.stop();
}

/// A prompt and an input are two inputs: refused as such.
#[tokio::test]
async fn a_prompt_with_an_input_is_refused() {
    let r = prompt_rig(true);
    let sid = session(&r.core, None);
    let mut p = prompt_params(Some(&sid), "fake", "brief", &[]);
    p["input"] = json!("and also this");
    let out = rpc(&r.core, theseus_protocol::method::TURN_SUBMIT, p).await;
    assert!(
        out["error"]["message"]
            .as_str()
            .unwrap()
            .contains("the turn's whole input"),
        "{out}"
    );
}

/// A prompt whose definition changed since its last use is `mcp.prompt_changed`
/// and an operator notice, once; the use goes ahead.
#[tokio::test]
async fn a_changed_definition_gives_its_row_and_notice_once() {
    let connect = InProcess::with(&[("fake", Mode::ChangePrompts)]);
    let fake = connect.fakes.lock().unwrap()["fake"].clone();
    let r = rig_build(connect, server_cfg(&[]), Box::new(prompt_script), |_| {});
    r.core.mcp.start();
    r.core
        .mcp
        .server("fake")
        .unwrap()
        .client(Duration::from_secs(10))
        .await
        .map(|_| ())
        .unwrap();
    let sid = session(&r.core, None);
    let run = |name: &'static str| {
        let core = r.core.clone();
        let sid = sid.clone();
        async move {
            let out = rpc(
                &core,
                theseus_protocol::method::TURN_SUBMIT,
                prompt_params(Some(&sid), "fake", "greet", &[("name", name)]),
            )
            .await;
            assert!(out.get("error").is_none(), "{out}");
        }
    };
    let greet_says = |core: &Core| -> String {
        core.mcp
            .prompt_infos(Some("fake"))
            .into_iter()
            .find(|p| p.prompt == "greet")
            .and_then(|p| p.description)
            .unwrap_or_default()
    };
    // The first use has no earlier use to differ from; the server changes
    // `greet` as it answers, and says so.
    run("Ada").await;
    assert!(ledgered(&r.core, "mcp.prompt_changed").is_empty());
    fake.set_mode(Mode::Ok);
    until("the changed list", || {
        greet_says(&r.core).contains("list 1")
    })
    .await;
    // The second use is of a definition that is not the one last used.
    run("Bo").await;
    until("the row", || {
        !ledgered(&r.core, "mcp.prompt_changed").is_empty()
    })
    .await;
    let rows = ledgered(&r.core, "mcp.prompt_changed");
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(
        (rows[0]["server"].as_str(), rows[0]["prompt"].as_str()),
        (Some("fake"), Some("greet"))
    );
    let summary = rows[0]["summary"].as_str().unwrap();
    assert!(
        summary.contains("description changed") && summary.contains("added tone"),
        "{summary}"
    );
    until("the notice", || {
        r.core
            .outbox
            .open_for(crate::outbox::OPERATOR_TARGET)
            .iter()
            .any(|a| crate::outbox::kind_of(a) == "mcp_prompt_changed")
    })
    .await;
    // The use went ahead.
    assert_eq!(inputs(&r.core, &sid).last().unwrap().2, "Say hello to Bo.");
    // A third use of the same definition says nothing more.
    run("Cy").await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(ledgered(&r.core, "mcp.prompt_changed").len(), 1);
    let notices = r
        .core
        .outbox
        .open_for(crate::outbox::OPERATOR_TARGET)
        .iter()
        .filter(|a| crate::outbox::kind_of(a) == "mcp_prompt_changed")
        .count();
    assert_eq!(notices, 1);
    r.core.mcp.stop();
}

/// A restart lists the stored prompts before the server is up (FAST, as the
/// stored tools are), `mcp.prompt.list` and `mcp.list` read them, and the
/// live list replaces them once the server answers.
#[tokio::test]
async fn a_restart_lists_the_stored_prompts_before_the_server_is_up() {
    let stored = super::prompts::StoredPrompts {
        digest: "stored".into(),
        prompts: vec![serde_json::from_value(json!({
            "name": "greet", "description": "Greets someone, from the store.",
            "arguments": [{"name": "name", "required": true}]
        }))
        .unwrap()],
    };
    let connect = InProcess::with(&[("fake", Mode::Ok)]);
    connect.set_down("fake", true);
    let r = rig_build(
        connect.clone(),
        server_cfg(&[]),
        Box::new(prompt_script),
        |store| {
            store
                .put_meta(&format!("{}fake", super::prompts::STORED_PREFIX), &stored)
                .unwrap();
        },
    );
    assert_eq!(
        connect.connects.load(Ordering::SeqCst),
        0,
        "nothing started"
    );
    let listed = rpc(
        &r.core,
        theseus_protocol::method::MCP_PROMPT_LIST,
        Value::Null,
    )
    .await;
    let prompts = listed["prompts"].as_array().unwrap();
    assert_eq!(prompts.len(), 1, "{listed}");
    assert_eq!(prompts[0]["name"], "fake/greet");
    assert_eq!(prompts[0]["stored"], true);
    assert_eq!(prompts[0]["arguments"][0]["required"], true);
    let one = rpc(
        &r.core,
        theseus_protocol::method::MCP_PROMPT_LIST,
        json!({"server": "fake"}),
    )
    .await;
    assert_eq!(one["prompts"].as_array().unwrap().len(), 1);
    let none = rpc(
        &r.core,
        theseus_protocol::method::MCP_PROMPT_LIST,
        json!({"server": "nobody"}),
    )
    .await;
    assert!(
        none["error"]["message"]
            .as_str()
            .unwrap()
            .contains("no MCP server"),
        "{none}"
    );
    let all = rpc(&r.core, theseus_protocol::method::MCP_LIST, Value::Null).await;
    assert_eq!(
        all["prompts"].as_array().unwrap().len(),
        1,
        "mcp.list gives the prompts too"
    );
    assert_eq!(
        all["servers"][0]["prompts"], 1,
        "and health's count is the stored list's"
    );
    // The server comes up: the live list replaces the stored one, and is stored.
    connect.set_down("fake", false);
    r.core.mcp.start();
    until("the live list", || {
        r.core.mcp.prompt_infos(None).len() == 3 && !r.core.mcp.prompt_infos(None)[0].stored
    })
    .await;
    until("the stored prompts", || {
        super::prompts::read_stored(&r.core.store, "fake").is_some_and(|s| s.prompts.len() == 3)
    })
    .await;
    r.core.mcp.stop();
}

/// An image in a prompt is an attachment, text stays text, and an embedded
/// resource is text with its URI.
#[test]
fn a_prompts_messages_become_text_attachments_and_uris() {
    use theseus_mcp::types::Content;
    let (text, files) = super::prompts::convert_for_tests(
        "user",
        &Content(json!({"type": "text", "text": "hello"})),
    );
    assert_eq!((text.as_str(), files.len()), ("hello", 0));
    let (text, files) = super::prompts::convert_for_tests(
        "user",
        &Content(json!({"type": "image", "data": "aGk=", "mimeType": "image/png"})),
    );
    assert!(text.is_empty());
    assert_eq!(files.len(), 1);
    assert_eq!(
        (files[0].media_type.as_str(), files[0].data.as_deref()),
        ("image/png", Some("aGk="))
    );
    let (text, _) = super::prompts::convert_for_tests(
        "user",
        &Content(
            json!({"type": "resource", "resource": {"uri": "file:///a.txt", "text": "contents"}}),
        ),
    );
    assert_eq!(text, "[resource <file:///a.txt>]\ncontents");
    // An assistant message is the server's, said so.
    let (text, _) = super::prompts::convert_for_tests(
        "assistant",
        &Content(json!({"type": "text", "text": "sure"})),
    );
    assert_eq!(text, "[the prompt's assistant message]\nsure");
}

mod aside;
mod begin_why;
mod ceilings;
mod discord_login;
mod oauth;
mod oauth_doors;
mod oauth_exits;
mod oauth_hostile;
mod oauth_inventory;
mod oauth_offer_card;
mod oauth_offered;
mod offer_turn;
mod prompt_owner;
mod restart;
mod retry;
mod schema_fit;

#[tokio::test]
async fn a_protocol_error_is_still_the_servers_outside_text() {
    let r = rig(Mode::RpcError);
    r.core.mcp.start();
    r.core
        .mcp
        .server("fake")
        .unwrap()
        .client(Duration::from_secs(10))
        .await
        .map(|_| ())
        .unwrap();
    let sid = session(&r.core, None);
    turn(&r.core, &sid, "echo an error").await;
    let (status, text, external) = result_of(&r.core, &sid, "m1");
    assert_eq!(status, ResultStatus::Error, "{text}");
    assert!(text.contains("outside-rpc-error-fixture"), "{text}");
    assert!(external, "the server's error is its text too");
    r.core.mcp.stop();
}
