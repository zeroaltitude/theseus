//! What the broker knows, and what it does with each message: no sockets, no processes, no clock but the wall's. The
//! server's messages come in by [`State::server_says`], the client's by [`State::client_says`]; what goes out is queued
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
//! - **A server behind a view** (`view`, issue 154) is spoken to in the view's paths and heard in the root's: what is
//!   here is in the root's, and only what goes to the server is turned. A document its client opens where the root has no
//!   file, or says is gone, is a file there, or none, in the view, said to the server as a change on disk.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use serde_json::{json, Value};
use theseus_lsp::broker::{self, Attach, Hello, Packages};
use theseus_lsp::jsonrpc::{self, code, Incoming};
use theseus_protocol::now_unix_ms;
use tokio::sync::mpsc;

use crate::config::{Config, Ready, Rest};
use crate::view::{Changes, View};
use crate::watch::{written, Folders};

/// LSP's "server not initialized".
const NOT_INITIALIZED: i64 = -32002;

/// The most bytes that may wait for a client that does not read; past it, the client is dropped.
pub const CLIENT_BACKLOG: usize = 64 << 20;

/// The most bytes that may wait for a server that does not read; past it, the broker ends, and its service manager
/// starts the two again.
pub const SERVER_BACKLOG: usize = 256 << 20;

/// The most requests a client may have waiting; one past it is refused. A server that answers nothing leaves each one
/// waiting, its cancel too.
pub const MOST_WAITING: usize = 1024;

/// The most documents a client may have open; one past it, the client is dropped.
pub const MOST_OPEN: usize = 4096;

/// The most characters kept of a progress' title, or of its token.
const TITLE: usize = 200;

/// The most bytes of pushed lists kept for the next client; past it they are forgotten, and the server's next lists are
/// kept again.
const KEPT_LISTS: usize = 16 << 20;

/// The most progress tokens, registrations and document versions kept.
const KEPT_NAMES: usize = 20_000;

/// The way out to one peer: its queue, and how much of it waits.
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

    fn over(&self, most: usize) -> bool {
        self.waiting.load(Ordering::SeqCst) > most
    }
}

/// The most bytes of open documents' texts kept, to open them again in a server that rested; past it, it does not rest.
const KEPT_TEXTS: usize = 64 << 20;

/// The client attached now.
struct Client {
    conn: u64,
    out: Out,
    /// Its open documents: by URI, what is added to its version for the server's.
    docs: HashMap<String, i64>,
    /// Their texts and language ids, while the file has a rest (`Config::rest`); a document changed by a part of it has none.
    texts: HashMap<String, (String, String)>,
    /// It takes [`broker::NOW`]: its server may be started again under it.
    knows_now: bool,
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
    /// What the server reads in place of the root.
    view: Option<View>,
    /// Where the project's installed packages are, as [`Hello`] says it.
    packages: Option<Packages>,
    /// The folders the watch has seen.
    folders: Folders,
    pid: Option<u32>,
    server: Out,
    /// The server is between two lives: one that ends, or one that has not answered `initialize`. Nothing of a client's, nor of
    /// one that goes, may reach it (a server ends at a word before its `initialized`); a file changed on disk is said after.
    between: bool,
    held: Vec<Value>,
    /// Why no question goes to the server ([`State::not_read`]).
    unread: Option<String>,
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
    /// How many bytes they are.
    pushed_bytes: usize,
    /// The highest version the server was sent of each file.
    versions: HashMap<String, i64>,
    /// The highest of those forgotten: a file not in `versions` may have had any up to it.
    forgotten: i64,
    /// Capabilities the server registered after its start: by id, its method and options.
    registered: BTreeMap<String, (String, Value)>,
    started_ms: u64,
    ready: bool,
    since_ms: u64,
    requests: u64,
    /// When a client last asked anything, or the server started.
    asked_ms: u64,
    /// The last question about uses: what warms a server that rested.
    last_question: Option<(String, Value)>,
    resting_since: Option<u64>,
    /// The broker asked that question of it since it rested.
    warmed: bool,
    rests: u64,
}

/// What a look at an idle server comes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Nothing,
    /// End it and start it again small.
    Rest,
    /// There is room again: ask it what it was last asked.
    Warm,
}

/// The notice of files changed on disk.
const CHANGED: &str = "workspace/didChangeWatchedFiles";

/// Whether a client's message asks how the broker is, which it answers itself.
pub fn asks_status(v: &Value) -> bool {
    v["method"] == broker::STATUS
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
    pub fn new(cfg: Config, pid: Option<u32>, server: Out) -> Self {
        let now = now_unix_ms();
        Self {
            cfg,
            view: None,
            packages: None,
            folders: Folders::default(),
            pid,
            server,
            between: false,
            held: Vec::new(),
            unread: None,
            client: None,
            initialized: Value::Null,
            waiting: HashMap::new(),
            // 0 is the broker's own `initialize`; its `shutdown` takes the next free one.
            next_id: 1,
            progress: BTreeMap::new(),
            status: None,
            pushed: BTreeMap::new(),
            pushed_bytes: 0,
            versions: HashMap::new(),
            forgotten: 0,
            registered: BTreeMap::new(),
            started_ms: now,
            ready: false,
            since_ms: now,
            requests: 0,
            asked_ms: now,
            last_question: None,
            resting_since: None,
            warmed: false,
            rests: 0,
        }
    }

    /// With what its server reads, and what was found of its project's packages.
    pub fn seated(mut self, view: Option<View>, packages: Option<Packages>) -> Self {
        self.view = view;
        self.packages = packages;
        self
    }

    /// The folders the watch has seen, which it keeps here.
    pub fn folders(&self) -> Folders {
        self.folders.clone()
    }

    /// The checkout a view is of: what the watch then watches.
    pub fn viewed(&self) -> Option<PathBuf> {
        self.view.as_ref().map(|v| v.top().to_path_buf())
    }

    fn tell(&mut self, v: Value) {
        if !self.between {
            self.server.send(&v);
        } else if v["method"] == CHANGED {
            self.held.push(v);
        }
    }

    /// `v`, whose paths are the root's, as the server knows them.
    fn theirs(&self, mut v: Value) -> Value {
        if let Some(view) = &self.view {
            view.names().theirs(&mut v);
        }
        v
    }

    /// Changes on disk, as the server knows the paths, for the files it is told of (`watch`), and every folder but for a
    /// server that is told of nothing else (`watch_offered`: the hub's rust-analyzer, which would look into one).
    fn tell_changes(&mut self, changes: &Changes) {
        let folders = !self.cfg.watch_offered;
        let wanted = |p: &Path, kind: u8| match p.extension().and_then(|e| e.to_str()) {
            Some(e) if self.cfg.watch.iter().any(|w| w == e) => true,
            None if kind == 3 => folders,
            _ => folders && p.is_dir(),
        };
        let list = written(changes.iter().filter(|(p, k)| wanted(p, *k)));
        if !list.is_empty() {
            self.tell(jsonrpc::notification(CHANGED, json!({ "changes": list })));
        }
    }

    /// The server reads nothing: more than [`SERVER_BACKLOG`] waits for it.
    pub fn server_stuck(&self) -> bool {
        self.server.over(SERVER_BACKLOG)
    }

    fn id(&mut self) -> i64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// The broker's `initialize`, under id 0. What it offers the server is the client library's own list, but no
    /// late registration of pull diagnostics: a client that attaches later reads them from the kept answer.
    pub fn initialize(&mut self) {
        let mut can = theseus_lsp::client::capabilities();
        can["textDocument"]["diagnostic"]["dynamicRegistration"] = json!(false);
        // Its file watchers registered with the broker, which tells it of `watch` alone: a server that would otherwise
        // watch the root itself (rust-analyzer) sees no other file change until it restarts (issue 144).
        if self.cfg.watch_offered {
            can["workspace"]["didChangeWatchedFiles"]["dynamicRegistration"] = json!(true);
        }
        let folder = self.folder();
        self.server.send(&jsonrpc::request(
            0,
            "initialize",
            json!({
                "processId": std::process::id(),
                "clientInfo": { "name": "theseus-lspd", "version": env!("CARGO_PKG_VERSION") },
                "rootUri": folder["uri"],
                "rootPath": self.seat(),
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
        self.between = false;
        self.tell(jsonrpc::notification("initialized", json!({})));
        for v in std::mem::take(&mut self.held) {
            self.tell(v);
        }
        self.look();
    }

    /// Ask the server to stop: `shutdown`, whose id is the answer here, then `exit`.
    pub fn stop(&mut self) -> i64 {
        let id = self.id();
        self.tell(jsonrpc::request(id, "shutdown", Value::Null));
        self.tell(jsonrpc::notification("exit", Value::Null));
        id
    }

    /// Files and folders changed on disk under the root, or under a view's whole checkout.
    pub fn files_changed(&mut self, changes: &Changes) {
        match &mut self.view {
            Some(v) => {
                let said = v.changed(changes.iter().map(|(p, _)| p.as_path()));
                self.tell_changes(&said);
            }
            None => self.tell_changes(changes),
        }
    }

    /// The client's own word of changed files, which comes before the watch's: with each new folder one is in, said
    /// first (`watch`: ty looks in no folder it was not told of).
    fn client_changed(&mut self, params: &Value) {
        let mut changes = Changes::new();
        let known = self.folders.clone();
        let mut known = known
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for c in params["changes"].as_array().into_iter().flatten() {
            let Some(p) = theseus_lsp::uri::to_path(text(c, "/uri")) else {
                continue;
            };
            let mut new: Vec<&Path> = p
                .ancestors()
                .skip(1)
                .take_while(|d| d.starts_with(&self.cfg.root))
                .filter(|d| !known.is_empty() && !known.contains(*d) && d.is_dir())
                .collect();
            new.reverse();
            for d in new {
                changes.push((d.to_path_buf(), 1));
                known.insert(d.to_path_buf());
            }
            let kind = c.get("type").and_then(Value::as_u64).unwrap_or(2);
            changes.push((p, u8::try_from(kind).unwrap_or(2)));
        }
        drop(known);
        self.files_changed(&changes);
    }

    /// The root as the server knows it.
    fn seat(&self) -> PathBuf {
        match &self.view {
            Some(v) => v.of(&self.cfg.root),
            None => self.cfg.root.clone(),
        }
    }

    fn folder(&self) -> Value {
        let root = &self.seat();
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
            self.unread = None;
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
            resting_since_ms: self.resting_since,
            rests: self.rests,
            view: self.view.is_some(),
            packages: self.packages.clone(),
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
        if out.over(CLIENT_BACKLOG) {
            eprintln!(
                "theseus-lspd: more is kept for a new client than one may have waiting: refused"
            );
            return After::Close;
        }
        self.client = Some(Client {
            conn,
            out,
            docs: HashMap::new(),
            texts: HashMap::new(),
            knows_now: Attach::knows_now(&params),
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
    pub fn client_says(&mut self, conn: u64, msg: Value) -> After {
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
            _ if self.waiting.len() >= MOST_WAITING => {
                let why = format!("{MOST_WAITING} requests wait for the server already");
                jsonrpc::error_response(id, code::REQUEST_FAILED, &why)
            }
            _ if self.unread.is_some() => {
                let why = self.unread.clone().unwrap_or_default();
                jsonrpc::error_response(id, code::REQUEST_FAILED, &why)
            }
            _ => {
                let mine = self.id();
                self.waiting.insert(mine, Waiting { conn, id });
                self.requests += 1;
                self.was_asked();
                if method == "textDocument/references" && self.cfg.rest.is_some() {
                    self.last_question = Some((method.to_string(), params.clone()));
                }
                self.tell(jsonrpc::request(mine, method, self.theirs(params)));
                return;
            }
        };
        self.pass_on(&answer);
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
            "workspace/didChangeWatchedFiles" if !self.cfg.watch.is_empty() => {
                self.client_changed(&params);
                return After::Keep;
            }
            broker::GONE => {
                let gone = params.get("gone") == Some(&json!(true));
                if let Some(v) = &mut self.view {
                    let said = v.gone(text(&params, "/uri"), gone);
                    self.tell_changes(&said);
                }
                return After::Keep;
            }
            "textDocument/didOpen" | "textDocument/didChange" => {
                self.placed(&params);
                self.in_its_language(&mut params);
                self.keep_text(&params);
                self.versioned(&mut params);
                if self
                    .client
                    .as_ref()
                    .is_some_and(|c| c.docs.len() > MOST_OPEN)
                {
                    eprintln!(
                        "theseus-lspd: the client has over {MOST_OPEN} documents open: dropped"
                    );
                    return After::Close;
                }
            }
            "textDocument/didClose" => {
                let uri = text(&params, "/textDocument/uri").to_string();
                if let Some(c) = &mut self.client {
                    c.docs.remove(&uri);
                    c.texts.remove(&uri);
                }
                self.closed(&uri);
                return After::Keep;
            }
            _ => {}
        }
        self.tell(jsonrpc::notification(method, self.theirs(params)));
        After::Keep
    }

    /// A document the client opens or changes where the view has no file: one is made, and said, before the document is.
    fn placed(&mut self, params: &Value) {
        let Some(v) = &mut self.view else { return };
        let now = match text(params, "/textDocument/text") {
            "" => text(params, "/contentChanges/0/text"),
            t => t,
        };
        let said = v.opened(text(params, "/textDocument/uri"), now);
        self.tell_changes(&said);
    }

    /// `didClose` of `uri`, then a file that was in the view for that document alone taken out of it.
    fn closed(&mut self, uri: &str) {
        self.tell(jsonrpc::notification(
            "textDocument/didClose",
            self.theirs(json!({ "textDocument": { "uri": uri } })),
        ));
        if let Some(v) = &mut self.view {
            let said = v.closed(uri);
            self.tell_changes(&said);
        }
    }

    /// A document whose language the client has no name for is in the one this broker serves (issue 161: a language a person
    /// added, whose files LSP does not name).
    fn in_its_language(&self, params: &mut Value) {
        let own = &self.cfg.languages;
        if let (Some(l), Some(id)) = (own.first(), params.pointer_mut("/textDocument/languageId")) {
            if id == "plaintext" && !own.iter().any(|l| l == "plaintext") {
                *id = json!(l);
            }
        }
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
        if self.versions.len() >= KEPT_NAMES && !self.versions.contains_key(&uri) {
            // Forgotten all at once: a file named again goes on past the highest of them, so its versions still grow.
            let most = self.versions.values().copied().max().unwrap_or(0);
            self.forgotten = self.forgotten.max(most);
            self.versions.clear();
        }
        let last = self.versions.get(&uri).copied().unwrap_or(self.forgotten);
        let add = *c
            .docs
            .entry(uri.clone())
            .or_insert_with(|| (last + 1 - version).max(0));
        params["textDocument"]["version"] = json!(version + add);
        self.versions.insert(uri, last.max(version + add));
    }

    fn pass_on(&mut self, v: &Value) {
        let Some(c) = &self.client else { return };
        c.out.send(v);
        if c.out.over(CLIENT_BACKLOG) {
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
            self.closed(&uri);
        }
        if let Some(v) = &mut self.view {
            let said = v.reset();
            self.tell_changes(&said);
        }
    }

    /// A client asked something: whatever rested is at work again, and says so.
    fn was_asked(&mut self) {
        self.asked_ms = now_unix_ms();
        self.warmed = false;
        if self.resting_since.take().is_some() {
            self.say_now();
        }
    }

    /// Tell the client what the broker says of itself now.
    fn say_now(&mut self) {
        let hello = json!(self.hello());
        self.pass_on(&jsonrpc::notification(broker::NOW, hello));
    }

    /// The text of a document the client opens or changes, kept to open it again.
    fn keep_text(&mut self, params: &Value) {
        if self.cfg.rest.is_none() {
            return;
        }
        let Some(c) = &mut self.client else { return };
        let uri = text(params, "/textDocument/uri").to_string();
        if let Some(t) = params.pointer("/textDocument/text").and_then(Value::as_str) {
            let lang = text(params, "/textDocument/languageId").to_string();
            c.texts.insert(uri, (lang, t.to_string()));
            return;
        }
        let whole = params["contentChanges"].as_array().and_then(|c| c.last());
        let whole = whole
            .filter(|c| c.get("range").is_none())
            .and_then(|c| c["text"].as_str());
        match (whole, c.texts.get_mut(&uri)) {
            (Some(t), Some(kept)) => kept.1 = t.to_string(),
            _ => {
                c.texts.remove(&uri);
            }
        }
    }

    /// Whether the client would know of another server, and every document it has open could be opened again as it is.
    fn could_reopen(&self) -> bool {
        self.client.as_ref().is_none_or(|c| {
            if !c.knows_now {
                return false;
            }
            let bytes: usize = c.texts.values().map(|(_, t)| t.len()).sum();
            bytes <= KEPT_TEXTS && c.docs.keys().all(|u| c.texts.contains_key(u))
        })
    }

    /// What an idle server is to do now (`Config::rest`), at `now` with `free_mib` available on the machine.
    pub fn look_idle(&self, rest: &Rest, now: u64, held_mib: u64, free_mib: Option<u64>) -> Look {
        let idle = now.saturating_sub(self.asked_ms) >= rest.idle_secs * 1000;
        if !idle || !self.ready || !self.waiting.is_empty() {
            return Look::Nothing;
        }
        let short = rest.keep_free_mib == 0 || free_mib.is_some_and(|f| f < rest.keep_free_mib);
        // One that rested and was not warmed since holds what a start does: there is nothing to give back.
        let grown = self.resting_since.is_none() || self.warmed;
        if short && grown && (rest.over_mib == 0 || held_mib > rest.over_mib) && self.could_reopen()
        {
            return Look::Rest;
        }
        let room = rest
            .warm_mib
            .is_some_and(|w| free_mib.is_some_and(|f| f >= rest.keep_free_mib + w));
        let cold = self.resting_since.is_some() && !self.warmed;
        match cold && room && self.last_question.is_some() && self.may_warm(now, rest) {
            true => Look::Warm,
            false => Look::Nothing,
        }
    }

    /// Not in the first minutes of a rest: what wanted the memory is about to take it.
    fn may_warm(&self, now: u64, rest: &Rest) -> bool {
        let since = self.resting_since.unwrap_or(now);
        now.saturating_sub(since) >= (rest.idle_secs * 1000 / 3).min(600_000)
    }

    /// The server was told to stop, to be started again: nothing more goes to it, and its queue ends when it is written.
    pub fn resting(&mut self) {
        self.server = Out::new().0;
        self.between = true;
        let now = now_unix_ms();
        self.resting_since = Some(now);
        self.ready = false;
        self.since_ms = now;
    }

    pub fn is_ready(&self) -> bool {
        self.ready
    }

    /// The server that took a resting one's place does not get through its project: until it is ready every question is answered
    /// with `why`, whoever asks. It would answer from half of it.
    pub fn not_read(&mut self, why: String) {
        self.unread = Some(why);
    }

    /// The server is another one from here on, `server` the way to it: everything the last one said of itself is forgotten.
    /// The client, its documents and the view stay as they are.
    pub fn rested(&mut self, server: Out, pid: Option<u32>) {
        let now = now_unix_ms();
        self.server = server;
        self.pid = pid;
        self.progress.clear();
        self.status = None;
        self.pushed.clear();
        self.pushed_bytes = 0;
        self.registered.clear();
        self.ready = false;
        self.unread = None;
        self.since_ms = now;
        self.started_ms = now;
        self.requests = 0;
        self.resting_since = Some(now);
        self.warmed = false;
        self.rests += 1;
        // Before a word of the new server's: what the client held of the last one's is void.
        self.say_now();
    }

    /// The new server answered: the client's documents are opened in it as they are, and the client is told.
    pub fn reopened(&mut self) {
        let docs: Vec<Value> = (self.client.iter())
            .flat_map(|c| &c.texts)
            .map(|(uri, (lang, t))| {
                let version = self.versions.get(uri).copied().unwrap_or(1);
                json!({ "textDocument": { "uri": uri, "languageId": lang, "version": version, "text": t } })
            })
            .collect();
        for d in docs {
            self.tell(jsonrpc::notification(
                "textDocument/didOpen",
                self.theirs(d),
            ));
        }
        self.say_now();
    }

    /// Ask the server what it was last asked, for nobody: its answer is dropped, and it is warm. Not again until somebody has
    /// asked: where memory comes and goes it would be warmed and ended in turn, for nobody.
    pub fn warm(&mut self) {
        self.warmed = true;
        // It has an idle time of its own before it may rest again.
        self.asked_ms = now_unix_ms();
        let Some((method, params)) = self.last_question.take() else {
            return;
        };
        let id = self.id();
        self.tell(jsonrpc::request(id, &method, self.theirs(params)));
    }

    /// The connection attached now, if one is.
    pub fn attached(&self) -> Option<u64> {
        self.client.as_ref().map(|c| c.conn)
    }

    /// One message of the server's.
    pub fn server_says(&mut self, msg: Value) {
        match jsonrpc::classify(msg.clone()) {
            Ok(Incoming::Response { id, .. }) => self.replied(&id, msg),
            Ok(Incoming::Request { id, method, params }) => {
                let answer = match self.answer(&method, &params) {
                    Ok(v) => jsonrpc::response(id, v),
                    Err((c, why)) => jsonrpc::error_response(id, c, &why),
                };
                self.server.send(&answer);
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
        self.pass_on(&msg);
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
                self.keep_list(&uri, (!empty).then(|| params.clone()));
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
                    "begin" if self.progress.len() < KEPT_NAMES && t.len() <= TITLE => {
                        let title = jsonrpc::clip(text(&params, "/value/title"), TITLE);
                        let kept = json!({ "token": params["token"], "value": { "kind": "begin", "title": title } });
                        self.progress.insert(t, kept);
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
        self.pass_on(&jsonrpc::notification(method, params));
    }

    /// The last list pushed for `uri`, kept for the next client, or none any more.
    fn keep_list(&mut self, uri: &str, list: Option<Value>) {
        let size = |v: &Value| v.to_string().len();
        if let Some(old) = self.pushed.remove(uri) {
            self.pushed_bytes -= size(&old);
        }
        let Some(list) = list else { return };
        let n = size(&list);
        if self.pushed_bytes + n > KEPT_LISTS {
            self.pushed.clear();
            self.pushed_bytes = 0;
        }
        if n <= KEPT_LISTS {
            self.pushed_bytes += n;
            self.pushed.insert(uri.to_string(), list);
        }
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
                    .map(|v| self.theirs(v))
                    .collect())
            }
            "client/registerCapability" => {
                for r in params["registrations"].as_array().into_iter().flatten() {
                    let options = r.get("registerOptions").cloned().unwrap_or(Value::Null);
                    if self.registered.len() >= KEPT_NAMES {
                        break;
                    }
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
                self.pass_on(&jsonrpc::notification(broker::REFRESH, json!({})));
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

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> (
        tempfile::TempDir,
        State,
        mpsc::UnboundedReceiver<String>,
        Arc<AtomicUsize>,
    ) {
        let d = tempfile::tempdir().unwrap();
        let text = format!(
            "command = [\"x\"]\nroot = {:?}\nsocket = \"/x/a.sock\"\nlanguages = [\"x\"]\n",
            d.path().display().to_string()
        );
        let cfg = Config::parse("a", &text, &|_| None).unwrap();
        let (out, rx, waiting) = Out::new();
        (d, State::new(cfg, None, out), rx, waiting)
    }

    fn attach(s: &mut State) -> mpsc::UnboundedReceiver<String> {
        let options = Attach {
            root: s.cfg.root.clone(),
        }
        .options();
        let init = jsonrpc::request(1, "initialize", json!({ "initializationOptions": options }));
        let (out, rx, _) = Out::new();
        assert_eq!(s.first(1, init, out), After::Keep);
        rx
    }

    /// What is kept of a server that floods, or of a client whose requests are never answered, is bounded.
    #[test]
    fn what_is_kept_is_bounded() {
        let (_d, mut s, _server, waiting) = state();
        let mut client = attach(&mut s);
        let big = "x".repeat(1 << 20);
        for n in 0..40 {
            let list =
                json!({ "uri": format!("file:///{n}.rs"), "diagnostics": [{ "message": big }] });
            s.server_says(jsonrpc::notification(
                "textDocument/publishDiagnostics",
                list,
            ));
            while client.try_recv().is_ok() {}
        }
        let kept: usize = s.pushed.values().map(|v| v.to_string().len()).sum();
        assert!(kept <= KEPT_LISTS && !s.pushed.is_empty(), "{kept}");
        assert_eq!(kept, s.pushed_bytes, "the count is of what is there");
        for n in 0..KEPT_NAMES + 10 {
            s.server_says(jsonrpc::notification(
                "$/progress",
                json!({ "token": n, "value": { "kind": "begin", "title": "t" } }),
            ));
        }
        assert_eq!(s.progress.len(), KEPT_NAMES);

        for n in 0..MOST_WAITING + 5 {
            let id = i64::try_from(n).unwrap();
            s.client_says(1, jsonrpc::request(id, "x/slow", json!({})));
            s.client_says(
                1,
                jsonrpc::notification("$/cancelRequest", json!({ "id": id })),
            );
        }
        assert_eq!(s.waiting.len(), MOST_WAITING);
        let mut refused = 0;
        while let Ok(m) = client.try_recv() {
            refused += usize::from(m.contains("requests wait for the server already"));
        }
        assert_eq!(refused, 5, "each one past it is answered");
        assert!(!s.server_stuck());
        waiting.fetch_add(SERVER_BACKLOG, Ordering::SeqCst);
        assert!(s.server_stuck());
    }

    /// A file LSP has no name for is opened under the language this broker serves (issue 161); one it names keeps its own.
    #[test]
    fn a_file_of_no_known_language_is_opened_in_the_brokers_own() {
        let (_d, mut s, mut server, _) = state();
        let own = s.cfg.languages[0].clone();
        let _client = attach(&mut s);
        for (given, told) in [("plaintext", own.as_str()), ("python", "python")] {
            while server.try_recv().is_ok() {}
            let doc = json!({ "textDocument": { "uri": format!("file:///{given}"), "version": 1, "languageId": given, "text": "" } });
            s.client_says(1, jsonrpc::notification("textDocument/didOpen", doc));
            let said = std::iter::from_fn(|| server.try_recv().ok()).collect::<String>();
            assert!(
                said.contains(&format!("\"languageId\":\"{told}\"")),
                "{said}"
            );
        }
    }

    /// A client that opens and never closes is dropped; one for whom more is kept than may wait is refused, not
    /// attached and stuck.
    #[test]
    fn a_client_with_too_much_open_or_kept_for_it_is_let_go() {
        let (_d, mut s, mut server, _) = state();
        let _client = attach(&mut s);
        let mut open = |n: usize| {
            let doc = json!({ "textDocument": { "uri": format!("file:///{n}"), "version": 1, "text": "" } });
            s.client_says(1, jsonrpc::notification("textDocument/didOpen", doc))
        };
        assert!((0..MOST_OPEN).all(|n| open(n) == After::Keep));
        assert_eq!(open(MOST_OPEN), After::Close);
        s.gone(1);
        let mut closed = 0;
        while let Ok(m) = server.try_recv() {
            closed += usize::from(m.contains("didClose"));
        }
        assert!(closed >= MOST_OPEN, "what it had open is closed: {closed}");

        s.status = Some(json!({ "message": "x".repeat(CLIENT_BACKLOG + 1) }));
        let options = Attach {
            root: s.cfg.root.clone(),
        }
        .options();
        let init = jsonrpc::request(1, "initialize", json!({ "initializationOptions": options }));
        let (out, _rx, _) = Out::new();
        assert_eq!(s.first(2, init, out), After::Close);
        assert!(
            s.attached().is_none(),
            "the next client is not refused for it"
        );
    }

    /// A file whose version was forgotten still goes on upward.
    #[test]
    fn a_forgotten_files_versions_still_grow() {
        let (_d, mut s, mut server, _) = state();
        let _client = attach(&mut s);
        let mut open = |s: &mut State, uri: &str, version: i64| {
            let doc = json!({ "textDocument": { "uri": uri, "version": version, "text": "" } });
            s.client_says(1, jsonrpc::notification("textDocument/didOpen", doc));
            let doc = json!({ "textDocument": { "uri": uri } });
            s.client_says(1, jsonrpc::notification("textDocument/didClose", doc));
            let sent = server.try_recv().unwrap();
            server.try_recv().unwrap();
            let v: Value = serde_json::from_str(&sent).unwrap();
            v["params"]["textDocument"]["version"].as_i64().unwrap()
        };
        assert_eq!(open(&mut s, "file:///a", 7), 7);
        for n in 0..KEPT_NAMES {
            open(&mut s, &format!("file:///{n}"), 1);
        }
        assert!(s.versions.len() <= KEPT_NAMES);
        assert!(open(&mut s, "file:///a", 1) > 7);
    }
}
