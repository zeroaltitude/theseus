//! The connection to one configured server: made at the first need, kept, made again once when it drops, and, when it
//! cannot be made, refused from memory for [`ABSENT_FOR`]. Nothing here starts a process.
//!
//! - **The first need** is a call's, an edit's of a file it serves, or a grep's or read's pointer: the socket is
//!   connected to and the client library's handshake run, which the broker answers from its own (milliseconds).
//! - **The root is checked twice**: the client names the root it expects and the broker refuses another, and the
//!   broker's own word is compared here, with the settings' hash when the entry names one.
//! - **Not there** (no socket, a refused connection, another project, a broker that has a client, no handshake within
//!   [`HANDSHAKE_WITHIN`]): the call fails with one line that names the server and the address, and so does every call
//!   within [`ABSENT_FOR`] of it, from memory. The first call after that asks again: a service that was stopped and
//!   started again is used without a restart of the daemon.
//! - **Dropped** (the service restarted, the server died): the next call connects once more. A service manager needs a
//!   moment to start the pair again, so that one attempt waits up to [`BACK_WITHIN`] for the socket; if it fails, the
//!   server is not there, as above.
//! - **A daemon that restarts** may meet the broker before its old connection has ended: "has a client already" is
//!   asked again for [`BUSY_WITHIN`], and only then is it an answer.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use theseus_lsp::broker::{Attach, Hello, BUSY};
use theseus_lsp::{Client, Error, Event, Events, Options};
use theseus_protocol::lsp::LspServerStatus;

use super::{canonical_best_effort, lock, now_unix_ms, Board, Entry, Live};
use crate::fact::lsp::{LspConnected, LspFailed};

/// The longest a broker may take to answer the handshake.
const HANDSHAKE_WITHIN: Duration = Duration::from_secs(5);

/// The longest the one attempt after a drop waits for the service to come back.
const BACK_WITHIN: Duration = Duration::from_secs(10);

/// The longest a broker that still holds this daemon's last connection is asked again.
const BUSY_WITHIN: Duration = Duration::from_secs(2);

/// Between two tries of one attempt.
const AGAIN_AFTER: Duration = Duration::from_millis(100);

/// How long a server that was not there is answered for from memory, so a missing service costs one try and not one a call.
const ABSENT_FOR: Duration = Duration::from_secs(60);

/// The two ends of a connection to a broker.
pub type Dialed = Pin<Box<dyn Future<Output = std::io::Result<theseus_lsp::Server>> + Send>>;

/// How a broker's address is connected to: its unix socket; in a test, a server in the same process.
pub trait Dial: Send + Sync + 'static {
    fn dial(&self, address: &Path) -> Dialed;
}

/// The unix socket.
pub(super) struct Socket;

impl Dial for Socket {
    fn dial(&self, address: &Path) -> Dialed {
        let address = address.to_path_buf();
        Box::pin(async move {
            let (r, w) = tokio::net::UnixStream::connect(&address)
                .await?
                .into_split();
            Ok(theseus_lsp::Server::pipes(r, w))
        })
    }
}

/// What is known of a server.
enum State {
    NotAsked,
    Up(Arc<Live>),
    /// It could not be reached: since when, the line every call gets, and from when it is asked for again.
    Absent {
        at: u64,
        line: String,
        again: tokio::time::Instant,
    },
    /// Never asked in this daemon's life ([`Server::refuse`]): since when, the line every call gets, and why, for health.
    Unused(u64, String, String),
    /// A hub's server the hub refused (issue 145): when, the line every call gets, and the hub's reason for health. Kept
    /// until the daemon restarts.
    Refused(u64, String, String),
    /// A hub's server that did not start, or a hub that did not answer in time (issue 145): when, the line, the reason
    /// for health, and from when it is asked for again.
    Failed {
        at: u64,
        line: String,
        why: String,
        again_at: u64,
    },
}

/// Why an attempt failed, as it is kept.
enum Fail {
    /// Not there: asked again after [`ABSENT_FOR`].
    Absent(String),
    /// A hub's refusal: kept until a restart.
    Refused(String),
    /// A hub's broker that did not start, or a slow hub: asked again after the bound.
    Failed(String, Duration),
}

impl Fail {
    fn words(&self) -> &str {
        match self {
            Self::Absent(w) | Self::Refused(w) | Self::Failed(w, _) => w,
        }
    }
}

/// One entry and its connection.
pub(super) struct Server {
    pub(super) entry: Arc<Entry>,
    state: Mutex<State>,
    /// One attempt at a time.
    trying: Arc<tokio::sync::Mutex<()>>,
}

impl Server {
    pub(super) fn new(entry: Entry) -> Self {
        Self {
            entry: Arc::new(entry),
            state: Mutex::new(State::NotAsked),
            trying: Arc::default(),
        }
    }

    /// Never asked in this daemon's life, and why.
    pub(super) fn refuse(&self, why: String) {
        let line = never(&self.entry, &why);
        *lock(&self.state) = State::Unused(now_unix_ms(), line, why);
    }

    /// The connection, when there is one and it stands.
    pub(super) fn up(&self) -> Option<Arc<Live>> {
        match &*lock(&self.state) {
            State::Up(l) if l.client.closed().is_none() => Some(l.clone()),
            _ => None,
        }
    }

    pub(super) fn health(&self) -> LspServerStatus {
        let e = &self.entry;
        let base = LspServerStatus {
            server: e.name.clone(),
            root: e.root.display().to_string(),
            address: e.address.display().to_string(),
            ..Default::default()
        };
        match &*lock(&self.state) {
            State::NotAsked => LspServerStatus {
                state: "not asked".into(),
                ..base
            },
            State::Absent { at, line, .. } => LspServerStatus {
                state: "absent".into(),
                since_ms: *at,
                why: Some(line.clone()),
                ..base
            },
            State::Unused(at, _, why) => LspServerStatus {
                state: "not used".into(),
                since_ms: *at,
                why: Some(why.clone()),
                ..base
            },
            State::Refused(at, _, why) => LspServerStatus {
                state: "refused".into(),
                since_ms: *at,
                why: Some(why.clone()),
                ..base
            },
            State::Failed { at, why, .. } => LspServerStatus {
                state: "failed".into(),
                since_ms: *at,
                why: Some(why.clone()),
                ..base
            },
            State::Up(l) => match l.client.closed() {
                Some(why) => LspServerStatus {
                    state: "dropped".into(),
                    since_ms: l.connected_ms,
                    why: Some(why),
                    ..base
                },
                None => {
                    let hello = l.client.broker().unwrap_or_default();
                    LspServerStatus {
                        // One that rests answers as any other: its next question wakes it, and is slow (issue 159).
                        state: match (hello.resting_since_ms, l.is_ready()) {
                            (Some(_), _) => "resting",
                            (None, true) => "ready",
                            (None, false) => "loading",
                        }
                        .into(),
                        since_ms: hello.started_at_ms,
                        // The broker's word: a server that rested is another process.
                        pid: hello.pid.or(l.pid),
                        memory_kib: hello
                            .pid
                            .or(l.pid)
                            .map(theseus_lsp::spawn::group_rss_kib)
                            .filter(|k| *k > 0),
                        requests: l.requests.load(Ordering::SeqCst),
                        edit_blocks: l.edit_blocks.load(Ordering::SeqCst),
                        broker: Some(hello.version),
                        // Whose packages it reads, when they are not the project's own (issue 154).
                        why: hello.packages.map(|p| p.say).filter(|s| !s.is_empty()),
                        ..base
                    }
                }
            },
        }
    }
}

impl Board {
    /// How the brokers are connected to: a test's stand-in.
    pub fn set_dial(&self, d: Arc<dyn Dial>) {
        *lock(&self.dial) = d;
    }

    /// A test's: `name`'s server is not to be used in this daemon's life, as one whose directory could not be covered.
    #[cfg(test)]
    pub(crate) fn put_off(&self, name: &str, why: &str) {
        self.server(name).unwrap().refuse(why.into());
    }

    fn server(&self, name: &str) -> Option<Arc<Server>> {
        self.servers
            .iter()
            .find(|s| s.entry.name == name)
            .cloned()
            .or_else(|| self.hubbed().into_iter().find(|s| s.entry.name == name))
    }

    /// Connect, in the background, to the configured servers that serve the project `dir` is in: a session that works on
    /// code does so before its first question, so that a grep's rows say which function they are in from the first one on
    /// (`grep_symbols`, `pointers`, which connect to nothing). Never the hub's, which would start a server for it.
    pub(crate) fn near(self: &Arc<Self>, dir: PathBuf) {
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let me = self.clone();
        rt.spawn(async move { me.connected(dir).await });
    }

    /// [`Board::near`]'s work, for one that waits for it.
    pub(crate) async fn connected(self: &Arc<Self>, dir: PathBuf) {
        let me = self.clone();
        let found = tokio::task::spawn_blocking(move || me.serving(&dir)).await;
        for entry in found.unwrap_or_default() {
            let Some(s) = self.server(&entry.name) else {
                continue;
            };
            // One already asked for stays as it is: one that must not be used in this daemon's life among them.
            if !matches!(*lock(&s.state), State::NotAsked) {
                continue;
            }
            // One that is not there yet is asked for again by the first question, as if this had not been.
            if self.live(&entry).await.is_err() {
                let mut now = lock(&s.state);
                if matches!(*now, State::Absent { .. }) {
                    *now = State::NotAsked;
                }
            }
        }
    }

    /// The configured servers of the project `dir` is in. Blocking, a few milliseconds.
    pub(super) fn serving(&self, dir: &Path) -> Vec<Arc<Entry>> {
        let dir = theseus_tools::paths::canonical_best_effort(dir);
        let wt = theseus_tools::worktree::checkout_of(&dir);
        self.servers
            .iter()
            .filter(|s| {
                let part = wt.as_ref().zip(self.served(&s.entry));
                let part = part.map(|(wt, served)| super::overlay::part(wt, &served.prefix));
                s.entry.extensions.iter().take(1).any(|e| {
                    let file = |d: &Path| d.join("any").with_extension(e);
                    [Some(dir.clone()), part.clone()]
                        .into_iter()
                        .flatten()
                        .any(|d| {
                            self.serves(&file(&d))
                                .is_ok_and(|x| x.entry.name == s.entry.name)
                        })
                })
            })
            .map(|s| s.entry.clone())
            .collect()
    }

    /// The connection to `entry`'s server, made when there is none yet, or the line that says it is not there.
    pub async fn live(self: &Arc<Self>, entry: &Arc<Entry>) -> Result<Arc<Live>, String> {
        let s = self
            .server(&entry.name)
            .ok_or_else(|| format!("no language server is configured as {}", entry.name))?;
        if let Some(l) = s.up() {
            l.touch();
            return Ok(l);
        }
        let one = s.trying.clone().lock_owned().await;
        let again = match &*lock(&s.state) {
            State::NotAsked => false,
            // A hub that has read its settings again since it refused may answer otherwise (issue 161).
            State::Refused(at, ..) if super::hub::said_since(entry, *at) => false,
            State::Absent { again, .. } if tokio::time::Instant::now() >= *again => false,
            State::Absent { line, .. } | State::Unused(_, line, _) | State::Refused(_, line, _) => {
                return Err(line.clone())
            }
            State::Failed { line, again_at, .. } if now_unix_ms() < *again_at => {
                return Err(line.clone())
            }
            State::Failed { .. } => false,
            State::Up(l) if l.client.closed().is_none() => return Ok(l.clone()),
            State::Up(_) => true,
        };
        if again {
            if let State::Up(l) = &*lock(&s.state) {
                self.lost(l, &l.client.closed().unwrap_or_default());
            }
        }
        // A task of its own: a cancelled call leaves the attempt to finish, for the next call.
        let (me, entry) = (self.clone(), entry.clone());
        tokio::spawn(async move {
            let _one = one;
            me.attempt(&entry, again).await
        })
        .await
        .map_err(|e| format!("connecting failed: {e}"))?
    }

    /// One attempt, and what it leaves known.
    async fn attempt(
        self: &Arc<Self>,
        entry: &Arc<Entry>,
        again: bool,
    ) -> Result<Arc<Live>, String> {
        let root = canonical_best_effort(&entry.root);
        let r = self.connect(entry, &root, again).await;
        let Some(s) = self.server(&entry.name) else {
            return Err(format!(
                "no language server is configured as {}",
                entry.name
            ));
        };
        match r {
            Ok((client, events, hello)) => {
                let live = Arc::new(Live {
                    entry: entry.clone(),
                    root,
                    client,
                    pid: hello.pid,
                    connected_ms: now_unix_ms(),
                    last_used: Mutex::new(tokio::time::Instant::now()),
                    requests: Default::default(),
                    opened: Mutex::default(),
                    edit_blocks: Default::default(),
                    lost: Default::default(),
                    gate: Default::default(),
                    laid: Default::default(),
                    warm: Mutex::default(),
                });
                *lock(&s.state) = State::Up(live.clone());
                self.record(&LspConnected {
                    server: live.server(),
                    root: live.root(),
                    address: &entry.address,
                    pid: live.pid,
                    ready: live.is_ready(),
                    broker: &hello.version,
                    settings: &hello.settings_hash,
                });
                tokio::spawn(drain(events));
                Ok(live)
            }
            Err(fail) => {
                // A server still not there for the same reason is recorded once, and keeps since when.
                let since = match (&fail, &*lock(&s.state)) {
                    (Fail::Absent(why), State::Absent { at, line, .. })
                        if *line == absent(entry, why) =>
                    {
                        Some(*at)
                    }
                    _ => None,
                };
                if since.is_none() {
                    self.record(&LspFailed {
                        server: &entry.name,
                        root: &root,
                        address: &entry.address,
                        pid: None,
                        why: fail.words(),
                    });
                }
                let now = now_unix_ms();
                // A hub's refusal is kept; its broker's failure, or a hub slow to answer (another server's start, review
                // r1, S4), is asked again later, and shown failed meanwhile, never "not asked" (issue 145).
                let (state, line) = match fail {
                    Fail::Absent(why) => {
                        let line = absent(entry, &why);
                        let state = State::Absent {
                            at: since.unwrap_or(now),
                            line: line.clone(),
                            again: tokio::time::Instant::now() + ABSENT_FOR,
                        };
                        (state, line)
                    }
                    Fail::Refused(why) => {
                        let line = refused(entry, &why);
                        let short = super::hub::short(&entry.root, &why);
                        (State::Refused(now, line.clone(), short), line)
                    }
                    Fail::Failed(why, after) => {
                        let line = failed(entry, &why, after);
                        let state = State::Failed {
                            at: now,
                            line: line.clone(),
                            why,
                            again_at: now + after.as_millis() as u64,
                        };
                        (state, line)
                    }
                };
                *lock(&s.state) = state;
                Err(line)
            }
        }
    }

    async fn connect(
        &self,
        entry: &Entry,
        root: &Path,
        again: bool,
    ) -> Result<(Client, Events, Hello), Fail> {
        use super::hub::HubNo;
        let dial = lock(&self.dial).clone();
        // A hub's server: the hub says where its broker is, starting it if it is not running (issue 144).
        let address = match &Board::hub_of(entry) {
            None => entry.address.clone(),
            Some(hub) => {
                let got = super::hub::ask(hub, entry).await;
                self.hub_said(&got);
                got.map_err(|no| match no {
                    HubNo::Absent(w) => Fail::Absent(w),
                    HubNo::Refused(w) => Fail::Refused(w),
                    HubNo::Slow(w) => Fail::Failed(w, Duration::ZERO),
                    HubNo::Failed(w) => Fail::Failed(w, super::hub::FAILED_AGAIN),
                })?
            }
        };
        self.dialed(entry, root, again, dial, &address)
            .await
            .map_err(Fail::Absent)
    }

    /// The connection to the broker at `address`, with the tries a restart or a busy broker allows.
    async fn dialed(
        &self,
        entry: &Entry,
        root: &Path,
        again: bool,
        dial: Arc<dyn Dial>,
        address: &Path,
    ) -> Result<(Client, Events, Hello), String> {
        let start = tokio::time::Instant::now();
        loop {
            let waited = start.elapsed();
            let ends = match dial.dial(address).await {
                Ok(e) => e,
                // The service that was there is starting again.
                Err(_) if again && waited < BACK_WITHIN => {
                    tokio::time::sleep(AGAIN_AFTER).await;
                    continue;
                }
                Err(e) => return Err(said(&e)),
            };
            let mut o = Options::new(root);
            o.initialization_options = Attach {
                root: root.to_path_buf(),
            }
            .options();
            o.initialize_timeout = HANDSHAKE_WITHIN;
            // The board bounds each request itself; a late edit's wait is the longest there is.
            o.request_timeout = super::LATE_WITHIN.max(self.timeout);
            match Client::start(ends, o).await {
                Ok((c, events)) => return checked(entry, root, c, events),
                Err(Error::Rpc { code: BUSY, .. }) if waited < BUSY_WITHIN => {
                    tokio::time::sleep(AGAIN_AFTER).await;
                }
                // It went away under the handshake: the same restart, seen a moment earlier.
                Err(Error::Closed(_)) if again && waited < BACK_WITHIN => {
                    tokio::time::sleep(AGAIN_AFTER).await;
                }
                Err(Error::Rpc { message, .. }) => return Err(message),
                Err(e) => return Err(e.to_string()),
            }
        }
    }

    /// A connection that ended unasked, recorded once.
    pub(super) fn lost(&self, l: &Arc<Live>, why: &str) {
        if l.lost.swap(true, Ordering::SeqCst) {
            return;
        }
        self.record(&LspFailed {
            server: l.server(),
            root: l.root(),
            address: &l.entry.address,
            pid: l.pid,
            why,
        });
    }

    /// The daemon stops: each connection ends, and its server runs on.
    pub fn disconnect(&self) {
        for l in self.up() {
            l.client.notify("exit", serde_json::Value::Null);
        }
    }
}

/// The line every call of a hub's server that did not start gets until it is asked for again (issue 145).
fn failed(e: &Entry, why: &str, after: Duration) -> String {
    let again = match after.as_secs() {
        0 => "at the next call".to_string(),
        s => format!(
            "at a call {} or more from now",
            crate::narrative::count(s.div_ceil(60), "minute", "minutes")
        ),
    };
    format!(
        "no language server for {}: {why}. Theseus asks the hub for it again {again}; until then use fs_read and \
         fs_grep.",
        e.root.display()
    )
}

/// The one line every call of a server that is not there gets.
fn absent(e: &Entry, why: &str) -> String {
    if e.hub.is_some() {
        return format!(
            "no language server for {}: {why}. Theseus asks the hub for it again at a call a minute or more from now. \
             Until then use fs_read and fs_grep.",
            e.root.display()
        );
    }
    format!(
        "the language server {} is not there: {} ({why}). Theseus does not start it, and asks again at a call a minute \
         or more from now: start the service. Until then use fs_read and fs_grep.",
        e.name,
        e.address.display()
    )
}

/// The line every call of a hub's server that the hub refused gets.
fn refused(e: &Entry, why: &str) -> String {
    format!(
        "no language server for {}: the hub refused it: {why}. Theseus asks the hub for it again when the hub's \
         settings have changed, or when Theseus restarts. Until then use fs_read and fs_grep.",
        e.root.display()
    )
}

/// The line of a server this daemon never asks for ([`Server::refuse`]).
fn never(e: &Entry, why: &str) -> String {
    format!(
        "the language server {} is not used: {} ({why}). Theseus does not ask for it until it restarts. Until then use \
         fs_read and fs_grep.",
        e.name,
        e.address.display()
    )
}

/// A connection failure in words a person can act on.
fn said(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::NotFound => "no such socket".into(),
        std::io::ErrorKind::ConnectionRefused => "nothing answers on it".into(),
        _ => e.to_string(),
    }
}

/// The broker's own word against the entry's.
fn checked(
    entry: &Entry,
    root: &Path,
    c: Client,
    events: Events,
) -> Result<(Client, Events, Hello), String> {
    let hello = c.broker().ok_or("what answers there is not theseus-lspd")?;
    if canonical_best_effort(&hello.root) != root {
        return Err(format!(
            "it serves {}, not {}",
            hello.root.display(),
            root.display()
        ));
    }
    if let Some(want) = entry
        .settings_hash
        .as_ref()
        .filter(|w| **w != hello.settings_hash)
    {
        return Err(format!(
            "it was started with settings {}, and the entry accepts {want}",
            hello.settings_hash
        ));
    }
    Ok((c, events, hello))
}

/// The client's events, drained so its unbounded channel never grows: what matters of them the client keeps.
async fn drain(mut events: Events) {
    while let Some(e) = events.recv().await {
        if let Event::Closed { .. } = e {
            return;
        }
    }
}
