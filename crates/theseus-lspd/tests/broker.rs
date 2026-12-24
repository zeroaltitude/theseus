//! The broker in this process, before the scripted fake server over pipes: raw messages on its socket where the wire is
//! what is tested, the client library where a real client's view is.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use theseus_lsp::broker::{Attach, Hello, BUSY, KEY, STATUS, WRONG_ROOT};
use theseus_lsp::client::Server;
use theseus_lsp::fake::{Config as FakeConfig, Diagnostics, Fake};
use theseus_lsp::{framing, jsonrpc, Client, Freshness, Options};
use theseus_lspd::config::{Config, Ready};
use tokio::io::BufReader;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::UnixStream;
use tokio::sync::{oneshot, Notify};

/// A broker on a scratch root, its server the fake as `cfg` scripts it.
struct Rig {
    dir: tempfile::TempDir,
    root: PathBuf,
    socket: PathBuf,
    stop: Option<oneshot::Sender<()>>,
    run: tokio::task::JoinHandle<anyhow::Result<()>>,
}

fn config(dir: &Path, more: &str) -> Config {
    let root = dir.join("ledger");
    std::fs::create_dir_all(&root).unwrap();
    let text = format!(
        "command = [\"fake\"]\nroot = {:?}\nsocket = {:?}\nlanguages = [\"fake\"]\nstop_grace_secs = 1\n{more}",
        root.display().to_string(),
        dir.join("run/ledger.sock").display().to_string()
    );
    Config::parse("ledger", &text, &|_| None).unwrap()
}

/// The machine has `mib` available from now on.
fn available(meminfo: &Path, mib: u64) {
    let text = format!("MemTotal: 99999999 kB\nMemAvailable:   {} kB\n", mib * 1024);
    std::fs::write(meminfo, text).unwrap();
}

/// A fake that says nothing until `gate` lets it: a server that is slow to start.
fn held(cfg: FakeConfig, gate: Arc<Notify>) -> Server {
    let (ours, theirs) = tokio::io::duplex(1 << 16);
    let (r, w) = tokio::io::split(theirs);
    tokio::spawn(async move {
        gate.notified().await;
        Fake::serve(cfg, r, w).await
    });
    let (r, w) = tokio::io::split(ours);
    Server::pipes(r, w)
}

/// A server that answers `initialize` and nothing after it, its `shutdown` neither.
fn mute() -> Server {
    let (ours, theirs) = tokio::io::duplex(1 << 16);
    let (r, mut w) = tokio::io::split(theirs);
    tokio::spawn(async move {
        let mut r = BufReader::new(r);
        while let Ok(Some(body)) = framing::read_message(&mut r, 64 << 20).await {
            let m: Value = serde_json::from_slice(&body).unwrap();
            if m["method"] == "initialize" {
                let a = jsonrpc::response(m["id"].clone(), json!({ "capabilities": {} }));
                let _ = framing::write_message(&mut w, a.to_string().as_bytes()).await;
            }
        }
        std::future::pending::<()>().await;
    });
    let (r, w) = tokio::io::split(ours);
    Server::pipes(r, w)
}

/// Until `is`, for ten seconds.
async fn until(what: &str, mut is: impl FnMut() -> bool) {
    for _ in 0..1000 {
        if is() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("not in 10 s: {what}");
}

fn pipes(cfg: FakeConfig) -> Server {
    let (ours, theirs) = tokio::io::duplex(1 << 16);
    let (r, w) = tokio::io::split(theirs);
    tokio::spawn(Fake::serve(cfg, r, w));
    let (r, w) = tokio::io::split(ours);
    Server::pipes(r, w)
}

impl Rig {
    fn start(fake: FakeConfig, more: &str) -> Self {
        Self::with(more, |_| pipes(fake))
    }

    fn with(more: &str, server: impl FnOnce(&Path) -> Server) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let cfg = config(dir.path(), more);
        let (root, socket) = (cfg.root.clone(), cfg.socket.clone());
        let (stop, stopped) = oneshot::channel::<()>();
        let server = server(&root);
        let run = tokio::spawn(theseus_lspd::serve(cfg, server, async {
            let _ = stopped.await;
        }));
        Self {
            dir,
            root,
            socket,
            stop: Some(stop),
            run,
        }
    }

    /// A broker whose file has the server rest as `rest` says, on a machine with what `free` (`/proc/meminfo`'s words) says is
    /// available; each server started after the first is another fake. How many were started again is the last answer.
    fn resting(fake: FakeConfig, rest: &str) -> (Self, PathBuf, Arc<AtomicUsize>) {
        let next = fake.clone();
        Self::resting_with(rest, 1, pipes(fake), move || pipes(next.clone()))
    }

    /// [`Rig::resting`] with its first server and the maker of the next ones, and a server's grace in seconds.
    fn resting_with(
        rest: &str,
        grace: u64,
        first: Server,
        next: impl FnMut() -> Server + Send + 'static,
    ) -> (Self, PathBuf, Arc<AtomicUsize>) {
        Self::resting_as(rest, first, next, |c| {
            c.stop_grace = Duration::from_secs(grace)
        })
    }

    /// [`Rig::resting_with`], its times as `set` says.
    fn resting_as(
        rest: &str,
        first: Server,
        mut next: impl FnMut() -> Server + Send + 'static,
        set: impl FnOnce(&mut Config),
    ) -> (Self, PathBuf, Arc<AtomicUsize>) {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = config(dir.path(), &format!("[rest]\n{rest}"));
        set(&mut cfg);
        let free = dir.path().join("meminfo");
        cfg.rest.as_mut().unwrap().meminfo = free.clone();
        available(&free, 1000);
        let (root, socket) = (cfg.root.clone(), cfg.socket.clone());
        let (stop, stopped) = oneshot::channel::<()>();
        let started = Arc::new(AtomicUsize::new(0));
        let n = started.clone();
        let again: theseus_lspd::Again = Box::new(move || {
            let server = next();
            n.fetch_add(1, Ordering::SeqCst);
            Ok(server)
        });
        let run = tokio::spawn(theseus_lspd::serve_again(cfg, first, Some(again), async {
            let _ = stopped.await;
        }));
        let rig = Self {
            dir,
            root,
            socket,
            stop: Some(stop),
            run,
        };
        (rig, free, started)
    }

    /// Until the server was started again `n` times.
    async fn rested(&self, n: u64) -> Hello {
        for _ in 0..400 {
            let s = self.status().await;
            if s.rests >= n && s.ready {
                return s;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("it did not rest {n} times in 10 s");
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let p = self.root.join(name);
        std::fs::write(&p, text).unwrap();
        p
    }

    async fn up(&self) {
        for _ in 0..1000 {
            if self.socket.exists() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("no socket in 5 s");
    }

    async fn raw(&self) -> Raw {
        self.up().await;
        let (r, w) = UnixStream::connect(&self.socket)
            .await
            .unwrap()
            .into_split();
        Raw {
            r: BufReader::new(r),
            w,
        }
    }

    /// A connection attached with raw messages, and its `initialize` answer.
    async fn attached(&self) -> (Raw, Value) {
        let mut raw = self.raw().await;
        let answer = raw.initialize(&self.root).await;
        (raw, answer)
    }

    /// The client library, attached.
    async fn client(&self) -> Client {
        self.up().await;
        let (r, w) = UnixStream::connect(&self.socket)
            .await
            .unwrap()
            .into_split();
        let mut o = Options::new(&self.root);
        o.initialization_options = Attach {
            root: self.root.clone(),
        }
        .options();
        Client::start(Server::pipes(r, w), o).await.unwrap().0
    }

    async fn status(&self) -> Hello {
        serde_json::from_value(theseus_lspd::status(&self.socket).await.unwrap()).unwrap()
    }

    /// The fake's own account, asked through a client of its own.
    async fn seen(&self) -> Value {
        let (mut raw, _) = self.attached().await;
        let seen = raw.ask(99, "fake/seen", Value::Null).await["result"].clone();
        raw.tell("exit", Value::Null).await;
        assert!(raw.ended().await);
        seen
    }
}

struct Raw {
    r: BufReader<OwnedReadHalf>,
    w: OwnedWriteHalf,
}

impl Raw {
    async fn send(&mut self, v: Value) {
        framing::write_message(&mut self.w, v.to_string().as_bytes())
            .await
            .unwrap();
    }

    async fn tell(&mut self, method: &str, params: Value) {
        self.send(jsonrpc::notification(method, params)).await;
    }

    async fn next(&mut self) -> Option<Value> {
        let read = framing::read_message(&mut self.r, 64 << 20);
        let body = tokio::time::timeout(Duration::from_secs(60), read)
            .await
            .expect("a message within a minute")
            .ok()??;
        Some(serde_json::from_slice(&body).unwrap())
    }

    /// The answer to `id`, past whatever comes before it.
    async fn answer(&mut self, id: impl Into<Value>) -> Value {
        let id = id.into();
        loop {
            let v = self.next().await.expect("an answer, not the end");
            if v.get("method").is_none() && v["id"] == id {
                return v;
            }
        }
    }

    async fn ask(&mut self, id: i64, method: &str, params: Value) -> Value {
        self.send(jsonrpc::request(id, method, params)).await;
        self.answer(id).await
    }

    async fn initialize(&mut self, root: &Path) -> Value {
        let options = Attach { root: root.into() }.options();
        let params = json!({ "initializationOptions": options, "capabilities": {} });
        let v = self.ask(1, "initialize", params).await;
        self.tell("initialized", json!({})).await;
        v
    }

    async fn open(&mut self, path: &Path, version: i64, text: &str) {
        let uri = theseus_lsp::uri::from_path(path);
        self.tell(
            "textDocument/didOpen",
            json!({ "textDocument": { "uri": uri, "languageId": "fake", "version": version, "text": text } }),
        )
        .await;
    }

    async fn ended(&mut self) -> bool {
        while let Some(_v) = self.next().await {}
        true
    }
}

/// The handshake is answered from the broker's own: the server saw one `initialize`, with the file's options, and
/// never a client's `initialize`, `shutdown` or `exit`; the answer carries the server's capabilities and the broker's
/// word of itself. A client that leaves finds the same warm server when it comes back.
#[tokio::test]
async fn a_client_is_answered_from_the_one_handshake_and_comes_back_to_the_same_server() {
    let r = Rig::start(
        FakeConfig::default(),
        "initialize_from = \"fake\"\n[settings.fake]\nlight = true\n",
    );
    let (mut raw, answer) = r.attached().await;
    let result = &answer["result"];
    assert_eq!(result["capabilities"]["definitionProvider"], true);
    assert_eq!(result["serverInfo"]["name"], "theseus-lsp-fake");
    let hello = Hello::read(result).unwrap();
    assert_eq!(hello.name, "ledger");
    assert_eq!(hello.root, r.root);
    assert_eq!(hello.command, ["fake"]);
    assert_eq!(hello.version, env!("CARGO_PKG_VERSION"));
    assert_eq!(hello.settings_hash.len(), 12);
    assert!(hello.ready && hello.started_at_ms > 0 && hello.check_token.is_none());
    assert_eq!(
        raw.ask(2, "initialize", json!({})).await["error"]["code"],
        jsonrpc::code::INVALID_REQUEST
    );
    assert_eq!(
        raw.ask(3, "shutdown", Value::Null).await["result"],
        Value::Null
    );
    raw.tell("exit", Value::Null).await;
    assert!(raw.ended().await, "an exit ends the connection alone");

    let (mut again, answer) = r.attached().await;
    let back = Hello::read(&answer["result"]).unwrap();
    assert_eq!(back.started_at_ms, hello.started_at_ms, "the same server");
    let seen = again.ask(4, "fake/seen", Value::Null).await["result"].clone();
    assert_eq!(seen["requests"], json!(["initialize", "fake/seen"]));
    assert_eq!(seen["initialization_options"], json!({ "light": true }));
    assert_eq!(seen["initialized"], true);
    assert_eq!(seen["shutdown"], false);
    assert_eq!(seen["exit"], false);
}

/// One client at a time: a second gets one error that says so, and the end; the first is not disturbed. The status is
/// answered beside it.
#[tokio::test]
async fn a_second_client_is_refused_and_the_status_is_answered_beside_the_first() {
    let r = Rig::start(FakeConfig::default(), "");
    let (mut first, _) = r.attached().await;
    let mut second = r.raw().await;
    let e = second.initialize_refused(&r.root).await;
    assert_eq!(e["error"]["code"], BUSY, "{e}");
    assert!(e["error"]["message"]
        .as_str()
        .unwrap()
        .contains("one at a time"));
    assert!(second.next().await.is_none(), "then it is closed");
    let s = r.status().await;
    assert_eq!((s.requests, s.ready), (0, true));
    assert_eq!(
        first.ask(5, "fake/seen", Value::Null).await["result"]["initialized"],
        true
    );
    assert_eq!(
        first.ask(6, STATUS, Value::Null).await["result"]["requests"],
        1
    );
}

impl Raw {
    async fn initialize_refused(&mut self, root: &Path) -> Value {
        let options = Attach { root: root.into() }.options();
        self.ask(1, "initialize", json!({ "initializationOptions": options }))
            .await
    }
}

/// A client that names another root, or none, is refused loudly, and the broker stays free for the right one.
#[tokio::test]
async fn a_wrong_root_is_refused() {
    let r = Rig::start(FakeConfig::default(), "");
    let other = r.dir.path().join("elsewhere");
    std::fs::create_dir_all(&other).unwrap();
    let mut raw = r.raw().await;
    let e = raw.initialize_refused(&other).await;
    assert_eq!(e["error"]["code"], WRONG_ROOT, "{e}");
    let said = e["error"]["message"].as_str().unwrap();
    assert!(
        said.contains(&r.root.display().to_string()) && said.contains(&other.display().to_string()),
        "{said}"
    );
    assert!(raw.next().await.is_none());
    let mut raw = r.raw().await;
    let e = raw
        .ask(1, "initialize", json!({ "capabilities": {} }))
        .await;
    assert_eq!(e["error"]["code"], WRONG_ROOT);
    assert!(e["error"]["message"].as_str().unwrap().contains(KEY));
    let mut raw = r.raw().await;
    let e = raw.ask(1, "textDocument/hover", json!({})).await;
    assert!(e["error"]["message"]
        .as_str()
        .unwrap()
        .contains("before initialize"));
    r.attached().await;
}

/// Two clients in turn both use id 7: the server sees two ids of the broker's own, a cancel names the broker's, and an
/// answer for a client that has gone reaches nobody.
#[tokio::test]
async fn ids_are_the_brokers_own_and_a_leaving_client_cancels_what_it_waits_for() {
    let r = Rig::start(
        FakeConfig {
            slow_ms: 60_000,
            ..FakeConfig::default()
        },
        "",
    );
    let f = r.write("a.fake", "def total\n");
    let uri = theseus_lsp::uri::from_path(&f);
    let hover =
        json!({ "textDocument": { "uri": uri }, "position": { "line": 0, "character": 5 } });
    let (mut a, _) = r.attached().await;
    a.send(jsonrpc::request(7, "textDocument/hover", hover.clone()))
        .await;
    a.tell("$/cancelRequest", json!({ "id": 7 })).await;
    let e = a.answer(7).await;
    assert_eq!(e["error"]["code"], jsonrpc::code::REQUEST_CANCELLED, "{e}");
    // A string id is given back as it was.
    a.send(jsonrpc::request(
        "seven",
        "textDocument/hover",
        hover.clone(),
    ))
    .await;
    a.tell("$/cancelRequest", json!({ "id": "seven" })).await;
    assert_eq!(a.answer("seven").await["id"], "seven");
    a.send(jsonrpc::request(7, "textDocument/hover", hover.clone()))
        .await;
    a.ask(8, "fake/seen", Value::Null).await;
    drop(a);
    let (mut b, _) = loop {
        let mut raw = r.raw().await;
        let v = raw.initialize_refused(&r.root).await;
        if v.get("result").is_some() {
            break (raw, v);
        }
    };
    b.send(jsonrpc::request(7, "textDocument/hover", hover))
        .await;
    let seen = b.ask(9, "fake/seen", Value::Null).await["result"].clone();
    let cancels: Vec<i64> = seen["cancels"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_i64)
        .collect();
    assert_eq!(
        cancels.len(),
        3,
        "the third for the client that left: {seen}"
    );
    assert!(cancels.windows(2).all(|w| w[0] < w[1]), "{cancels:?}");
    b.tell("$/cancelRequest", json!({ "id": 7 })).await;
    let e = b.answer(7).await;
    assert_eq!(
        e["error"]["code"],
        jsonrpc::code::REQUEST_CANCELLED,
        "its own, not the one the first client left behind"
    );
}

/// Documents a client left open are closed when it goes, and the versions the server sees of a file only grow across
/// clients, while each client sees its own.
#[tokio::test]
async fn documents_are_closed_on_disconnect_and_versions_only_grow() {
    let r = Rig::start(FakeConfig::default(), "");
    let f = r.write("a.fake", "ERROR\n");
    let g = r.write("b.fake", "fine\n");
    let uri = |p: &Path| theseus_lsp::uri::from_path(p).unwrap();
    let list = |v: &Value| {
        (
            v["params"]["version"].clone(),
            v["params"]["diagnostics"].as_array().map(Vec::len),
        )
    };
    let (mut a, _) = r.attached().await;
    a.open(&f, 1, "ERROR\n").await;
    a.open(&g, 1, "fine\n").await;
    let v = a.next().await.unwrap();
    assert_eq!(v["method"], "textDocument/publishDiagnostics");
    assert_eq!(list(&v), (json!(1), Some(1)));
    a.tell(
        "textDocument/didChange",
        json!({ "textDocument": { "uri": uri(&f), "version": 2 }, "contentChanges": [{ "text": "ERROR ERROR\n" }] }),
    )
    .await;
    a.tell(
        "textDocument/didClose",
        json!({ "textDocument": { "uri": uri(&g) } }),
    )
    .await;
    a.ask(2, "fake/seen", Value::Null).await;
    drop(a);

    let (mut b, _) = loop {
        let mut raw = r.raw().await;
        // The list kept from before comes first, with no version: it is for a text this client never sent.
        let options = Attach {
            root: r.root.clone(),
        }
        .options();
        raw.send(jsonrpc::request(
            1,
            "initialize",
            json!({ "initializationOptions": options }),
        ))
        .await;
        let first = raw.next().await.unwrap();
        if first.get("error").is_some() {
            continue;
        }
        assert_eq!(
            first["method"], "textDocument/publishDiagnostics",
            "{first}"
        );
        assert_eq!(list(&first), (Value::Null, Some(1)));
        break (raw, first);
    };
    b.answer(1).await;
    b.open(&f, 1, "ok\n").await;
    let v = loop {
        let v = b.next().await.unwrap();
        if v["method"] == "textDocument/publishDiagnostics" {
            break v;
        }
    };
    assert_eq!(list(&v), (json!(1), Some(0)), "its own version 1");
    let seen = b.ask(3, "fake/seen", Value::Null).await["result"].clone();
    assert_eq!(
        seen["closes"],
        json!([uri(&g), uri(&f)]),
        "the one left open too"
    );
    let versions: Vec<i64> = seen["versions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|v| v[0] == json!(uri(&f)))
        .filter_map(|v| v[1].as_i64())
        .collect();
    assert_eq!(versions, [1, 2, 3]);
}

/// The server's own requests are answered with no client attached, from the file; progress it began then is told to
/// the client that comes, before its `initialize` answer, so it knows at once that the server is loading.
#[tokio::test]
async fn the_servers_questions_are_answered_alone_and_a_late_client_knows_it_is_loading() {
    let r = Rig::start(
        FakeConfig {
            ask: true,
            ..FakeConfig::default()
        },
        "[settings.fake]\ncheck = { mode = \"light\" }\n",
    );
    r.up().await;
    let s = loop {
        let s = r.status().await;
        if !s.ready {
            break s;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    };
    assert!(s.since_ms >= s.started_at_ms);
    let c = r.client().await;
    assert!(!c.is_ready(), "the open progress came before the answer");
    assert_eq!(c.broker().map(|b| b.ready), Some(false));
    let seen = r_seen(&c).await;
    let a = &seen["answers"];
    assert_eq!(a["workspace/configuration"][0], json!({ "mode": "light" }));
    assert_eq!(a["workspace/configuration"][1], Value::Null);
    assert_eq!(a["client/registerCapability"], Value::Null);
    assert_eq!(a["window/workDoneProgress/create"], Value::Null);
    assert_eq!(a["workspace/applyEdit"]["applied"], false);
    assert_eq!(
        a["fake/unknownRequest"]["error"],
        jsonrpc::code::METHOD_NOT_FOUND
    );
}

async fn r_seen(c: &Client) -> Value {
    c.request("fake/seen", Value::Null).await.unwrap()
}

/// A server that logs and asks before it answers `initialize` is served all the same, and the socket appears only
/// after the answer; one that never answers ends the broker within the start timeout, with no socket.
#[tokio::test]
async fn a_server_may_speak_before_it_answers_and_one_that_never_answers_ends_the_broker() {
    let (ours, theirs) = tokio::io::duplex(1 << 16);
    let (go, wait) = oneshot::channel::<()>();
    let noisy = tokio::spawn(async move {
        let (r, mut w) = tokio::io::split(theirs);
        let mut r = BufReader::new(r);
        let read = |b: Option<Vec<u8>>| serde_json::from_slice::<Value>(&b.unwrap()).unwrap();
        let init = read(framing::read_message(&mut r, 1 << 20).await.unwrap());
        for m in [
            jsonrpc::notification(
                "window/logMessage",
                json!({ "type": 3, "message": "hello" }),
            ),
            jsonrpc::request("early", "workspace/configuration", json!({ "items": [{}] })),
        ] {
            framing::write_message(&mut w, m.to_string().as_bytes())
                .await
                .unwrap();
        }
        let early = read(framing::read_message(&mut r, 1 << 20).await.unwrap());
        assert_eq!(early["id"], "early");
        wait.await.unwrap();
        let a = jsonrpc::response(init["id"].clone(), json!({ "capabilities": {} }));
        framing::write_message(&mut w, a.to_string().as_bytes())
            .await
            .unwrap();
        while let Ok(Some(_)) = framing::read_message(&mut r, 1 << 20).await {}
    });
    let r = Rig::with("", move |_| {
        let (r, w) = tokio::io::split(ours);
        Server::pipes(r, w)
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!r.socket.exists(), "no socket before the answer");
    go.send(()).unwrap();
    let (_raw, answer) = r.attached().await;
    assert!(answer.get("result").is_some());
    noisy.abort();

    let deaf = Rig::with("start_timeout_secs = 1\n", |_| {
        let (ours, theirs) = tokio::io::duplex(1 << 16);
        std::mem::forget(theirs);
        let (r, w) = tokio::io::split(ours);
        Server::pipes(r, w)
    });
    let e = format!("{:#}", deaf.run.await.unwrap().unwrap_err());
    assert!(e.contains("did not answer initialize within 1 s"), "{e}");
    assert!(!deaf.socket.exists());
}

/// The server's death ends the broker with an error, its client's connection, and its socket; a stop ends it cleanly,
/// after the server's `shutdown` and `exit`.
#[tokio::test]
async fn the_broker_ends_with_its_server_and_a_stop_is_clean() {
    let r = Rig::start(
        FakeConfig {
            crash_after: Some(1),
            ..FakeConfig::default()
        },
        "",
    );
    let c = r.client().await;
    let e = c.request("fake/seen", Value::Null).await.unwrap_err();
    assert!(e.to_string().contains("closed"), "{e}");
    let e = format!("{:#}", r.run.await.unwrap().unwrap_err());
    assert!(e.contains("the language server ended"), "{e}");
    assert!(!r.socket.exists(), "a missing socket means not there");

    let mut r = Rig::start(FakeConfig::default(), "");
    let c = r.client().await;
    let t0 = std::time::Instant::now();
    r.stop.take().unwrap().send(()).unwrap();
    r.run.await.unwrap().unwrap();
    assert!(!r.socket.exists());
    assert!(t0.elapsed() < Duration::from_secs(1), "within the grace");
    assert!(c.request("fake/seen", Value::Null).await.is_err());
}

/// The socket is this user's alone; a dead broker's leftover is replaced, a live one's never.
#[tokio::test]
async fn the_socket_is_private_and_a_live_brokers_is_not_taken() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(dir.path(), "");
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    std::fs::create_dir_all(cfg.socket.parent().unwrap()).unwrap();
    drop(std::os::unix::net::UnixListener::bind(&cfg.socket).unwrap());
    assert!(cfg.socket.exists(), "a dead broker's leftover");
    let live = tokio::spawn(theseus_lspd::serve(
        cfg.clone(),
        pipes(FakeConfig::default()),
        std::future::pending(),
    ));
    for _ in 0..1000 {
        if theseus_lspd::status(&cfg.socket).await.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(mode(&cfg.socket), 0o600);
    let e = theseus_lspd::serve(
        cfg.clone(),
        pipes(FakeConfig::default()),
        std::future::pending(),
    )
    .await
    .unwrap_err();
    assert!(format!("{e:#}").contains("another broker serves"), "{e:#}");
    assert!(theseus_lspd::status(&cfg.socket).await.is_ok(), "untouched");
    live.abort();

    let fresh = Rig::start(FakeConfig::default(), "");
    fresh.up().await;
    assert_eq!(mode(fresh.socket.parent().unwrap()), 0o700);
}

/// A client that stops reading does not stall the server's output or the next status.
#[tokio::test]
async fn a_client_that_reads_nothing_stalls_nothing() {
    let r = Rig::start(FakeConfig::default(), "");
    let (mut a, _) = r.attached().await;
    let big = "ERROR\n".repeat(2_000);
    let f = r.write("a.fake", &big);
    // Each open's list is over 300 KB: far past what the socket and the pipes hold.
    for v in 1..=40 {
        a.open(&f, v, &big).await;
    }
    let s = r.status().await;
    assert_eq!(s.name, "ledger");
    drop(a);
    let seen = r.seen_once_free().await;
    assert_eq!(seen["versions"].as_array().unwrap().len(), 40);
}

/// A client dropped for reading nothing keeps its end open: its writer, its socket and its queue go all the same, so one
/// after another costs nothing that stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_dropped_for_reading_nothing_leaves_nothing_behind() {
    let r = Rig::start(FakeConfig::default(), "");
    r.up().await;
    let fds = || std::fs::read_dir("/proc/self/fd").unwrap().count();
    let big = "ERROR\n".repeat(20_000);
    let f = r.write("a.fake", &big);
    let before = fds();
    let mut held = Vec::new();
    for _ in 0..3 {
        let mut a = r.attached_once_free().await;
        // Each list is over 3 MB: the queue is full long before the last.
        for v in 1..=60 {
            let uri = theseus_lsp::uri::from_path(&f);
            let open = json!({ "textDocument": { "uri": uri, "languageId": "fake", "version": v, "text": big } });
            let m = jsonrpc::notification("textDocument/didOpen", open);
            if framing::write_message(&mut a.w, m.to_string().as_bytes())
                .await
                .is_err()
            {
                break;
            }
        }
        held.push(a);
    }
    r.attached_once_free().await;
    // This side's three ends are still open; the broker's are not.
    for _ in 0..300 {
        if fds() <= before + 4 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(fds() <= before + 4, "{} then, {} now", before, fds());
    drop(held);
}

impl Rig {
    async fn attached_once_free(&self) -> Raw {
        for _ in 0..2000 {
            let mut raw = self.raw().await;
            if raw
                .initialize_refused(&self.root)
                .await
                .get("result")
                .is_some()
            {
                return raw;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the broker never came free");
    }

    /// [`Rig::seen`], once the client before has been let go.
    async fn seen_once_free(&self) -> Value {
        for _ in 0..200 {
            let mut raw = self.raw().await;
            if raw
                .initialize_refused(&self.root)
                .await
                .get("result")
                .is_some()
            {
                return raw.ask(99, "fake/seen", Value::Null).await["result"].clone();
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the broker never came free");
    }
}

/// With `watch`, the broker tells the server what changed on disk while no client is attached; and the client library
/// works through it: diagnostics for the text of now, a definition, and the refusal to wait for a check nobody runs.
#[tokio::test]
async fn files_changed_with_no_client_reach_the_server_and_the_library_works_through_it() {
    let r = Rig::start(
        FakeConfig {
            diagnostics: Diagnostics::Pull,
            ..FakeConfig::default()
        },
        "watch = [\"fake\"]\n",
    );
    r.up().await;
    let f = r.root.join("a.fake");
    let uri = theseus_lsp::uri::from_path(&f).unwrap();
    // The first walk may still be under way: the file is written until the server has heard of it.
    let mut heard = false;
    for n in 0..100 {
        std::fs::write(&f, format!("def total\nlet x = total\nERROR {n}\n")).unwrap();
        tokio::time::sleep(Duration::from_millis(400)).await;
        let seen = r.seen().await;
        let w = seen["watched"].as_array().unwrap().clone();
        if w.iter().any(|w| w[0] == json!(uri)) {
            heard = true;
            break;
        }
    }
    assert!(heard, "the change reached the server");
    let c = r.client().await;
    let t0 = std::time::Instant::now();
    c.file_changed(&f).await.unwrap();
    let d = c.diagnostics(&f, Duration::from_secs(5)).await.unwrap();
    assert_eq!(d.errors().count(), 1);
    assert!(
        t0.elapsed() < Duration::from_millis(900),
        "no check is configured, so none is waited for: {:?}",
        t0.elapsed()
    );
    let text = std::fs::read_to_string(&f).unwrap();
    let at = theseus_lsp::locate(&text, 2, "total", None).unwrap();
    let defs = c.definition(&f, at).await.unwrap();
    assert_eq!(defs[0].range.start.line, 0);
}

/// A server behind a view (issue 154): its client's files that the root lacks are files there, one the client says is gone
/// is not, and the client hears the root's own paths alone. When the client leaves, the server is told all is as it was,
/// and the root was never touched.
#[tokio::test]
async fn a_server_behind_a_view_sees_the_clients_added_and_removed_files() {
    let more = "watch = [\"fake\"]\nview = true\nview_dir = \"VIEW\"\n";
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path().canonicalize().unwrap().join("views/ledger");
    let more = more.replace("VIEW", &at.display().to_string());
    let r = Rig::with(&more, |root| {
        std::fs::write(root.join("a.fake"), "def total\n").unwrap();
        std::fs::write(root.join("b.fake"), "use total\n").unwrap();
        pipes(FakeConfig::default())
    });
    let tree = at.join("tree");
    let uri = |p: &Path| theseus_lsp::uri::from_path(p).unwrap();
    let c = r.client().await;
    assert!(c.has_view() && r.status().await.view);
    let refs = |c: Client, f: PathBuf| async move {
        let pos = theseus_lsp::types::Position {
            line: 0,
            character: 4,
        };
        let mut at: Vec<String> = c
            .references(&f, pos, true)
            .await
            .unwrap()
            .into_iter()
            .map(|l| l.uri)
            .collect();
        at.sort();
        at
    };
    let (a, b, n) = (
        r.root.join("a.fake"),
        r.root.join("b.fake"),
        r.root.join("n.fake"),
    );
    assert_eq!(refs(c.clone(), a.clone()).await, [uri(&a), uri(&b)]);

    c.hold(&n, "total here\n".into()).await.unwrap();
    c.gone(&b).await.unwrap();
    assert!(c.is_held(&b) && c.is_held(&n));
    assert_eq!(
        refs(c.clone(), a.clone()).await,
        [uri(&a), uri(&n)],
        "in the root's paths"
    );
    assert!(tree.join("n.fake").is_file() && !tree.join("b.fake").exists());
    assert!(!n.exists() && b.is_file(), "the root is as it was");

    c.release(&n).await.unwrap();
    c.release(&b).await.unwrap();
    assert!(!c.is_held(&b) && !c.is_held(&n));
    assert_eq!(refs(c.clone(), a.clone()).await, [uri(&a), uri(&b)]);
    assert!(!tree.join("n.fake").exists() && tree.join("b.fake").is_file());

    // A client that leaves with both laid over.
    c.hold(&n, "total here\n".into()).await.unwrap();
    c.gone(&b).await.unwrap();
    refs(c.clone(), a.clone()).await;
    drop(c);
    let seen = r.seen_once_free().await;
    assert!(!tree.join("n.fake").exists() && tree.join("b.fake").is_file());
    let watched = seen["watched"].as_array().unwrap().clone();
    let last: Vec<&Value> = watched.iter().rev().take(2).collect();
    // What the server was told is said here in the root's paths: the way out turns them.
    assert!(
        last.contains(&&json!([uri(&n), 3])) && last.contains(&&json!([uri(&b), 1])),
        "{watched:?}"
    );
    let versions = seen["versions"].as_array().unwrap().clone();
    assert!(
        versions
            .iter()
            .all(|v| v[0].as_str().unwrap().starts_with(&uri(&r.root))),
        "{versions:?}"
    );
    assert_eq!(std::fs::read_to_string(&b).unwrap(), "use total\n");
}

/// A new folder is said to the server before the file in it, by the client's word and by the watch's (issue 154: ty looks
/// for a module in no folder it was not told of).
#[tokio::test]
async fn a_new_folder_is_said_before_its_file() {
    let r = Rig::start(FakeConfig::default(), "watch = [\"fake\"]\n");
    r.write("a.fake", "def total\n");
    let c = r.client().await;
    c.request("fake/seen", Value::Null).await.unwrap();
    let new = r.root.join("pkg/deep");
    // The watch's first walk is done once a change it sees reaches the server.
    for i in 0.. {
        r.write("a.fake", &format!("def total {i}\n"));
        tokio::time::sleep(Duration::from_millis(400)).await;
        if !r_watched(&c).await.is_empty() {
            break;
        }
    }
    std::fs::create_dir_all(&new).unwrap();
    std::fs::write(new.join("n.fake"), "x\n").unwrap();
    c.file_changed(&new.join("n.fake")).await.unwrap();
    let uri = |p: &Path| theseus_lsp::uri::from_path(p).unwrap();
    let want = [
        uri(&r.root.join("pkg")),
        uri(&new),
        uri(&new.join("n.fake")),
    ];
    let got = r_watched(&c).await;
    let at: Vec<Option<usize>> = want
        .iter()
        .map(|w| got.iter().position(|g| g == w))
        .collect();
    assert!(at.iter().all(Option::is_some) && at.is_sorted(), "{got:?}");
}

async fn r_watched(c: &Client) -> Vec<String> {
    let seen = r_seen(c).await;
    let all = seen["watched"].as_array().unwrap().clone();
    all.iter()
        .map(|w| w[0].as_str().unwrap().to_string())
        .collect()
}

/// A server nobody asks is started again small (issue 159): its socket and its client stay, the client's open document is open in
/// the new one as it was, and the status says it rests until a question comes.
#[tokio::test]
async fn an_idle_server_is_started_again_and_its_client_never_knows() {
    let (r, _, started) = Rig::resting(FakeConfig::default(), "idle_secs = 1\n");
    let f = r.write("a.fake", "def total\n");
    let uri = theseus_lsp::uri::from_path(&f).unwrap();
    let (mut raw, _) = r.attached().await;
    raw.open(&f, 1, "def laid over\n").await;
    let changed = json!({ "textDocument": { "uri": uri, "version": 2 }, "contentChanges": [{ "text": "def newer\n" }] });
    raw.tell("textDocument/didChange", changed).await;
    let before = raw.ask(2, "fake/seen", Value::Null).await["result"].clone();
    let version = before["versions"].as_array().unwrap().last().unwrap()[1].clone();
    assert!(r.status().await.resting_since_ms.is_none());

    let s = r.rested(1).await;
    assert!(s.resting_since_ms.is_some() && s.ready);
    assert!(!r.run.is_finished() && r.socket.exists());
    assert_eq!(started.load(Ordering::SeqCst), 1);

    let seen = raw.ask(3, "fake/seen", Value::Null).await["result"].clone();
    assert_eq!(
        seen["requests"],
        json!(["initialize", "fake/seen"]),
        "another server"
    );
    assert_eq!(
        seen["versions"],
        json!([[uri, version]]),
        "with the document open, at its version"
    );
    let hover =
        json!({ "textDocument": { "uri": uri }, "position": { "line": 0, "character": 5 } });
    let said = raw.ask(4, "textDocument/hover", hover).await;
    assert!(said.to_string().contains("newer"), "{said}");
    let s = r.status().await;
    assert!(s.resting_since_ms.is_none() && s.requests == 2, "{s:?}");
}

/// It rests once for each idle time, not over and over: one that nobody asked since has nothing to give back.
#[tokio::test]
async fn a_resting_server_is_left_alone() {
    let (r, _, started) = Rig::resting(FakeConfig::default(), "idle_secs = 1\n");
    r.up().await;
    r.rested(1).await;
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert_eq!(started.load(Ordering::SeqCst), 1);
}

/// Memory nobody wants is left with the server, which stays warm; so is a small one.
#[tokio::test]
async fn it_rests_only_where_the_machine_is_short_and_the_server_has_grown() {
    let (r, free, started) = Rig::resting(
        FakeConfig::default(),
        "idle_secs = 1\nkeep_free_mib = 5000\n",
    );
    available(&free, 6000);
    r.up().await;
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert_eq!(started.load(Ordering::SeqCst), 0, "there is room");
    available(&free, 4000);
    r.rested(1).await;

    let (r, _, started) = Rig::resting(FakeConfig::default(), "idle_secs = 1\nover_mib = 9000\n");
    r.up().await;
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert_eq!(started.load(Ordering::SeqCst), 0, "it is small");
}

/// What is asked while the server is started again waits for the new one and is answered once (issue 159): here the new one
/// says nothing until all of it was sent.
#[tokio::test]
async fn a_question_during_the_change_is_answered() {
    let gate = Arc::new(Notify::new());
    let g = gate.clone();
    let (r, _, started) = Rig::resting_with(
        "idle_secs = 1\n",
        1,
        pipes(FakeConfig::default()),
        move || held(FakeConfig::default(), g.clone()),
    );
    let f = r.write("a.fake", "def total\nuse total\n");
    let uri = theseus_lsp::uri::from_path(&f).unwrap();
    let (mut raw, _) = r.attached().await;
    let hover =
        json!({ "textDocument": { "uri": uri }, "position": { "line": 0, "character": 5 } });
    until("the new server", || started.load(Ordering::SeqCst) == 1).await;
    for id in [10, 11, 12] {
        raw.send(jsonrpc::request(id, "textDocument/hover", hover.clone()))
            .await;
    }
    raw.tell("$/cancelRequest", json!({ "id": 11 })).await;
    let mut second = r.raw().await;
    let refused = tokio::spawn({
        let root = r.root.clone();
        async move { second.initialize_refused(&root).await }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    gate.notify_one();
    raw.send(jsonrpc::request(13, "textDocument/hover", hover))
        .await;
    let mut answers = Vec::new();
    while !answers.iter().any(|(id, _)| *id == 13) {
        let v = raw.next().await.expect("the client is kept");
        if let (Some(id), None) = (v["id"].as_i64(), v.get("method")) {
            answers.push((id, v.get("result").is_some()));
        }
    }
    answers.sort_unstable();
    // A cancelled one is answered too, as its answer or as cancelled.
    let ids: Vec<i64> = answers.iter().map(|(id, _)| *id).collect();
    assert_eq!(ids, [10, 11, 12, 13], "each once");
    assert!(
        answers.iter().all(|(id, ok)| *id == 11 || *ok),
        "{answers:?}"
    );
    assert_eq!(refused.await.unwrap()["error"]["code"], BUSY);
}

/// A new server that does not get through its project gets no question it would answer from half of it: what waited is told so,
/// once, and the status is answered all the while.
#[tokio::test]
async fn a_new_server_that_never_gets_ready_answers_nothing_from_half_a_project() {
    let loads = |ms| FakeConfig {
        diagnostics: Diagnostics::PullAndCheck,
        load_ms: ms,
        ..FakeConfig::default()
    };
    let (r, _, started) = Rig::resting_as(
        "idle_secs = 1\n",
        pipes(loads(1)),
        move || pipes(loads(600_000)),
        |c| {
            c.start_timeout = Duration::from_secs(1);
            c.ready = Ready::Status;
        },
    );
    let f = r.write("a.fake", "def total\nuse total\n");
    let uri = theseus_lsp::uri::from_path(&f).unwrap();
    let (mut raw, _) = r.attached().await;
    until("the new server", || started.load(Ordering::SeqCst) == 1).await;
    // The one that waited, the same asked again as it says, and a new client's: none goes to the server.
    for (id, anew) in [(10, false), (11, false), (12, true)] {
        if anew {
            drop(raw);
            raw = r.attached_once_free().await;
        }
        let hover =
            json!({ "textDocument": { "uri": uri }, "position": { "line": 0, "character": 5 } });
        raw.send(jsonrpc::request(id, "textDocument/hover", hover))
            .await;
        let answer = loop {
            let v = raw.next().await.expect("the client is kept");
            if v["id"] == id {
                break v;
            }
        };
        let e = &answer["error"];
        assert_eq!(e["code"], jsonrpc::code::REQUEST_FAILED, "{answer}");
        let why = e["message"].as_str().unwrap();
        assert!(why.contains("has not read the project after 5 s"), "{why}");
    }
    assert!(!r.status().await.ready);
}

/// A broker told to stop while its old server has its grace leaves no server behind: that one is killed.
#[tokio::test]
async fn a_stop_during_the_change_leaves_no_server() {
    let killed = Arc::new(AtomicBool::new(false));
    let k = killed.clone();
    let mut first = mute();
    first.kill = Some(Box::new(move || k.store(true, Ordering::SeqCst)));
    let (mut r, _, started) =
        Rig::resting_with(
            "idle_secs = 1\n",
            60,
            first,
            || pipes(FakeConfig::default()),
        );
    r.up().await;
    // Idle after a second, looked at four times in one: from here on it is in its grace, a minute of it.
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(started.load(Ordering::SeqCst), 0);
    assert!(!killed.load(Ordering::SeqCst));
    let _ = r.stop.take().unwrap().send(());
    let end = tokio::time::timeout(Duration::from_secs(10), &mut r.run).await;
    end.expect("it does not wait the minute").unwrap().unwrap();
    assert!(killed.load(Ordering::SeqCst));
}

/// A server that has answered its shutdown and only gives its memory back is not waited for (issue 159: rust-analyzer took over
/// ten seconds for 6 GB), however long its grace is.
#[tokio::test]
async fn a_server_that_is_done_is_not_waited_for() {
    let killed = Arc::new(AtomicBool::new(false));
    let k = killed.clone();
    let mut first = pipes(FakeConfig {
        ignore_exit: true,
        ..FakeConfig::default()
    });
    first.kill = Some(Box::new(move || k.store(true, Ordering::SeqCst)));
    let next = || pipes(FakeConfig::default());
    let (r, _, _) = Rig::resting_with("idle_secs = 1\n", 600, first, next);
    r.up().await;
    r.rested(1).await;
    assert!(killed.load(Ordering::SeqCst));
}

/// The broker says how it is at any time of a rest: while the old server has its grace, and while the new one starts.
#[tokio::test]
async fn the_status_is_answered_during_the_change() {
    let gate = Arc::new(Notify::new());
    let g = gate.clone();
    let next = move || held(FakeConfig::default(), g.clone());
    let (r, _, started) = Rig::resting_with("idle_secs = 1\n", 3, mute(), next);
    let (mut raw, _) = r.attached().await;
    let mut old = None;
    while started.load(Ordering::SeqCst) == 0 {
        let s = r.status().await;
        if s.resting_since_ms.is_some() && s.rests == 0 {
            old = Some(s);
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let old = old.expect("asked in the old one's grace, and answered");
    assert!(!old.ready, "{old:?}");
    for _ in 0..3 {
        let s = r.status().await;
        assert!(s.rests == 1 && !s.ready, "{s:?}");
        // The client asks the same way, and is answered before the new server says a word.
        let v = raw.ask(7, STATUS, Value::Null).await;
        assert_eq!(v["result"]["rests"], 1);
    }
    gate.notify_one();
    r.rested(1).await;
}

/// A client that comes while the server is started again, in the place of one that went (a restarted Theseus), is taken at
/// once; its question waits for the new server, which hears nothing of the first client's.
#[tokio::test]
async fn a_new_client_during_the_change_is_taken_at_once() {
    let gate = Arc::new(Notify::new());
    let g = gate.clone();
    let next = move || held(FakeConfig::default(), g.clone());
    let (r, _, started) =
        Rig::resting_with("idle_secs = 1\n", 1, pipes(FakeConfig::default()), next);
    let f = r.write("a.fake", "def total\n");
    let uri = theseus_lsp::uri::from_path(&f).unwrap();
    let (mut raw, _) = r.attached().await;
    raw.open(&f, 1, "def laid over\n").await;
    until("the new server", || started.load(Ordering::SeqCst) == 1).await;
    let hover =
        json!({ "textDocument": { "uri": uri }, "position": { "line": 0, "character": 5 } });
    raw.send(jsonrpc::request(5, "textDocument/hover", hover.clone()))
        .await;
    drop(raw);
    let (mut raw, answer) = loop {
        let mut raw = r.raw().await;
        let answer = raw.initialize(&r.root).await;
        // The end of the first one's connection may be read a moment later.
        if answer["error"]["code"] != BUSY {
            break (raw, answer);
        }
    };
    assert_eq!(answer["result"]["capabilities"]["definitionProvider"], true);
    assert!(!Hello::read(&answer["result"]).unwrap().ready);
    raw.open(&f, 1, "def newer\n").await;
    raw.send(jsonrpc::request(6, "textDocument/hover", hover))
        .await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    gate.notify_one();
    let said = raw.answer(6).await;
    assert!(said.to_string().contains("newer"), "{said}");
    let seen = raw.ask(7, "fake/seen", Value::Null).await["result"].clone();
    let asked = json!(["initialize", "textDocument/hover", "fake/seen"]);
    assert_eq!(seen["requests"], asked);
    assert_eq!(seen["versions"].as_array().unwrap().len(), 1, "{seen}");
}

/// What the last server pushed is no answer of the new one's: until that one has spoken, the client knows nothing of the file.
#[tokio::test]
async fn an_old_servers_errors_are_not_the_new_ones() {
    let gate = Arc::new(Notify::new());
    let g = gate.clone();
    let (r, _, started) = Rig::resting_with(
        "idle_secs = 1\n",
        1,
        pipes(FakeConfig::default()),
        move || held(FakeConfig::default(), g.clone()),
    );
    let f = r.write("a.fake", "def total\nERROR one\n");
    let c = r.client().await;
    let d = c.diagnostics(&f, Duration::from_secs(20)).await.unwrap();
    assert_eq!((d.freshness, d.items.len()), (Freshness::Pushed, 1));
    // The new server is there and has said nothing; the client is told of it before its first word.
    until("the new server", || started.load(Ordering::SeqCst) == 1).await;
    until("the client told", || c.broker().unwrap().rests == 1).await;
    let d = c.diagnostics(&f, Duration::from_millis(300)).await.unwrap();
    assert_eq!((d.freshness, d.items.len()), (Freshness::Stale, 0));
    gate.notify_one();
    let d = c.diagnostics(&f, Duration::from_secs(20)).await.unwrap();
    assert_eq!((d.freshness, d.items.len()), (Freshness::Pushed, 1));
}

/// A client from before the broker could rest would take the last server's answers for the new one's: its server is left alone.
#[tokio::test]
async fn a_client_that_knows_no_rest_keeps_its_server() {
    let (r, _, started) = Rig::resting(FakeConfig::default(), "idle_secs = 1\n");
    let mut raw = r.raw().await;
    let options = json!({ KEY: { "root": r.root } });
    let params = json!({ "initializationOptions": options, "capabilities": {} });
    raw.ask(1, "initialize", params).await;
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert_eq!(started.load(Ordering::SeqCst), 0);
    raw.tell("exit", Value::Null).await;
    assert!(raw.ended().await);
    r.rested(1).await;
}

/// Once there is room again the broker asks the last question itself, once, and nobody gets the answer.
#[tokio::test]
async fn a_rested_server_is_warmed_once_when_there_is_room() {
    let rest = "idle_secs = 1\nkeep_free_mib = 2000\nwarm_mib = 3000\n";
    let (r, free, started) = Rig::resting(FakeConfig::default(), rest);
    let f = r.write("a.fake", "def total\nuse total\n");
    let (mut raw, _) = r.attached().await;
    let uri = theseus_lsp::uri::from_path(&f).unwrap();
    let references = json!({
        "textDocument": { "uri": uri }, "position": { "line": 0, "character": 5 },
        "context": { "includeDeclaration": true },
    });
    raw.ask(2, "textDocument/references", references).await;
    r.rested(1).await;
    // Enough to keep, not enough to be warm in.
    available(&free, 4000);
    tokio::time::sleep(Duration::from_millis(1200)).await;
    available(&free, 6000);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let s = r.status().await;
    assert!(
        s.resting_since_ms.is_some(),
        "nobody has asked it since: {s:?}"
    );
    let seen = raw.ask(3, "fake/seen", Value::Null).await["result"].clone();
    let asked = json!(["initialize", "textDocument/references", "fake/seen"]);
    assert_eq!(seen["requests"], asked, "once");
    assert_eq!(started.load(Ordering::SeqCst), 1);
    // Short again, then room again, and no such question since: it rests and is not warmed a second time for nobody.
    available(&free, 1000);
    r.rested(2).await;
    available(&free, 6000);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let seen = raw.ask(4, "fake/seen", Value::Null).await["result"].clone();
    assert_eq!(seen["requests"], json!(["initialize", "fake/seen"]));
}

/// The client library takes the broker's word of its new server.
#[tokio::test]
async fn the_client_is_told_that_its_server_rests() {
    let (r, _, _) = Rig::resting(FakeConfig::default(), "idle_secs = 1\n");
    let c = r.client().await;
    assert!(c.broker().unwrap().resting_since_ms.is_none());
    r.rested(1).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(c.broker().unwrap().resting_since_ms.is_some());
    c.request("fake/seen", Value::Null).await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(c.broker().unwrap().resting_since_ms.is_none());
}
