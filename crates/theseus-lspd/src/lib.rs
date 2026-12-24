//! The language-server broker (issue 143): one process for one language server and one project root, run by the
//! machine's service manager, holding the server warm behind a unix socket that speaks ordinary LSP.
//!
//! - [`config`]: the one file that says everything the server is started with.
//! - [`state`]: what each message does, with no socket and no process.
//! - [`watch`]: the root's files, watched for a server that does not watch them itself.
//! - [`packages`]: where a Python or TypeScript project's installed packages are (issue 154).
//! - [`view`]: the tree a server reads in place of its root, when another checkout's files are laid over it (issue 154).
//! - [`run`]: the server started, the socket opened once it has answered `initialize`, the loop, the stop.
//! - A server nobody asks is ended and started again small where its file says so ([`config::Rest`], issue 159): the socket and
//!   the client stay, what comes meanwhile waits its turn, and the client's documents are opened in the new one as they are.
//! - [`hub`]: `--hub`, a server for a workspace no configured service covers, started at its first question and
//!   stopped when it idles (issue 144).
//!
//! A missing socket means "not there": the file appears only when the server is up, and goes with it. The broker ends
//! when the server does, with an error, so its service manager starts the two again together. It holds no secret and
//! opens nothing but its socket, which only its own user may use.

pub mod config;
pub mod hub;
pub mod packages;
pub mod setup;
pub mod state;
pub mod view;
pub mod watch;

/// The broker's own version, which moves only when the broker changes.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

use std::collections::VecDeque;
use std::future::Future;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use theseus_lsp::broker::STATUS;
use theseus_lsp::client::Server;
use theseus_lsp::framing;
use theseus_lsp::jsonrpc::{self, Incoming};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use config::Config;
use state::{After, Out, State};

/// The largest message either side may send.
const MAX_MESSAGE: usize = 64 << 20;

/// How long a new connection has to send its first message: long past a loop busy with a flood, since one that says
/// nothing costs a descriptor and no more.
const FIRST_WITHIN: Duration = Duration::from_secs(10);

/// How long a connection the broker lets go of has to take its last messages.
const LAST_WORDS: Duration = Duration::from_secs(1);

/// How often an idle server is looked at, at most: a quarter of the time after which it rests.
const LOOK_EVERY: Duration = Duration::from_secs(20);

/// How long a server that answered `shutdown` has to end by itself. It has then done what it wanted done; what is left is giving
/// its memory back piece by piece, which takes rust-analyzer longer the more it holds, and which the system does at once.
const LEAVE_WITHIN: Duration = Duration::from_secs(1);

/// Starts the language server again, once it has rested.
pub type Again = Box<dyn FnMut() -> Result<Server> + Send>;

/// What the loop hears. A server's words carry which of the broker's servers it is, the first being 0: one that rests may
/// still say something after the next was started.
enum Heard {
    Server(u64, Value),
    ServerEnded(u64, String),
    /// A new connection's first message.
    Door(UnixStream, Value),
    Client(u64, Value),
    ClientGone(u64),
    Files(view::Changes),
}

/// Start the server `cfg` names and serve it until `stop` ends (`Ok`) or the server does (an error).
pub async fn run(cfg: Config, stop: impl Future<Output = ()>) -> Result<()> {
    let (cfg, seat) = seated(cfg).await?;
    let root = seat
        .view
        .as_ref()
        .map_or_else(|| cfg.root.clone(), |v| v.of(&cfg.root));
    let (command, env) = (cfg.command.clone(), cfg.env.clone());
    let started = Arc::new(std::sync::Mutex::new(None));
    let kept = started.clone();
    let mut again: Again = Box::new(move || {
        let (server, process) = theseus_lsp::spawn::spawn(&command, &root, &env, Stdio::inherit())
            .with_context(|| format!("starting {command:?}"))?;
        *kept
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(process.status);
        Ok(server)
    });
    let server = again()?;
    let r = serve_in(cfg, seat, server, Some(again), stop).await;
    let last = started
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    if let (true, Some(mut status)) = (r.is_err(), last) {
        // How it ended, when it did: the service manager's log is where an operator looks.
        let _ = tokio::time::timeout(Duration::from_secs(1), status.changed()).await;
        if let Some(s) = *status.borrow() {
            eprintln!("theseus-lspd: the language server ended: {s}");
        }
    }
    r
}

/// What a server reads, and what was found of its project's packages.
#[derive(Default)]
struct Seat {
    view: Option<view::View>,
    packages: Option<theseus_lsp::broker::Packages>,
}

/// `cfg` with what its project's packages add to the server's settings, under the file's own; and its view, when the
/// file asks for one or a worktree's `node_modules` are the main checkout's.
async fn seated(cfg: Config) -> Result<(Config, Seat)> {
    tokio::task::spawn_blocking(move || seat_of(cfg)).await?
}

fn seat_of(mut cfg: Config) -> Result<(Config, Seat)> {
    let Some(kind) = packages::kind_of(&cfg.languages) else {
        let view = match cfg.view {
            true => Some(view_of(&cfg, None)?),
            false => None,
        };
        let packages = None;
        return Ok((cfg, Seat { view, packages }));
    };
    let found = packages::find(kind, &cfg.root, cfg.view);
    let mut said = found.said;
    let view = match (cfg.view, &found.modules_from) {
        (false, None) => None,
        (asked, from) => match view_of(&cfg, from.as_deref()) {
            Ok(v) => Some(v),
            Err(e) if asked => return Err(e),
            Err(e) => {
                // Served without them: the server's word on packages is then no error of anyone's.
                said.found = theseus_lsp::broker::Found::None;
                said.say = format!(
                    "no node_modules in {}, and the main checkout's could not be used ({e:#})",
                    cfg.root.display()
                );
                None
            }
        },
    };
    if !said.say.is_empty() {
        eprintln!("theseus-lspd: {}: {}", cfg.name, said.say);
    }
    cfg.settings = packages::laid(found.settings, std::mem::take(&mut cfg.settings));
    let packages = Some(said);
    Ok((cfg, Seat { view, packages }))
}

fn view_of(cfg: &Config, modules: Option<&Path>) -> Result<view::View> {
    let dir = cfg
        .view_dir
        .as_ref()
        .context("no folder is known for a view")?;
    view::View::build(&packages::top_of(&cfg.root), dir, modules)
}

/// [`run`] on a server already started.
pub async fn serve(cfg: Config, server: Server, stop: impl Future<Output = ()>) -> Result<()> {
    serve_again(cfg, server, None, stop).await
}

/// [`serve`] with the way to start the server again, for one whose file has it rest.
pub async fn serve_again(
    cfg: Config,
    server: Server,
    again: Option<Again>,
    stop: impl Future<Output = ()>,
) -> Result<()> {
    let (cfg, seat) = seated(cfg).await?;
    serve_in(cfg, seat, server, again, stop).await
}

/// One language server the broker started, and the tasks that read and write it.
struct Life {
    n: u64,
    kill: Kill,
    writing: JoinHandle<()>,
    reading: JoinHandle<()>,
}

/// The way to kill a server, used when this drops unless its end was seen: a broker that stops while an old one has its grace, or
/// whose next one does not start, leaves none behind.
struct Kill(Option<theseus_lsp::client::Kill>);

impl Drop for Kill {
    fn drop(&mut self) {
        if let Some(k) = self.0.take() {
            k();
        }
    }
}

impl Life {
    /// `server`'s pipes read and written, and the way to it for the state.
    fn begin(
        n: u64,
        server: Server,
        names: Option<view::Names>,
        tx: &mpsc::Sender<Heard>,
    ) -> (Self, Out, Option<u32>) {
        let (to_server, from_state, unwritten) = Out::new();
        let life = Self {
            n,
            kill: Kill(server.kill),
            writing: tokio::spawn(write_out(server.writer, from_state, unwritten)),
            reading: tokio::spawn(read_server(n, server.reader, names, tx.clone())),
        };
        (life, to_server, server.pid)
    }

    /// Its end, once it was asked to stop (`asked`: its `shutdown`'s id) and nothing more will be sent to it: within `grace`, and
    /// within [`LEAVE_WITHIN`] of its answer to that, else it is killed. What others say meanwhile is `mid`'s; its own last words
    /// are read, so its last writes do not block it.
    async fn end(
        self,
        asked: i64,
        grace: Duration,
        heard: &mut mpsc::Receiver<Heard>,
        mid: &mut impl FnMut(Heard),
    ) {
        let Self {
            n,
            mut kill,
            writing,
            mut reading,
        } = self;
        let start = tokio::time::Instant::now();
        let last = start + grace;
        let mut answered = false;
        let mut by = last;
        let ended = loop {
            tokio::select! {
                _ = &mut reading => break true,
                () = tokio::time::sleep_until(by) => break false,
                h = heard.recv() => match h {
                    Some(Heard::Server(m, v)) if m == n => {
                        if v["id"] == json!(asked) && v.get("method").is_none() {
                            answered = true;
                            by = last.min(tokio::time::Instant::now() + LEAVE_WITHIN);
                        }
                    }
                    Some(Heard::ServerEnded(m, _)) if m == n => {}
                    Some(h) => mid(h),
                    None => break true,
                }
            }
        };
        writing.abort();
        match (ended, answered) {
            (true, _) => kill.0 = None,
            (false, true) => eprintln!(
                "theseus-lspd: the server said it was done and had not ended {} s later: killed",
                LEAVE_WITHIN.as_secs()
            ),
            (false, false) => eprintln!(
                "theseus-lspd: the server did not answer its shutdown in {} s: killed",
                start.elapsed().as_secs()
            ),
        }
    }
}

async fn serve_in(
    cfg: Config,
    seat: Seat,
    server: Server,
    again: Option<Again>,
    stop: impl Future<Output = ()>,
) -> Result<()> {
    let (tx, mut heard) = mpsc::channel::<Heard>(1024);
    let names = seat.view.as_ref().map(|v| v.names().clone());
    let (life, to_server, pid) = Life::begin(0, server, names.clone(), &tx);
    let mut lives = Lives {
        now: Some(life),
        again,
        names,
        tx: tx.clone(),
    };
    let mut state = State::new(cfg.clone(), pid, to_server).seated(seat.view, seat.packages);
    let mut clients = Clients::new(tx.clone());
    tokio::pin!(stop);
    let end = async {
        tokio::select! {
            r = handshake(&cfg, &mut state, 0, &mut heard, &mut clients) => r?,
            () = &mut stop => return Ok(()),
        }
        let socket = Socket::open(&cfg.socket)?;
        eprintln!(
            "theseus-lspd {}: {} serves {} at {}",
            env!("CARGO_PKG_VERSION"),
            cfg.name,
            cfg.root.display(),
            cfg.socket.display()
        );
        let _watch = watch::start(&cfg, state.viewed().as_deref(), state.folders(), tx.clone());
        tokio::select! {
            r = serving(&cfg, &mut state, &mut heard, &mut lives, &mut clients) => r,
            // Beside the loop, not in it: a connection is taken while the server is started again too.
            () = accepting(&socket, &tx) => Ok(()),
            () = &mut stop => Ok(()),
        }
    }
    .await;
    // The socket is gone by now: nothing new comes. The server gets its shutdown and exit, and its grace.
    if let Some(conn) = state.attached() {
        state.gone(conn);
    }
    let asked = state.stop();
    drop(state);
    if let Some(life) = lives.now.take() {
        life.end(asked, cfg.stop_grace, &mut heard, &mut |_| {})
            .await;
    }
    end
}

/// The connections: the one attached, and what was said while the server was started again.
struct Clients {
    tx: mpsc::Sender<Heard>,
    conns: u64,
    /// The attached client's reader and writer, ended when the broker lets the client go.
    attached: Option<(u64, JoinHandle<()>, JoinHandle<()>)>,
    /// What waits for the new server, in its order.
    later: VecDeque<Heard>,
}

impl Clients {
    fn new(tx: mpsc::Sender<Heard>) -> Self {
        Self {
            tx,
            conns: 0,
            attached: None,
            later: VecDeque::new(),
        }
    }

    /// A new connection and its first message.
    fn door(&mut self, state: &mut State, stream: UnixStream, first: Value) {
        self.conns += 1;
        let conn = self.conns;
        let (r, w) = stream.into_split();
        let (out, rx, waiting) = Out::new();
        let write = tokio::spawn(write_out(w, rx, waiting));
        match state.first(conn, first, out) {
            After::Keep => {
                let read = tokio::spawn(read_client(r, conn, self.tx.clone()));
                self.attached = Some((conn, read, write));
            }
            After::Close => let_go(write),
        }
    }

    /// A client the state let go of (its `exit`, its end, a full queue): its connection ends too, and what still waits for it.
    fn look(&mut self, state: &State) {
        let gone = |c: &mut (u64, JoinHandle<()>, JoinHandle<()>)| state.attached() != Some(c.0);
        if let Some((_, read, write)) = self.attached.take_if(gone) {
            read.abort();
            let_go(write);
        }
    }

    /// What is said while the server is started again. A question for the server waits for the new one. What the broker answers
    /// itself is answered now: how it is, and a new client, which takes the place of one that has gone. The new server is the
    /// old one's program with the old one's settings, so what that one said it can do holds for it.
    fn meanwhile(&mut self, state: &mut State, h: Heard) {
        match h {
            Heard::Door(stream, first) => self.door(state, stream, first),
            Heard::ClientGone(conn) => {
                state.gone(conn);
                self.look(state);
            }
            Heard::Client(conn, v) if state::asks_status(&v) => {
                state.client_says(conn, v);
            }
            h => self.later.push_back(h),
        }
    }
}

/// Each new connection, for its first message. It never ends.
async fn accepting(socket: &Socket, tx: &mpsc::Sender<Heard>) {
    loop {
        match socket.listener.accept().await {
            Ok((s, _)) => {
                tokio::spawn(door(s, tx.clone()));
            }
            Err(e) => {
                eprintln!("theseus-lspd: accepting a connection: {e}");
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }
}

/// The broker's server now, and what the next one is started with.
struct Lives {
    now: Option<Life>,
    again: Option<Again>,
    names: Option<view::Names>,
    tx: mpsc::Sender<Heard>,
}

impl Lives {
    /// End the server and start it again (issue 159). The old one is gone before the new one starts: the two together would
    /// pass the unit's memory limit. What a client says meanwhile is [`Clients::meanwhile`]'s; its questions wait until the new
    /// server has read the project, or its answers would be a part of it.
    async fn rest(
        &mut self,
        cfg: &Config,
        state: &mut State,
        heard: &mut mpsc::Receiver<Heard>,
        clients: &mut Clients,
    ) -> Result<()> {
        let (Some(old), Some(again)) = (self.now.take(), &mut self.again) else {
            bail!("there is no way to start the server again");
        };
        let start = tokio::time::Instant::now();
        let n = old.n + 1;
        let asked = state.stop();
        // Nothing more goes to it: its writer ends when what is queued is written.
        state.resting();
        let mut mid = |h| clients.meanwhile(state, h);
        old.end(asked, cfg.stop_grace, heard, &mut mid).await;
        let ended = start.elapsed();
        let (life, out, pid) = Life::begin(n, again()?, self.names.clone(), &self.tx);
        self.now = Some(life);
        state.rested(out, pid);
        handshake(cfg, state, n, heard, clients).await?;
        state.reopened();
        loaded(cfg, state, n, heard, clients).await?;
        if !state.is_ready() {
            state.not_read(format!(
                "the server was started again and has not read the project after {} s: ask again later",
                load_within(cfg).as_secs()
            ));
        }
        eprintln!(
            "theseus-lspd: {}: the old server gone after {:.1} s, the new one {} after {:.1} s",
            cfg.name,
            ended.as_secs_f64(),
            if state.is_ready() {
                "ready"
            } else {
                "still loading"
            },
            start.elapsed().as_secs_f64(),
        );
        Ok(())
    }

    fn n(&self) -> u64 {
        self.now.as_ref().map_or(0, |l| l.n)
    }
}

/// How long what was asked during a rest is held for the new server to read its project: longer than anyone waits for an answer.
fn load_within(cfg: &Config) -> Duration {
    cfg.start_timeout * 5
}

/// Until server `n` has read its project, or [`load_within`] has gone by.
async fn loaded(
    cfg: &Config,
    state: &mut State,
    n: u64,
    heard: &mut mpsc::Receiver<Heard>,
    clients: &mut Clients,
) -> Result<()> {
    let by = tokio::time::Instant::now() + load_within(cfg);
    while !state.is_ready() {
        match tokio::time::timeout_at(by, heard.recv()).await {
            Err(_) => break,
            Ok(None) => bail!("the server's output is gone"),
            Ok(Some(Heard::Server(m, v))) if m == n => state.server_says(v),
            Ok(Some(Heard::ServerEnded(m, why))) if m == n => {
                bail!("the language server ended: {why}")
            }
            Ok(Some(Heard::Server(..) | Heard::ServerEnded(..))) => {}
            Ok(Some(h)) => clients.meanwhile(state, h),
        }
    }
    Ok(())
}

/// `initialize`, and whatever the server says before it answers.
async fn handshake(
    cfg: &Config,
    state: &mut State,
    n: u64,
    heard: &mut mpsc::Receiver<Heard>,
    clients: &mut Clients,
) -> Result<()> {
    state.initialize();
    let answered = async {
        loop {
            match heard.recv().await {
                Some(Heard::Server(m, v)) if m == n => match jsonrpc::classify(v.clone()) {
                    Ok(Incoming::Response { id, outcome }) if id == json!(0) => {
                        return outcome
                            .map_err(|e| anyhow::anyhow!("the server refused initialize: {e:?}"))
                    }
                    _ => state.server_says(v),
                },
                Some(Heard::ServerEnded(m, why)) if m == n => {
                    bail!("the server ended before it answered initialize: {why}")
                }
                Some(Heard::Server(..) | Heard::ServerEnded(..)) => {}
                // A client, or a new connection, while the server is started again: after it.
                Some(h) => clients.meanwhile(state, h),
                None => bail!("the server's output is gone"),
            }
        }
    };
    let result = tokio::time::timeout(cfg.start_timeout, answered)
        .await
        .map_err(|_| {
            anyhow::anyhow!(
                "the server did not answer initialize within {} s",
                cfg.start_timeout.as_secs()
            )
        })??;
    state.answered(result);
    Ok(())
}

/// The loop once the socket is open. It never waits on a peer: everything it sends is queued.
async fn serving(
    cfg: &Config,
    state: &mut State,
    heard: &mut mpsc::Receiver<Heard>,
    lives: &mut Lives,
    clients: &mut Clients,
) -> Result<()> {
    // Looked at only where the file has it rest: nothing here runs on a timer otherwise.
    let rest = cfg.rest.clone().filter(|_| lives.again.is_some());
    let every = rest.as_ref().map_or(LOOK_EVERY, |r| {
        LOOK_EVERY.min(Duration::from_millis(r.idle_secs * 250))
    });
    let mut look = tokio::time::interval(every);
    look.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        // What waited while the server was started again comes first, in its order.
        let waited = clients.later.pop_front();
        let h = tokio::select! {
            biased;
            () = std::future::ready(()), if waited.is_some() => waited.context("checked above")?,
            h = heard.recv() => h.context("the server's output is gone")?,
            _ = look.tick(), if rest.is_some() => {
                if let Some(r) = &rest {
                    idle(cfg, r, state, heard, lives, clients).await?;
                }
                continue;
            }
        };
        match h {
            Heard::Server(n, v) if n == lives.n() => state.server_says(v),
            Heard::ServerEnded(n, why) if n == lives.n() => {
                bail!("the language server ended: {why}")
            }
            Heard::Server(..) | Heard::ServerEnded(..) => {}
            Heard::Files(changes) => state.files_changed(&changes),
            Heard::Door(stream, first) => clients.door(state, stream, first),
            Heard::Client(conn, v) => {
                if state.client_says(conn, v) == After::Close {
                    state.gone(conn);
                }
            }
            Heard::ClientGone(conn) => state.gone(conn),
        }
        clients.look(state);
        if state.server_stuck() {
            bail!(
                "the language server reads nothing: {} MB wait for it",
                state::SERVER_BACKLOG >> 20
            );
        }
    }
}

/// One look at an idle server (`Config::rest`): it rests, or is warmed again, or nothing.
async fn idle(
    cfg: &Config,
    rest: &config::Rest,
    state: &mut State,
    heard: &mut mpsc::Receiver<Heard>,
    lives: &mut Lives,
    clients: &mut Clients,
) -> Result<()> {
    let held = state.hello().memory_kib.unwrap_or(0) / 1024;
    let free = config::memory_mib(&rest.meminfo, "MemAvailable");
    let now = theseus_protocol::now_unix_ms();
    match state.look_idle(rest, now, held, free) {
        state::Look::Nothing => {}
        state::Look::Rest => {
            eprintln!(
                "theseus-lspd: {}: nobody asked for {} s and it holds {held} MiB, with {} MiB available here: started again small",
                cfg.name,
                rest.idle_secs,
                free.map_or_else(|| "?".into(), |f| f.to_string()),
            );
            lives.rest(cfg, state, heard, clients).await?;
        }
        state::Look::Warm => {
            eprintln!(
                "theseus-lspd: {}: there is room again: warmed by what it was last asked",
                cfg.name
            );
            state.warm();
        }
    }
    Ok(())
}

/// A connection that is over: its writer has [`LAST_WORDS`] for what is queued (a refusal, an answer), then ends, and the
/// socket and the queue with it, whether or not the peer reads.
fn let_go(mut write: JoinHandle<()>) {
    tokio::spawn(async move {
        if tokio::time::timeout(LAST_WORDS, &mut write).await.is_err() {
            write.abort();
        }
    });
}

/// A new connection: its first message, within [`FIRST_WITHIN`], from this user.
async fn door(mut stream: UnixStream, tx: mpsc::Sender<Heard>) {
    // SAFETY: getuid(2) takes nothing and cannot fail.
    let me = unsafe { libc::getuid() };
    if !stream.peer_cred().is_ok_and(|c| c.uid() == me) {
        return;
    }
    // Unbuffered, so nothing past the first message is read and lost here.
    let first = async {
        let mut one = BufReader::with_capacity(1, &mut stream);
        framing::read_message(&mut one, MAX_MESSAGE).await
    };
    let msg = match tokio::time::timeout(FIRST_WITHIN, first).await {
        Ok(Ok(Some(body))) => serde_json::from_slice(&body).ok(),
        Ok(Ok(None)) => return,
        _ => None,
    };
    let Some(msg) = msg else {
        let why = "no readable first message: this is an LSP socket, and initialize comes first";
        let e = jsonrpc::error_response(Value::Null, jsonrpc::code::INVALID_REQUEST, why);
        let _ = framing::write_message(&mut stream, e.to_string().as_bytes()).await;
        return;
    };
    let _ = tx.send(Heard::Door(stream, msg)).await;
}

async fn read_client(r: impl AsyncRead + Unpin, conn: u64, tx: mpsc::Sender<Heard>) {
    let mut r = BufReader::with_capacity(64 * 1024, r);
    while let Ok(Some(body)) = framing::read_message(&mut r, MAX_MESSAGE).await {
        if let Ok(v) = serde_json::from_slice(&body) {
            if tx.send(Heard::Client(conn, v)).await.is_err() {
                return;
            }
        }
    }
    let _ = tx.send(Heard::ClientGone(conn)).await;
}

/// What is queued for a peer, written as fast as it reads.
async fn write_out(
    mut w: impl AsyncWrite + Unpin,
    mut rx: mpsc::UnboundedReceiver<String>,
    waiting: Arc<AtomicUsize>,
) {
    while let Some(m) = rx.recv().await {
        if framing::write_message(&mut w, m.as_bytes()).await.is_err() {
            break;
        }
        waiting.fetch_sub(m.len(), Ordering::SeqCst);
    }
    let _ = w.shutdown().await;
}

/// The server's output, read as fast as it comes: nothing a client does can stall it. With a view, its paths are turned
/// into the root's here (`names`), so nothing past this knows of it.
async fn read_server(
    n: u64,
    r: Box<dyn AsyncRead + Send + Unpin>,
    names: Option<view::Names>,
    tx: mpsc::Sender<Heard>,
) {
    let mut r = BufReader::with_capacity(64 * 1024, r);
    let why = loop {
        match framing::read_message(&mut r, MAX_MESSAGE).await {
            Ok(Some(body)) => match serde_json::from_slice(&match &names {
                Some(names) => names.ours(body),
                None => body,
            }) {
                Ok(v) => {
                    if tx.send(Heard::Server(n, v)).await.is_err() {
                        return;
                    }
                }
                Err(e) => eprintln!("theseus-lspd: a message from the server is not JSON: {e}"),
            },
            Ok(None) => break "it closed its output".to_string(),
            Err(e) => break e.to_string(),
        }
    };
    let _ = tx.send(Heard::ServerEnded(n, why)).await;
}

/// The socket's file, removed when this drops if it is still this broker's.
pub(crate) struct Socket {
    pub(crate) listener: UnixListener,
    path: PathBuf,
    inode: Option<u64>,
}

impl Socket {
    /// Open `path`, mode 0600, in a directory only this user may enter (made if it is not there). A socket another
    /// broker answers on is an error; one nobody answers on is a dead broker's, and goes.
    pub(crate) fn open(path: &Path) -> Result<Self> {
        let dir = path.parent().context("the socket has no directory")?;
        if !dir.is_dir() {
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(dir)
                .with_context(|| dir.display().to_string())?;
        }
        if std::os::unix::net::UnixStream::connect(path).is_ok() {
            bail!("another broker serves {}", path.display());
        }
        if let Err(e) = std::fs::remove_file(path) {
            if e.kind() != std::io::ErrorKind::NotFound {
                return Err(e).with_context(|| path.display().to_string());
            }
        }
        // Made under a name of its own and closed to others before it takes the one clients look for.
        let made = path.with_extension(format!("sock.{}", std::process::id()));
        let _ = std::fs::remove_file(&made);
        let listener = UnixListener::bind(&made).with_context(|| made.display().to_string())?;
        std::fs::set_permissions(&made, std::fs::Permissions::from_mode(0o600))
            .and_then(|()| std::fs::rename(&made, path))
            .with_context(|| path.display().to_string())?;
        Ok(Self {
            listener,
            path: path.to_path_buf(),
            inode: std::fs::metadata(path).ok().map(|m| m.ino()),
        })
    }

    /// The socket at `path` as the program before this one in the same process handed it over, already listening at `fd`.
    pub(crate) fn handed(path: &Path, fd: std::os::fd::RawFd) -> Result<Self> {
        use std::os::fd::FromRawFd;
        // SAFETY: a plain question of a number: whether it is an open file of this process.
        if fd <= 2 || unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } == -1 {
            bail!("no socket was handed over at {fd}");
        }
        // SAFETY: open, and this program's alone: the one before it left it for this.
        let l = unsafe { std::os::unix::net::UnixListener::from_raw_fd(fd) };
        let at = l
            .local_addr()
            .context("what was handed over is no socket")?;
        l.set_nonblocking(true)?;
        eprintln!("theseus-lspd: listening on, as {at:?}");
        Ok(Self {
            listener: UnixListener::from_std(l)?,
            path: path.to_path_buf(),
            inode: std::fs::metadata(path).ok().map(|m| m.ino()),
        })
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        let now = std::fs::metadata(&self.path).ok().map(|m| m.ino());
        if now.is_some() && now == self.inode {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Ask the broker at `socket` how it is (`theseus-lspd --status`): it answers beside its one client.
pub async fn status(socket: &Path) -> Result<Value> {
    let ask = async {
        let mut s = UnixStream::connect(socket).await.with_context(|| {
            format!(
                "nothing answers at {}: is the service up?",
                socket.display()
            )
        })?;
        let q = jsonrpc::request(1, STATUS, Value::Null);
        framing::write_message(&mut s, q.to_string().as_bytes()).await?;
        let body = framing::read_message(&mut BufReader::new(s), MAX_MESSAGE)
            .await?
            .context("the broker closed the connection")?;
        let v: Value = serde_json::from_slice(&body)?;
        match v.get("result") {
            Some(r) => Ok(r.clone()),
            None => bail!("the broker answered {v}"),
        }
    };
    tokio::time::timeout(Duration::from_secs(5), ask)
        .await
        .map_err(|_| anyhow::anyhow!("the broker did not answer within 5 s"))?
}
