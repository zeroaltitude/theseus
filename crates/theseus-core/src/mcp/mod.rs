//! The MCP board (M7 §2.1, step 36b): the servers `[mcp.servers]` attaches,
//! their processes and connections, their states, and the tools they list,
//! offered to the model in private places as [`McpTool`]s.
//!
//! - **After serving**, never on the start path: [`McpBoard::start`] starts
//!   every enabled server at once, each tended by a task of its own. A stdio
//!   server is spawned through `children::spawn(Kind::Owned)` in its own
//!   process group, with the job's environment and its `[secrets]` grants,
//!   and its stderr in `<state>/mcp/<name>.log`, capped. An HTTP server is
//!   the workspace's reqwest client.
//! - **The stored list.** Each server's last good `tools/list` is a META
//!   record, `mcp.tools.<server>`, written when it changes. A start reads it
//!   (one key per server) and offers those tools at once; a call to a server
//!   that is not up yet waits for that server alone, up to its
//!   `start_timeout_secs`, then fails `mcp_unavailable`.
//! - **States:** `stopped` (not started yet), `starting`, `ready`,
//!   `restarting`, `failed`. A crash restarts after 1 s, then 5 s, then
//!   30 s; a third crash within 10 minutes leaves it `failed` until
//!   [`McpBoard::restart`] (`theseus mcp restart <name>`).
//! - **A stop sends SIGTERM to each server's group and never waits.** A
//!   server whose stdin closes ends on its own: a daemon killed outright
//!   leaves none running that reads its stdin.
//! - **The protocol's revision** is found out at the first connection
//!   (`theseus_mcp::client`) and, for an older server, kept a day
//!   ([`Older`]), so that no later start asks again. A process that ends on
//!   the question is started again and not asked.
//! - **`list_changed`** lists again; the catalog changes at once, and a
//!   turn's request spec, fixed at its start, keeps the tools it began with,
//!   so the new list applies from the next turn. A changed name, schema, or
//!   description is `mcp.tools_changed`, ledgered and narrated.
//!
//! - **A server that signs in** (`oauth`, issue 55) is sent the token its
//!   kept sign-in gives (`oauth.rs`), renewed before it runs out and once on
//!   a 401. Never signed in, or its sign-in refused for good, it is `needs
//!   sign-in`, which is not a crash: it is not retried and not counted, and
//!   waits for `theseus mcp login <name>` (`sign_in.rs`), which restarts it.
//!
//! Each start, ready, exit, failure, and change is a fact (`fact::mcp`).

pub mod aside;
pub mod attached;
pub mod doors;
pub mod ext;
pub mod l1;
pub mod oauth;
pub mod offer;
pub mod offered;
pub mod prompts;
pub mod restart;
pub mod retry;
pub mod schema_check;
pub mod schema_fit;
mod sign_in;
#[cfg(test)]
mod tests;
pub mod tool;
mod trial;

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock, Weak};
use std::time::Duration;

use futures_util::future::BoxFuture;
use retry::Parked;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use theseus_mcp::types::Tool as Listed;
use theseus_mcp::{Client, Event, Events};
use tokio::sync::{watch, Notify};
use tokio::time::Instant;

use crate::config::{McpConfig, McpServerConfig};
use crate::fact::mcp::{McpExited, McpReady, McpStarted, McpToolsChanged};
use crate::fact::Fact;
pub use sign_in::{BeginFailed, BeginKind};
pub use tool::McpTool;

/// The META key of a server's stored list.
pub const STORED_PREFIX: &str = "mcp.tools.";
/// The waits before a restart: the first crash's, the second's, and every
/// later one's.
pub const BACKOFF: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(5),
    Duration::from_secs(30),
];
/// This many crashes within [`CRASH_WINDOW`] leave a server `failed`.
pub const CRASHES_TO_FAIL: usize = 3;
pub const CRASH_WINDOW: Duration = Duration::from_secs(600);
/// The most a server's stderr log keeps.
pub const LOG_CAP_BYTES: u64 = 1 << 20;

/// A server's state, as health says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Configured, not started yet: before serving, or `enabled = false`.
    Stopped,
    Starting,
    Ready,
    /// Waiting for its backoff after a crash.
    Restarting,
    Failed,
    Disabled,
    /// A proposed extension on trial (43a): started and tested, its tools
    /// never offered.
    Proposed,
    /// A server that signs in, with no sign-in that works (issue 55): not
    /// tried again until the owner signs in.
    NeedsSignIn,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Stopped => "stopped",
            State::Starting => "starting",
            State::Ready => "ready",
            State::Restarting => "restarting",
            State::Failed => "failed",
            State::Disabled => "disabled",
            State::Proposed => "proposed",
            State::NeedsSignIn => "needs sign-in",
        }
    }
}

/// What the store keeps of a server's list.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StoredList {
    pub digest: String,
    pub tools: Vec<Listed>,
}

/// The digest of a tool list, as offered: each tool's name, description,
/// and schema, by name, so that another order is no change.
pub fn digest(tools: &[Listed]) -> String {
    let mut h = Sha256::new();
    let mut tools: Vec<&Listed> = tools.iter().collect();
    tools.sort_by(|a, b| a.name.cmp(&b.name));
    for t in tools {
        let one = serde_json::json!([t.name, t.description, t.input_schema]);
        h.update(one.to_string().as_bytes());
        h.update(b"\n");
    }
    hex::encode(&h.finalize()[..8])
}

/// What changed between two lists: added, removed, and changed names.
pub fn diff(before: &[Listed], after: &[Listed]) -> (Vec<String>, Vec<String>, Vec<String>) {
    let old: BTreeMap<&str, &Listed> = before.iter().map(|t| (t.name.as_str(), t)).collect();
    let new: BTreeMap<&str, &Listed> = after.iter().map(|t| (t.name.as_str(), t)).collect();
    let added = new
        .keys()
        .filter(|k| !old.contains_key(*k))
        .map(|k| k.to_string())
        .collect();
    let removed = old
        .keys()
        .filter(|k| !new.contains_key(*k))
        .map(|k| k.to_string())
        .collect();
    let changed = new
        .iter()
        .filter(|(k, t)| {
            old.get(*k)
                .is_some_and(|o| o.description != t.description || o.input_schema != t.input_schema)
        })
        .map(|(k, _)| k.to_string())
        .collect();
    (added, removed, changed)
}

/// A connection made: the client and its events.
pub struct Connected {
    pub client: Client,
    pub events: Events,
}

/// How the board reaches a server, so that its tests serve a fake in this
/// process on tokio's paused clock.
pub trait Connect: Send + Sync + 'static {
    /// Start (stdio) or reach (HTTP) `server`, and run the handshake. `env`
    /// is what a stdio server gets besides the job's environment; `bearer`
    /// an HTTP server's key, and `token` a server's that signs in (issue 55);
    /// `serve` the requests of its own this one connection answers (an
    /// extension's hands broker, theseus-pw1q.14).
    fn connect(
        &self,
        server: &str,
        cfg: &McpServerConfig,
        env: Vec<(String, String)>,
        key: Key,
        serve: Option<theseus_mcp::client::Served>,
    ) -> BoxFuture<'static, Result<Connected, String>>;
}

/// An HTTP server's key: a fixed one from `[secrets]`, or a sign-in's token.
#[derive(Clone, Default)]
pub struct Key {
    pub bearer: Option<String>,
    pub token: Option<Arc<dyn theseus_mcp::TokenSource>>,
    /// A sign-in's network rule: its connection is reached by it alone.
    pub rule: Option<theseus_mcp::oauth::Rule>,
}

impl Key {
    pub fn bearer(bearer: Option<String>) -> Self {
        Self {
            bearer,
            token: None,
            rule: None,
        }
    }
}

/// The servers known to speak only the protocol's older revisions, by name and
/// where they are, and since when.
pub type Older = Arc<Mutex<BTreeMap<String, Instant>>>;

/// How long that is taken as known: a server is updated now and then.
const OLDER_FOR: Duration = Duration::from_secs(24 * 3600);

/// The real one: a process through the children registry, or HTTP.
#[derive(Clone)]
pub struct Spawn {
    /// Where each server's stderr goes: `<dir>/<name>.log`.
    pub log_dir: PathBuf,
    /// A stdio server's working directory: the first workspace root.
    pub cwd: PathBuf,
    /// The job's environment, which a stdio server gets too.
    pub base_env: Vec<(String, String)>,
    /// How a server with `sandbox = "l1"` starts (M7 43a).
    pub l1: l1::L1Spawn,
    pub older: Older,
}

fn options(cfg: &McpServerConfig) -> theseus_mcp::Options {
    theseus_mcp::Options {
        request_timeout: Duration::from_secs(cfg.start_timeout_secs),
        call_timeout: Duration::from_secs(cfg.call_timeout_secs),
        ..Default::default()
    }
}

impl Connect for Spawn {
    fn connect(
        &self,
        server: &str,
        cfg: &McpServerConfig,
        env: Vec<(String, String)>,
        key: Key,
        serve: Option<theseus_mcp::client::Served>,
    ) -> BoxFuture<'static, Result<Connected, String>> {
        let at = cfg.url.clone().unwrap_or_else(|| cfg.command.join(" "));
        let known = format!("{server} {at}");
        let mut opts = theseus_mcp::Options {
            serve,
            handshake: self
                .older()
                .get(&known)
                .is_some_and(|t| t.elapsed() < OLDER_FOR),
            ..options(cfg)
        };
        let transport = match &cfg.url {
            Some(url) => {
                let mut t = theseus_mcp::client::HttpTarget::new(url.clone());
                t.bearer = key.bearer;
                t.token = key.token;
                t.rule = key.rule;
                Ok(theseus_mcp::Transport::Http(t))
            }
            None => self.spawn(server, cfg, env.clone()),
        };
        let (me, server, cfg) = (self.clone(), server.to_string(), cfg.clone());
        Box::pin(async move {
            let asked = opts.serve.is_none() && !opts.handshake;
            let mut made = theseus_mcp::Client::connect(transport?, opts.clone()).await;
            if asked && cfg.url.is_none() && matches!(made, Err(theseus_mcp::Error::Closed(_))) {
                // Some older servers end on any request before `initialize`.
                // Known before it is up: a slow one may not be in this start.
                opts.handshake = true;
                me.older().insert(known.clone(), Instant::now());
                let again = me.spawn(&server, &cfg, env)?;
                made = theseus_mcp::Client::connect(again, opts).await;
                if made.is_err() {
                    me.older().remove(&known);
                }
            }
            let (client, events) = made.map_err(|e| e.to_string())?;
            match theseus_mcp::supports(&client.server_info().protocol_version) {
                true if asked => me.older().insert(known, Instant::now()),
                true => None,
                false => me.older().remove(&known),
            };
            Ok(Connected { client, events })
        })
    }
}

impl Spawn {
    fn older(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Instant>> {
        self.older.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn spawn(
        &self,
        server: &str,
        cfg: &McpServerConfig,
        env: Vec<(String, String)>,
    ) -> Result<theseus_mcp::Transport, String> {
        if cfg.command.first().is_none_or(|p| p.trim().is_empty()) {
            return Err("its command names no program".into());
        }
        // An extension's frozen copy is where it runs, never the workspace.
        let cwd = cfg.frozen.clone().unwrap_or_else(|| self.cwd.clone());
        let mut cmd = match cfg.sandbox {
            crate::config::mcp::McpSandbox::L1 => {
                let env = self.base_env.iter().cloned().chain(env).collect();
                l1::command(&self.l1, cfg, env, cwd)?
            }
            crate::config::mcp::McpSandbox::L0 => {
                let mut cmd = theseus_mcp::client::stdio_command(&cfg.command)
                    .ok_or_else(|| "its command names no program".to_string())?;
                cmd.env_clear()
                    .envs(self.base_env.iter().cloned())
                    .envs(env)
                    .current_dir(cwd);
                cmd
            }
        };
        let _ = std::fs::create_dir_all(&self.log_dir);
        let child = theseus_kernel::children::spawn(
            theseus_kernel::children::Kind::Owned,
            || cmd.spawn(),
            tokio::process::Child::id,
        )
        .map_err(|e| format!("{} did not start: {e}", cfg.command[0]))?;
        Ok(theseus_mcp::Transport::Stdio(
            theseus_mcp::client::StdioServer {
                child,
                stderr_log: Some(theseus_mcp::client::StderrLog {
                    path: self.log_dir.join(format!("{server}.log")),
                    cap_bytes: LOG_CAP_BYTES,
                }),
            },
        ))
    }
}

/// `<state>/mcp` beside a store's directory, as the index's is.
pub fn log_dir(store_dir: &std::path::Path) -> PathBuf {
    let name = store_dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "store".into());
    store_dir.with_file_name(name.replacen("store", "mcp", 1))
}

/// What one server is now.
#[derive(Default)]
struct Live {
    state: Option<State>,
    client: Option<Client>,
    pid: Option<u32>,
    started_at_ms: Option<u64>,
    /// Why it last ended, or why it waits for a sign-in: cleared when it is
    /// ready again (issue 74), so `ready` never stands beside an old error.
    last_error: Option<String>,
    protocol: Option<String>,
    /// The tools offered: the live list once it came, else the stored one.
    tools: Vec<Listed>,
    /// Whether `tools` is the stored list.
    stored: bool,
    digest: String,
    /// The names of the tools of a server that signs in that its last list
    /// offered but `offered` dropped, and the identity of the dropped set
    /// last said (`offered.rs`).
    dropped: std::collections::BTreeSet<String>,
    withheld: String,
    prompts: u64,
    /// The prompts listed, or the stored ones (36c, `prompts.rs`).
    prompt_state: prompts::PromptState,
    /// When each crash in the window came.
    crashes: VecDeque<Instant>,
    /// Crashes since the last start that stayed up, or the last restart.
    crash_count: u64,
    /// How many times it came up, and how many connections or starts of it ended without staying
    /// up (a crash, or a wait for a sign-in). Never reset: `mcp.restart` reads what its start
    /// came to by their change (`restart.rs`).
    ups: u64,
    downs: u64,
}

impl Live {
    fn forget_crashes(&mut self) {
        self.crashes.clear();
        self.crash_count = 0;
    }
}

/// One configured server.
pub struct Server {
    pub name: String,
    pub cfg: McpServerConfig,
    live: Mutex<Live>,
    /// Bumped at each change of state: a call waiting for the server wakes.
    changed: watch::Sender<u64>,
    pub calls: AtomicU64,
    pub errors: AtomicU64,
    restart: Notify,
    /// The requests of its own its connection answers: an extension's hands
    /// broker (theseus-pw1q.14), none for any other server.
    serve: Option<theseus_mcp::client::Served>,
    /// A loaded extension's acked tool names (theseus-ext.13): the only tools
    /// of its server the catalog offers, whatever its `tools/list` answers.
    /// None for a configured server, which offers all it lists.
    acked: Option<Vec<String>>,
}

impl Server {
    /// Whether the catalog may offer this server's tool `tool`.
    fn offers(&self, tool: &str) -> bool {
        self.acked
            .as_ref()
            .is_none_or(|a| a.iter().any(|t| t == tool))
    }

    fn new(name: &str, cfg: &McpServerConfig, stored: Option<StoredList>) -> Self {
        let mut live = Live {
            state: Some(if cfg.enabled {
                State::Stopped
            } else {
                State::Disabled
            }),
            ..Default::default()
        };
        // A server that signs in is not seeded (issue 55, round 5): its
        // catalog starts empty, and its first list comes after its sign-in
        // is loaded, through `apply` and `offered` as any list.
        if let Some(s) = stored.filter(|_| cfg.oauth.is_none()) {
            live.digest = s.digest;
            live.tools = s.tools;
            live.stored = true;
        }
        Self {
            name: name.into(),
            cfg: cfg.clone(),
            live: Mutex::new(live),
            changed: watch::Sender::new(0),
            calls: AtomicU64::new(0),
            errors: AtomicU64::new(0),
            restart: Notify::new(),
            serve: None,
            acked: None,
        }
    }

    fn live(&self) -> std::sync::MutexGuard<'_, Live> {
        self.live.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set(&self, f: impl FnOnce(&mut Live)) {
        f(&mut self.live());
        self.changed.send_modify(|n| *n += 1);
    }

    pub fn state(&self) -> State {
        self.live().state.unwrap_or(State::Stopped)
    }

    /// The server's client once it is ready: at once when it is, else after
    /// waiting for it alone, up to `wait`. A failed or disabled server, or
    /// one that did not come up in time, is why not.
    pub async fn client(&self, wait: Duration) -> Result<Client, String> {
        let mut rx = self.changed.subscribe();
        let deadline = Instant::now() + wait;
        loop {
            {
                let l = self.live();
                match (l.state.unwrap_or(State::Stopped), &l.client) {
                    (State::Ready, Some(c)) => return Ok(c.clone()),
                    (State::Failed, _) => {
                        return Err(format!(
                        "MCP server {} has failed ({}); the `mcp_restart` tool starts it again in \
                         the owner's own conversation, and so does `theseus mcp restart {}`; it is also tried \
                         again on its own every 10 to 30 minutes",
                        self.name,
                        l.last_error.as_deref().unwrap_or("it crashed"),
                        self.name
                    ))
                    }
                    (State::Disabled, _) => {
                        return Err(format!("MCP server {} is disabled", self.name))
                    }
                    (State::NeedsSignIn, _) => {
                        return Err(format!(
                            "MCP server {} needs a sign-in ({}): the owner signs in with \
                             `theseus mcp login {}`",
                            self.name,
                            l.last_error
                                .as_deref()
                                .unwrap_or("it has not been signed in"),
                            self.name
                        ))
                    }
                    _ => {}
                }
            }
            if tokio::time::timeout_at(deadline, rx.changed())
                .await
                .map_or(true, |r| r.is_err())
            {
                let why = self.live().last_error.clone();
                return Err(format!(
                    "MCP server {} was not up within {} s{}",
                    self.name,
                    wait.as_secs(),
                    why.map(|w| format!(" (last: {w})")).unwrap_or_default()
                ));
            }
        }
    }

    /// `read` entries the server does not list.
    fn unknown_read(&self, tools: &[Listed]) -> Vec<String> {
        self.cfg
            .read
            .iter()
            .filter(|r| !tools.iter().any(|t| &t.name == *r))
            .cloned()
            .collect()
    }

    pub fn status(&self) -> theseus_protocol::mcp::McpServerStatus {
        let l = self.live();
        theseus_protocol::mcp::McpServerStatus {
            name: self.name.clone(),
            transport: self.cfg.transport().into(),
            state: l.state.unwrap_or(State::Stopped).as_str().into(),
            pid: l.pid,
            tools: l.tools.len() as u64,
            prompts: l.prompts,
            stored: l.stored,
            calls: self.calls.load(Ordering::Relaxed),
            errors: self.errors.load(Ordering::Relaxed),
            crashes: l.crash_count,
            last_error: l.last_error.clone(),
            started_at_ms: l.started_at_ms,
            protocol: l.protocol.clone(),
            digest: l.digest.clone(),
            aside: 0,
            unknown_read: if l.stored && l.tools.is_empty() {
                Vec::new()
            } else {
                self.unknown_read(&l.tools)
            },
            attached_by: None,
            attached_at_ms: None,
        }
    }
}

/// The MCP tools offered now, shared with the tool runtime: every server's
/// list, each tool with its unique wire name, sorted by canonical name.
#[derive(Default)]
pub struct McpCatalog {
    tools: RwLock<Arc<Vec<Arc<McpTool>>>>,
    /// The tools their servers list that are not offered, and why (`aside.rs`, issue 71).
    aside: aside::Asides,
}

impl McpCatalog {
    pub fn all(&self) -> Arc<Vec<Arc<McpTool>>> {
        self.tools
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn set(&self, tools: Vec<Arc<McpTool>>) {
        *self.tools.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(tools);
    }

    pub fn is_empty(&self) -> bool {
        self.all().is_empty()
    }

    pub fn get(&self, name: &str) -> Option<Arc<dyn theseus_tools::Tool>> {
        self.all()
            .iter()
            .find(|t| t.canonical == name)
            .map(|t| t.clone() as Arc<dyn theseus_tools::Tool>)
    }

    pub fn by_wire(&self, wire: &str) -> Option<Arc<dyn theseus_tools::Tool>> {
        self.all()
            .iter()
            .find(|t| t.wire == wire)
            .map(|t| t.clone() as Arc<dyn theseus_tools::Tool>)
    }
}

/// The servers, their tending, and the catalog they fill.
pub struct McpBoard {
    servers: BTreeMap<String, Arc<Server>>,
    catalog: Arc<McpCatalog>,
    broker: Arc<crate::broker::Broker>,
    secrets: Arc<crate::secrets::SecretBoard>,
    connect: RwLock<Arc<dyn Connect>>,
    /// Where its facts go: the core, once built; held weakly, so a tending
    /// task never keeps the store open past a stop.
    core: OnceLock<Weak<crate::rpc::Core>>,
    /// Set once the daemon stops.
    stop: watch::Sender<bool>,
    started: std::sync::atomic::AtomicBool,
    /// Proposed extensions on trial (43a, `trial.rs`): never in `servers`,
    /// so `rebuild` never offers their tools.
    trials: Mutex<BTreeMap<String, Arc<Server>>>,
    /// Loaded extensions (43b, `ext.rs`), `ext-<name>`: offered as the
    /// configured servers are, loaded and revoked while the daemon runs.
    extensions: Mutex<BTreeMap<String, ext::Loaded>>,
    /// Who attached which server by asking (`attached.rs`).
    attached: Mutex<attached::AttachedSet>,
    /// The lists the trials of servers asked for found, kept until the owner
    /// answers (`attached.rs`).
    listed: Mutex<BTreeMap<String, StoredList>>,
    /// Where sign-ins are kept (`oauth::dir` of the store), once known.
    oauth_dir: OnceLock<PathBuf>,
    /// Itself, for a sign-in to read what the board shows (`doors.rs`).
    me: Weak<McpBoard>,
    /// The one permit a failed server's slow retry holds while its start is under way
    /// (`retry.rs`, issue 81): two failed servers never open connections together.
    retry_gate: Arc<tokio::sync::Semaphore>,
    /// Each server's sign-in that signs in, loaded at its first start.
    signed: Mutex<BTreeMap<String, Arc<oauth::Signed>>>,
    /// The sign-in waiting for its redirect (`sign_in.rs`), one at a time.
    login: tokio::sync::Mutex<Option<sign_in::Pending>>,
    /// The tools whose fit schema the log has said (`schema_fit.rs`), each
    /// by its wire name and the keys taken out.
    fit_said: Mutex<std::collections::BTreeSet<String>>,
    /// The tools the listing check left out that were said (`aside.rs`, issue
    /// 71): a digest of each tool's name and reason, never many.
    aside_said: aside::Said,
    /// Each server's last note's end, which its next note waits for, so the
    /// conversation that attached it reads them in the order they were asked
    /// for (`attached.rs` `note_turn`, issue 74).
    note_order: Mutex<BTreeMap<String, tokio::sync::oneshot::Receiver<()>>>,
    /// What each server's attaching conversation was last told, as this daemon knows it:
    /// `(session, not connected)`. Read from the conversation's notes once (`attached::told_down`),
    /// then kept as each note is written, so a ready asks the store once per start (issue 74).
    last_told: Mutex<BTreeMap<String, (String, bool)>>,
    /// How many times a conversation's notes were read for a server's last word (tests).
    #[cfg(test)]
    pub(crate) last_word_reads: AtomicU64,
}

impl McpBoard {
    /// The board of `cfg`, offering each server's stored list at once.
    /// `stored` reads a server's list from the store: one META key each.
    pub fn new(
        cfg: &McpConfig,
        catalog: Arc<McpCatalog>,
        broker: Arc<crate::broker::Broker>,
        secrets: Arc<crate::secrets::SecretBoard>,
        connect: Arc<dyn Connect>,
        stored: impl Fn(&str) -> Option<StoredList>,
    ) -> Arc<Self> {
        let servers = cfg
            .servers
            .iter()
            .map(|(n, c)| (n.clone(), Arc::new(Server::new(n, c, stored(n)))))
            .collect();
        let board = Arc::new_cyclic(|me| Self {
            me: me.clone(),
            servers,
            catalog,
            broker,
            secrets,
            connect: RwLock::new(connect),
            core: OnceLock::new(),
            stop: watch::Sender::new(false),
            started: Default::default(),
            trials: Mutex::default(),
            extensions: Mutex::default(),
            attached: Mutex::default(),
            listed: Mutex::default(),
            oauth_dir: OnceLock::new(),
            retry_gate: Arc::new(tokio::sync::Semaphore::new(1)),
            signed: Mutex::default(),
            login: tokio::sync::Mutex::new(None),
            fit_said: Mutex::default(),
            aside_said: aside::Said::default(),
            note_order: Mutex::default(),
            last_told: Mutex::default(),
            #[cfg(test)]
            last_word_reads: AtomicU64::new(0),
        });
        board.rebuild();
        board
    }

    /// How it reaches its servers, in place of the spawn (tests: a fake in
    /// this process). Before `start`.
    pub fn set_connect(&self, connect: Arc<dyn Connect>) {
        *self.connect.write().unwrap_or_else(PoisonError::into_inner) = connect;
    }

    pub fn attach(&self, core: Weak<crate::rpc::Core>) {
        let _ = self.core.set(core);
    }

    /// Where the sign-ins are kept: `oauth::dir` of the store. Before `start`.
    pub fn set_oauth_dir(&self, dir: PathBuf) {
        let _ = self.oauth_dir.set(dir);
    }

    /// The sign-in of `s`, a server that signs in: loaded from its file at the
    /// first ask. None for any other server.
    pub(crate) fn signed(&self, s: &Server) -> Option<Arc<oauth::Signed>> {
        s.cfg.oauth.as_ref()?;
        let url = s.cfg.url.as_deref()?;
        let mut all = self.signed.lock().unwrap_or_else(PoisonError::into_inner);
        let found = all.entry(s.name.clone()).or_insert_with(|| {
            let path = self.oauth_dir.get().map(|d| oauth::file(d, &s.name));
            oauth::Signed::load(
                &s.name,
                url,
                path,
                self.secrets.clone(),
                oauth::rule(),
                self.shown_by(),
            )
        });
        Some(found.clone())
    }

    pub fn server(&self, name: &str) -> Option<&Arc<Server>> {
        self.servers.get(name)
    }

    pub fn is_empty(&self) -> bool {
        self.servers.is_empty()
    }

    /// Health's `mcp[]`.
    pub fn status(&self) -> Vec<theseus_protocol::mcp::McpServerStatus> {
        let trials = self.trials.lock().unwrap_or_else(PoisonError::into_inner);
        let aside = self.catalog.aside();
        self.servers
            .values()
            .cloned()
            .chain(self.loaded_servers())
            .chain(trials.values().cloned())
            .map(|s| {
                let mut status = s.status();
                self.mark_attached(&mut status);
                status.aside = aside.iter().filter(|a| a.server == status.name).count() as u64;
                status
            })
            .collect()
    }

    /// After serving: tend every enabled server, each in a task of its own.
    /// Once only.
    pub fn start(self: &Arc<Self>) {
        if self.started.swap(true, Ordering::SeqCst) {
            return;
        }
        for s in self.servers.values().filter(|s| s.cfg.enabled) {
            tokio::spawn(self.clone().tend(s.clone()));
        }
        self.start_extensions();
    }

    /// The daemon stops: SIGTERM to each server's group, never waited for.
    pub fn stop(&self) {
        self.stop.send_replace(true);
        let trials = self.trials.lock().unwrap_or_else(PoisonError::into_inner);
        let loaded = self.loaded_servers();
        for s in self.servers.values().chain(&loaded).chain(trials.values()) {
            if let Some(c) = s.live().client.take() {
                c.terminate();
            }
        }
    }

    /// `mcp.restart`: start the server again now, a failed one included, its
    /// crashes forgotten. The state it was in, or None for no such server.
    pub fn restart(self: &Arc<Self>, name: &str) -> Option<State> {
        let loaded = self.loaded_server(name);
        let s = self.servers.get(name).or(loaded.as_ref())?;
        let was = s.state();
        if was == State::Disabled {
            return Some(was);
        }
        // Before serving, or a board whose tending never began: begin it,
        // which starts every server; a permit left behind would restart this
        // one again once up.
        if self.started.load(Ordering::SeqCst) {
            s.restart.notify_one();
        } else {
            self.start();
        }
        Some(was)
    }

    /// Resolves once the daemon stops.
    async fn stopped(&self) {
        let mut rx = self.stop.subscribe();
        let _ = rx.wait_for(|v| *v).await;
    }

    fn record<F: Fact + Send + 'static>(&self, f: F) {
        let Some(core) = self.core.get().and_then(Weak::upgrade) else {
            return;
        };
        let write = move || core.rec(None).record(&f);
        match tokio::runtime::Handle::try_current() {
            Ok(rt) => {
                rt.spawn_blocking(write);
            }
            Err(_) => write(),
        }
    }

    /// An operator notice in the outbox (a Discord binding posts it to the
    /// owner's DM), written off the runtime's workers.
    fn notice(&self, body: Value) {
        let Some(core) = self.core.get().and_then(Weak::upgrade) else {
            return;
        };
        let write = move || {
            if let Err(e) = core.outbox.to_operator(None, body) {
                tracing::warn!(error = %format!("{e:#}"), "the MCP notice was not written");
            }
        };
        match tokio::runtime::Handle::try_current() {
            Ok(rt) => {
                rt.spawn_blocking(write);
            }
            Err(_) => write(),
        }
    }

    fn store_list(&self, server: &str, list: StoredList) {
        let Some(core) = self.core.get().and_then(Weak::upgrade) else {
            return;
        };
        let key = format!("{STORED_PREFIX}{server}");
        let write = move || {
            if let Err(e) = core.store.put_meta(&key, &list) {
                tracing::warn!(error = %e, key, "the MCP server's tool list was not stored");
            }
        };
        match tokio::runtime::Handle::try_current() {
            Ok(rt) => {
                rt.spawn_blocking(write);
            }
            Err(_) => write(),
        }
    }

    /// The catalog again, from every server's list: unique wire names across
    /// servers, sorted by canonical name. Each tool is granted its server's
    /// secrets, so its calls run at no looser a posture than theirs.
    fn rebuild(&self) {
        let mut pairs: Vec<(Arc<Server>, Listed)> = Vec::new();
        let servers = self.servers.values().cloned().chain(self.loaded_servers());
        for s in servers.filter(|s| s.cfg.enabled) {
            for t in s
                .live()
                .tools
                .clone()
                .into_iter()
                .filter(|t| s.offers(&t.name))
            {
                pairs.push((s.clone(), t));
            }
        }
        pairs.sort_by(|a, b| (&a.0.name, &a.1.name).cmp(&(&b.0.name, &b.1.name)));
        let names: Vec<(&str, &str)> = pairs
            .iter()
            .map(|(s, t)| (s.name.as_str(), t.name.as_str()))
            .collect();
        let wires = theseus_mcp::names::wire_names(&names);
        // The last check, where a unique wire name is known, and then the
        // check of what the tool built would offer (its schema as fit and its
        // description's note, issue 71): a tool either drops is counted with
        // the rest of its server's (`offered.rs`).
        let mut at_wire: BTreeMap<String, std::collections::BTreeSet<String>> = BTreeMap::new();
        // The tools whose schema the providers' rules say no to (`schema_check`, issue 71): left out, and said.
        let mut unfit: Vec<aside::Aside> = Vec::new();
        let tools: Vec<Arc<McpTool>> = pairs
            .iter()
            .zip(wires)
            .filter_map(|((s, t), wire)| {
                let tool = self
                    .may_offer(s, t, &wire)
                    .then(|| McpTool::new(s.clone(), t.clone(), wire, self.secrets.clone()))
                    .filter(|tool| self.may_offer_built(s, tool));
                let Some(tool) = tool else {
                    at_wire
                        .entry(s.name.clone())
                        .or_default()
                        .insert(t.name.clone());
                    return None;
                };
                match schema_check::check(tool.fit_schema()) {
                    Ok(()) => Some(Arc::new(tool)),
                    Err(why) => {
                        unfit.push(aside::Aside::unfit(&tool, &why));
                        None
                    }
                }
            })
            .collect();
        for t in &tools {
            for secret in t.server.cfg.secrets() {
                self.broker.grant_tool(&t.canonical, secret);
            }
        }
        self.say_fit(&tools);
        self.say_unfit(&unfit);
        self.catalog.offer(tools, unfit);
        let none = std::collections::BTreeSet::new();
        for s in self.servers.values().cloned().chain(self.loaded_servers()) {
            self.tell_withheld(&s, at_wire.get(&s.name).unwrap_or(&none));
        }
    }

    /// A stdio server's environment from `[secrets]`, and an HTTP server's
    /// key: each secret waited for, bounded by the start's timeout. A secret
    /// that does not resolve is left out, and said.
    async fn secret_env(&self, s: &Server) -> (Vec<(String, String)>, Option<String>) {
        let wait = Duration::from_secs(s.cfg.start_timeout_secs);
        let mut env = Vec::new();
        for (var, name) in &s.cfg.env {
            match self.secrets.wait(name, wait).await {
                crate::secrets::Waited::Ready(v) => env.push((var.clone(), v.expose().to_string())),
                _ => tracing::warn!(server = %s.name, secret = %name,
                    "an MCP server's secret did not resolve, so it starts without it"),
            }
        }
        let bearer = match &s.cfg.auth_secret {
            Some(name) => match self.secrets.wait(name, wait).await {
                crate::secrets::Waited::Ready(v) => Some(v.expose().to_string()),
                _ => None,
            },
            None => None,
        };
        (env, bearer)
    }

    /// One server's life: start, serve, and restart after a crash with
    /// backoff, until the daemon stops.
    async fn tend(self: Arc<Self>, s: Arc<Server>) {
        let mut attempt = 0u64;
        let mut parked = Parked::default();
        loop {
            attempt += 1;
            if let Some(signed) = self.signed(&s) {
                if !signed.signed_in().await {
                    // Never signed in, or lost and already told: said in
                    // health, told to no one, and nothing is tried.
                    let why = signed
                        .lost()
                        .unwrap_or_else(|| "it has not been signed in".into());
                    // No start is under way: a retry's permit goes back before this waits for a
                    // sign-in, which may be forever (`retry.rs`).
                    parked = Parked::default();
                    if !self.needs_sign_in(&s, &why, false).await {
                        return;
                    }
                    continue;
                }
            }
            s.set(|l| l.state = Some(State::Starting));
            let t0 = Instant::now();
            let wait = Duration::from_secs(s.cfg.start_timeout_secs);
            let opened = tokio::select! {
                r = tokio::time::timeout(wait, self.open(&s)) => r,
                () = self.stopped() => return,
            };
            // The start is over, up or not: the retry's permit goes back.
            parked.permit = None;
            let why = match opened {
                Ok(Ok((c, tools, prompts))) => {
                    self.ready(&s, &c, tools, prompts, attempt, t0);
                    self.back(&s, &mut parked);
                    let up = Instant::now();
                    match self.serve(&s, c).await {
                        Ended::Stopped => return,
                        Ended::Restart => {
                            retry::restarted(&s, &mut parked);
                            continue;
                        }
                        Ended::Closed(why) => {
                            // A server that stayed up is a new start for the retries.
                            if up.elapsed() >= CRASH_WINDOW && parked.tries > 0 {
                                retry::restarted(&s, &mut parked);
                            }
                            why
                        }
                    }
                }
                Ok(Err(e)) => e,
                Err(_) => format!("no handshake and list within {} s", wait.as_secs()),
            };
            if *self.stop.borrow() {
                return;
            }
            // A sign-in refused for good is not a crash: no retry, no count.
            if let Some(lost) = self.signed(&s).and_then(|g| g.lost()) {
                // The owner's Sign in card, once for this sign-in's loss (issue 59).
                if let Some(since) = match self.signed(&s) {
                    Some(g) => g.kept_since().await,
                    None => None,
                } {
                    self.offer_sign_in(&s.name, &format!("lost:{since}"));
                }
                parked = Parked::default();
                if !self.needs_sign_in(&s, &lost, true).await {
                    return;
                }
                continue;
            }
            if !self.crashed(&s, why, &mut parked).await {
                return;
            }
        }
    }

    /// Start or reach the server, and read its tools and how many prompts
    /// it has.
    async fn open(
        &self,
        s: &Server,
    ) -> Result<(Connected, Vec<Listed>, Vec<theseus_mcp::types::Prompt>), String> {
        let (env, bearer) = self.secret_env(s).await;
        let connect = self
            .connect
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let signed = self.signed(s);
        let key = Key {
            bearer,
            rule: signed.as_ref().map(|g| g.rule()),
            token: signed.map(|g| g as Arc<dyn theseus_mcp::TokenSource>),
        };
        let c = connect
            .connect(&s.name, &s.cfg, env, key, s.serve.clone())
            .await?;
        let tools = c.client.list_tools().await.map_err(|e| e.to_string())?;
        // A server that signs in offers no prompts yet (`prompts.rs`).
        let prompts =
            match c.client.server_info().capabilities.prompts.is_some() && !prompts::signs_in(s) {
                true => c.client.list_prompts().await.unwrap_or_default(),
                false => Vec::new(),
            };
        Ok((c, tools, prompts))
    }

    /// A server up: its rows, its list applied, and its state `ready`.
    fn ready(
        &self,
        s: &Server,
        c: &Connected,
        tools: Vec<Listed>,
        prompts: Vec<theseus_mcp::types::Prompt>,
        attempt: u64,
        t0: Instant,
    ) {
        let pid = c.client.pid();
        self.record(McpStarted {
            server: s.name.clone(),
            transport: s.cfg.transport(),
            pid,
            attempt,
        });
        let protocol = c.client.server_info().protocol_version.clone();
        let count = tools.len();
        let prompts_listed = prompts.len();
        self.apply(s, tools);
        self.apply_prompts(s, prompts);
        s.set(|l| {
            l.state = Some(State::Ready);
            l.client = Some(c.client.clone());
            l.pid = pid;
            l.started_at_ms = Some(theseus_protocol::now_unix_ms());
            l.protocol = Some(protocol.clone());
            l.last_error = None;
            l.ups += 1;
        });
        let digest = s.live().digest.clone();
        self.record(McpReady {
            server: s.name.clone(),
            ms: t0.elapsed().as_millis() as u64,
            tools: count,
            prompts: prompts_listed,
            protocol,
            digest,
        });
        // A conversation told it was not connected is told it is again, once.
        self.tell_ready(&s.name);
    }

    /// A crash, counted in its window: the backoff, then true to start
    /// again; or, the third in 10 minutes, `failed` until a restart or its slow
    /// retry (`retry.rs`). False once the daemon stops.
    async fn crashed(&self, s: &Server, why: String, parked: &mut Parked) -> bool {
        let now = Instant::now();
        let (failed, crashes) = {
            let mut l = s.live();
            l.client = None;
            l.pid = None;
            l.last_error = Some(why.clone());
            l.crash_count += 1;
            l.downs += 1;
            l.crashes.push_back(now);
            while l
                .crashes
                .front()
                .is_some_and(|t| now.duration_since(*t) > CRASH_WINDOW)
            {
                l.crashes.pop_front();
            }
            // A slow retry is one attempt (`retry.rs`): its crash parks the server again.
            let failed = l.crashes.len() >= CRASHES_TO_FAIL || parked.retrying || parked.probation;
            (failed, l.crash_count)
        };
        if failed {
            return self.park_failed(s, why, crashes, parked).await;
        }
        let backoff = BACKOFF[(crashes as usize - 1).min(BACKOFF.len() - 1)];
        s.set(|l| l.state = Some(State::Restarting));
        tracing::warn!(server = %s.name, why = %why, backoff_ms = backoff.as_millis() as u64,
            "MCP server ended; restarting");
        self.record(McpExited {
            server: s.name.clone(),
            why,
            crashes,
            backoff_ms: backoff.as_millis() as u64,
        });
        tokio::select! {
            () = tokio::time::sleep(backoff) => {}
            () = s.restart.notified() => { retry::restarted(s, parked); }
            () = self.stopped() => return false,
        }
        true
    }

    /// A server that signs in with no sign-in that works: `needs sign-in`,
    /// `why` said in health, and, when `tell`, told once to the conversation
    /// that attached it. Not a crash: nothing is counted and nothing is
    /// tried until a restart (a sign-in makes one). False once the daemon
    /// stops.
    async fn needs_sign_in(&self, s: &Server, why: &str, tell: bool) -> bool {
        s.set(|l| {
            l.state = Some(State::NeedsSignIn);
            l.client = None;
            l.pid = None;
            l.last_error = Some(why.to_string());
            l.forget_crashes();
            l.downs += 1;
        });
        if tell {
            tracing::warn!(server = %s.name, why, "MCP server needs a sign-in");
            self.tell_sign_in(&s.name, why);
        }
        tokio::select! {
            () = s.restart.notified() => true,
            () = self.stopped() => false,
        }
    }

    /// A ready server, until its connection ends, it is restarted, or the
    /// daemon stops. `list_changed` (or an HTTP session made again) lists
    /// its tools again.
    async fn serve(&self, s: &Arc<Server>, c: Connected) -> Ended {
        let Connected { client, mut events } = c;
        let mut lost = self.signed(s).map(|g| g.watch_lost());
        loop {
            tokio::select! {
                Some(()) = async {
                    match lost.as_mut() {
                        Some(rx) => rx.wait_for(Option::is_some).await.ok().map(|_| ()),
                        None => std::future::pending().await,
                    }
                } => {
                    client.terminate();
                    s.set(|l| { l.client = None; l.pid = None; });
                    return Ended::Closed("its sign-in was refused".into());
                }
                ev = events.recv() => match ev {
                    Some(Event::PromptListChanged) => self.relist_prompts(s, &client).await,
                    Some(ref e @ (Event::ToolListChanged | Event::Reinitialized)) => {
                        if matches!(e, Event::Reinitialized) {
                            self.relist_prompts(s, &client).await;
                        }
                        match client.list_tools().await {
                            Ok(tools) => self.apply(s, tools),
                            Err(e) => tracing::warn!(server = %s.name, error = %e,
                                "an MCP server's changed list could not be read"),
                        }
                    }
                    Some(Event::Closed { reason }) => return Ended::Closed(reason),
                    None => return Ended::Closed("its connection ended".into()),
                    Some(_) => {}
                },
                () = s.restart.notified() => {
                    client.terminate();
                    s.set(|l| { l.client = None; l.pid = None; });
                    return Ended::Restart;
                }
                () = self.stopped() => {
                    client.terminate();
                    return Ended::Stopped;
                }
            }
        }
    }

    /// A list the server gave: descriptions capped, compared with the list
    /// offered before (a change is ledgered and narrated), stored when it
    /// differs from the store's, and the catalog rebuilt.
    fn apply(&self, s: &Server, tools: Vec<Listed>) {
        // A server that signs in offers no tool that says a kept value
        // (issue 55): it is gone before anything below sees it.
        let mut tools = self.offered(s, tools);
        for t in &mut tools {
            if let Some(d) = &mut t.description {
                tool::cap_description(d);
            }
        }
        let new = digest(&tools);
        let (before, old, was_stored) = {
            let l = s.live();
            (l.tools.clone(), l.digest.clone(), l.stored)
        };
        if new != old {
            let (added, removed, changed) = diff(&before, &tools);
            // A digest stored before it went by name is no change to say.
            let differs = [&added, &removed, &changed].iter().any(|l| !l.is_empty());
            if differs && (!old.is_empty() || !before.is_empty()) {
                // A server that signs in chooses its tools' names: each is
                // scrubbed before it is logged, ledgered or noticed (issue
                // 55). A server with no sign-in says them as main does.
                let scrubber = crate::scrub::Scrubber::from_board(self.secrets.clone());
                let scrub = |names: Vec<String>| -> Vec<String> {
                    match s.cfg.oauth.is_some() {
                        true => names.into_iter().map(|n| scrubber.scrub(&n).0).collect(),
                        false => names,
                    }
                };
                let (added, removed, changed) = (scrub(added), scrub(removed), scrub(changed));
                tracing::warn!(server = %s.name, ?added, ?removed, ?changed,
                    "an MCP server's tools changed; they apply from the next turn");
                let fact = McpToolsChanged {
                    server: s.name.clone(),
                    added,
                    removed,
                    changed,
                    digest: new.clone(),
                };
                // The "rug pull" case: said where the operator looks.
                self.notice(serde_json::json!({"kind": "mcp_changed", "server": s.name,
                    "summary": fact.summary()}));
                self.record(fact);
            }
            self.store_list(
                &s.name,
                StoredList {
                    digest: new.clone(),
                    tools: tools.clone(),
                },
            );
        } else if was_stored {
            // The same list as the store's: nothing to write.
        }
        s.set(|l| {
            l.tools = tools;
            l.digest = new;
            l.stored = false;
        });
        self.rebuild();
    }

    /// `mcp.list`: the servers, and every tool offered with its posture.
    pub fn list(&self, rt: &crate::toolrun::ToolRuntime) -> theseus_protocol::mcp::McpListResult {
        let calls = rt.calls.lock().unwrap().clone();
        let tools = self
            .catalog
            .all()
            .iter()
            .map(|t| {
                let now = rt.posture_now(&t.canonical);
                theseus_protocol::mcp::McpToolInfo {
                    server: t.server.name.clone(),
                    tool: t.listed.name.clone(),
                    name: t.canonical.clone(),
                    wire_name: t.wire.clone(),
                    class: theseus_tools::Tool::class(t.as_ref()).as_str().into(),
                    posture: now.posture.as_str().into(),
                    setting: now.setting,
                    hints: t.hints(),
                    description: t.description.clone(),
                    calls: calls.get(&t.canonical).copied().unwrap_or(0),
                }
            })
            .collect();
        theseus_protocol::mcp::McpListResult {
            servers: self.status(),
            tools,
            prompts: self.prompt_infos(None),
            aside: self
                .catalog
                .aside()
                .iter()
                .map(aside::Aside::info)
                .collect(),
        }
    }
}

enum Ended {
    Stopped,
    Restart,
    Closed(String),
}

/// What a stored list of a server reads as, when it reads.
pub fn read_stored(store: &crate::store::Store, server: &str) -> Option<StoredList> {
    match store.get_meta::<StoredList>(&format!("{STORED_PREFIX}{server}")) {
        Ok(v) => v,
        Err(_) => {
            tracing::warn!(server, "an MCP server's stored tool list did not read");
            None
        }
    }
}

/// A value's JSON, cut to `max` characters, for a call's summary.
pub(crate) fn short(v: &Value, max: usize) -> String {
    crate::scrub::safe::head_marked(&v.to_string(), max)
}

/// An MCP call's span attributes (`mcp.call`): its server and its tool.
pub fn span_attrs(tool: Option<&dyn theseus_tools::Tool>, attrs: &mut Value) {
    let Some(name) = tool
        .map(|t| t.name())
        .filter(|n| n.starts_with(crate::policy::MCP_PREFIX))
    else {
        return;
    };
    if let Some((server, tool)) = name[crate::policy::MCP_PREFIX.len()..].split_once('/') {
        attrs["mcp.call"] = Value::Bool(true);
        attrs["mcp.server"] = Value::String(server.into());
        attrs["mcp.tool"] = Value::String(tool.into());
    }
}
