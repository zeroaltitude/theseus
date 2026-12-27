//! The language servers the `lsp.*` and `code.*` tools ask (issue 143): each a resource outside Theseus, run by the
//! machine's service manager behind a broker (`theseus-lspd`), which this connects to and never starts, stops, caps or
//! restarts.
//!
//! - **What serves a file** is the configured entry whose `root` holds it, or one of whose `mirrors` does, or, with no
//!   config, whose served checkout's repository the file's git working tree is (another checkout of it: `mirror`,
//!   `overlay`), and whose extensions name it ([`Board::serves`]). A file under none gets one plain line, with no
//!   connection tried.
//! - **A dependency's source** (a crate cargo downloaded, the standard library) is asked of the server of a project
//!   whose `Cargo.lock` lists it (`deps`).
//! - **Another checkout's changed files are laid over the server** for the length of a question (`overlay`), one set at
//!   a time per server, and its answers are shown at that checkout's paths.
//! - **A connection is made at the first need** and kept for the daemon's life; one that drops is made again once, at
//!   the next call. One that cannot be made is remembered for a minute: every call within it gets the same line at
//!   once, and the first after it asks again (`conn`).
//! - **No wait for a server that still loads**: its answers say that they may be partial ([`LOADING`]).
//! - **What a server names is read under the session's own rule** (`readable`), since the server sees the whole project
//!   and Theseus's mask is not over it.
//! - **Seen in** its facts (`fact::lsp`: `lsp.connected`, `lsp.failed`, `lsp.timeout`), health's `lsp` block, and each
//!   request's `lsp.request` span under its call's, which telemetry's `theseus.lsp.request.duration` reads.

mod breaks;
mod calls;
mod code_read;
mod code_replace;
pub mod coding;
mod conn;
pub(crate) mod delta;
mod deps;
pub(crate) mod edits;
mod grep_symbols;
mod hub;
mod lang;
mod meta;
mod mirror;
mod names;
mod overlay;
pub mod own;
mod pointers;
mod readable;
mod refs_group;
mod rename;
mod symbol;
mod tools;
mod txn;
mod uses;

use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::{Duration, Instant};

use theseus_lsp::Client;
use theseus_protocol::lsp::LspServerStatus;
use theseus_protocol::{now_unix_ms, Span};
use theseus_tools::paths::canonical_best_effort;
use theseus_tools::Tool;

use crate::config::LspConfig;
use crate::fact::lsp::LspTimeout;
use crate::fact::Fact;
use crate::ledger::LedgerRow;
use crate::toolrun::ToolRuntime;

pub use conn::{Dial, Dialed};
#[cfg(test)]
pub(crate) use edits::LATE_CHARS;
pub use edits::{Attached, EDITS};
pub(crate) use mirror::Asked;
pub use rename::RenameShown;

/// Every `lsp.*` tool, and the `code.*` tools over the same servers (issue 136), for the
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

/// Those of [`NAMES`] that only read and answer: what a turn that reads code is offered, a reviewer's included. Not
/// `lsp.rename.plan`, which changes nothing itself but is of use only to `lsp.rename`.
pub const READS: [&str; 8] = [
    "code.read",
    "lsp.calls",
    "lsp.definition",
    "lsp.diagnostics",
    "lsp.hover",
    "lsp.implementations",
    "lsp.references",
    "lsp.symbols",
];

/// The words a result from a loading server carries, in every tool.
pub const LOADING: &str = "index still loading: answers may be partial";

/// What the board's own bound adds to a request's, so the client's bound (a diagnostics wait's, which answers stale
/// rather than fail) ends first.
const GRACE: Duration = Duration::from_secs(1);

/// How long an edit's diagnostics may still arrive from a server that was loading its project at the edit: the errors
/// come late rather than never (issue 140).
const LATE_WITHIN: Duration = Duration::from_secs(600);

/// One configured server: the project it serves and where it is reached.
#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    pub extensions: Vec<String>,
    /// The project root the service was started on, as configured.
    pub root: PathBuf,
    /// The broker's socket.
    pub address: PathBuf,
    mirrors: Vec<mirror::Pattern>,
    /// The settings the service must have been started with, by their hash; any when unset.
    settings_hash: Option<String>,
    /// A hub's server (issue 144): its language; `address` is then the hub's, which says the broker's at each
    /// connection.
    hub: Option<String>,
}

impl Entry {
    /// Every entry `cfg` gives an address, in order of name.
    pub fn all(cfg: &LspConfig) -> Vec<Entry> {
        cfg.servers
            .iter()
            .filter_map(|(name, c)| {
                Some(Entry {
                    name: name.clone(),
                    extensions: c.extensions.clone(),
                    root: crate::config::expand(c.root.as_deref()?),
                    address: crate::config::expand(c.connect.as_deref()?),
                    mirrors: c.mirrors.iter().map(|m| mirror::Pattern::new(m)).collect(),
                    settings_hash: c.settings_hash.clone(),
                    hub: None,
                })
            })
            .collect()
    }

    fn serves(&self, path: &Path) -> bool {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        self.extensions.iter().any(|e| e == ext)
    }
}

/// What serves a file: the entry, and the checkout of its project the file is in.
#[derive(Debug, Clone)]
pub struct Serves {
    pub entry: Arc<Entry>,
    /// The served root, resolved.
    pub root: PathBuf,
    /// The mirror's root, resolved, for a file in another checkout; none for one under the served root.
    pub mirror: Option<PathBuf>,
    /// That checkout's git working tree, when it is one.
    pub wt: Option<PathBuf>,
}

/// Where the board's facts' rows go: the ledger, off the runtime's workers.
pub type Ledger = Arc<dyn Fn(LedgerRow) + Send + Sync>;

/// The state a server's next answer comes from: which process it is (when it started, as its broker says: one that rested
/// is another), and how often what is laid over it changed. In a new one it has worked nothing out yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Since {
    started_ms: u64,
    laid: u64,
}

/// What a server has answered in its [`Since`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Warm {
    /// A question about one place, for which it reads little.
    Place,
    /// A question about the whole project ([`whole`]); or one was waited for as long as any is.
    Whole,
}

/// Whether `method` asks for every use in the project: the server then reads every file that may hold one, which takes most of
/// a minute the first time (54 to 61 s on this repository, issue 159), however quick its other answers were before.
fn whole(method: &str) -> bool {
    matches!(
        method,
        "textDocument/references" | "callHierarchy/incomingCalls" | "textDocument/rename"
    )
}

/// A server connected to.
pub struct Live {
    entry: Arc<Entry>,
    /// The root it serves, resolved.
    root: PathBuf,
    pub client: Client,
    /// The server's process, as its broker says.
    pub pid: Option<u32>,
    connected_ms: u64,
    last_used: Mutex<tokio::time::Instant>,
    requests: AtomicU64,
    /// The files the tools opened in it, for `lsp.diagnostics` with no path.
    opened: Mutex<BTreeSet<PathBuf>>,
    /// The edit results that carried its diagnostics (L3).
    edit_blocks: AtomicU64,
    /// Its end was recorded.
    lost: AtomicBool,
    /// What is laid over its served checkout, and the lock a question holds for its length (`overlay`).
    gate: overlay::Gate,
    /// How often what is laid over it changed.
    laid: AtomicU64,
    /// The last [`Since`] it answered a question in, and which: what [`Board::may_wait`] goes by.
    warm: Mutex<Option<(Since, Warm)>>,
}

impl Live {
    pub fn server(&self) -> &str {
        &self.entry.name
    }

    pub fn root(&self) -> &Path {
        &self.root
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

    /// Whether it has loaded its project, as its broker and its own progress say.
    pub fn is_ready(&self) -> bool {
        self.client.is_ready()
    }

    /// What is laid over it changed: its next request is a first one again ([`Board::call`]).
    pub(super) fn changed(&self) {
        self.laid.fetch_add(1, Ordering::SeqCst);
    }

    fn since(&self) -> Since {
        Since {
            started_ms: self.client.broker().map_or(0, |b| b.started_at_ms),
            laid: self.laid.load(Ordering::SeqCst),
        }
    }

    /// What it has answered as it is now; none for one just started, rested or changed.
    fn warm(&self) -> Option<Warm> {
        let now = self.since();
        (*lock(&self.warm))
            .filter(|(s, _)| *s == now)
            .map(|(_, w)| w)
    }

    fn warmed(&self, w: Warm) {
        let most = self.warm().map_or(w, |before| before.max(w));
        *lock(&self.warm) = Some((self.since(), most));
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
    servers: Vec<Arc<conn::Server>>,
    /// The hub's socket (`[lsp] hub`), when one is configured (issue 144).
    hub: Option<PathBuf>,
    /// The servers asked of the hub, by name.
    hubbed: Mutex<std::collections::BTreeMap<String, Arc<conn::Server>>>,
    /// What the hub last answered: when, and why it was not there.
    hub_seen: Mutex<Option<(u64, Option<String>)>>,
    /// The hub is not used in this daemon's life, and why.
    hub_off: OnceLock<String>,
    timeout: Duration,
    /// The bound of a first request ([`Board::call`]), in ms: a loading server's, [`LATE_WITHIN`].
    first_within_ms: AtomicU64,
    dial: Mutex<Arc<dyn Dial>>,
    /// The job environment, for the light mask's lists (`readable`).
    env: Vec<(String, String)>,
    /// The light mask's lists, once the runtime hands them over (`readable`).
    sandbox: OnceLock<Arc<crate::sandbox::Sandbox>>,
    /// L3: whether an edit's result carries diagnostics, and its wait.
    edit_diagnostics: bool,
    edit_wait: Duration,
    ledger: OnceLock<Ledger>,
    traced: Mutex<VecDeque<Traced>>,
    /// The renames plans showed, by digest.
    renames: rename::Shows,
    /// Each session's edit diagnostics the bound beat (L3).
    pending: edits::Pendings,
    /// The longest a turn waits at its end for those still to come, in ms (issue 162); 0: it does not ask.
    pub(crate) end_wait_ms: AtomicU64,
    /// The longest a look at the other files an edit may have broken takes, in ms.
    pub(crate) look_ms: AtomicU64,
    /// Each file's last edit block, which the next one is a delta against.
    diag_seen: delta::Seen,
    /// The sessions told that a mirror has no error reports, with the mirror's root.
    no_reports: Mutex<BTreeSet<(String, PathBuf)>>,
    /// What each session's greps and reads were pointed at (issue 142).
    pointed: pointers::Pointed,
    /// Each entry's served checkout: its working tree and first commit, once read (`overlay`).
    served: Mutex<std::collections::HashMap<String, Option<overlay::Served>>>,
    /// Each working tree asked about: whether it is a checkout of a served repository, by that repository's first commit.
    /// Shared with the read rule, for which a recognised one is readable for results (`readable`, issue 145).
    checkouts: Arc<Mutex<Checkouts>>,
    /// The blob ids of files git's stat could not vouch for, by path and stat.
    hashes: Mutex<theseus_tools::worktree::Hashes>,
    /// The plans made lately, by entry and working tree, for what may reuse one (`overlay::Board::plan_for`).
    plans: Mutex<std::collections::HashMap<(String, PathBuf), (std::time::Instant, overlay::Plan)>>,
    /// The runtime its tools run in, once the core is built.
    rt: OnceLock<Weak<ToolRuntime>>,
}

/// Each working tree asked about, by that tree and the served repository's first commit: whether it is a checkout of it.
pub(crate) type Checkouts =
    std::collections::HashMap<(PathBuf, theseus_tools::worktree::Commit), bool>;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Board {
    /// The board for `cfg`, with the job environment `env`. Nothing is connected to.
    pub fn new(cfg: &LspConfig, env: Vec<(String, String)>) -> Arc<Self> {
        let board = Self::built(cfg, env);
        // Each served checkout's history is walked once, on a thread of its own, and not on a plan's path (review r1, S6).
        let warm = board.clone();
        let _ = std::thread::Builder::new()
            .name("lsp-served".into())
            .spawn(move || {
                for s in &warm.servers {
                    warm.served(&s.entry);
                }
            });
        board
    }

    fn built(cfg: &LspConfig, env: Vec<(String, String)>) -> Arc<Self> {
        Arc::new(Self {
            servers: Entry::all(cfg)
                .into_iter()
                .map(|e| Arc::new(conn::Server::new(e)))
                .collect(),
            hub: cfg.hub.as_deref().map(crate::config::expand),
            hubbed: Mutex::default(),
            hub_seen: Mutex::default(),
            hub_off: OnceLock::new(),
            timeout: Duration::from_secs(cfg.request_timeout_secs),
            first_within_ms: AtomicU64::new(LATE_WITHIN.as_millis() as u64),
            dial: Mutex::new(Arc::new(conn::Socket)),
            env,
            sandbox: OnceLock::new(),
            edit_diagnostics: cfg.edit_diagnostics,
            edit_wait: Duration::from_millis(cfg.edit_wait_ms),
            ledger: OnceLock::new(),
            traced: Mutex::default(),
            renames: rename::Shows::default(),
            pending: edits::Pendings::default(),
            end_wait_ms: AtomicU64::new(20_000),
            look_ms: AtomicU64::new(breaks::WITHIN_MS),
            diag_seen: delta::Seen::default(),
            no_reports: Mutex::default(),
            pointed: pointers::Pointed::default(),
            served: Mutex::default(),
            checkouts: Arc::default(),
            hashes: Mutex::default(),
            plans: Mutex::default(),
            rt: OnceLock::new(),
        })
    }

    /// The tools over this board.
    pub fn tools(self: &Arc<Self>) -> Vec<Arc<dyn Tool>> {
        tools::all(self)
    }

    /// The light mask of `s`, whose lists the read rule takes (`readable`); and each broker's socket covered by it, a
    /// job that reached one could ask the server, which no mask is over, for what the job may not read. Its whole
    /// directory is covered, and made first (this user's alone) if it is not there: the mask covers only what exists
    /// when a job starts, and a service started later would make its socket in the job's sight. The config refuses a
    /// socket in a directory others share (`config::lsp`).
    pub fn masked_by(self: Arc<Self>, s: Arc<crate::sandbox::Sandbox>) -> Arc<Self> {
        use std::os::unix::fs::DirBuilderExt;
        for x in &self.servers {
            let Some(dir) = x.entry.address.parent() else {
                continue;
            };
            if !dir.exists() {
                let made = std::fs::DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(dir);
                // Not covered for a job that starts before it is there: so it is not used in this daemon's life.
                if let Err(e) = made {
                    tracing::warn!(server = %x.entry.name, dir = %dir.display(), error = %e, "lsp: a socket's directory is not there and could not be made: its server is not used");
                    x.refuse(format!(
                        "its directory is not there and could not be made: {e}"
                    ));
                }
            }
            s.hide(dir.to_path_buf());
        }
        // The hub's socket too: a job that reached it could have a server started for any folder the hub serves. Its
        // brokers' sockets are under the same directory (`hub/`).
        if let Some(dir) = self.hub.as_ref().and_then(|h| h.parent()) {
            if !dir.exists() {
                let made = std::fs::DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(dir);
                if let Err(e) = made {
                    tracing::warn!(dir = %dir.display(), error = %e, "lsp: the hub's directory is not there and could not be made: the hub is not used");
                    let _ = self
                        .hub_off
                        .set(format!("its directory could not be made: {e}"));
                }
            }
            s.hide(dir.to_path_buf());
        }
        let _ = self.sandbox.set(s);
        self
    }

    pub fn set_ledger(&self, l: Ledger) {
        let _ = self.ledger.set(l);
    }

    /// The runtime the board's tools run in, for the read rule's policy: set once the core is built.
    pub fn attach_runtime(&self, rt: Weak<ToolRuntime>) {
        let _ = self.rt.set(rt);
    }

    fn runtime(&self) -> Option<Arc<ToolRuntime>> {
        self.rt.get().and_then(Weak::upgrade)
    }

    fn record<F: Fact>(&self, f: &F) {
        if let (Some(kind), Some(l)) = (F::KIND, self.ledger.get()) {
            l(LedgerRow::new(kind, None, None, f.row()));
        }
    }

    pub fn request_timeout(&self) -> Duration {
        self.timeout
    }

    /// The entry that serves `path`, and which checkout of its project the file is in: the deepest root or mirror that
    /// holds it, a root before a mirror of the same depth; or, when none does, the entry whose served checkout's
    /// repository the file's git working tree is (`overlay`). `path` is taken as it resolves, so a link or a `..` that
    /// leads out of a root is not in it. Synchronous, for a plan: a working tree's repository is looked at once a daemon's
    /// life (milliseconds), each served checkout's history walked once.
    pub fn serves(&self, path: &Path) -> Result<Serves, String> {
        let at = canonical_best_effort(path);
        let wt = theseus_tools::worktree::checkout_of(&at);
        // Each checkout that holds the file: its depth, whether it is a served root, and what serves it.
        let mut here: Vec<((usize, bool), Serves)> = Vec::new();
        for s in &self.servers {
            let root = canonical_best_effort(&s.entry.root);
            let mut held = |checkout: &Path, mirror: Option<PathBuf>| {
                let rank = (checkout.components().count(), mirror.is_none());
                let serves = Serves {
                    entry: s.entry.clone(),
                    root: root.clone(),
                    wt: mirror.as_ref().and(wt.clone()),
                    mirror,
                };
                here.push((rank, serves));
            };
            if at.starts_with(&root) {
                held(&root, None);
            }
            // A pattern that also names the served root names no other checkout there.
            let mirrors = s.entry.mirrors.iter().filter_map(|m| m.root_of(&at));
            for m in mirrors.filter(|m| *m != root) {
                held(&m, Some(m.clone()));
            }
        }
        if here.is_empty() {
            here = self.recognised(&at, wt.as_deref());
        }
        if here.is_empty() {
            // A dependency's source is no workspace of its own: its project's server, never the hub (`deps`).
            if let Some(served) = self.by_dependency(&at) {
                return served;
            }
            if let Some(h) = self.by_hub(&at) {
                return Ok(h);
            }
            return Err(format!(
                "no language server is configured for this folder ({})",
                path.display()
            ));
        }
        let mut exts: Vec<String> = here
            .iter()
            .flat_map(|(_, h)| h.entry.extensions.clone())
            .collect();
        here.retain(|(_, h)| h.entry.serves(&at));
        if let Some((_, best)) = here.into_iter().max_by_key(|(rank, _)| *rank) {
            return Ok(best);
        }
        exts.sort_unstable();
        exts.dedup();
        Err(format!(
            "no language server serves {}: this folder's serve .{}",
            match path.extension().and_then(|e| e.to_str()) {
                None => format!("{} (it has no extension)", path.display()),
                Some(e) => format!(".{e} files"),
            },
            exts.join(", .")
        ))
    }

    /// The entries whose served checkout's repository the git working tree `wt` (which holds `at`) is a checkout of,
    /// as [`Board::serves`] ranks them: at the depth of that checkout's part the entry serves.
    fn recognised(&self, at: &Path, wt: Option<&Path>) -> Vec<((usize, bool), Serves)> {
        let Some(wt) = wt else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for s in &self.servers {
            let Some(served) = self.served(&s.entry) else {
                continue;
            };
            let here = overlay::part(wt, &served.prefix);
            if wt == served.wt || !at.starts_with(&here) || !self.same_repository(wt, &served) {
                continue;
            }
            let serves = Serves {
                entry: s.entry.clone(),
                root: overlay::part(&served.wt, &served.prefix),
                mirror: Some(here.clone()),
                wt: Some(wt.to_path_buf()),
            };
            out.push(((here.components().count(), false), serves));
        }
        out
    }

    /// The servers connected to now, the hub's among them.
    pub fn up(&self) -> Vec<Arc<Live>> {
        self.servers
            .iter()
            .chain(self.hubbed().iter())
            .filter_map(|s| s.up())
            .collect()
    }

    /// One request of a tool's: timed for its call's span, counted, and bounded by the request timeout. One that times
    /// out, or whose call is dropped (a cancel, `/stop`), is cancelled at the server (`$/cancelRequest`), which is
    /// otherwise left alone.
    ///
    /// How long it may take is [`Board::may_wait`]'s to say, asked again when that has passed: a server that rested meanwhile
    /// is another one, and the question waits for that one's answer.
    pub async fn call<T>(
        &self,
        live: &Arc<Live>,
        method: &str,
        req: impl std::future::Future<Output = Result<T, theseus_lsp::Error>>,
    ) -> Result<T, String> {
        let ready = live.is_ready();
        let r = self
            .bounded(live, method, || self.may_wait(live, method), req)
            .await;
        match &r {
            // What a server said while it still read its project is no sign that its next answer is quick.
            Ok(_) if ready && live.is_ready() => live.warmed(match whole(method) {
                true => Warm::Whole,
                false => Warm::Place,
            }),
            Err(theseus_lsp::Error::Timeout { .. }) => live.warmed(Warm::Whole),
            _ => {}
        }
        r.map_err(|e| self.in_words(live, e))
    }

    /// **How long a question may wait, from the server's state**: the one place that says it (issues 145, 159).
    ///
    /// - A server that has answered nothing since it was started, since it rested, or since what is laid over it changed, is
    ///   waited for as one that loads is ([`LATE_WITHIN`]), within the tool's own deadline less a request timeout, so the
    ///   board's words come before the tool's (90 s with the defaults). So is the first question about the whole project
    ///   ([`whole`]), whatever small ones were answered before it.
    /// - Every other one has the request timeout. So has the next after one that got no answer in the longer time: a server that
    ///   hangs costs that wait once.
    fn may_wait(&self, live: &Live, method: &str) -> Duration {
        let cold = match live.warm() {
            None => true,
            Some(w) => whole(method) && w < Warm::Whole,
        };
        if !cold {
            return self.timeout;
        }
        let loading = Duration::from_millis(self.first_within_ms.load(Ordering::SeqCst));
        let tool = tools::deadline(self).saturating_sub(self.timeout);
        self.timeout.max(loading.min(tool))
    }

    /// A test's bound of a first request, in place of [`LATE_WITHIN`].
    #[cfg(test)]
    pub(crate) fn set_first_within(&self, d: Duration) {
        self.first_within_ms
            .store(d.as_millis() as u64, Ordering::SeqCst);
    }

    /// A request that is no tool's question (an edit's report), within a bound of its own; what it comes to says nothing of how
    /// long a question takes.
    async fn call_within<T>(
        &self,
        live: &Arc<Live>,
        method: &str,
        bound: Duration,
        req: impl std::future::Future<Output = Result<T, theseus_lsp::Error>>,
    ) -> Result<T, String> {
        let r = self.bounded(live, method, || bound, req).await;
        r.map_err(|e| self.in_words(live, e))
    }

    /// One request, counted and timed for its call's span, cancelled when `bound` has passed: that is asked again then, and a
    /// longer one goes on waiting.
    async fn bounded<T>(
        &self,
        live: &Arc<Live>,
        method: &str,
        bound: impl Fn() -> Duration,
        req: impl std::future::Future<Output = Result<T, theseus_lsp::Error>>,
    ) -> Result<T, theseus_lsp::Error> {
        let mut t = Tracking {
            board: self,
            live,
            method,
            start: Instant::now(),
            outcome: "cancelled",
        };
        live.requests.fetch_add(1, Ordering::SeqCst);
        tokio::pin!(req);
        let start = tokio::time::Instant::now();
        let mut after = bound();
        let r = loop {
            if let Ok(r) = tokio::time::timeout_at(start + after + GRACE, &mut req).await {
                break r;
            }
            match bound() {
                longer if longer > after => after = longer,
                _ => {
                    break Err(theseus_lsp::Error::Timeout {
                        method: method.to_string(),
                        after,
                    })
                }
            }
        };
        live.touch();
        t.outcome = match &r {
            Ok(_) => "ok",
            Err(theseus_lsp::Error::Timeout { .. }) => "timeout",
            Err(_) => "error",
        };
        r
    }

    /// Why a request failed, in words; a connection that ended is recorded.
    fn in_words(&self, live: &Arc<Live>, e: theseus_lsp::Error) -> String {
        match e {
            theseus_lsp::Error::Timeout { method, after } => self.timed_out(live, &method, after),
            theseus_lsp::Error::Closed(why) => {
                self.lost(live, &why);
                format!(
                    "the connection to {} for {} ended: {why}. The next call connects once more.",
                    live.server(),
                    live.root().display()
                )
            }
            e => e.to_string(),
        }
    }

    fn timed_out(&self, live: &Live, method: &str, after: Duration) -> String {
        self.record(&LspTimeout {
            server: live.server(),
            root: live.root(),
            pid: live.pid,
            method,
            after_ms: after.as_millis() as u64,
        });
        let loading = match live.is_ready() {
            true => String::new(),
            false => format!(" ({LOADING})"),
        };
        format!(
            "{method} got no answer within {} s, and was cancelled; {} on {} stays connected{loading}. \
             Ask again, or something narrower.",
            after.as_secs(),
            live.server(),
            live.root().display()
        )
    }

    /// The line a result of a call gets when the server it came from (its `meta.server`) is still loading its project.
    pub fn loading_note(&self, meta: &serde_json::Value) -> Option<String> {
        let server = meta.get("server")?.as_str()?;
        let live = self.up().into_iter().find(|l| l.server() == server)?;
        (!live.is_ready()).then(|| format!("{server}: {LOADING}"))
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

    /// Health's `lsp` block: every configured server, whether it was reached or not.
    pub fn health(&self) -> Vec<LspServerStatus> {
        let mut out: Vec<LspServerStatus> = self
            .servers
            .iter()
            .chain(self.hubbed().iter())
            .map(|s| s.health())
            .collect();
        if let Some(h) = &self.hub {
            out.push(self.hub_health(h));
        }
        out.sort_by(|a, b| a.server.cmp(&b.server));
        out
    }
}
