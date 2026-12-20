//! The language-server board (L2, theseus-n88g.8): the servers the `lsp.*`
//! tools drive, over theseus-lsp's client.
//!
//! - **Lazy, never on the start path.** Nothing starts with the daemon. A
//!   server starts at the first call for a file of its language under a
//!   root, one per (server, root). The root is the nearest marker at or above
//!   the file, inside the workspace roots ([`Board::root_for`]): for Rust,
//!   the nearest `Cargo.toml` with `[workspace]`, else the topmost. With no
//!   marker, the file's own directory, never the workspace root (issue 140:
//!   a loose Python file served from the whole projects directory scanned
//!   606 files for its references' text mentions).
//! - **Spawned as a job's program is**: through `children::spawn`
//!   (`Kind::Owned`, so the reaper never takes its status), in a process
//!   group of its own, with the job environment (`[tools] proc_env`), its
//!   stderr in a capped `<state>/lsp/<server>-<root hash>.log`; and confined
//!   (`confine`, build 263): the light mask, the operator's umask, a memory
//!   cap per process (`[lsp] memory_mb`), and a cgroup of its own with a
//!   process cap where the daemon's is delegated.
//! - **The start is a run** (`gate`): a language server runs build scripts
//!   and proc macros, as `cargo build` would, so a call that would start one
//!   is judged at `proc.run`'s posture for the server's argv as well as its
//!   own, the stricter winning; once a server has started for a root, its
//!   calls take their own postures.
//! - **The stop.** A server stops when idle for `[lsp] idle_stop_mins`, at
//!   the daemon's stop (SIGTERM to its group, never waited for), after
//!   [`TIMEOUTS_IN_A_ROW`] requests in a row it left unanswered, or a timeout
//!   and then no answer to a probe (`lifecycle`: a timeout alone cancels the
//!   request and keeps the server), or as the least recently used idle one
//!   of its class when a start would pass its cap: `[lsp] max_servers` for
//!   the heavy (rust-analyzer, the operator's own), `max_light_servers` for
//!   the light ([`LIGHT`]), counted apart, so a light start never stops a
//!   heavy server (issue 140); one that ends unasked is
//!   `lsp.failed`. The next call starts it again. A call's cancel or `/stop`
//!   aborts its task, which drops its request: the client sends
//!   `$/cancelRequest`, and the server stays up.
//! - **Seen in** its facts (`fact::lsp`: `lsp.started`, `lsp.ready`,
//!   `lsp.stopped`, `lsp.failed`), health's `lsp` block, and each request's
//!   `lsp.request` span under its call's, which telemetry's
//!   `theseus.lsp.request.duration` reads. The count of servers up is
//!   health's, not a metric: the encoder has no gauge.

mod calls;
mod code_read;
mod code_replace;
pub mod coding;
pub mod confine;
pub(crate) mod delta;
pub(crate) mod edits;
mod grep_symbols;
pub mod guard;
mod lifecycle;
mod meta;
mod pointers;
mod readable;
mod refs_group;
mod rename;
mod resolve;
pub mod self_build;
mod self_tree;
mod symbol;
mod tools;
mod txn;
pub(crate) mod warm;

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::{Duration, Instant};
use theseus_protocol::now_unix_ms;

use serde_json::Value;
use sha2::{Digest, Sha256};
use theseus_lsp::servers::Preset;
use theseus_lsp::{Client, Event, Events};
use theseus_protocol::lsp::LspServerStatus;
use theseus_protocol::Span;
use theseus_tools::{Access, Plan, Resource, Tool};

use crate::config::LspConfig;
use crate::fact::lsp::{LspFailed, LspReady, LspStarted, LspStopped};
use crate::fact::Fact;
use crate::ledger::LedgerRow;
use crate::policy::Decision;
use crate::toolrun::ToolRuntime;

pub use edits::{Attached, EDITS};
pub use lifecycle::{LOADING, PROBE_WITHIN, TIMEOUTS_IN_A_ROW};
pub use rename::RenameShown;

/// Every `lsp.*` tool, and the `code.*` tools over the same board (issue 136), for the
/// config's `[policy.tools]` check.
pub const NAMES: [&str; 11] = [
    "lsp.definition",
    "lsp.references",
    "lsp.hover",
    "lsp.symbols",
    "lsp.diagnostics",
    "lsp.rename.plan",
    "lsp.rename",
    "lsp.implementations",
    "lsp.calls",
    "code.read",
    "code.replace",
];

/// The built-in servers, in the order a file's server is chosen among those
/// installed.
pub const PRESETS: [&str; 6] = [
    "rust-analyzer",
    "ty",
    "pyright",
    "basedpyright",
    "tsgo",
    "typescript-language-server",
];

/// The presets an edit starts when `[lsp.servers.<name>] start_on_edit` is
/// unset (theseus-ext.12): the fast checkers, and rust-analyzer, whose
/// checks build apart from the agent's (its preset's `cargo.targetDir`).
pub const START_ON_EDIT: [&str; 3] = ["rust-analyzer", "ty", "tsgo"];

/// The presets that are light (tens of MB, against rust-analyzer's gigabytes on a large
/// workspace) when `[lsp.servers.<name>] heavy` is unset: counted under `[lsp]
/// max_light_servers`, apart from the heavy ones' `max_servers` (issue 140).
pub const LIGHT: [&str; 5] = [
    "ty",
    "pyright",
    "basedpyright",
    "tsgo",
    "typescript-language-server",
];

const RUST: &[&str] = &["rs"];
const PYTHON: &[&str] = &["py", "pyi"];
const TS_JS: &[&str] = &["ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs"];
const CARGO: &str = "Cargo.toml";

/// A preset by name, with the extensions it serves and its root markers.
pub fn preset(name: &str) -> Option<(Preset, &'static [&'static str], &'static [&'static str])> {
    use theseus_lsp::servers as s;
    let py: &[&str] = &["pyproject.toml", "setup.py", "requirements.txt"];
    let ts: &[&str] = &["tsconfig.json", "jsconfig.json", "package.json"];
    Some(match name {
        "rust-analyzer" => (s::rust_analyzer(), RUST, &[CARGO]),
        "ty" => (s::ty(), PYTHON, py),
        "pyright" => (s::pyright(), PYTHON, py),
        "basedpyright" => (s::basedpyright(), PYTHON, py),
        "tsgo" => (s::tsgo(), TS_JS, ts),
        // Its tsserver is the root's own, when it has one (`Spec::options`).
        "typescript-language-server" => (s::typescript_language_server(""), TS_JS, ts),
        _ => return None,
    })
}

/// One server the board may start: a preset, as `[lsp.servers]` changed
/// it, or one of the operator's own.
#[derive(Debug, Clone)]
pub struct Spec {
    pub name: String,
    pub argv: Vec<String>,
    pub extensions: Vec<String>,
    pub markers: Vec<String>,
    /// An edit of one of its files starts it (L3).
    pub start_on_edit: bool,
    /// Counted under `[lsp] max_servers`; light, under `max_light_servers`.
    pub heavy: bool,
    settings: Value,
    preset: Option<Preset>,
}

impl Spec {
    /// Every server `cfg` names, then every preset it does not, in order;
    /// none it turns off.
    pub fn all(cfg: &LspConfig) -> Vec<Spec> {
        let named = cfg.servers.keys().map(String::as_str);
        let rest = PRESETS
            .iter()
            .copied()
            .filter(|p| !cfg.servers.contains_key(*p));
        named
            .chain(rest)
            .filter_map(|name| {
                let c = cfg.servers.get(name).cloned().unwrap_or_default();
                if !c.enabled {
                    return None;
                }
                let p = preset(name);
                let strings = |v: &[&str]| v.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
                Some(Spec {
                    name: name.to_string(),
                    argv: c.command.or_else(|| p.as_ref().map(|p| p.0.argv.clone()))?,
                    extensions: c.extensions.or_else(|| p.as_ref().map(|p| strings(p.1)))?,
                    markers: c
                        .roots
                        .or_else(|| p.as_ref().map(|p| strings(p.2)))
                        .unwrap_or_default(),
                    start_on_edit: c
                        .start_on_edit
                        .unwrap_or_else(|| START_ON_EDIT.contains(&name)),
                    heavy: c.heavy.unwrap_or_else(|| !LIGHT.contains(&name)),
                    settings: c
                        .settings
                        .and_then(|s| serde_json::to_value(s).ok())
                        .or_else(|| p.as_ref().map(|p| p.0.settings.clone()))
                        .unwrap_or(Value::Null),
                    preset: p.map(|p| p.0),
                })
            })
            .collect()
    }

    /// The client's options on `root`: its own bound on a request is the
    /// cold one, the longer; the board bounds each request
    /// ([`Board::bound_for`]).
    fn options(&self, root: &Path, timeout: Duration, cold: Duration) -> theseus_lsp::Options {
        let mut o = match &self.preset {
            Some(p) => p.options(root),
            None => theseus_lsp::Options::new(root),
        };
        o.settings = self.settings.clone();
        o.request_timeout = cold.max(timeout);
        o.initialize_timeout = timeout.max(Duration::from_secs(30));
        if self.name == "typescript-language-server" {
            let ts = root.join("node_modules/typescript/lib/tsserver.js");
            o.initialization_options = match ts.is_file() {
                true => serde_json::json!({ "tsserver": { "path": ts } }),
                false => Value::Null,
            };
        }
        o
    }

    fn serves(&self, path: &Path) -> bool {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        self.extensions.iter().any(|e| e == ext)
    }
}

/// A started server's process, as the board's spawner hands it over.
pub struct Spawned {
    pub server: theseus_lsp::Server,
    pub pid: Option<u32>,
    /// SIGTERM to its group: the daemon's stop, which never waits.
    pub term: Option<Box<dyn Fn() + Send + Sync>>,
    /// The end of every stop: SIGKILL to its group, and every process in its own cgroup killed,
    /// whatever group or session it moved to, then the cgroup removed (review r2, finding 1).
    /// `true` waits for the cgroup to empty (the daemon's stop); `false` leaves that to a thread.
    pub end: Option<End>,
}

/// [`Spawned::end`].
pub type End = Box<dyn Fn(bool) + Send + Sync>;

/// Starts a server. The daemon's goes through the children registry
/// ([`ChildrenSpawn`]); tests serve the fake in this process.
pub trait Spawn: Send + Sync + 'static {
    fn spawn(
        &self,
        argv: &[String],
        cwd: &Path,
        env: &[(String, String)],
        log: &Path,
    ) -> std::io::Result<Spawned>;

    /// [`Spawn::spawn`] under `c` (`confine`), with what the start's record
    /// says of it. A test's stand-in confines nothing, and says so (null).
    fn spawn_confined(
        &self,
        argv: &[String],
        cwd: &Path,
        env: &[(String, String)],
        log: &Path,
        c: &confine::Confine,
    ) -> std::io::Result<(Spawned, Value)> {
        let _ = c;
        self.spawn(argv, cwd, env, log).map(|s| (s, Value::Null))
    }

    /// A self task's tree's server, started where [`self_build::Placed`] says: the builder's own
    /// confinement. A test's stand-in serves the fake as [`Spawn::spawn`] does, and says where
    /// it would have run.
    fn spawn_placed(
        &self,
        p: &self_build::Placed,
        argv: &[String],
        cwd: &Path,
        log: &Path,
    ) -> std::io::Result<(Spawned, Value)> {
        let said = serde_json::json!({"self_tree": true, "class": p.at.class()});
        self.spawn(argv, cwd, &p.env, log).map(|s| (s, said))
    }

    /// Whether `program` is there to run, on the job's `PATH`.
    fn installed(&self, program: &str, path: Option<&str>) -> bool {
        installed(program, path)
    }
}

/// Whether `program` names a file, or is found on `path`.
pub fn installed(program: &str, path: Option<&str>) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let exec = |p: &Path| {
        std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    if program.contains('/') {
        return exec(Path::new(program));
    }
    path.unwrap_or_default()
        .split(':')
        .filter(|d| !d.is_empty())
        .any(|d| exec(&Path::new(d).join(program)))
}

/// The most a server's stderr log keeps.
pub const LOG_CAP_BYTES: u64 = 1 << 20;

/// The daemon's spawner: a child the registry knows (`Kind::Owned`, waited
/// for here), in its own process group, with exactly `env`.
pub struct ChildrenSpawn;

impl Spawn for ChildrenSpawn {
    fn spawn(
        &self,
        argv: &[String],
        cwd: &Path,
        env: &[(String, String)],
        log: &Path,
    ) -> std::io::Result<Spawned> {
        confine::spawn(argv, cwd, env, log, &confine::Confine::default()).map(|(s, _)| s)
    }

    fn spawn_confined(
        &self,
        argv: &[String],
        cwd: &Path,
        env: &[(String, String)],
        log: &Path,
        c: &confine::Confine,
    ) -> std::io::Result<(Spawned, Value)> {
        confine::spawn(argv, cwd, env, log, c)
    }

    fn spawn_placed(
        &self,
        p: &self_build::Placed,
        argv: &[String],
        cwd: &Path,
        log: &Path,
    ) -> std::io::Result<(Spawned, Value)> {
        self_build::spawn_placed(p, argv, cwd, log)
    }
}

/// A start whose `initialize` failed: SIGTERM to its group, then its end ([`Spawned::end`]), so
/// nothing it started is left behind.
fn abandon(term: Option<&(dyn Fn() + Send + Sync)>, end: Option<&(dyn Fn(bool) + Send + Sync)>) {
    if let Some(t) = term {
        t();
    }
    if let Some(e) = end {
        e(false);
    }
}

/// A server's stderr into its log, up to [`LOG_CAP_BYTES`], then read and
/// dropped, so the server never blocks on a full pipe.
async fn capped_log(mut from: tokio::process::ChildStderr, path: PathBuf) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut file = tokio::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .await
        .ok();
    let mut written = file
        .as_ref()
        .and_then(|_| std::fs::metadata(&path).ok())
        .map_or(0, |m| m.len());
    let mut buf = vec![0u8; 16 * 1024];
    loop {
        let n = match from.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        let Some(f) = file.as_mut() else { continue };
        let room = LOG_CAP_BYTES.saturating_sub(written) as usize;
        let take = n.min(room);
        if take > 0 && f.write_all(&buf[..take]).await.is_ok() {
            written += take as u64;
        }
        if take < n {
            let _ = f
                .write_all(b"\n[theseus: the log reached its cap; the rest is dropped]\n")
                .await;
            file = None;
        }
    }
}

/// Where the board's facts' rows go: the ledger, off the runtime's workers.
pub type Ledger = Arc<dyn Fn(LedgerRow) + Send + Sync>;

type Key = (String, PathBuf);

/// A server that is up.
pub struct Live {
    key: Key,
    pub client: Client,
    pub pid: Option<u32>,
    term: Option<Box<dyn Fn() + Send + Sync>>,
    /// [`Spawned::end`]: every stop's last step.
    end: Option<End>,
    /// The self task's tree whose builder's confinement it was started in (`self_build`); none
    /// for the board's own start. Only such a server serves that tree (review r2, finding 3).
    self_tree: Option<PathBuf>,
    started: tokio::time::Instant,
    since_ms: u64,
    ready_ms: Mutex<Option<u64>>,
    last_used: Mutex<tokio::time::Instant>,
    requests: AtomicU64,
    /// Tool requests waiting for their answers.
    busy: AtomicU64,
    /// Its requests that timed out in a row (`lifecycle`).
    timeouts: AtomicU32,
    /// The board stopped it, so its close is no failure.
    ended: AtomicBool,
    /// What it was started under (`confine::Confine::said`); null for a
    /// test's stand-in.
    confined: Value,
    /// Its stderr's log, whose tail says whether it reached its memory cap (`guard`).
    log: PathBuf,
    /// The files the tools opened in it, for `lsp.diagnostics` with no path.
    opened: Mutex<BTreeSet<PathBuf>>,
    /// The edit results that carried its diagnostics (L3).
    edit_blocks: AtomicU64,
}

impl Live {
    pub fn server(&self) -> &str {
        &self.key.0
    }

    pub fn root(&self) -> &Path {
        &self.key.1
    }

    fn touch(&self) {
        *lock(&self.last_used) = tokio::time::Instant::now();
    }

    fn opened(&self, path: &Path) {
        lock(&self.opened).insert(path.to_path_buf());
    }

    pub fn open_files(&self) -> Vec<PathBuf> {
        lock(&self.opened).iter().cloned().collect()
    }

    /// Whether it was started in the builder's confinement of the self task whose tree is `own`.
    pub(crate) fn confined_for(&self, own: Option<&Path>) -> bool {
        own.is_some() && self.self_tree.as_deref() == own
    }

    /// Its end ([`Spawned::end`]), when it has one.
    fn end(&self, wait: bool) {
        if let Some(e) = &self.end {
            e(wait);
        }
    }
}

/// One request a tool made: for its call's span.
struct Traced {
    task: Option<tokio::task::Id>,
    tool_use_id: Option<String>,
    server: String,
    method: String,
    outcome: &'static str,
    start: Instant,
    end: Instant,
}

/// The requests kept for their calls' spans.
const TRACED: usize = 512;

pub struct Board {
    this: Weak<Board>,
    specs: Vec<Spec>,
    roots: Vec<PathBuf>,
    env: Vec<(String, String)>,
    log_dir: PathBuf,
    idle: Duration,
    timeout: Duration,
    /// The bound on a request to a server still loading its index.
    cold: Duration,
    /// The most heavy servers up at once, and the most light ones.
    max_servers: usize,
    max_light: usize,
    /// `[lsp] warm`: roots a server starts for after serving (`warm`).
    warm: Vec<String>,
    /// `[lsp] memory_mb`, in bytes: each server process's RLIMIT_DATA.
    memory_bytes: u64,
    /// `[lsp] self_builds`: a self task's tree gets its server, in the builder's confinement
    /// (`self_build`).
    self_builds: bool,
    /// `[lsp] self_light`: there rust-analyzer runs without proc macros, build scripts or its
    /// check after a save (`self_build::light`).
    self_light: bool,
    /// `[lsp] self_during_compile`: off, a self task's server stops while that task's own build,
    /// test, pre-gate check or gate runs (`self_build`).
    self_during_compile: bool,
    /// `[lsp] min_available_mb`: the machine's floor (`guard`); 0, no guard.
    min_available_mb: u64,
    /// The machine's available memory, as the guard reads it, and how often it looks.
    meminfo: Mutex<(guard::Reader, Duration)>,
    /// The guard's watch is running.
    watching: AtomicBool,
    /// A plain line for the next result on a root, by its key: its server was stopped for
    /// memory (`guard`).
    notes: Mutex<BTreeMap<Key, String>>,
    /// The light mask's lists (`confine`), once the runtime hands them over.
    sandbox: OnceLock<Arc<crate::sandbox::Sandbox>>,
    /// L3: whether an edit's result carries diagnostics, and its wait.
    edit_diagnostics: bool,
    edit_wait: Duration,
    spawner: Mutex<Arc<dyn Spawn>>,
    ledger: OnceLock<Ledger>,
    /// One start at a time per key.
    cells: Mutex<HashMap<Key, Arc<tokio::sync::Mutex<()>>>>,
    up: Mutex<BTreeMap<Key, Arc<Live>>>,
    /// Starts not yet answered: since when.
    starting: Mutex<BTreeMap<Key, u64>>,
    /// Starts holding a place under `max_servers` (`lifecycle::Slot`), until they are up or
    /// have ended.
    reserved: Mutex<BTreeSet<Key>>,
    /// Servers taken off `up` whose stop has not ended, light then heavy: still running, so
    /// still counted under their cap until it has (`lifecycle::Draining`; review r2, finding 6).
    draining: [std::sync::atomic::AtomicUsize; 2],
    /// The last failure of each key not up: when, and why.
    failed: Mutex<BTreeMap<Key, (u64, String)>>,
    /// Every key a start was made for in this daemon's life: its later
    /// calls take their own postures.
    started: Mutex<BTreeSet<Key>>,
    traced: Mutex<VecDeque<Traced>>,
    /// The renames plans showed, by digest.
    renames: rename::Shows,
    /// Each session's edit diagnostics the bound beat (L3).
    pending: edits::Pendings,
    /// Each file's last edit block, which the next one is a delta against.
    diag_seen: delta::Seen,
    /// What each session's greps and reads were pointed at (issue 142).
    pointed: pointers::Pointed,
    /// The runtime its tools run in (`self_tree`), once the core is built.
    rt: OnceLock<Weak<ToolRuntime>>,
    /// The self trees and servers whose start's notice was posted (`self_build`): once each.
    notified: Mutex<BTreeSet<Key>>,
    /// Each self tree's compile stops so far (`self_build::stop_for_compile`): a start placed
    /// before the last one is not made.
    compiles: Mutex<BTreeMap<PathBuf, u64>>,
    /// The daemon is stopping: nothing starts.
    stopping: AtomicBool,
    /// What the daemon's stop signalled, kept until the process ends, so no
    /// drop kills them before their SIGTERM's grace.
    stopped: Mutex<Vec<Arc<Live>>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A root's short name in its log's file name.
fn root_hash(root: &Path) -> String {
    hex::encode(&Sha256::digest(root.as_os_str().as_encoded_bytes())[..6])
}

/// Whether a `Cargo.toml` declares a workspace.
fn cargo_workspace(manifest: &Path) -> bool {
    std::fs::read_to_string(manifest).is_ok_and(|t| t.lines().any(|l| l.trim() == "[workspace]"))
}

impl Board {
    /// The board for `cfg`, over the workspace `roots` (canonical), the job
    /// environment `env`, and the state dir. Nothing starts.
    pub fn new(
        cfg: &LspConfig,
        roots: Vec<PathBuf>,
        env: Vec<(String, String)>,
        state_dir: &Path,
    ) -> Arc<Self> {
        Arc::new_cyclic(|this| Self {
            this: this.clone(),
            specs: Spec::all(cfg),
            roots,
            env,
            log_dir: state_dir.join("lsp"),
            idle: Duration::from_secs_f64(cfg.idle_stop_mins * 60.0),
            timeout: Duration::from_secs(cfg.request_timeout_secs),
            cold: Duration::from_secs(cfg.cold_timeout_secs),
            max_servers: cfg.max_servers.max(1),
            max_light: cfg.max_light_servers.max(1),
            warm: cfg.warm.clone(),
            memory_bytes: cfg.memory_mb << 20,
            min_available_mb: cfg.min_available_mb,
            self_builds: cfg.self_builds,
            self_light: cfg.self_light,
            self_during_compile: cfg.self_during_compile,
            meminfo: Mutex::new((guard::host(), guard::LOOK)),
            watching: AtomicBool::new(false),
            notes: Mutex::default(),
            sandbox: OnceLock::new(),
            edit_diagnostics: cfg.edit_diagnostics,
            edit_wait: Duration::from_millis(cfg.edit_wait_ms),
            spawner: Mutex::new(Arc::new(ChildrenSpawn)),
            ledger: OnceLock::new(),
            cells: Mutex::default(),
            up: Mutex::default(),
            starting: Mutex::default(),
            reserved: Mutex::default(),
            draining: Default::default(),
            failed: Mutex::default(),
            started: Mutex::default(),
            traced: Mutex::default(),
            renames: rename::Shows::default(),
            pending: edits::Pendings::default(),
            diag_seen: delta::Seen::default(),
            pointed: pointers::Pointed::default(),
            rt: OnceLock::new(),
            notified: Mutex::default(),
            compiles: Mutex::default(),
            stopping: AtomicBool::new(false),
            stopped: Mutex::default(),
        })
    }

    /// The tools over this board.
    pub fn tools(self: &Arc<Self>) -> Vec<Arc<dyn Tool>> {
        tools::all(self)
    }

    /// Who starts servers: the children registry, or a test's stand-in.
    pub fn set_spawner(&self, s: Arc<dyn Spawn>) {
        *lock(&self.spawner) = s;
    }

    /// Every server from now on is born under the light mask of `s`
    /// (`confine`): the daemon's runtime sets it as it builds the board.
    /// The board, for the builder's chain.
    pub fn masked_by(self: Arc<Self>, s: Arc<crate::sandbox::Sandbox>) -> Arc<Self> {
        let _ = self.sandbox.set(s);
        self
    }

    /// What a server is started under now: the mask (the sandbox's lists,
    /// read at each start, for the job environment), the operator's umask,
    /// the memory cap, and the daemon's cgroup once readied.
    pub fn confine(&self) -> confine::Confine {
        confine::Confine {
            mask: self.sandbox.get().map(|s| s.mask_for(&self.env)),
            umask: theseus_kernel::umask::operator(),
            memory_bytes: Some(self.memory_bytes),
            cgroup: theseus_kernel::cgroup::ready_jobs().cloned(),
            cgroup_required: false,
        }
    }

    pub fn set_ledger(&self, l: Ledger) {
        let _ = self.ledger.set(l);
    }

    fn record<F: Fact>(&self, f: &F) {
        if let (Some(kind), Some(l)) = (F::KIND, self.ledger.get()) {
            l(LedgerRow::new(kind, None, None, f.row()));
        }
    }

    pub fn request_timeout(&self) -> Duration {
        self.timeout
    }

    fn job_path(&self) -> Option<String> {
        self.env
            .iter()
            .find(|(k, _)| k == "PATH")
            .map(|(_, v)| v.clone())
    }

    /// The server for `path`, and its root: the first whose extensions name
    /// the file's and whose program is installed. Synchronous, for a plan.
    pub fn server_for(&self, path: &Path) -> Result<(Spec, PathBuf), String> {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        let serving: Vec<&Spec> = self.specs.iter().filter(|s| s.serves(path)).collect();
        if serving.is_empty() {
            let mut exts: Vec<&str> = self
                .specs
                .iter()
                .flat_map(|s| s.extensions.iter().map(String::as_str))
                .collect();
            exts.sort_unstable();
            exts.dedup();
            return Err(format!(
                "no language server serves {}: the servers serve .{}",
                match ext {
                    "" => format!("{} (it has no extension)", path.display()),
                    e => format!(".{e} files"),
                },
                exts.join(", .")
            ));
        }
        let spawner = lock(&self.spawner).clone();
        let path_var = self.job_path();
        let Some(spec) = serving
            .iter()
            .find(|s| spawner.installed(&s.argv[0], path_var.as_deref()))
        else {
            let names: Vec<&str> = serving.iter().map(|s| s.name.as_str()).collect();
            return Err(format!(
                "no language server for .{ext} files is installed: none of {} is on the job's PATH \
                 ([lsp.servers.<name>] command names another)",
                names.join(", ")
            ));
        };
        Ok(((*spec).clone(), self.root_for(spec, path)))
    }

    /// The workspace root `spec` serves `path` from: the nearest directory
    /// at or above it, inside the workspace root that holds it, with one of
    /// its markers; for `Cargo.toml`, the nearest that declares a workspace,
    /// else the topmost. With none, the file's own directory (a directory's
    /// own self), inside a workspace root or outside every one: never the
    /// workspace root above it, which may be a whole projects directory
    /// (issue 140).
    pub fn root_for(&self, spec: &Spec, path: &Path) -> PathBuf {
        let top = self
            .roots
            .iter()
            .filter(|r| path.starts_with(r))
            .max_by_key(|r| r.components().count());
        let start = match path.is_dir() {
            true => Some(path),
            false => path.parent(),
        };
        let (mut nearest, mut workspace, mut topmost) = (None, None, None);
        let mut dir = start;
        while let Some(d) = dir {
            for m in &spec.markers {
                if !d.join(m).is_file() {
                    continue;
                }
                if m == CARGO {
                    if workspace.is_none() && cargo_workspace(&d.join(m)) {
                        workspace = Some(d);
                    }
                    topmost = Some(d);
                } else if nearest.is_none() {
                    nearest = Some(d);
                }
            }
            if Some(d) == top.map(PathBuf::as_path) {
                break;
            }
            dir = d.parent();
        }
        workspace
            .or(topmost)
            .or(nearest)
            .or(start)
            .unwrap_or(path)
            .to_path_buf()
    }

    /// Whether a start was made for this server and root in this daemon's
    /// life.
    pub fn started_before(&self, server: &str, root: &Path) -> bool {
        lock(&self.started).contains(&(server.to_string(), root.to_path_buf()))
    }

    /// The servers up now.
    pub fn up(&self) -> Vec<Arc<Live>> {
        lock(&self.up).values().cloned().collect()
    }

    /// The server for `spec` on `root`, started if it is not up, and ready,
    /// or past the request timeout waiting to be.
    pub async fn live(self: &Arc<Self>, spec: &Spec, root: &Path) -> Result<Arc<Live>, String> {
        let live = self.get_or_start(spec, root).await?;
        live.touch();
        let _ = live.client.wait_ready(self.timeout).await;
        Ok(live)
    }

    async fn get_or_start(self: &Arc<Self>, spec: &Spec, root: &Path) -> Result<Arc<Live>, String> {
        self.get_or_start_in(spec, root, None).await
    }

    /// [`Board::get_or_start`], a start made where `placed` says (a self tree's, `self_build`).
    async fn get_or_start_in(
        self: &Arc<Self>,
        spec: &Spec,
        root: &Path,
        placed: Option<self_build::Placed>,
    ) -> Result<Arc<Live>, String> {
        let key: Key = (spec.name.clone(), root.to_path_buf());
        let cell = lock(&self.cells).entry(key.clone()).or_default().clone();
        let guard = cell.lock_owned().await;
        let found = lock(&self.up).get(&key).cloned();
        if let Some(l) = found {
            match l.client.closed() {
                // A self tree's start takes only a server started in that tree's builder's
                // confinement; any other there is stopped first (review r2, finding 3).
                None if placed
                    .as_ref()
                    .is_none_or(|p| l.confined_for(Some(&p.tree))) =>
                {
                    return Ok(l)
                }
                None => self.stop_unconfined(&l).await,
                Some(why) => self.lost(&l, &why),
            }
        }
        if self.stopping.load(Ordering::SeqCst) {
            return Err("the daemon is stopping: no language server starts".into());
        }
        match &placed {
            None => self.self_dir_refuses(spec, root)?,
            Some(p) => self.compiled_since(spec, root, p)?,
        }
        // The start is a task of its own: a cancelled call leaves it to
        // finish, for the next call.
        let (me, spec) = (self.clone(), spec.clone());
        tokio::spawn(async move {
            let _one = guard;
            me.start(&spec, key, placed).await
        })
        .await
        .map_err(|e| format!("the language server's start failed: {e}"))?
    }

    async fn start(
        self: &Arc<Self>,
        spec: &Spec,
        key: Key,
        placed: Option<self_build::Placed>,
    ) -> Result<Arc<Live>, String> {
        let root = key.1.clone();
        lock(&self.starting).insert(key.clone(), now_unix_ms());
        let started = tokio::time::Instant::now();
        let fail = |pid: Option<u32>, why: String| {
            lock(&self.starting).remove(&key);
            self.record(&LspFailed {
                server: &spec.name,
                root: &root,
                pid,
                why: &why,
            });
            lock(&self.failed).insert(key.clone(), (now_unix_ms(), why.clone()));
            Err(format!(
                "{} could not start on {}: {why}",
                spec.name,
                root.display()
            ))
        };
        let log = self
            .log_dir
            .join(format!("{}-{}.log", spec.name, root_hash(&root)));
        if let Err(e) = std::fs::create_dir_all(&self.log_dir) {
            return fail(None, format!("its log directory: {e}"));
        }
        if let Some(line) = self.floor_refuses(&spec.name, &root) {
            return fail(None, line);
        }
        // Held to the end of the start: given back once the server is up, or at its failure.
        let _slot = match self.make_room(&key).await {
            Ok(s) => s,
            Err(why) => return fail(None, why),
        };
        let argv = match resolve::argv(&spec.argv, &root, &self.env).await {
            Ok(a) => a,
            Err(why) => return fail(None, why),
        };
        let (s, confined) = match self.spawn_for(spec, &argv, (&root, &log), placed.as_ref()) {
            Ok(s) => s,
            Err(e) => return fail(None, format!("`{}`: {e}", argv.join(" "))),
        };
        let pid = s.pid;
        lock(&self.started).insert(key.clone());
        self.record(&LspStarted {
            server: &spec.name,
            root: &root,
            pid,
            argv: &argv,
            log: &log,
            confined: &confined,
        });
        let opts = self.options_for(spec, &root, placed.is_some());
        let (client, events) = match theseus_lsp::Client::start(s.server, opts).await {
            Ok(c) => c,
            Err(e) => {
                abandon(s.term.as_deref(), s.end.as_deref());
                return fail(pid, format!("initialize: {e} (its log: {})", log.display()));
            }
        };
        let live = Arc::new(Live {
            key: key.clone(),
            client,
            pid,
            term: s.term,
            end: s.end,
            self_tree: placed.as_ref().map(|p| p.tree.clone()),
            started,
            since_ms: now_unix_ms(),
            ready_ms: Mutex::new(None),
            last_used: Mutex::new(tokio::time::Instant::now()),
            requests: AtomicU64::new(0),
            busy: AtomicU64::new(0),
            timeouts: AtomicU32::new(0),
            confined,
            log,
            ended: AtomicBool::new(false),
            opened: Mutex::default(),
            edit_blocks: AtomicU64::new(0),
        });
        lock(&self.starting).remove(&key);
        lock(&self.failed).remove(&key);
        lock(&self.up).insert(key, live.clone());
        let board = Arc::downgrade(self);
        tokio::spawn(drain(events, board.clone(), Arc::downgrade(&live)));
        tokio::spawn(readiness(board.clone(), Arc::downgrade(&live)));
        tokio::spawn(idle_stop(board, Arc::downgrade(&live), self.idle));
        self.watch_memory();
        Ok(live)
    }

    /// A server that ended unasked: `lsp.failed`, and off the board.
    fn lost(&self, l: &Arc<Live>, why: &str) {
        if l.ended.swap(true, Ordering::SeqCst) {
            return;
        }
        self.take(l);
        // Whatever it left behind, in its group or its cgroup, goes with it (review r2, finding 1).
        l.end(false);
        // A server its own `memory_mb` stopped says so (`guard`), here and on the root's next result.
        let cap = self.cap_line(l);
        if let Some(line) = &cap {
            self.note(&l.key, line);
        }
        let why = cap.as_deref().unwrap_or(why);
        self.record(&LspFailed {
            server: l.server(),
            root: l.root(),
            pid: l.pid,
            why,
        });
        lock(&self.failed).insert(l.key.clone(), (now_unix_ms(), why.to_string()));
    }

    /// Off the board, if it is still the one there.
    fn take(&self, l: &Arc<Live>) {
        let mut up = lock(&self.up);
        if up.get(&l.key).is_some_and(|x| Arc::ptr_eq(x, l)) {
            up.remove(&l.key);
        }
    }

    /// Stop a server the board decided to (`idle`, `timeouts`,
    /// `unresponsive`, `lru`): `shutdown`,
    /// `exit`, then the kill after its grace.
    pub async fn stop_live(&self, l: &Arc<Live>, why: &str) {
        self.stop_said(l, why, None).await;
    }

    /// [`Board::stop_live`], with the plain line its record carries (`memory`, `compile`).
    pub(super) async fn stop_said(&self, l: &Arc<Live>, why: &str, said: Option<&str>) {
        if l.ended.swap(true, Ordering::SeqCst) {
            return;
        }
        let _draining =
            lifecycle::Draining::new(&self.draining[usize::from(self.heavy(l.server()))]);
        self.take(l);
        self.record(&LspStopped {
            server: l.server(),
            root: l.root(),
            pid: l.pid,
            why,
            said,
            ran_ms: l.started.elapsed().as_millis() as u64,
            requests: l.requests.load(Ordering::SeqCst),
        });
        l.client.stop().await;
        // After its own exit or its kill: nothing it started outlives the stop, whatever group or
        // session it moved to (review r2, finding 1).
        l.end(false);
    }

    /// The daemon stops: SIGTERM to each server's group, never waited for.
    pub fn stop_all(&self) {
        self.stopping.store(true, Ordering::SeqCst);
        let all: Vec<Arc<Live>> = std::mem::take(&mut *lock(&self.up)).into_values().collect();
        for l in all {
            if l.ended.swap(true, Ordering::SeqCst) {
                continue;
            }
            if let Some(t) = &l.term {
                t();
            }
            // A server with a cgroup of its own leaves nothing in it (review r2, finding 1); one
            // with none keeps its SIGTERM's grace.
            if l.confined["cgroup"].is_string() {
                l.end(true);
            }
            self.record(&LspStopped {
                server: l.server(),
                root: l.root(),
                pid: l.pid,
                why: "daemon",
                said: None,
                ran_ms: l.started.elapsed().as_millis() as u64,
                requests: l.requests.load(Ordering::SeqCst),
            });
            lock(&self.stopped).push(l);
        }
    }

    /// One request of a tool's: timed for its call's span, counted, and
    /// bounded by [`Board::bound_for`] (cold while the index loads). A
    /// timeout cancels it at the server and probes the server, which stays
    /// up when it answers (`lifecycle`). A dropped request (a cancel,
    /// `/stop`) is cancelled at the server by the client, and the server
    /// stays up.
    pub async fn call<T>(
        &self,
        live: &Arc<Live>,
        method: &str,
        req: impl std::future::Future<Output = Result<T, theseus_lsp::Error>>,
    ) -> Result<T, String> {
        let mut t = Tracking {
            board: self,
            live,
            method,
            start: Instant::now(),
            outcome: "cancelled",
        };
        live.busy.fetch_add(1, Ordering::SeqCst);
        live.requests.fetch_add(1, Ordering::SeqCst);
        let bound = self.bound_for(live);
        // Past the bound the request is dropped, which cancels it at the
        // server (`$/cancelRequest`).
        let r = match tokio::time::timeout(bound + lifecycle::GRACE, req).await {
            Ok(r) => r,
            Err(_) => Err(theseus_lsp::Error::Timeout {
                method: method.to_string(),
                after: bound,
            }),
        };
        live.touch();
        if !matches!(r, Err(theseus_lsp::Error::Timeout { .. })) {
            live.timeouts.store(0, Ordering::SeqCst);
        }
        t.outcome = match &r {
            Ok(_) => "ok",
            Err(theseus_lsp::Error::Timeout { .. }) => "timeout",
            Err(_) => "error",
        };
        drop(t);
        let r = match r {
            Err(theseus_lsp::Error::Timeout { method, after }) => {
                return Err(self.timed_out(live, &method, after).await)
            }
            r => r,
        };
        r.map_err(|e| match e {
            theseus_lsp::Error::Closed(why) => {
                self.lost(live, &why);
                format!(
                    "{} on {} ended: {why}. The next call starts it again.",
                    live.server(),
                    live.root().display()
                )
            }
            e => e.to_string(),
        })
    }

    fn me(&self) -> Option<Arc<Board>> {
        self.this.upgrade()
    }

    /// A test's start under the board's own confinement for any root, past every rule of
    /// `get_or_start_in` (the self loop's directory's among them): a server a self tree must not
    /// reuse.
    #[cfg(test)]
    pub(crate) async fn start_unplaced(
        self: &Arc<Self>,
        spec: &Spec,
        root: &Path,
    ) -> Result<Arc<Live>, String> {
        self.start(spec, (spec.name.clone(), root.to_path_buf()), None)
            .await
    }
}

/// A request in flight: on its end, or its drop, its span's record.
struct Tracking<'a> {
    board: &'a Board,
    live: &'a Arc<Live>,
    method: &'a str,
    start: Instant,
    outcome: &'static str,
}

impl Drop for Tracking<'_> {
    fn drop(&mut self) {
        self.live.busy.fetch_sub(1, Ordering::SeqCst);
        let mut t = lock(&self.board.traced);
        if t.len() >= TRACED {
            t.pop_front();
        }
        t.push_back(Traced {
            task: tokio::task::try_id(),
            tool_use_id: None,
            server: self.live.server().to_string(),
            method: self.method.to_string(),
            outcome: self.outcome,
            start: self.start,
            end: Instant::now(),
        });
    }
}

impl Board {
    /// The call whose task was `task` is `tool_use_id`: its requests become
    /// its spans (`toolrun`'s async run, once the task has ended).
    pub fn bind(&self, task: tokio::task::Id, tool_use_id: &str) {
        for t in lock(&self.traced).iter_mut() {
            if t.task == Some(task) && t.tool_use_id.is_none() {
                t.tool_use_id = Some(tool_use_id.to_string());
            }
        }
    }

    /// The `lsp.request` spans of one call's requests, placed on the turn's
    /// clock by `at`. A call's are taken once.
    pub fn spans(&self, tool_use_id: &str, at: impl Fn(Instant) -> u64) -> Vec<Span> {
        let mut t = lock(&self.traced);
        let mut out = Vec::new();
        t.retain(|r| {
            if r.tool_use_id.as_deref() != Some(tool_use_id) {
                return true;
            }
            out.push(crate::fact::lsp::request_span(
                &r.server,
                &r.method,
                r.outcome,
                at(r.start),
                at(r.end),
            ));
            false
        });
        out
    }

    /// Health's `lsp` block: each server up, each starting, and each key's
    /// last failure while it is not up.
    pub fn health(&self) -> Vec<LspServerStatus> {
        let now = tokio::time::Instant::now();
        let mut out: Vec<LspServerStatus> = self
            .up()
            .iter()
            .map(|l| {
                let ready = *lock(&l.ready_ms);
                LspServerStatus {
                    server: l.server().into(),
                    root: l.root().display().to_string(),
                    state: match ready {
                        Some(_) => "ready",
                        None => "loading",
                    }
                    .into(),
                    pid: l.pid,
                    since_ms: l.since_ms,
                    ready_ms: ready,
                    // Its group's, or its process tree's where that is more: a server in L1
                    // runs below the role, in groups of its namespace's own.
                    memory_kib: l
                        .pid
                        .map(|p| theseus_lsp::spawn::group_rss_kib(p).max(guard::tree_rss_kib(p)))
                        .filter(|k| *k > 0),
                    idle_secs: Some(now.saturating_duration_since(*lock(&l.last_used)).as_secs()),
                    requests: l.requests.load(Ordering::SeqCst),
                    edit_blocks: l.edit_blocks.load(Ordering::SeqCst),
                    why: None,
                    confinement: (!l.confined.is_null()).then(|| confine::line(&l.confined)),
                }
            })
            .collect();
        for ((server, root), since) in lock(&self.starting).iter() {
            out.push(LspServerStatus {
                server: server.clone(),
                root: root.display().to_string(),
                state: "starting".into(),
                since_ms: *since,
                ..Default::default()
            });
        }
        let up = lock(&self.up);
        for ((server, root), (at, why)) in lock(&self.failed).iter() {
            if up.contains_key(&(server.clone(), root.clone())) {
                continue;
            }
            out.push(LspServerStatus {
                server: server.clone(),
                root: root.display().to_string(),
                state: "failed".into(),
                since_ms: *at,
                why: Some(why.clone()),
                ..Default::default()
            });
        }
        out.sort_by(|a, b| (&a.server, &a.root).cmp(&(&b.server, &b.root)));
        out
    }
}

/// The client's events, drained so its unbounded channel never grows: a
/// close the board did not ask for is a failure.
async fn drain(mut events: Events, board: Weak<Board>, live: Weak<Live>) {
    while let Some(e) = events.recv().await {
        if let Event::Closed { reason } = e {
            // A server's last words reach its log a moment after its output ends: the tail
            // says whether its memory cap ended it (`guard`).
            if live.upgrade().is_some_and(|l| l.log.is_file()) {
                tokio::time::sleep(Duration::from_millis(300)).await;
            }
            if let (Some(b), Some(l)) = (board.upgrade(), live.upgrade()) {
                b.lost(&l, &reason);
            }
            return;
        }
    }
}

/// How long a server may take to be ready before the board stops waiting
/// to say so: rust-analyzer took 18 s on a large workspace.
const READY_WITHIN: Duration = Duration::from_secs(600);

/// `lsp.ready`, once the server is.
async fn readiness(board: Weak<Board>, live: Weak<Live>) {
    let Some(client) = live.upgrade().map(|l| l.client.clone()) else {
        return;
    };
    let ready = client.wait_ready(READY_WITHIN).await.is_ok();
    drop(client);
    let (Some(b), Some(l)) = (board.upgrade(), live.upgrade()) else {
        return;
    };
    if !ready || l.client.closed().is_some() {
        return;
    }
    let ms = l.started.elapsed().as_millis() as u64;
    *lock(&l.ready_ms) = Some(ms);
    b.record(&LspReady {
        server: l.server(),
        root: l.root(),
        pid: l.pid,
        ready_ms: ms,
    });
}

/// The idle stop: once the server has gone `idle` unused, with no request
/// in flight, it stops.
async fn idle_stop(board: Weak<Board>, live: Weak<Live>, idle: Duration) {
    loop {
        let due = match live.upgrade() {
            Some(l) if !l.ended.load(Ordering::SeqCst) => *lock(&l.last_used) + idle,
            _ => return,
        };
        tokio::time::sleep_until(due).await;
        let (Some(b), Some(l)) = (board.upgrade(), live.upgrade()) else {
            return;
        };
        if l.ended.load(Ordering::SeqCst) {
            return;
        }
        let quiet = tokio::time::Instant::now() >= *lock(&l.last_used) + idle;
        if quiet && l.busy.load(Ordering::SeqCst) == 0 {
            b.stop_live(&l, "idle").await;
            return;
        }
        if !quiet {
            continue;
        }
        // Busy past its due: look again once the request has had its time.
        drop(l);
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

/// The gate's step for an `lsp.*` call (L2), after the call's own order:
/// a call that would start its server for a root none was started for is
/// judged at `proc.run`'s posture for the server's argv too, the stricter
/// winning, since a language server runs build scripts and proc macros as
/// `cargo build` would. It never loosens the call's own decision. A rename's
/// write outside the workspace roots is labelled by the call's own order
/// (`decide_in` names each file), not here.
pub(crate) fn gate(rt: &ToolRuntime, tool: &dyn Tool, plan: &Plan, d: Decision) -> Decision {
    // The `code.*` tools ask the same servers (issue 136); `code.replace`'s one resource is its
    // write, whose file's server it asks first.
    let code = tool.family() == "code";
    let Some(board) = rt.lsp.as_ref().filter(|_| tool.family() == "lsp" || code) else {
        return d;
    };
    let Some(path) = plan
        .resources
        .iter()
        .find(|r| r.access == Access::Read || code)
        .map(|r| r.path.clone())
    else {
        return d;
    };
    let Ok((spec, root)) = board.server_for(&path) else {
        return d;
    };
    if board.started_before(&spec.name, &root) {
        return d;
    }
    judge_start(rt, &spec, &root, plan, d)
}

/// A call that starts `spec` on `root`, judged at `proc.run`'s posture for
/// its argv as well as its own, the stricter winning (L2's `gate`, and L3's
/// for an edit whose server starts on edit).
pub(crate) fn judge_start(
    rt: &ToolRuntime,
    spec: &Spec,
    root: &Path,
    plan: &Plan,
    d: Decision,
) -> Decision {
    let Some(proc) = rt.registry.get("proc.run") else {
        return d;
    };
    let start = Plan {
        resources: vec![Resource {
            path: root.to_path_buf(),
            access: Access::Exec,
        }],
        argv: Some(spec.argv.clone()),
        summary: format!("start {} on {}", spec.name, root.display()),
        ..Default::default()
    };
    let t = rt.tightened.get("proc.run");
    let s = rt.policy.decide_with(
        proc.as_ref(),
        &start,
        t.as_ref().map(crate::tighten::as_tightened),
    );
    if s.posture <= d.posture {
        return d;
    }
    let why = format!(
        "this call starts {} on {} (`{}`), a program, judged as proc.run: {}",
        spec.name,
        root.display(),
        spec.argv.join(" "),
        s.reason
    );
    Decision {
        reason: format!("{}: {why}", plan.summary),
        notify: s.notify.map(|mut n| {
            n.rule = why.clone();
            n
        }),
        granted: d.granted,
        ..s
    }
}
