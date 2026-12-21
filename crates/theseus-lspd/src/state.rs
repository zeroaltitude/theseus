//! What the broker knows, and what it does with each message: no sockets, no processes, no clock but the wall's. The
//! server's messages come in by [`State::from_server`], the client's by [`State::from_client`]; what goes out is queued
//! on the server's channel and the client's.
//!
//! - **The server has one client for its whole life, the broker.** The broker opened it (`initialize`), answers what it
//!   asks, and never passes it a client's `initialize`, `initialized`, `shutdown` or `exit`, nor a client's settings.
//! - **Request ids are the broker's.** Each client request goes on under a new id, so two clients' equal ids never meet;
//!   the id inside `$/cancelRequest` is changed the same way, and an answer for a client that has gone is dropped.
//! - **Document versions are too.** A server may keep the last version it saw of a file it was told to close, and what
//!   it says of an old text can arrive after a new client opened the file. So the versions the server sees of a file
//!   only ever grow, across clients, and are turned back into the client's own on the way out; a list for a version
//!   this client never sent reaches it with no version, before it opens the file.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use serde_json::{json, Value};
use theseus_lsp::broker::{self, Attach, Hello};
use theseus_lsp::jsonrpc::{self, code, Incoming};
use theseus_protocol::now_unix_ms;
use tokio::sync::mpsc;

use crate::config::{Config, Ready};

/// LSP's "server not initialized".
const NOT_INITIALIZED: i64 = -32002;

/// The most bytes that may wait for a client that does not read; past it, the client is dropped.
pub const CLIENT_BACKLOG: usize = 64 << 20;

/// The way out to one connection: its queue, and how much of it waits.
#[derive(Clone)]
pub struct Out {
    tx: mpsc::UnboundedSender<String>,
    waiting: Arc<AtomicUsize>,
}

impl Out {
    pub fn new() -> (Self, mpsc::UnboundedReceiver<String>, Arc<AtomicUsize>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let waiting = Arc::new(AtomicUsize::new(0));
        let out = Self {
            tx,
            waiting: waiting.clone(),
        };
        (out, rx, waiting)
    }

    pub fn send(&self, v: &Value) {
        let s = v.to_string();
        self.waiting.fetch_add(s.len(), Ordering::SeqCst);
        let _ = self.tx.send(s);
    }

    fn flooded(&self) -> bool {
        self.waiting.load(Ordering::SeqCst) > CLIENT_BACKLOG
    }
}

/// The client attached now.
struct Client {
    conn: u64,
    out: Out,
    /// Its open documents: by URI, what is added to its version for the server's.
    docs: HashMap<String, i64>,
}

/// A client's request the server has not answered.
struct Waiting {
    conn: u64,
    /// The id the client gave it.
    id: Value,
}

/// What becomes of a connection after one of its messages.
#[derive(Debug, PartialEq, Eq)]
pub enum After {
    Keep,
    Close,
}

pub struct State {
    cfg: Config,
    pid: Option<u32>,
    server: mpsc::UnboundedSender<Value>,
    client: Option<Client>,
    /// The server's answer to the broker's `initialize`.
    initialized: Value,
    waiting: HashMap<i64, Waiting>,
    next_id: i64,
    /// Work-done progress begun and not ended: by token, its `begin`.
    progress: BTreeMap<String, Value>,
    /// The last `experimental/serverStatus`.
    status: Option<Value>,
    /// The last list pushed for each file.
    pushed: BTreeMap<String, Value>,
    /// The highest version the server was sent of each file.
    versions: HashMap<String, i64>,
    /// Capabilities the server registered after its start: by id, its method and options.
    registered: BTreeMap<String, (String, Value)>,
    started_ms: u64,
    ready: bool,
    since_ms: u64,
    requests: u64,
}

fn text<'a>(v: &'a Value, at: &str) -> &'a str {
    v.pointer(at).and_then(Value::as_str).unwrap_or_default()
}

fn token(params: &Value) -> Option<String> {
    match params.get("token")? {
        Value::String(s) => Some(s.clone()),
        v => Some(v.to_string()),
    }
}

impl State {
    pub fn new(cfg: Config, pid: Option<u32>, server: mpsc::UnboundedSender<Value>) -> Self {
        let now = now_unix_ms();
        Self {
            cfg,
            pid,
            server,
            client: None,
            initialized: Value::Null,
            waiting: HashMap::new(),
            // 0 is the broker's own `initialize`; its `shutdown` takes the next free one.
            next_id: 1,
            progress: BTreeMap::new(),
            status: None,
            pushed: BTreeMap::new(),
            versions: HashMap::new(),
            registered: BTreeMap::new(),
            started_ms: now,
            ready: false,
            since_ms: now,
            requests: 0,
        }
    }

    fn tell(&self, v: Value) {
        let _ = self.server.send(v);
    }

    fn id(&mut self) -> i64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// The broker's `initialize`, under id 0. What it offers the server is the client library's own list, but no
    /// late registration of pull diagnostics: a client that attaches later reads them from the kept answer.
    pub fn initialize(&self) {
        let mut can = theseus_lsp::client::capabilities();
        can["textDocument"]["diagnostic"]["dynamicRegistration"] = json!(false);
        let folder = self.folder();
        self.tell(jsonrpc::request(
            0,
            "initialize",
            json!({
                "processId": std::process::id(),
                "clientInfo": { "name": "theseus-lspd", "version": env!("CARGO_PKG_VERSION") },
                "rootUri": folder["uri"],
                "rootPath": self.cfg.root,
                "workspaceFolders": [folder],
                "capabilities": can,
                "initializationOptions": self.cfg.initialization_options,
                "trace": "off",
            }),
        ));
    }

    /// The server answered `initialize`: keep the answer, and say `initialized`.
    pub fn answered(&mut self, result: Value) {
        self.initialized = result;
        self.tell(jsonrpc::notification("initialized", json!({})));
        self.look();
    }

    /// Ask the server to stop: `shutdown`, whose answer nobody waits for here, then `exit`.
    pub fn stop(&mut self) {
        let id = self.id();
        self.tell(jsonrpc::request(id, "shutdown", Value::Null));
        self.tell(jsonrpc::notification("exit", Value::Null));
    }

    /// Files changed on disk under the root (`workspace/didChangeWatchedFiles`'s changes).
    pub fn files_changed(&self, changes: &[Value]) {
        if !changes.is_empty() {
            self.tell(jsonrpc::notification(
                "workspace/didChangeWatchedFiles",
                json!({ "changes": changes }),
            ));
        }
    }

    fn folder(&self) -> Value {
        let root = &self.cfg.root;
        let name = root
            .file_name()
            .map_or_else(|| "root".into(), |n| n.to_string_lossy().into_owned());
        json!({ "uri": theseus_lsp::uri::from_path(root), "name": name })
    }

    /// Whether the server is ready now, and since when it has been so (or not).
    fn look(&mut self) {
        let check = self.cfg.check_token.as_deref();
        let working = self
            .progress
            .keys()
            .any(|t| !check.is_some_and(|c| t.starts_with(c)));
        let quiet = match self.cfg.ready {
            Ready::Progress => true,
            Ready::Status => self
                .status
                .as_ref()
                .is_some_and(|s| s.get("quiescent") == Some(&json!(true))),
        };
        let ready = !working && quiet;
        if ready != self.ready {
            self.ready = ready;
            self.since_ms = now_unix_ms();
        }
    }

    /// What the broker says of itself now.
    pub fn hello(&self) -> Hello {
        let health = self.status.as_ref().and_then(|s| {
            let h = text(s, "/health");
            let m = text(s, "/message");
            (!h.is_empty() && h != "ok").then(|| match m {
                "" => h.to_string(),
                m => format!("{h}: {}", jsonrpc::clip(m, 300)),
            })
        });
        Hello {
            version: env!("CARGO_PKG_VERSION").into(),
            name: self.cfg.name.clone(),
            command: self.cfg.command.clone(),
            root: self.cfg.root.clone(),
            settings_hash: self.cfg.settings_hash(),
            started_at_ms: self.started_ms,
            ready: self.ready,
            since_ms: self.since_ms,
            requests: self.requests,
            pid: self.pid,
            memory_kib: self
                .pid
                .map(theseus_lsp::spawn::group_rss_kib)
                .filter(|k| *k > 0),
            expects_status: self.cfg.ready == Ready::Status,
            check_token: self.cfg.check_token.clone(),
            health,
        }
    }

    /// A connection's first message. An `initialize` attaches it (or is refused); a status request is answered, whoever
    /// is attached; anything else is refused. Only an attached connection is kept.
    pub fn first(&mut self, conn: u64, msg: Value, out: Out) -> After {
        let (id, method, params) = match jsonrpc::classify(msg) {
            Ok(Incoming::Request { id, method, params }) => (id, method, params),
            _ => {
                let why = "the first message must be a request: initialize";
                out.send(&jsonrpc::error_response(Value::Null, NOT_INITIALIZED, why));
                return After::Close;
            }
        };
        if method == broker::STATUS {
            out.send(&jsonrpc::response(id, json!(self.hello())));
            return After::Close;
        }
        if method != "initialize" {
            let why = format!("{method} before initialize");
            out.send(&jsonrpc::error_response(id, NOT_INITIALIZED, &why));
            return After::Close;
        }
        if let Err((c, why)) = self.may_attach(&params) {
            out.send(&jsonrpc::error_response(id, c, &why));
            return After::Close;
        }
        // What is open now goes first, so the client knows whether the server is ready before its answer comes.
        if let Some(s) = &self.status {
            out.send(&jsonrpc::notification(
                "experimental/serverStatus",
                s.clone(),
            ));
        }
        for begin in self.progress.values() {
            out.send(&jsonrpc::notification("$/progress", begin.clone()));
        }
        for list in self.pushed.values() {
            let mut list = list.clone();
            unversioned(&mut list);
            out.send(&jsonrpc::notification(
                "textDocument/publishDiagnostics",
                list,
            ));
        }
        out.send(&jsonrpc::response(id, self.initialize_answer()));
        self.client = Some(Client {
            conn,
            out,
            docs: HashMap::new(),
        });
        After::Keep
    }

    fn may_attach(&self, params: &Value) -> Result<(), (i64, String)> {
        let root = self.cfg.root.display();
        let name = &self.cfg.name;
        let Some(want) = Attach::read(params) else {
            return Err((
                broker::WRONG_ROOT,
                format!(
                    "{name} serves {root}: name the root you expect in \
                     initializationOptions.{}.root",
                    broker::KEY
                ),
            ));
        };
        let wanted = std::fs::canonicalize(&want.root).unwrap_or_else(|_| want.root.clone());
        if wanted != self.cfg.root {
            return Err((
                broker::WRONG_ROOT,
                format!("{name} serves {root}, not {}", want.root.display()),
            ));
        }
        if self.client.is_some() {
            return Err((
                broker::BUSY,
                format!("{name} has a client already, and takes one at a time"),
            ));
        }
        Ok(())
    }

    /// The server's own answer, with what it registered since and the broker's [`Hello`].
    fn initialize_answer(&self) -> Value {
        let mut answer = match &self.initialized {
            Value::Object(_) => self.initialized.clone(),
            _ => json!({}),
        };
        if !answer["capabilities"].is_object() {
            answer["capabilities"] = json!({});
        }
        for (method, options) in self.registered.values() {
            if method == "textDocument/diagnostic" {
                answer["capabilities"]["diagnosticProvider"] = match options {
                    Value::Null => json!({}),
                    o => o.clone(),
                };
            }
        }
        answer[broker::KEY] = json!(self.hello());
        answer
    }

    fn is(&self, conn: u64) -> bool {
        self.client.as_ref().is_some_and(|c| c.conn == conn)
    }

    /// One message of the attached client `conn`.
    pub fn from_client(&mut self, conn: u64, msg: Value) -> After {
        if !self.is(conn) {
            return After::Close;
        }
        match jsonrpc::classify(msg) {
            Ok(Incoming::Request { id, method, params }) => self.asked(conn, id, &method, params),
            Ok(Incoming::Notification { method, params }) => {
                return self.noted(conn, &method, params)
            }
            // The broker asks a client nothing, so an answer answers nothing.
            Ok(Incoming::Response { .. }) | Err(_) => {}
        }
        After::Keep
    }

    fn asked(&mut self, conn: u64, id: Value, method: &str, params: Value) {
        let answer = match method {
            broker::STATUS => jsonrpc::response(id, json!(self.hello())),
            // The server outlives every client: its shutdown is the broker's own to ask.
            "shutdown" => jsonrpc::response(id, Value::Null),
            "initialize" => {
                jsonrpc::error_response(id, code::INVALID_REQUEST, "initialize was sent already")
            }
            _ => {
                let mine = self.id();
                self.waiting.insert(mine, Waiting { conn, id });
                self.requests += 1;
                self.tell(jsonrpc::request(mine, method, params));
                return;
            }
        };
        self.to_client(&answer);
    }

    fn noted(&mut self, conn: u64, method: &str, mut params: Value) -> After {
        match method {
            "exit" => return After::Close,
            // The settings and the folder are the file's; the rest is the broker's own handshake.
            "initialized"
            | "$/setTrace"
            | "workspace/didChangeConfiguration"
            | "workspace/didChangeWorkspaceFolders" => return After::Keep,
            "$/cancelRequest" => {
                let theirs = params.get("id").cloned().unwrap_or(Value::Null);
                let mine = self
                    .waiting
                    .iter()
                    .find(|(_, w)| w.conn == conn && w.id == theirs)
                    .map(|(n, _)| *n);
                if let Some(n) = mine {
                    self.tell(jsonrpc::notification(method, json!({ "id": n })));
                }
                return After::Keep;
            }
            "textDocument/didOpen" | "textDocument/didChange" => self.versioned(&mut params),
            "textDocument/didClose" => {
                let uri = text(&params, "/textDocument/uri").to_string();
                if let Some(c) = &mut self.client {
                    c.docs.remove(&uri);
                }
            }
            _ => {}
        }
        self.tell(jsonrpc::notification(method, params));
        After::Keep
    }

    /// A document's version as the server is told it: past every version it was told of that file before.
    fn versioned(&mut self, params: &mut Value) {
        let uri = text(params, "/textDocument/uri").to_string();
        let Some(version) = params
            .pointer("/textDocument/version")
            .and_then(Value::as_i64)
        else {
            return;
        };
        let Some(c) = &mut self.client else { return };
        let last = self.versions.get(&uri).copied().unwrap_or(0);
        let add = *c
            .docs
            .entry(uri.clone())
            .or_insert_with(|| (last + 1 - version).max(0));
        params["textDocument"]["version"] = json!(version + add);
        self.versions.insert(uri, last.max(version + add));
    }

    fn to_client(&mut self, v: &Value) {
        let Some(c) = &self.client else { return };
        c.out.send(v);
        if c.out.flooded() {
            eprintln!(
                "theseus-lspd: the client reads nothing ({} MB wait for it): dropped",
                CLIENT_BACKLOG >> 20
            );
            let conn = c.conn;
            self.gone(conn);
        }
    }

    /// The connection `conn` ended: what it waits for is cancelled at the server, and every document it left open is
    /// closed there.
    pub fn gone(&mut self, conn: u64) {
        if !self.is(conn) {
            return;
        }
        let Some(c) = self.client.take() else { return };
        let mut left: Vec<i64> = self
            .waiting
            .iter()
            .filter(|(_, w)| w.conn == conn)
            .map(|(n, _)| *n)
            .collect();
        left.sort_unstable();
        for n in left {
            self.waiting.remove(&n);
            self.tell(jsonrpc::notification("$/cancelRequest", json!({ "id": n })));
        }
        let mut open: Vec<String> = c.docs.into_keys().collect();
        open.sort_unstable();
        for uri in open {
            self.tell(jsonrpc::notification(
                "textDocument/didClose",
                json!({ "textDocument": { "uri": uri } }),
            ));
        }
    }

    /// The connection attached now, if one is.
    pub fn attached(&self) -> Option<u64> {
        self.client.as_ref().map(|c| c.conn)
    }

    /// One message of the server's.
    pub fn from_server(&mut self, msg: Value) {
        match jsonrpc::classify(msg.clone()) {
            Ok(Incoming::Response { id, .. }) => self.replied(&id, msg),
            Ok(Incoming::Request { id, method, params }) => {
                let answer = match self.answer(&method, &params) {
                    Ok(v) => jsonrpc::response(id, v),
                    Err((c, why)) => jsonrpc::error_response(id, c, &why),
                };
                self.tell(answer);
            }
            Ok(Incoming::Notification { method, params }) => self.heard(&method, params),
            Err(why) => eprintln!("theseus-lspd: an unreadable message from the server: {why}"),
        }
    }

    fn replied(&mut self, id: &Value, mut msg: Value) {
        let Some(w) = jsonrpc::id_number(id).and_then(|n| self.waiting.remove(&n)) else {
            return;
        };
        if !self.is(w.conn) {
            return;
        }
        msg["id"] = w.id;
        self.edit_versions(&mut msg);
        self.to_client(&msg);
    }

    /// The versions a workspace edit names (`documentChanges`), as the client gave them.
    fn edit_versions(&self, msg: &mut Value) {
        let Some(c) = &self.client else { return };
        let Some(changes) = msg
            .pointer_mut("/result/documentChanges")
            .and_then(Value::as_array_mut)
        else {
            return;
        };
        for ch in changes {
            let add = c.docs.get(text(ch, "/textDocument/uri")).copied();
            let v = ch.pointer("/textDocument/version").and_then(Value::as_i64);
            if let (Some(add), Some(v)) = (add, v) {
                ch["textDocument"]["version"] = json!(v - add);
            }
        }
    }

    fn heard(&mut self, method: &str, mut params: Value) {
        match method {
            "textDocument/publishDiagnostics" => {
                let uri = text(&params, "/uri").to_string();
                let empty = params["diagnostics"].as_array().is_none_or(Vec::is_empty);
                match empty {
                    true => self.pushed.remove(&uri),
                    false => self.pushed.insert(uri.clone(), params.clone()),
                };
                let add = self.client.as_ref().and_then(|c| c.docs.get(&uri).copied());
                match (add, params.get("version").and_then(Value::as_i64)) {
                    // For a text of an earlier client's: not this client's to hear while it has the file open.
                    (Some(add), Some(v)) if v <= add => return,
                    (Some(add), Some(v)) => params["version"] = json!(v - add),
                    _ => unversioned(&mut params),
                }
            }
            "$/progress" => {
                let Some(t) = token(&params) else { return };
                match text(&params, "/value/kind") {
                    "begin" => {
                        self.progress.insert(t, params.clone());
                    }
                    "end" => {
                        self.progress.remove(&t);
                    }
                    _ => {}
                }
                self.look();
            }
            "experimental/serverStatus" => {
                self.status = Some(params.clone());
                self.look();
            }
            _ => {}
        }
        self.to_client(&jsonrpc::notification(method, params));
    }

    /// The answer to one of the server's own requests, client or no client.
    fn answer(&mut self, method: &str, params: &Value) -> Result<Value, (i64, String)> {
        match method {
            "workspace/configuration" => {
                let items = params.get("items").and_then(Value::as_array);
                Ok(items
                    .into_iter()
                    .flatten()
                    .map(|i| self.cfg.section(i.get("section").and_then(Value::as_str)))
                    .collect())
            }
            "client/registerCapability" => {
                for r in params["registrations"].as_array().into_iter().flatten() {
                    let options = r.get("registerOptions").cloned().unwrap_or(Value::Null);
                    let what = (text(r, "/method").to_string(), options);
                    self.registered.insert(text(r, "/id").to_string(), what);
                }
                Ok(Value::Null)
            }
            "client/unregisterCapability" => {
                // The spec's own spelling.
                for r in params["unregisterations"].as_array().into_iter().flatten() {
                    self.registered.remove(text(r, "/id"));
                }
                Ok(Value::Null)
            }
            "workspace/workspaceFolders" => Ok(json!([self.folder()])),
            "workspace/diagnostic/refresh" => {
                self.to_client(&jsonrpc::notification(broker::REFRESH, json!({})));
                Ok(Value::Null)
            }
            "window/workDoneProgress/create"
            | "window/showMessageRequest"
            | "workspace/semanticTokens/refresh"
            | "workspace/inlayHint/refresh"
            | "workspace/inlineValue/refresh"
            | "workspace/codeLens/refresh"
            | "workspace/foldingRange/refresh" => Ok(Value::Null),
            "window/showDocument" => Ok(json!({ "success": false })),
            "workspace/applyEdit" => Ok(json!({
                "applied": false,
                "failureReason": "the broker never applies an edit"
            })),
            m => Err((
                code::METHOD_NOT_FOUND,
                format!("the broker offers no {}", jsonrpc::clip(m, 80)),
            )),
        }
    }
}

fn unversioned(params: &mut Value) {
    if let Some(o) = params.as_object_mut() {
        o.remove("version");
    }
}
