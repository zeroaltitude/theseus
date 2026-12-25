//! The language-server board and its tools (L2, theseus-n88g.8; issue 143), against theseus-lsp's fake served in this
//! process behind the board's dial: the read tools, a connection at the first call and one per server, what serves a
//! file, the place rule, the rename's gate, a cancel's `$/cancelRequest`, and the requests' spans and metric.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use theseus_lsp::fake::{Config as FakeConfig, Fake};
use theseus_tools::{Tool, ToolCtx};

use crate::config::LspServerConfig;
use crate::ledger::LedgerRow;
use crate::lsp::{Board, Dial, Dialed};
use crate::policy::Posture;
use crate::provider::FakeProvider;
use crate::store::Store;
use crate::{Config, Core};

/// The fake, served in this process over pipes, at every address, as a broker with its server behind it: each
/// connection counted, with its address. A `cfg` set later is the next connection's.
#[derive(Default)]
pub(crate) struct InProcess {
    pub(crate) dials: Mutex<Vec<PathBuf>>,
    pub(crate) cfg: Mutex<Option<FakeConfig>>,
    /// Nothing answers: the next connections are refused.
    pub(crate) down: AtomicBool,
}

impl InProcess {
    pub(crate) fn count(&self) -> usize {
        self.dials.lock().unwrap().len()
    }
}

impl Dial for InProcess {
    fn dial(&self, address: &Path) -> Dialed {
        self.dials.lock().unwrap().push(address.to_path_buf());
        if self.down.load(Ordering::SeqCst) {
            return Box::pin(async { Err(std::io::ErrorKind::NotFound.into()) });
        }
        let (client, server) = tokio::io::duplex(1 << 20);
        let (sr, sw) = tokio::io::split(server);
        let cfg = self.cfg.lock().unwrap().clone().unwrap_or_default();
        tokio::spawn(Fake::serve(cfg, sr, sw));
        let (cr, cw) = tokio::io::split(client);
        Box::pin(async { Ok(theseus_lsp::Server::pipes(cr, cw)) })
    }
}

/// Where a test's servers are said to be: beside its project, in a directory of their own.
pub(crate) fn address(work: &Path, name: &str) -> PathBuf {
    work.with_file_name("run").join(format!("{name}.sock"))
}

/// `[lsp]` on, with the fake as the server `fake` of `work`'s `.fake` files, and as `far` of the `.far` files under
/// its `sub/`.
pub(crate) fn lsp_config(cfg: &mut Config, work: &Path) {
    let entry = |ext: &str, root: PathBuf| LspServerConfig {
        extensions: vec![ext.into()],
        root: Some(root.display().to_string()),
        connect: Some(address(work, ext).display().to_string()),
        ..Default::default()
    };
    cfg.lsp.enabled = true;
    cfg.lsp.servers = [
        ("fake".to_string(), entry("fake", work.to_path_buf())),
        ("far".to_string(), entry("far", work.join("sub"))),
    ]
    .into();
}

/// A project: `a.fake` defines `total`, which `b.fake` uses; `a.fake`'s
/// fourth line holds a planted error. `sub/` is a project of its own, of `.far` files.
pub(crate) fn project(dir: &Path) -> PathBuf {
    let work = dir.join("work");
    std::fs::create_dir_all(work.join("sub")).unwrap();
    std::fs::write(
        work.join("a.fake"),
        "def total\nlet x = total\nlet y = 2\nERROR here\n",
    )
    .unwrap();
    std::fs::write(work.join("b.fake"), "use total here\n").unwrap();
    std::fs::write(work.join("sub/c.far"), "def other\n").unwrap();
    work.canonicalize().unwrap()
}

struct Rig {
    _dir: tempfile::TempDir,
    work: PathBuf,
    board: Arc<Board>,
    spawner: Arc<InProcess>,
    rows: Arc<Mutex<Vec<LedgerRow>>>,
}

fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let work = project(dir.path());
    let mut cfg = Config::example();
    lsp_config(&mut cfg, &work);
    let board = Board::new(&cfg.lsp, vec![]);
    let spawner = Arc::new(InProcess::default());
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

    /// One call, planned and run as the runtime runs an async tool.
    async fn call(&self, name: &str, input: Value) -> Result<String, String> {
        let t = self.tool(name);
        t.plan(&input, &self.ctx())?;
        t.run_async(&input, &self.ctx())
            .await
            .map(|(o, _)| o.text)
            .map_err(|f| f.message)
    }

    fn kinds(&self) -> Vec<String> {
        self.rows
            .lock()
            .unwrap()
            .iter()
            .map(|r| r.kind.clone())
            .collect()
    }
}

/// Definition, references, hover, an outline, workspace symbols, and
/// diagnostics, each through its tool; no connection before the first call,
/// one per server after, and its facts and health.
#[tokio::test]
async fn the_read_tools_answer_and_a_server_is_connected_to_at_its_first_call() {
    let r = rig();
    assert_eq!(r.spawner.count(), 0, "no connection before the first call");
    assert!(r.board.health().iter().all(|s| s.state == "not asked"));
    let a = r.work.join("a.fake");
    let at = |line: u32| json!({"path": a, "line": line, "symbol": "total"});

    let def = r.call("lsp.definition", at(2)).await.unwrap();
    assert!(def.starts_with(&format!("{}:1:5", a.display())), "{def}");
    assert!(
        def.contains("     1\tdef total") && def.contains(" — function total, line 1\n"),
        "{def}"
    );
    let refs = r.call("lsp.references", at(1)).await.unwrap();
    assert!(
        refs.starts_with("3 references to `total` in 2 files:"),
        "{refs}"
    );
    assert!(
        refs.contains("b.fake (1)") && refs.contains("      1: use total here"),
        "{refs}"
    );
    let hover = r.call("lsp.hover", at(2)).await.unwrap();
    assert_eq!(hover, "`total`: a fake symbol");
    let outline = r.call("lsp.symbols", json!({"path": a})).await.unwrap();
    assert!(outline.contains("function total — line 1"), "{outline}");
    let found = r
        .call("lsp.symbols", json!({"query": "tot"}))
        .await
        .unwrap();
    assert!(
        found.contains("function total — ") && found.contains("a.fake:1"),
        "{found}"
    );
    let diags = r.call("lsp.diagnostics", json!({"path": a})).await.unwrap();
    assert!(
        diags.contains(":4:1 error [F1]: planted error (fake)"),
        "{diags}"
    );
    let open = r.call("lsp.diagnostics", json!({})).await.unwrap();
    assert!(open.contains("planted error"), "{open}");
    // The symbol's addressing is checked before any server is asked.
    let e = r
        .call("lsp.hover", json!({"path": a, "line": 2, "symbol": "nope"}))
        .await
        .unwrap_err();
    assert!(e.contains("`nope` is not on line 2"), "{e}");

    assert_eq!(r.spawner.count(), 1, "one connection for the root");
    let c = r.work.join("sub/c.far");
    r.call(
        "lsp.hover",
        json!({"path": c, "line": 1, "symbol": "other"}),
    )
    .await
    .unwrap();
    r.call("lsp.hover", at(1)).await.unwrap();
    assert_eq!(
        *r.spawner.dials.lock().unwrap(),
        [address(&r.work, "fake"), address(&r.work, "far")],
        "one connection per server, each made once"
    );
    let h = r.board.health();
    assert_eq!(h.len(), 2, "{h:?}");
    assert!(
        h.iter().map(|s| s.server.as_str()).eq(["fake", "far"])
            && h.iter().all(|s| s.state == "ready"),
        "{h:?}"
    );
    // The definition's body asks for its file's symbols too (issue 136), and a part of a name the outline of each file
    // that holds it (issue 162).
    assert_eq!(h[0].requests, 10, "{h:?}");
    assert_eq!(r.kinds(), ["lsp.connected", "lsp.connected"]);
    // A file no server serves is refused at its plan, with what is served.
    let e = r
        .tool("lsp.hover")
        .plan(
            &json!({"path": "notes.md", "line": 1, "symbol": "x"}),
            &r.ctx(),
        )
        .unwrap_err();
    assert!(e.contains("no language server serves .md files"), "{e}");
}

/// A cancelled call (its task aborted, as a cancel and `/stop` abort an
/// async call) sends `$/cancelRequest`, and the server stays up.
#[tokio::test]
async fn a_cancel_sends_cancel_request_and_the_server_stays_up() {
    let r = rig();
    *r.spawner.cfg.lock().unwrap() = Some(FakeConfig {
        slow_ms: 60_000,
        ..FakeConfig::default()
    });
    let input = json!({"path": r.work.join("a.fake"), "line": 1, "symbol": "total"});
    let t = r.tool("lsp.references");
    let task = tokio::spawn(t.run_async(&input, &r.ctx()));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while r
        .board
        .up()
        .first()
        .is_none_or(|l| l.client.in_flight() == 0)
    {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the request never went out"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    let live = r.board.up().pop().expect("still up");
    assert_eq!(live.client.cancels_sent(), 1);
    let seen = live.client.request("fake/seen", Value::Null).await.unwrap();
    assert_eq!(seen["cancels"].as_array().unwrap().len(), 1, "{seen}");
    assert_eq!(r.spawner.count(), 1);
}

/// The requests a call's task made are its spans, `lsp.request` with
/// `lsp.server` and `lsp.method`, taken once.
#[tokio::test]
async fn a_calls_requests_are_its_spans() {
    let r = rig();
    let input = json!({"path": r.work.join("a.fake"), "line": 1, "symbol": "total"});
    let task = tokio::spawn(r.tool("lsp.definition").run_async(&input, &r.ctx()));
    let id = task.id();
    task.await.unwrap().unwrap();
    r.board.bind(id, "tu_1");
    let origin = std::time::Instant::now() - Duration::from_secs(1);
    let spans = r.board.spans("tu_1", |i| {
        i.saturating_duration_since(origin).as_micros() as u64
    });
    // The definition, then its file's symbols for its body (issue 136).
    assert_eq!(spans.len(), 2, "{spans:?}");
    assert_eq!(spans[0].name, "lsp.request");
    assert_eq!(spans[0].attrs["lsp.server"], "fake");
    assert_eq!(spans[0].attrs["lsp.method"], "textDocument/definition");
    assert_eq!(spans[0].attrs["outcome"], "ok");
    assert!(r.board.spans("tu_1", |_| 0).is_empty(), "taken once");
}

/// A core with `[lsp]` on over the fake, and `tweak` on its config.
fn core_in(
    dir: &Path,
    tweak: impl FnOnce(&mut Config, &Path),
) -> (Arc<Core>, PathBuf, Arc<InProcess>) {
    let work = project(dir);
    let mut cfg = Config::example();
    cfg.server.state_dir = dir.to_string_lossy().into_owned();
    cfg.tools.projects_dir = Some(work.to_string_lossy().into_owned());
    cfg.tools.roots = vec![];
    cfg.policy.enforcement = Posture::Notify;
    lsp_config(&mut cfg, &work);
    tweak(&mut cfg, &work);
    let store = Store::open(&dir.join("store")).unwrap();
    let core = Core::build(crate::rpc::Parts::for_tests(
        cfg,
        Arc::new(FakeProvider::scripted(vec![])),
        store,
    ))
    .unwrap();
    let spawner = Arc::new(InProcess::default());
    core.tools.lsp.as_ref().unwrap().set_dial(spawner.clone());
    (core, work, spawner)
}

/// The gate's decision for a call, as `toolrun`'s gate makes it for an L0
/// call.
fn decided(core: &Core, name: &str, input: &Value) -> crate::policy::Decision {
    let rt = &core.tools;
    let tool = rt.registry.get(name).unwrap().clone();
    let plan = tool.plan(input, &rt.ctx).unwrap();
    rt.policy.decide_with(tool.as_ref(), &plan, None)
}

/// The place rule: a language server reads the whole project, so no
/// `lsp.*` tool is offered in a shared place, even with public paths, and
/// the gate refuses one; a private place is offered them all.
#[tokio::test]
async fn a_shared_place_is_offered_no_lsp_tool() {
    let dir = tempfile::tempdir().unwrap();
    let (core, work, _) = core_in(dir.path(), |cfg, work| {
        cfg.places.public_paths = vec![work.to_string_lossy().into_owned()];
    });
    use crate::places::PlaceClass;
    let names = |c: PlaceClass| -> Vec<String> {
        core.tools
            .definitions_for(c.into())
            .iter()
            .map(|d| d["name"].as_str().unwrap().to_string())
            .collect()
    };
    let private = names(PlaceClass::Private);
    for n in crate::lsp::NAMES {
        assert!(private.contains(&theseus_tools::wire_name(n)), "{n}");
    }
    let shared = names(PlaceClass::Shared);
    assert!(
        shared.contains(&"fs_read".to_string()),
        "public paths offer the file tools"
    );
    assert!(!shared.iter().any(|n| n.starts_with("lsp_")), "{shared:?}");
    assert!(!shared.iter().any(|n| n.starts_with("code_")), "{shared:?}");
    let plan = core
        .tools
        .registry
        .get("lsp.hover")
        .unwrap()
        .plan(
            &json!({"path": work.join("a.fake"), "line": 1, "symbol": "total"}),
            &core.tools.ctx,
        )
        .unwrap();
    let why = crate::places::refusal(
        PlaceClass::Shared,
        "lsp.hover",
        &plan,
        &core.tools.public_roots,
    );
    assert!(why.is_some_and(|w| w.contains("not offered in a shared place")));
    assert!(!core
        .tools
        .system_note_for(PlaceClass::Shared.into())
        .contains("lsp"));
}

/// A rename: its plan shows the diff (but for a file this session may not
/// read, whose lines it does not show) and keeps it by digest, writing
/// nothing; its apply is gated as a write of every file it names, so one on
/// the floor waits, and one outside the roots does not; applied, it writes
/// exactly the plan's edit, and refuses a file changed since. The held file
/// was on the approve list until the owner retired it (2026-11-03,
/// theseus-c4i8m); the floor holds it now, and the config file is a floor
/// path a test can point at one file (the token file was, until issue 116
/// made it a key, which is told and not asked).
#[tokio::test]
async fn a_rename_is_gated_on_every_file_it_writes() {
    let dir = tempfile::tempdir().unwrap();
    let (core, work, _) = core_in(dir.path(), |cfg, work| {
        cfg.config_file = Some(work.join("b.fake"));
    });
    let rt = &core.tools;
    let plan_tool = rt.registry.get("lsp.rename.plan").unwrap().clone();
    let input =
        json!({"path": work.join("a.fake"), "line": 2, "symbol": "total", "new_name": "sum"});
    let out = plan_tool.run_async(&input, &rt.ctx).await.unwrap().0;
    assert!(
        out.text
            .contains("Rename `total` to `sum` (fake): 3 edits in 2 files."),
        "{}",
        out.text
    );
    // The floor's file is planned, never shown (review r1, finding 3).
    assert!(
        out.text.contains(
            "b.fake: 1 edit (in a place this session may not read: its lines are not shown"
        ) && !out.text.contains("use total here"),
        "{}",
        out.text
    );
    assert_eq!(
        std::fs::read_to_string(work.join("b.fake")).unwrap(),
        "use total here\n",
        "the plan writes nothing"
    );
    let digest = out.meta["digest"].as_str().unwrap().to_string();
    let apply = json!({"digest": digest});
    let d = decided(&core, "lsp.rename", &apply);
    assert_eq!(d.posture, Posture::Approve, "{}", d.reason);
    assert!(d.floor, "the floor holds b.fake: {}", d.reason);
    assert!(d.reason.contains("b.fake"), "{}", d.reason);
    let plan = rt
        .registry
        .get("lsp.rename")
        .unwrap()
        .plan(&apply, &rt.ctx)
        .unwrap();
    assert!(
        plan.summary.contains("write ")
            && plan.summary.contains("a.fake")
            && plan.summary.contains("b.fake")
    );
    assert!(plan
        .resources
        .iter()
        .all(|r| r.access == theseus_tools::Access::Write));

    // Outside the roots: the call's own order labels the write once
    // (theseus-m9fdg: the roots are a label, not a gate).
    let outside = theseus_tools::Plan {
        resources: vec![theseus_tools::Resource {
            path: PathBuf::from("/elsewhere/x.fake"),
            access: theseus_tools::Access::Write,
        }],
        summary: "rename".into(),
        ..Default::default()
    };
    let tool = rt.registry.get("lsp.rename").unwrap().clone();
    let d = rt.policy.decide_with(tool.as_ref(), &outside, None);
    assert_ne!(d.posture, Posture::Approve, "{}", d.reason);
    assert_eq!(
        d.reason
            .matches("wrote outside your project folder: /elsewhere/x.fake (roots: ")
            .count(),
        1,
        "{}",
        d.reason
    );

    // Applied (as the operator's approval would run it): exactly the edit.
    let wrote = tool.run_async(&apply, &rt.ctx).await.unwrap().0;
    assert!(
        wrote.text.starts_with("Renamed `total` to `sum`: wrote "),
        "{}",
        wrote.text
    );
    assert_eq!(
        std::fs::read_to_string(work.join("b.fake")).unwrap(),
        "use sum here\n"
    );
    assert!(std::fs::read_to_string(work.join("a.fake"))
        .unwrap()
        .starts_with("def sum\nlet x = sum\n"));
    // A digest applies once, and a file changed since its plan is refused.
    let e = tool.plan(&apply, &rt.ctx).unwrap_err();
    assert!(e.contains("no rename plan"), "{e}");
    let input = json!({"path": work.join("a.fake"), "line": 1, "symbol": "sum", "new_name": "s2"});
    let out = plan_tool.run_async(&input, &rt.ctx).await.unwrap().0;
    std::fs::write(work.join("b.fake"), "use sum here, changed\n").unwrap();
    let apply = json!({"digest": out.meta["digest"]});
    let e = tool.run_async(&apply, &rt.ctx).await.unwrap_err().message;
    assert!(
        e.contains("changed since plan") && e.contains("nothing was written"),
        "{e}"
    );
    assert!(std::fs::read_to_string(work.join("a.fake"))
        .unwrap()
        .starts_with("def sum\n"));
}

/// Without a posture of its own and with nothing protected, an applied
/// rename takes the inherited posture (here `notify`), whose notice names
/// every file it writes.
#[tokio::test]
async fn a_renames_notice_names_every_file_it_writes() {
    let dir = tempfile::tempdir().unwrap();
    let (core, work, _) = core_in(dir.path(), |_, _| {});
    let rt = &core.tools;
    let input =
        json!({"path": work.join("a.fake"), "line": 1, "symbol": "total", "new_name": "sum"});
    let out = rt
        .registry
        .get("lsp.rename.plan")
        .unwrap()
        .run_async(&input, &rt.ctx)
        .await
        .unwrap()
        .0;
    let d = decided(&core, "lsp.rename", &json!({"digest": out.meta["digest"]}));
    assert_eq!(d.posture, Posture::Notify, "{}", d.reason);
    let plan = rt
        .registry
        .get("lsp.rename")
        .unwrap()
        .plan(&json!({"digest": out.meta["digest"]}), &rt.ctx)
        .unwrap();
    for f in ["a.fake", "b.fake"] {
        assert!(
            plan.summary.contains(&work.join(f).display().to_string()),
            "{}",
            plan.summary
        );
    }
}

/// `[lsp]` off (the default): no board, no `lsp.*` tool, and no health block.
#[tokio::test]
async fn lsp_off_is_no_board_and_no_tools() {
    let dir = tempfile::tempdir().unwrap();
    let (core, _, _) = core_in(dir.path(), |cfg, _| cfg.lsp.enabled = true);
    assert!(core.health().lsp.is_some_and(|l| l.len() == 2));
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = Config::example();
    cfg.server.state_dir = dir.path().to_string_lossy().into_owned();
    let store = Store::open(&dir.path().join("store")).unwrap();
    let core = Core::build(crate::rpc::Parts::for_tests(
        cfg,
        Arc::new(FakeProvider::scripted(vec![])),
        store,
    ))
    .unwrap();
    assert!(core.tools.lsp.is_none() && core.health().lsp.is_none());
    assert!(core.tools.registry.all().all(|t| t.family() != "lsp"));
}

/// A broker's socket is out of every job's reach, whenever its service starts: its whole directory is covered, and made
/// first when it is not there, since a mask covers only what exists when a job starts.
#[tokio::test]
async fn a_brokers_socket_directory_is_covered_before_its_service_starts() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let run = dir.path().join("run/theseus-lsp");
    let (core, _, _) = core_in(dir.path(), |cfg, _| {
        cfg.lsp.servers.get_mut("fake").unwrap().connect =
            Some(run.join("a.sock").display().to_string());
    });
    assert!(run.is_dir(), "made before any job starts");
    let mode = std::fs::metadata(&run).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o700);
    let mask = core.tools.sandbox.mask_for(&[]);
    assert!(mask.hide.contains(&run), "{:?}", mask.hide);
}

/// A socket's directory that is not there and cannot be made could not be covered from a job that starts first: its
/// server is not used in that daemon's life, and health and the call say why.
#[tokio::test]
async fn a_server_whose_socket_cannot_be_covered_is_not_used() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("file"), "").unwrap();
    let (core, work, spawner) = core_in(dir.path(), |cfg, _| {
        cfg.lsp.servers.get_mut("fake").unwrap().connect =
            Some(dir.path().join("file/run/a.sock").display().to_string());
    });
    let tool = core.tools.registry.get("lsp.hover").unwrap().clone();
    let input = json!({"path": work.join("a.fake"), "line": 1, "symbol": "total"});
    let e = tool.run_async(&input, &core.tools.ctx).await.unwrap_err();
    assert!(
        e.message
            .contains("its directory is not there and could not be made"),
        "{}",
        e.message
    );
    assert_eq!(spawner.count(), 0);
    let h = core.health().lsp.unwrap();
    let fake = h.iter().find(|s| s.server == "fake").unwrap();
    assert_eq!(fake.state, "not used", "no later call asks it");
    let why = fake.why.as_deref().unwrap();
    assert!(why.starts_with("its directory is not there"), "{why}");
}
