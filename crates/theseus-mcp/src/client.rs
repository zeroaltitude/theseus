//! The MCP client (step 36a): one connection to one server.
//!
//! **Revisions.** 2026-07-28, which has no handshake and no session, with a
//! server that knows it, and the handshake's four revisions with any other:
//! found out at the start ([`era`]). What is said of `initialize`, a session,
//! the server's own stream and resuming below is theirs alone.
//!
//! **Transports.**
//! - *stdio*: a server process ([`stdio_command`], then
//!   [`Transport::Stdio`]); one JSON message per line on its stdin and
//!   stdout. Its stderr is drained into a capped log and a short tail that
//!   names a crash. Closing it closes its stdin and sends SIGTERM to its
//!   process group, without waiting (a shutdown never waits).
//! - *pipes*: the same framing over any pair of pipes: the fake in this
//!   process, in tests.
//! - *streamable HTTP*: one message per POST, answered as JSON or as a
//!   stream of server-sent events. The session id the server gives at
//!   `initialize` rides on every later request, with the negotiated
//!   revision (`MCP-Protocol-Version`). A 404 for that session makes a new
//!   `initialize`, once, then the request goes again ([`Event::Reinitialized`]).
//!   A stream that ends before its answer is resumed with a GET and
//!   `Last-Event-ID` when it gave an event id (resumable streams, and
//!   2025-11-25's servers that close a stream on purpose). The server's own
//!   stream (a GET) carries what it sends unasked, such as `list_changed`.
//!   Its connections are kept and used again (one, over HTTP/2), a silent one
//!   with a stream open is asked for a sign of life, and none is used longer
//!   than [`CONNECTION_LIFE`].
//!
//! **Calls.** Each request waits for its answer up to a timeout. A call
//! that times out, or whose future is dropped (a cancel, or a `/stop`
//! aborting its task), sends `notifications/cancelled` and forgets the
//! request; a late answer is dropped. `initialize` is never cancelled, and a
//! stateless server over HTTP is told by the closed stream alone. A
//! call whose connection ends gets [`Error::Closed`], whose outcome is
//! unknown. The server's own requests are answered at once: `ping`, and
//! "method not found" for anything else, since v1 declares no sampling,
//! elicitation, or roots, unless the core gave this one connection a
//! [`Serve`] (theseus-pw1q.14: an extension's `hands.*`): its methods are
//! answered by it, at most [`SERVED_AT_ONCE`] at a time, declared under
//! `capabilities.experimental` at `initialize`.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use reqwest::header::{ACCEPT, CONTENT_TYPE};
use serde_json::{json, Value};
use tokio::io::{
    AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt,
};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::AbortHandle;
use tokio_util::sync::CancellationToken;

use crate::jsonrpc::{self, Incoming, RpcError};
use crate::sse;
use crate::stateless;
use crate::types::{
    CallToolResult, GetPromptResult, Implementation, InitializeResult, Prompt, ServerCapabilities,
    Tool,
};

mod era;

/// The handshake's first request.
const INITIALIZE: &str = "initialize";

/// The longest a connection to a remote server is used for a new request.
pub const CONNECTION_LIFE: Duration = Duration::from_secs(4 * 3600);

/// How a client behaves. The defaults are the design's (§2.1).
#[derive(Debug, Clone)]
pub struct Options {
    /// Who the client says it is in `initialize`.
    pub client_info: Implementation,
    /// The longest wait for `initialize`, a list's page, a prompt, or a ping.
    pub request_timeout: Duration,
    /// The longest wait for a tool call that names none: 110 s, under the
    /// core's 120 s in-process deadline.
    pub call_timeout: Duration,
    /// A list of more pages than this is refused: a server that pages
    /// forever.
    pub max_pages: usize,
    /// A message (a line, a JSON body, an event) larger than this is
    /// refused.
    pub max_message_bytes: usize,
    /// The server's own requests this connection answers besides `ping`:
    /// none unless the core offers this one server a channel.
    pub serve: Option<Served>,
    /// The server is known to speak only the handshake's revisions, so it is
    /// not asked first ([`era`]).
    pub handshake: bool,
}

/// How many of the server's own requests a [`Serve`] answers at once; one
/// more is refused at once, never queued.
pub const SERVED_AT_ONCE: usize = 8;

/// The requests a core answers for one server it starts (theseus-pw1q.14):
/// a channel no other process holds, since it is that server's own pipe.
pub trait Serve: Send + Sync + 'static {
    /// The methods it answers, declared at `initialize`.
    fn methods(&self) -> &'static [&'static str];
    /// The answer to one request: its result, or a JSON-RPC error's code and
    /// message.
    fn answer(
        &self,
        method: String,
        params: Value,
    ) -> futures_util::future::BoxFuture<'static, Result<Value, (i64, String)>>;
}

/// A [`Serve`], as [`Options`] carries it.
#[derive(Clone)]
pub struct Served(pub Arc<dyn Serve>);

impl std::fmt::Debug for Served {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Served").field(&self.0.methods()).finish()
    }
}

impl Default for Options {
    fn default() -> Self {
        Self {
            client_info: Implementation::new("theseus", env!("CARGO_PKG_VERSION")),
            request_timeout: Duration::from_secs(30),
            call_timeout: Duration::from_secs(110),
            max_pages: 100,
            max_message_bytes: 16 << 20,
            serve: None,
            handshake: false,
        }
    }
}

/// How to reach a server.
pub enum Transport {
    Stdio(StdioServer),
    /// Newline-delimited JSON over any pipes: a server in this process.
    Pipes {
        reader: Box<dyn AsyncRead + Send + Unpin>,
        writer: Box<dyn AsyncWrite + Send + Unpin>,
    },
    Http(HttpTarget),
}

impl Transport {
    pub fn pipes(
        reader: impl AsyncRead + Send + Unpin + 'static,
        writer: impl AsyncWrite + Send + Unpin + 'static,
    ) -> Self {
        Transport::Pipes {
            reader: Box::new(reader),
            writer: Box::new(writer),
        }
    }
}

/// A server process, started with its stdin, stdout, and stderr piped
/// ([`stdio_command`]).
pub struct StdioServer {
    pub child: tokio::process::Child,
    /// Where its stderr goes, up to a cap; without one, only a short tail
    /// is kept, to name a crash.
    pub stderr_log: Option<StderrLog>,
}

#[derive(Debug, Clone)]
pub struct StderrLog {
    pub path: PathBuf,
    pub cap_bytes: u64,
}

/// A server's command, ready to spawn: stdin, stdout, and stderr piped, and
/// in a process group of its own, so a stop reaches the children it starts
/// (`npx` starts node). `kill_on_drop` stays off: a stop sends SIGTERM to
/// the group, and does not wait. A board adds the environment and the
/// working directory, and spawns it through its registry.
pub fn stdio_command(argv: &[String]) -> Option<tokio::process::Command> {
    let (program, args) = argv.split_first()?;
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .process_group(0);
    Some(cmd)
}

/// Where a server that signs in (issue 55) gets its token: asked before each
/// request, so a token about to run out is renewed first, and told when the
/// server refused one with 401, so it is renewed once and the request goes
/// again. Its values are never logged or shown.
pub trait TokenSource: Send + Sync + 'static {
    /// The token to send now; None when there is none (not signed in).
    fn token(&self) -> futures_util::future::BoxFuture<'_, Option<String>>;
    /// The server refused `sent` with 401: true when a new token is ready to
    /// try once more.
    fn refused<'a>(&'a self, sent: &'a str) -> futures_util::future::BoxFuture<'a, bool>;
}

/// A remote server, over streamable HTTP.
#[derive(Clone)]
pub struct HttpTarget {
    pub url: String,
    /// Sent as `Authorization: Bearer …`; never logged, never shown.
    pub bearer: Option<String>,
    /// A server that signs in: its token, in place of `bearer`. Such a
    /// connection follows no redirect, so its token goes to this `url` alone.
    pub token: Option<Arc<dyn TokenSource>>,
    /// The daemon's network rule, which a connection with a `token` must
    /// have: its address is checked at connect, every new connection
    /// resolves through the rule's checking resolver and connects to the very
    /// answer it checked, and no proxy resolves past it. A server with a
    /// fixed `bearer` or none keeps the client it always had.
    pub rule: Option<crate::oauth::Rule>,
    /// A connect that takes longer fails (on some hosts a connect to a
    /// loopback port nothing listens on hangs instead of being refused).
    pub connect_timeout: Duration,
    /// Open the server's own stream after `initialize`, for what it sends
    /// unasked.
    pub server_stream: bool,
    /// How long a connection is used for new requests.
    pub life: Duration,
}

impl HttpTarget {
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            bearer: None,
            token: None,
            rule: None,
            connect_timeout: Duration::from_secs(10),
            server_stream: true,
            life: CONNECTION_LIFE,
        }
    }
}

impl std::fmt::Debug for HttpTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpTarget")
            .field("url", &self.url)
            .field("bearer", &self.bearer.as_ref().map(|_| "(set)"))
            .field("token", &self.token.as_ref().map(|_| "(a sign-in)"))
            .field("rule", &self.rule.as_ref().map(|_| "(the daemon's)"))
            .field("connect_timeout", &self.connect_timeout)
            .field("server_stream", &self.server_stream)
            .finish()
    }
}

/// What the server said about itself, when it was last asked.
#[derive(Debug, Clone, PartialEq)]
pub struct ServerInfo {
    /// The negotiated revision.
    pub protocol_version: String,
    pub server: Implementation,
    pub capabilities: ServerCapabilities,
    pub instructions: Option<String>,
}

/// What the server sent unasked, and what became of the connection.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// List the tools again: they apply from the next turn (36b). The server
    /// said so, or what it said of its list no longer holds ([`era`]).
    ToolListChanged,
    PromptListChanged,
    ResourceListChanged,
    Progress {
        token: Value,
        progress: f64,
        total: Option<f64>,
        message: Option<String>,
    },
    /// `notifications/message`.
    Log {
        level: String,
        logger: Option<String>,
        data: Value,
    },
    /// Any other notification, as sent.
    Notification {
        method: String,
        params: Value,
    },
    /// HTTP: the server forgot the session (404), or speaks another revision
    /// now, so the connection was begun again. The server may have changed:
    /// list again.
    Reinitialized,
    /// The connection ended: a stdio server's stdout closed (it exited or
    /// crashed), or the client was closed. Every waiting call failed with
    /// this reason.
    Closed {
        reason: String,
    },
}

impl Event {
    fn from_notification(method: String, params: Value) -> Self {
        let s = |k: &str| params.get(k).and_then(Value::as_str).map(String::from);
        match method.as_str() {
            "notifications/tools/list_changed" => Event::ToolListChanged,
            "notifications/prompts/list_changed" => Event::PromptListChanged,
            "notifications/resources/list_changed" => Event::ResourceListChanged,
            "notifications/progress" => Event::Progress {
                token: params.get("progressToken").cloned().unwrap_or(Value::Null),
                progress: params
                    .get("progress")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0),
                total: params.get("total").and_then(Value::as_f64),
                message: s("message"),
            },
            "notifications/message" => Event::Log {
                level: s("level").unwrap_or_else(|| "info".into()),
                logger: s("logger"),
                data: params.get("data").cloned().unwrap_or(Value::Null),
            },
            _ => Event::Notification { method, params },
        }
    }
}

/// The server's notifications and the connection's end, in order.
pub type Events = mpsc::UnboundedReceiver<Event>;

#[derive(Debug, Clone, thiserror::Error)]
pub enum Error {
    /// Nothing was sent: the server could not be reached. Safe to retry.
    #[error("the server is unreachable: {0}")]
    Unreachable(String),
    /// No answer in time. The request was cancelled; whether it ran is
    /// unknown.
    #[error("{method} got no answer within {after:?}, and was cancelled")]
    Timeout { method: String, after: Duration },
    /// The connection ended while the call waited; whether it ran is
    /// unknown.
    #[error("the connection to the server closed: {0}")]
    Closed(String),
    /// The server answered with a JSON-RPC error.
    #[error("the server answered error {code}: {message}")]
    Rpc {
        code: i64,
        message: String,
        data: Value,
    },
    #[error("the server answered protocol revision {answered:?}, which this client does not speak (it offered {offered})")]
    UnsupportedVersion { offered: String, answered: String },
    /// `challenge`: a 401's `WWW-Authenticate`, which says where a server
    /// that wants a sign-in has its metadata (issue 55); never printed.
    #[error("HTTP {status}: {body}")]
    Http {
        status: u16,
        body: String,
        challenge: Option<WwwAuthenticate>,
    },
    #[error("the server broke the protocol: {0}")]
    Protocol(String),
    /// HTTP: the server ended the session the request carried (inside the
    /// client, where it makes a new `initialize`).
    #[error("the server ended MCP session {0:?}")]
    SessionExpired(String),
}

/// A 401's `WWW-Authenticate`, as the server sent it. A server may put
/// anything in it (the very token it was sent), so it is never printed.
#[derive(Clone, PartialEq, Eq)]
pub struct WwwAuthenticate(String);

impl WwwAuthenticate {
    pub fn new(header: impl Into<String>) -> Self {
        Self(header.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for WwwAuthenticate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("WwwAuthenticate(<a server's words>)")
    }
}

/// The words a signed-in server's refusal is reduced to, in place of its own.
const NOT_REPEATED: &str = "(the words of a server that signs in are not repeated)";

impl Error {
    /// A signed-in server's error, reduced to what the client knows without
    /// the server's words (issue 55): its kind, a status, a JSON-RPC code, a
    /// standard OAuth code. A server may echo the token it was sent anywhere
    /// it writes, so nothing it wrote is kept.
    fn reduced(self) -> Self {
        match self {
            Error::Rpc { code, .. } => Error::Rpc {
                code,
                message: NOT_REPEATED.into(),
                data: Value::Null,
            },
            Error::UnsupportedVersion { offered, .. } => Error::UnsupportedVersion {
                offered,
                answered: NOT_REPEATED.into(),
            },
            // Its body is already its standard code alone (`post`).
            Error::Http { status, body, .. } => Error::Http {
                status,
                body,
                challenge: None,
            },
            Error::Protocol(_) => {
                Error::Protocol(format!("an answer it could not read {NOT_REPEATED}"))
            }
            Error::Closed(_) => Error::Closed("the connection ended".into()),
            Error::SessionExpired(_) => Error::SessionExpired(String::new()),
            e @ (Error::Unreachable(_) | Error::Timeout { .. }) => e,
        }
    }

    /// Whether the request may have run at the server: after a timeout, or
    /// a connection lost while it waited. A non-repeatable call that ends
    /// this way is `outcome_unknown`, and nothing runs it again.
    pub fn outcome_unknown(&self) -> bool {
        matches!(self, Error::Timeout { .. } | Error::Closed(_))
    }
}

impl From<RpcError> for Error {
    fn from(e: RpcError) -> Self {
        Error::Rpc {
            code: e.code,
            message: e.message,
            data: e.data,
        }
    }
}

/// A tool call's own settings.
#[derive(Debug, Clone, Default)]
pub struct CallOptions {
    /// Instead of [`Options::call_timeout`].
    pub timeout: Option<Duration>,
    /// Asks the server for `notifications/progress` under this token.
    pub progress_token: Option<Value>,
}

/// A connection to one server. Clones share it; the last one dropped
/// closes it.
#[derive(Clone)]
pub struct Client {
    inner: Arc<Inner>,
}

struct Inner {
    shared: Arc<Shared>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.shared.shut("the client was dropped");
    }
}

impl Client {
    /// Connect, and find out what the server speaks ([`era`]): 2026-07-28, or
    /// the handshake, `initialize` (the revision is negotiated; the client
    /// declares no capabilities), then `notifications/initialized`. A server
    /// that answers a revision this client does not speak is refused, and its
    /// connection closed.
    pub async fn connect(transport: Transport, opts: Options) -> Result<(Client, Events), Error> {
        let (events, rx) = mpsc::unbounded_channel();
        let shared = match transport {
            Transport::Stdio(s) => start_stdio(s, opts, events)?,
            Transport::Pipes { reader, writer } => start_pipes(reader, writer, None, opts, events),
            Transport::Http(t) => {
                Arc::new(Shared::new(opts, events, None, Some(Http::new(t)?), None))
            }
        };
        let client = Client {
            inner: Arc::new(Inner {
                shared: shared.clone(),
            }),
        };
        begin(&shared, shared.opts.handshake)
            .await
            .map_err(|e| shared.guard(e))?;
        Ok((client, rx))
    }

    fn shared(&self) -> &Arc<Shared> {
        &self.inner.shared
    }

    /// What the server said when it was last asked.
    pub fn server_info(&self) -> Arc<ServerInfo> {
        self.shared()
            .server
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .expect("connect sets the server's info before it returns")
    }

    /// A stdio server's process id (and process group).
    pub fn pid(&self) -> Option<u32> {
        self.shared().process.as_ref().map(|p| p.pid)
    }

    /// HTTP: the session the server gave.
    pub fn session_id(&self) -> Option<String> {
        self.shared().http.as_ref().and_then(Http::session)
    }

    /// Why the connection closed, once it has.
    pub fn closed(&self) -> Option<String> {
        self.shared().lock().closed.clone()
    }

    /// Requests waiting for their answers.
    pub fn in_flight(&self) -> usize {
        self.shared().lock().pending.len()
    }

    /// Every tool, over every page. A malformed entry is skipped, and
    /// logged.
    pub async fn list_tools(&self) -> Result<Vec<Tool>, Error> {
        let raw = self.list_all("tools/list", "tools").await?;
        let shared = self.shared();
        let mut tools: Vec<Tool> = parse_each(raw, "tool", shared.signed());
        if shared.stateless() && shared.http.is_some() {
            let mut of = HashMap::new();
            tools.retain(|t| match stateless::param_headers(&t.input_schema) {
                Ok(h) => {
                    of.insert(t.name.clone(), h);
                    true
                }
                Err(why) => {
                    let tool = match shared.signed() {
                        true => "(its name is not repeated)",
                        false => t.name.as_str(),
                    };
                    tracing::warn!(
                        tool,
                        why,
                        "mcp: a tool whose definition breaks the protocol, left out"
                    );
                    false
                }
            });
            of.retain(|_, h| !h.is_empty());
            shared.lists().param_headers = of;
        }
        Ok(tools)
    }

    /// Every prompt, over every page.
    pub async fn list_prompts(&self) -> Result<Vec<Prompt>, Error> {
        let raw = self.list_all("prompts/list", "prompts").await?;
        Ok(parse_each(raw, "prompt", self.shared().signed()))
    }

    pub async fn call_tool(&self, name: &str, arguments: Value) -> Result<CallToolResult, Error> {
        self.call_tool_with(name, arguments, &CallOptions::default())
            .await
    }

    pub async fn call_tool_with(
        &self,
        name: &str,
        arguments: Value,
        call: &CallOptions,
    ) -> Result<CallToolResult, Error> {
        let shared = self.shared();
        let mut params = json!({ "name": name });
        if !arguments.is_null() {
            params["arguments"] = arguments;
        }
        if let Some(t) = &call.progress_token {
            params["_meta"] = json!({ "progressToken": t });
        }
        let timeout = call.timeout.unwrap_or(shared.opts.call_timeout);
        let mut answer = request(shared, "tools/call", params.clone(), timeout).await;
        let refused = |e: &Error| matches!(e, Error::Rpc { code, .. } if *code == stateless::code::HEADER_MISMATCH);
        if answer.as_ref().is_err_and(refused) {
            // Not run: the headers its definition asks for are others now.
            self.list_tools().await?;
            shared.event(Event::ToolListChanged);
            answer = request(shared, "tools/call", params, timeout).await;
        }
        shared.tools_may_have_changed();
        let v = answer?;
        serde_json::from_value(v).map_err(|e| {
            shared.guard(Error::Protocol(format!(
                "an unreadable tools/call answer: {e}"
            )))
        })
    }

    pub async fn get_prompt(
        &self,
        name: &str,
        arguments: &BTreeMap<String, String>,
    ) -> Result<GetPromptResult, Error> {
        let shared = self.shared();
        let mut params = json!({ "name": name });
        if !arguments.is_empty() {
            params["arguments"] = json!(arguments);
        }
        let v = request(shared, "prompts/get", params, shared.opts.request_timeout).await?;
        serde_json::from_value(v).map_err(|e| {
            shared.guard(Error::Protocol(format!(
                "an unreadable prompts/get answer: {e}"
            )))
        })
    }

    /// The round trip of one `ping`, or of what a stateless server has in its
    /// place.
    pub async fn ping(&self) -> Result<Duration, Error> {
        let shared = self.shared();
        let start = Instant::now();
        let method = match shared.stateless() {
            true => stateless::DISCOVER,
            false => "ping",
        };
        request(shared, method, Value::Null, shared.opts.request_timeout).await?;
        Ok(start.elapsed())
    }

    /// Any request, answered with its raw result.
    pub async fn request(&self, method: &str, params: Value) -> Result<Value, Error> {
        let shared = self.shared();
        request(shared, method, params, shared.opts.request_timeout).await
    }

    /// Send SIGTERM to a stdio server's process group, and do not wait.
    pub fn terminate(&self) {
        if let Some(p) = &self.shared().process {
            p.signal(libc::SIGTERM);
        }
    }

    /// Send SIGKILL to a stdio server's process group.
    pub fn kill(&self) {
        if let Some(p) = &self.shared().process {
            p.signal(libc::SIGKILL);
        }
    }

    /// End the connection: an HTTP session is ended with a DELETE (5 s at
    /// most); a stdio server's stdin closes and its group gets SIGTERM.
    /// Every waiting call fails.
    pub async fn close(self) {
        let shared = self.shared().clone();
        if shared.http.is_some() {
            delete_session(&shared).await;
        }
        shared.shut("closed by the client");
    }

    async fn list_all(&self, method: &str, key: &str) -> Result<Vec<Value>, Error> {
        let shared = self.shared();
        let mut items = Vec::new();
        let mut cursor: Option<String> = None;
        let mut seen = HashSet::new();
        let mut holds_ms = u64::MAX;
        for _ in 0..shared.opts.max_pages.max(1) {
            let params = match &cursor {
                Some(c) => json!({ "cursor": c }),
                None => Value::Null,
            };
            let mut page = request(shared, method, params, shared.opts.request_timeout).await?;
            match page.get_mut(key) {
                Some(Value::Array(a)) => items.append(a),
                None | Some(Value::Null) => {}
                Some(_) => return Err(Error::Protocol(format!("{method}: `{key}` is not a list"))),
            }
            holds_ms = holds_ms.min(page["ttlMs"].as_u64().unwrap_or(0));
            match page.get("nextCursor").and_then(Value::as_str) {
                // An empty cursor is one too, once, for a stateless server.
                Some(c) if !c.is_empty() || (shared.stateless() && !seen.contains(c)) => {
                    if !seen.insert(c.to_string()) {
                        return Err(Error::Protocol(format!(
                            "{method}: the server gave the same cursor twice"
                        )));
                    }
                    cursor = Some(c.to_string());
                }
                _ => {
                    if method == "tools/list" {
                        let holds = Duration::from_millis(holds_ms);
                        shared.lists().tools_until = (shared.stateless() && holds_ms > 0)
                            .then(|| tokio::time::Instant::now().checked_add(holds))
                            .flatten();
                    }
                    return Ok(items);
                }
            }
        }
        Err(Error::Protocol(format!(
            "{method}: more than {} pages",
            shared.opts.max_pages
        )))
    }
}

/// Each entry that reads; a malformed one is skipped and logged, without the
/// reader's words for a signed-in server (they can quote the entry).
fn parse_each<T: serde::de::DeserializeOwned>(raw: Vec<Value>, what: &str, quiet: bool) -> Vec<T> {
    raw.into_iter()
        .filter_map(|v| match serde_json::from_value(v) {
            Ok(t) => Some(t),
            Err(_) if quiet => {
                tracing::warn!("mcp: a malformed {what} in the server's list, skipped");
                None
            }
            Err(e) => {
                tracing::warn!(error = %e, "mcp: a malformed {what} in the server's list, skipped");
                None
            }
        })
        .collect()
}

/// What every task of one connection shares.
struct Shared {
    opts: Options,
    state: Mutex<State>,
    events: mpsc::UnboundedSender<Event>,
    /// stdio and pipes: the lines for the writer task.
    pipe: Option<mpsc::UnboundedSender<String>>,
    http: Option<Http>,
    /// Cancelled once the connection ends: every task stops.
    stop: CancellationToken,
    next_id: AtomicI64,
    server: RwLock<Option<Arc<ServerInfo>>>,
    /// It speaks the revision with no handshake ([`era`]).
    stateless: AtomicBool,
    lists: Mutex<era::Lists>,
    process: Option<Proc>,
}

#[derive(Default)]
struct State {
    pending: HashMap<i64, Waiter>,
    closed: Option<String>,
    /// The server's own requests a [`Serve`] is answering now.
    serving: usize,
}

struct Waiter {
    tx: oneshot::Sender<Result<Value, Error>>,
    /// HTTP: the request carrying the call, stopped when the call is.
    task: Option<AbortHandle>,
}

impl Shared {
    fn new(
        opts: Options,
        events: mpsc::UnboundedSender<Event>,
        pipe: Option<mpsc::UnboundedSender<String>>,
        http: Option<Http>,
        process: Option<Proc>,
    ) -> Self {
        Self {
            opts,
            state: Mutex::new(State::default()),
            events,
            pipe,
            http,
            stop: CancellationToken::new(),
            next_id: AtomicI64::new(1),
            server: RwLock::new(None),
            stateless: AtomicBool::new(false),
            lists: Mutex::default(),
            process,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_pending(&self, id: i64) -> bool {
        self.lock().pending.contains_key(&id)
    }

    /// A connection to a server that signs in (issue 55).
    fn signed(&self) -> bool {
        self.http.as_ref().is_some_and(|h| h.token.is_some())
    }

    /// `e` as it may leave the client: a signed-in server's reduced to what
    /// the client knows without the server's words ([`Error::reduced`]).
    fn guard(&self, e: Error) -> Error {
        match self.signed() {
            true => e.reduced(),
            false => e,
        }
    }

    fn fail(&self, id: i64, e: Error) {
        let waiter = self.lock().pending.remove(&id);
        if let Some(w) = waiter {
            let _ = w.tx.send(Err(e));
        }
    }

    fn event(&self, e: Event) {
        let _ = self.events.send(e);
    }

    /// Send one message. `carries` names the request it is, whose waiter
    /// fails if it cannot be sent.
    fn send(self: &Arc<Self>, msg: Value, carries: Option<i64>) {
        if let Some(pipe) = &self.pipe {
            let line = self.dressed(&msg).unwrap_or(msg).to_string();
            if pipe.send(line).is_err() {
                if let Some(id) = carries {
                    let why = self.lock().closed.clone();
                    self.fail(
                        id,
                        Error::Closed(why.unwrap_or_else(|| "the connection closed".into())),
                    );
                }
            }
            return;
        }
        if self.http.is_none() {
            return;
        }
        // A call dropped outside a runtime cannot send its cancel; there is
        // nothing left to send it on.
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            if let Some(id) = carries {
                self.fail(id, Error::Closed("no runtime to send on".into()));
            }
            return;
        };
        let me = self.clone();
        let task = rt.spawn(async move { exchange(me, msg, carries).await });
        if let Some(id) = carries {
            if let Some(w) = self.lock().pending.get_mut(&id) {
                w.task = Some(task.abort_handle());
            }
        }
    }

    /// Route one message from the server.
    fn dispatch(self: &Arc<Self>, v: Value) {
        for m in jsonrpc::classify(v) {
            match m {
                Ok(Incoming::Response { id, outcome }) => {
                    let waiter =
                        jsonrpc::id_number(&id).and_then(|n| self.lock().pending.remove(&n));
                    match waiter {
                        Some(w) => {
                            let _ = w.tx.send(outcome.map_err(Error::from));
                        }
                        None => self.dropped(&id),
                    }
                }
                Ok(Incoming::Notification { method, .. }) if method == era::ACKNOWLEDGED => {
                    self.acknowledged();
                }
                Ok(Incoming::Notification { method, params }) => {
                    self.event(Event::from_notification(method, params));
                }
                Ok(Incoming::Request { id, method, params }) => {
                    if let Some(s) = self.served(&method) {
                        self.serve(s, id, method, params);
                        continue;
                    }
                    let answer = if method == "ping" {
                        jsonrpc::response(id, json!({}))
                    } else {
                        jsonrpc::error_response(
                            id,
                            jsonrpc::code::METHOD_NOT_FOUND,
                            &format!("this client offers no {}", jsonrpc::clip(&method, 80)),
                        )
                    };
                    self.send(answer, None);
                }
                Err(e) => self.unreadable(&e),
            }
        }
    }

    /// An answer to no waiting call: dropped, and logged without its id for a
    /// signed-in server (an id is the server's to choose).
    fn dropped(&self, id: &Value) {
        match self.signed() {
            true => tracing::debug!("mcp: an answer to no waiting call, dropped"),
            false => tracing::debug!(%id, "mcp: an answer to no waiting call, dropped"),
        }
    }

    /// A message that does not read: skipped, and logged without the reader's
    /// words for a signed-in server (they can quote it).
    fn unreadable(&self, e: &dyn std::fmt::Display) {
        match self.signed() {
            true => tracing::warn!("mcp: an unreadable message from the server, skipped"),
            false => {
                tracing::warn!(error = %e, "mcp: an unreadable message from the server, skipped")
            }
        }
    }

    /// The [`Serve`] that answers `method`, if this connection has one.
    fn served(&self, method: &str) -> Option<Arc<dyn Serve>> {
        self.opts
            .serve
            .as_ref()
            .filter(|s| s.0.methods().contains(&method))
            .map(|s| s.0.clone())
    }

    /// Answer the server's own request `id` by `s`, in a task of its own,
    /// so the reader goes on; past [`SERVED_AT_ONCE`] it is refused at once.
    fn serve(self: &Arc<Self>, s: Arc<dyn Serve>, id: Value, method: String, params: Value) {
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            return;
        };
        {
            let mut st = self.lock();
            if st.serving >= SERVED_AT_ONCE {
                drop(st);
                let busy = format!("at most {SERVED_AT_ONCE} requests are answered at once");
                self.send(
                    jsonrpc::error_response(id, jsonrpc::code::BUSY, &busy),
                    None,
                );
                return;
            }
            st.serving += 1;
        }
        let me = self.clone();
        rt.spawn(async move {
            let msg = match s.answer(method, params).await {
                Ok(v) => jsonrpc::response(id, v),
                Err((c, m)) => jsonrpc::error_response(id, c, &m),
            };
            me.lock().serving -= 1;
            me.send(msg, None);
        });
    }

    /// The connection ended: every waiting call fails with `reason`, once.
    fn close(&self, reason: String) {
        let waiters = {
            let mut st = self.lock();
            if st.closed.is_some() {
                return;
            }
            st.closed = Some(reason.clone());
            std::mem::take(&mut st.pending)
        };
        for (_, w) in waiters {
            if let Some(t) = w.task {
                t.abort();
            }
            let _ = w.tx.send(Err(Error::Closed(reason.clone())));
        }
        self.event(Event::Closed { reason });
        self.stop.cancel();
    }

    /// Close, and send a stdio server's group SIGTERM.
    fn shut(&self, reason: &str) {
        self.close(reason.into());
        if let Some(p) = &self.process {
            p.signal(libc::SIGTERM);
        }
    }
}

/// One request, and its answer.
async fn request(
    shared: &Arc<Shared>,
    method: &str,
    params: Value,
    timeout: Duration,
) -> Result<Value, Error> {
    match shared.stateless() {
        true => era::rounds(shared, method, params, timeout).await,
        false => request_once(shared, method, params, timeout).await,
    }
}

/// Send one request, and wait for its answer.
async fn request_once(
    shared: &Arc<Shared>,
    method: &str,
    params: Value,
    timeout: Duration,
) -> Result<Value, Error> {
    let id = shared.next_id.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = oneshot::channel();
    {
        let mut st = shared.lock();
        if let Some(why) = &st.closed {
            return Err(Error::Closed(why.clone()));
        }
        st.pending.insert(id, Waiter { tx, task: None });
    }
    let mut call = Outstanding {
        shared,
        id,
        // The spec forbids cancelling `initialize`; an older server never
        // knew `server/discover`; over HTTP a stateless one has the closed
        // stream.
        cancel: method != INITIALIZE
            && method != stateless::DISCOVER
            && !(shared.stateless() && shared.http.is_some()),
        live: true,
    };
    shared.send(jsonrpc::request(id, method, params), Some(id));
    match tokio::time::timeout(timeout, rx).await {
        Ok(Ok(answer)) => {
            call.live = false;
            answer.map_err(|e| shared.guard(e))
        }
        Ok(Err(_)) => {
            call.live = false;
            Err(Error::Closed("the call's answer was lost".into()))
        }
        Err(_) => {
            call.end(&format!("no answer within {} ms", timeout.as_millis()));
            Err(Error::Timeout {
                method: method.into(),
                after: timeout,
            })
        }
    }
}

/// A request still waiting. Dropped while it waits (the caller stopped
/// waiting: a cancel, a `/stop`), it is cancelled at the server.
struct Outstanding<'a> {
    shared: &'a Arc<Shared>,
    id: i64,
    cancel: bool,
    live: bool,
}

impl Outstanding<'_> {
    fn end(&mut self, reason: &str) {
        if !std::mem::replace(&mut self.live, false) {
            return;
        }
        let waiter = self.shared.lock().pending.remove(&self.id);
        // Answered meanwhile: nothing to cancel.
        let Some(w) = waiter else { return };
        if let Some(t) = w.task {
            t.abort();
        }
        if self.cancel {
            self.shared.send(
                jsonrpc::notification(
                    "notifications/cancelled",
                    json!({ "requestId": self.id, "reason": reason }),
                ),
                None,
            );
        }
    }
}

impl Drop for Outstanding<'_> {
    fn drop(&mut self) {
        self.end("the caller stopped waiting");
    }
}

/// Begin the connection, or begin it again.
async fn begin(shared: &Arc<Shared>, old: bool) -> Result<(), Error> {
    let info = era::begin(shared, old).await?;
    began(shared, info);
    Ok(())
}

/// The connection has begun: what the server says of itself is kept, and what
/// it sends unasked is asked for.
fn began(shared: &Arc<Shared>, info: ServerInfo) {
    let info = Arc::new(info);
    *shared
        .server
        .write()
        .unwrap_or_else(PoisonError::into_inner) = Some(info.clone());
    era::listen(shared, &info);
}

async fn initialize(shared: &Arc<Shared>) -> Result<ServerInfo, Error> {
    let capabilities = match &shared.opts.serve {
        Some(s) => json!({"experimental": {"theseus": {"methods": s.0.methods()}}}),
        None => json!({}),
    };
    let params = json!({
        "protocolVersion": crate::LATEST_HANDSHAKE_VERSION,
        "capabilities": capabilities,
        "clientInfo": shared.opts.client_info,
    });
    let v = request_once(shared, INITIALIZE, params, shared.opts.request_timeout).await?;
    let r: InitializeResult = serde_json::from_value(v)
        .map_err(|e| Error::Protocol(format!("an unreadable initialize answer: {e}")))?;
    if !crate::supports(&r.protocol_version) {
        return Err(Error::UnsupportedVersion {
            offered: crate::LATEST_HANDSHAKE_VERSION.into(),
            answered: r.protocol_version,
        });
    }
    shared.stateless.store(false, Ordering::SeqCst);
    let initialized = jsonrpc::notification("notifications/initialized", Value::Null);
    if let Some(http) = &shared.http {
        http.set_version(Some(r.protocol_version.clone()));
        // Awaited, so it lands before any request that follows.
        post(shared, &initialized, None, &mut Told::default()).await?;
    } else {
        shared.send(initialized, None);
    }
    Ok(ServerInfo {
        protocol_version: r.protocol_version,
        server: r.server_info,
        capabilities: r.capabilities,
        instructions: r.instructions,
    })
}

// ---- stdio and pipes ----

/// A stdio server's process: its group is signalled, and its exit and
/// stderr name a crash.
struct Proc {
    pid: u32,
    exited: Arc<AtomicBool>,
    status: watch::Receiver<Option<String>>,
    tail: Arc<Mutex<Tail>>,
    /// Its stderr has been read to its end.
    drained: watch::Receiver<bool>,
}

impl Proc {
    fn signal(&self, sig: i32) {
        if self.exited.load(Ordering::SeqCst) {
            return;
        }
        let Ok(pid) = i32::try_from(self.pid) else {
            return;
        };
        // SAFETY: kill(2) only signals; it reads and writes no memory of
        // ours. A negative pid names the process group `stdio_command`
        // made; a child started without one gets the signal itself.
        unsafe {
            if libc::kill(-pid, sig) != 0 {
                libc::kill(pid, sig);
            }
        }
    }
}

/// The last few KiB of a server's stderr.
#[derive(Default)]
struct Tail {
    bytes: VecDeque<u8>,
}

impl Tail {
    const MAX: usize = 4096;

    fn push(&mut self, b: &[u8]) {
        self.bytes.extend(b);
        let excess = self.bytes.len().saturating_sub(Self::MAX);
        self.bytes.drain(..excess);
    }

    /// The last `max_chars` characters, on one line.
    fn text(&self, max_chars: usize) -> String {
        let bytes: Vec<u8> = self.bytes.iter().copied().collect();
        let s = String::from_utf8_lossy(&bytes);
        let words = s.split_whitespace().collect::<Vec<_>>().join(" ");
        let n = words.chars().count();
        let end: String = words.chars().skip(n.saturating_sub(max_chars)).collect();
        end.trim_start().to_string()
    }
}

fn start_stdio(
    s: StdioServer,
    opts: Options,
    events: mpsc::UnboundedSender<Event>,
) -> Result<Arc<Shared>, Error> {
    let StdioServer {
        mut child,
        stderr_log,
    } = s;
    let pid = child
        .id()
        .ok_or_else(|| Error::Unreachable("the server process has already exited".into()))?;
    let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(Error::Unreachable(
            "the server's stdin and stdout must be piped".into(),
        ));
    };
    let tail = Arc::new(Mutex::new(Tail::default()));
    let (drained_tx, drained) = watch::channel(child.stderr.is_none());
    if let Some(stderr) = child.stderr.take() {
        let tail = tail.clone();
        tokio::spawn(async move {
            drain_stderr(stderr, stderr_log, tail).await;
            let _ = drained_tx.send(true);
        });
    }
    let exited = Arc::new(AtomicBool::new(false));
    let (status_tx, status) = watch::channel(None);
    let flag = exited.clone();
    tokio::spawn(async move {
        let status = match child.wait().await {
            Ok(s) => s.to_string(),
            Err(e) => format!("an unknown status ({e})"),
        };
        flag.store(true, Ordering::SeqCst);
        let _ = status_tx.send(Some(status));
    });
    let proc = Proc {
        pid,
        exited,
        status,
        tail,
        drained,
    };
    Ok(start_pipes(
        Box::new(stdout),
        Box::new(stdin),
        Some(proc),
        opts,
        events,
    ))
}

fn start_pipes(
    reader: Box<dyn AsyncRead + Send + Unpin>,
    writer: Box<dyn AsyncWrite + Send + Unpin>,
    process: Option<Proc>,
    opts: Options,
    events: mpsc::UnboundedSender<Event>,
) -> Arc<Shared> {
    let (tx, rx) = mpsc::unbounded_channel();
    let shared = Arc::new(Shared::new(opts, events, Some(tx), None, process));
    tokio::spawn(write_lines(shared.clone(), writer, rx));
    tokio::spawn(read_lines(shared.clone(), reader));
    shared
}

async fn write_lines(
    shared: Arc<Shared>,
    mut w: Box<dyn AsyncWrite + Send + Unpin>,
    mut rx: mpsc::UnboundedReceiver<String>,
) {
    loop {
        let line = tokio::select! {
            _ = shared.stop.cancelled() => break,
            line = rx.recv() => match line {
                Some(l) => l,
                None => break,
            },
        };
        let wrote = async {
            w.write_all(line.as_bytes()).await?;
            w.write_all(b"\n").await?;
            w.flush().await
        }
        .await;
        if let Err(e) = wrote {
            let why = describe_exit(&shared, format!("writing to the server failed: {e}")).await;
            shared.close(why);
            break;
        }
    }
    // The server's stdin closes: a server ends on its own when it does.
    let _ = w.shutdown().await;
}

async fn read_lines(shared: Arc<Shared>, r: Box<dyn AsyncRead + Send + Unpin>) {
    let mut r = tokio::io::BufReader::with_capacity(64 * 1024, r);
    let max = shared.opts.max_message_bytes;
    let why = loop {
        let next = tokio::select! {
            _ = shared.stop.cancelled() => return,
            next = read_line(&mut r, max) => next,
        };
        match next {
            Ok(Line::Text(bytes)) => {
                if bytes.iter().all(u8::is_ascii_whitespace) {
                    continue;
                }
                match serde_json::from_slice::<Value>(&bytes) {
                    Ok(v) => shared.dispatch(v),
                    Err(e) => {
                        tracing::warn!(error = %e, "mcp: a line from the server that is not JSON, skipped")
                    }
                }
            }
            Ok(Line::TooLong) => {
                tracing::warn!(
                    max,
                    "mcp: a line from the server over the size limit, skipped"
                );
            }
            Ok(Line::Eof) => break "the server closed its stdout".to_string(),
            Err(e) => break format!("reading the server's stdout failed: {e}"),
        }
    };
    let why = describe_exit(&shared, why).await;
    shared.close(why);
}

/// Name a stdio server's end by its exit status and its last stderr, when
/// it has them (within half a second).
async fn describe_exit(shared: &Shared, why: String) -> String {
    let Some(p) = &shared.process else { return why };
    let deadline = tokio::time::Instant::now() + Duration::from_millis(500);
    let mut status = p.status.clone();
    let exited = match tokio::time::timeout_at(deadline, status.wait_for(Option::is_some)).await {
        Ok(Ok(s)) => (*s).clone(),
        _ => None,
    };
    let mut drained = p.drained.clone();
    let _ = tokio::time::timeout_at(deadline, drained.wait_for(|d| *d)).await;
    let mut why = match exited {
        Some(s) => format!("the server exited ({s})"),
        None => why,
    };
    let tail = p
        .tail
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .text(600);
    if !tail.is_empty() {
        why.push_str("; the end of its stderr: ");
        why.push_str(&tail);
    }
    why
}

enum Line {
    Text(Vec<u8>),
    TooLong,
    Eof,
}

/// One line, at most `max` bytes. A longer one is read to its end and
/// reported, so the next line is still found.
async fn read_line<R: AsyncBufRead + Unpin>(r: &mut R, max: usize) -> std::io::Result<Line> {
    let mut buf = Vec::new();
    let mut too_long = false;
    loop {
        let available = r.fill_buf().await?;
        if available.is_empty() {
            return Ok(if too_long {
                Line::TooLong
            } else if buf.is_empty() {
                Line::Eof
            } else {
                Line::Text(buf)
            });
        }
        match available.iter().position(|&b| b == b'\n') {
            Some(i) => {
                if !too_long {
                    buf.extend_from_slice(&available[..i]);
                }
                r.consume(i + 1);
                return Ok(if too_long || buf.len() > max {
                    Line::TooLong
                } else {
                    Line::Text(buf)
                });
            }
            None => {
                let n = available.len();
                if !too_long {
                    buf.extend_from_slice(available);
                }
                r.consume(n);
                if buf.len() > max {
                    too_long = true;
                    buf = Vec::new();
                }
            }
        }
    }
}

async fn drain_stderr(
    mut stderr: tokio::process::ChildStderr,
    log: Option<StderrLog>,
    tail: Arc<Mutex<Tail>>,
) {
    let mut file = match &log {
        // The operator's alone, as every file of Theseus's state is.
        Some(l) => tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(&l.path)
            .await
            .ok(),
        None => None,
    };
    let mut room = match (&log, &file) {
        (Some(l), Some(f)) => {
            let used = f.metadata().await.map(|m| m.len()).unwrap_or(0);
            l.cap_bytes.saturating_sub(used)
        }
        _ => 0,
    };
    let mut buf = vec![0u8; 8192];
    loop {
        let n = match stderr.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        tail.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(&buf[..n]);
        if let Some(f) = file.as_mut() {
            let k = usize::try_from(room).unwrap_or(usize::MAX).min(n);
            if k > 0 {
                // Flushed each time: tokio's file finishes a write later
                // otherwise, and a crash's last words must be on disk.
                if f.write_all(&buf[..k]).await.is_err() || f.flush().await.is_err() {
                    file = None;
                }
                room -= k as u64;
            }
        }
    }
}

// ---- streamable HTTP ----

struct Http {
    /// The client whose connections are used now, and since when: past `life`
    /// another is made, and what is open on the old one goes on.
    client: Mutex<(reqwest::Client, tokio::time::Instant)>,
    life: Duration,
    connect_timeout: Duration,
    url: reqwest::Url,
    bearer: Option<String>,
    token: Option<Arc<dyn TokenSource>>,
    /// A signed-in connection's network rule.
    rule: Option<crate::oauth::Rule>,
    server_stream: bool,
    session: Mutex<Option<String>>,
    /// The server gave a session once, so a request without one has lost it.
    had_session: AtomicBool,
    version: Mutex<Option<String>>,
    /// Held while the connection begins again, so only one does, and how
    /// often it has.
    reinit: tokio::sync::Mutex<()>,
    begun: AtomicU64,
    stream_task: Mutex<Option<AbortHandle>>,
}

impl Http {
    fn new(t: HttpTarget) -> Result<Self, Error> {
        let url = reqwest::Url::parse(&t.url)
            .map_err(|e| Error::Unreachable(format!("not a URL ({e})")))?;
        let rule = t.token.as_ref().map(|_| t.rule.as_ref());
        let client = http_client(&url, rule, t.connect_timeout)?;
        Ok(Self {
            client: Mutex::new((client, tokio::time::Instant::now())),
            life: t.life,
            connect_timeout: t.connect_timeout,
            url,
            bearer: t.bearer,
            token: t.token,
            rule: t.rule,
            server_stream: t.server_stream,
            session: Mutex::new(None),
            had_session: AtomicBool::new(false),
            version: Mutex::new(None),
            reinit: tokio::sync::Mutex::new(()),
            begun: AtomicU64::new(0),
            stream_task: Mutex::new(None),
        })
    }

    /// The client to send with now.
    fn client(&self) -> reqwest::Client {
        let mut c = self.client.lock().unwrap_or_else(PoisonError::into_inner);
        if c.1.elapsed() >= self.life {
            let rule = self.token.as_ref().map(|_| self.rule.as_ref());
            if let Ok(new) = http_client(&self.url, rule, self.connect_timeout) {
                *c = (new, tokio::time::Instant::now());
            }
        }
        c.0.clone()
    }

    /// What the server sends unasked comes by `task` from now on.
    fn streams_in(&self, task: AbortHandle) {
        let old = self
            .stream_task
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .replace(task);
        if let Some(old) = old {
            old.abort();
        }
    }

    /// A send's failure: for a signed-in connection, in fixed words (the
    /// rule's refusal of an address said as such), and never its address.
    fn send_error(&self, e: reqwest::Error) -> Error {
        match &self.rule {
            Some(rule) if (rule.refused)(&e) => Error::Unreachable(
                "its address is not public, so it was not reached: nothing was sent".into(),
            ),
            Some(_) if e.is_connect() || e.is_builder() => {
                Error::Unreachable("it could not be reached: nothing was sent".into())
            }
            Some(_) => Error::Closed("the connection ended".into()),
            None => send_error(e),
        }
    }

    fn session(&self) -> Option<String> {
        self.session
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn set_session(&self, s: Option<String>) {
        if s.is_some() {
            self.had_session.store(true, Ordering::SeqCst);
        }
        *self.session.lock().unwrap_or_else(PoisonError::into_inner) = s;
    }

    fn version(&self) -> Option<String> {
        self.version
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn set_version(&self, v: Option<String>) {
        *self.version.lock().unwrap_or_else(PoisonError::into_inner) = v;
    }

    /// A request with the session's headers, unless it is `bare` (the
    /// handshake, or a stateless server), and the key: a signed-in
    /// server's token as its source has it now, which is returned too, so
    /// this request's 401 names the very one it sent. A signed-in server
    /// whose source has no token (its sign-in is lost) is sent nothing.
    async fn build(
        &self,
        method: reqwest::Method,
        bare: bool,
    ) -> Result<(reqwest::RequestBuilder, Option<Sent>), Error> {
        let mut req = self.client().request(method, self.url.clone());
        if !bare {
            if let Some(s) = self.session() {
                req = req.header("mcp-session-id", s);
            }
            if let Some(v) = self.version() {
                req = req.header("mcp-protocol-version", v);
            }
        }
        let sent = match &self.token {
            Some(source) => match source.token().await {
                Some(t) => Some(Sent(zeroize::Zeroizing::new(t))),
                None => {
                    return Err(Error::Unreachable(
                        "its sign-in is not usable, so nothing was sent".into(),
                    ))
                }
            },
            None => None,
        };
        match (&sent, &self.bearer) {
            (Some(t), _) => req = req.bearer_auth(t.0.as_str()),
            (None, Some(b)) => req = req.bearer_auth(b),
            (None, None) => {}
        }
        Ok((req, sent))
    }
}

/// The signed-in token one request carried: what its 401 refused. Never
/// printed.
struct Sent(zeroize::Zeroizing<String>);

impl std::fmt::Debug for Sent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Sent(<hidden>)")
    }
}

/// Whether a 401 to a request that carried `sent` has a new token to try
/// once more: the source renews, unless it already has since.
async fn renewed_after(http: &Http, sent: Option<&Sent>) -> bool {
    match (&http.token, sent) {
        (Some(source), Some(sent)) => source.refused(sent.0.as_str()).await,
        _ => false,
    }
}

/// Whether `msg` asks the server what it speaks, or for its own stream: no
/// recovery is for it.
fn opens(msg: &Value) -> bool {
    matches!(
        msg["method"].as_str(),
        Some(INITIALIZE | stateless::DISCOVER | era::LISTEN)
    )
}

/// What a POST found out beside its answer.
#[derive(Default)]
struct Told {
    /// The signed-in token it carried.
    sent: Option<Sent>,
    /// Its refusal is one that a server of another revision gives.
    other_revision: bool,
}

/// One message over HTTP, with the connection's recovery, once. A request that
/// finds its session gone has the connection begun again, and goes again. One
/// whose refusal hints at another revision goes again only if the server, when
/// asked, does speak another now: else the refusal is the answer, and nothing
/// runs twice.
async fn exchange(shared: Arc<Shared>, msg: Value, carries: Option<i64>) {
    let http = shared.http.as_ref().expect("an HTTP connection");
    let mut recovers = !opens(&msg);
    let mut renewed = false;
    loop {
        let mut told = Told::default();
        let was = shared.stateless();
        let begun = http.begun.load(Ordering::SeqCst);
        let Err(e) = post(&shared, &msg, carries, &mut told).await else {
            return;
        };
        let again = match &e {
            // A signed-in server refused this request's token: renewed once,
            // and the message goes again.
            Error::Http { status: 401, .. } if !renewed => {
                renewed = true;
                renewed_after(http, told.sent.as_ref()).await
            }
            Error::SessionExpired(_) if recovers => {
                recovers = false;
                match reinitialize(&shared, begun).await {
                    Ok(()) => true,
                    Err(e) => return undelivered(&shared, carries, e),
                }
            }
            _ if told.other_revision && recovers && carries.is_some() => {
                recovers = false;
                era::changed(&shared, was).await
            }
            _ => false,
        };
        if !again {
            return undelivered(&shared, carries, e);
        }
    }
}

/// `e` is what became of a message: its waiter's, or the log's.
fn undelivered(shared: &Shared, carries: Option<i64>, e: Error) {
    let e = shared.guard(e);
    match carries {
        Some(id) => shared.fail(id, e),
        None => tracing::warn!(error = %e, "mcp: a message to the server was not delivered"),
    }
}

/// The connection begun again, after the server forgot its session; nothing,
/// if it was since (`begun` counts it).
async fn reinitialize(shared: &Arc<Shared>, begun: u64) -> Result<(), Error> {
    let http = shared.http.as_ref().expect("an HTTP connection");
    let _only = http.reinit.lock().await;
    if http.begun.load(Ordering::SeqCst) != begun {
        return Ok(());
    }
    let session = http.session().is_some() || http.had_session.load(Ordering::SeqCst);
    http.set_session(None);
    http.set_version(None);
    begin(shared, session).await?;
    http.begun.fetch_add(1, Ordering::SeqCst);
    shared.event(Event::Reinitialized);
    Ok(())
}

/// POST one message. Its answer, and whatever comes with it, is
/// dispatched; `carries`' waiter fails if none comes. `told` is given what its
/// sender must know of it.
async fn post(
    shared: &Arc<Shared>,
    msg: &Value,
    carries: Option<i64>,
    told: &mut Told,
) -> Result<(), Error> {
    let http = shared.http.as_ref().expect("an HTTP connection");
    let opens = opens(msg);
    let initialize = msg["method"].as_str() == Some(INITIALIZE);
    let dressed = shared.dressed(msg);
    let bare = opens || dressed.is_some();
    let session = http.session().filter(|_| !bare);
    if !bare && session.is_none() && http.had_session.load(Ordering::SeqCst) {
        // A new `initialize` is running, or one was interrupted.
        return Err(Error::SessionExpired(String::new()));
    }
    let (mut req, carried) = http.build(reqwest::Method::POST, bare).await?;
    told.sent = carried;
    if let Some(m) = &dressed {
        let (method, params) = (m["method"].as_str().unwrap_or(""), &m["params"]);
        let of_tool = stateless::name_of(method, params)
            .filter(|_| method == "tools/call")
            .and_then(|n| shared.lists().param_headers.get(n).cloned());
        for (k, v) in stateless::headers(method, params, &of_tool.unwrap_or_default()) {
            req = req.header(k, v);
        }
    }
    let resp = req
        .header(CONTENT_TYPE, "application/json")
        .header(ACCEPT, "application/json, text/event-stream")
        .body(dressed.as_ref().unwrap_or(msg).to_string())
        .send()
        .await
        .map_err(|e| http.send_error(e))?;
    let status = resp.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        if let Some(s) = session {
            return Err(Error::SessionExpired(s));
        }
    }
    if initialize && status.is_success() {
        let given = resp
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
            .map(String::from);
        http.had_session.store(given.is_some(), Ordering::SeqCst);
        http.set_session(given);
    }
    if status == reqwest::StatusCode::ACCEPTED {
        return match carries {
            Some(_) => Err(Error::Protocol(
                "the server accepted a request (202) without answering it".into(),
            )),
            None => Ok(()),
        };
    }
    if !status.is_success() {
        return Err(refusal(shared, resp, dressed.is_some(), told).await);
    }
    let kind = content_type(&resp);
    if kind.starts_with("text/event-stream") {
        let mut parser = sse::Parser::new(shared.opts.max_message_bytes);
        let ended = read_events(shared, resp, &mut parser, carries).await;
        return match carries {
            Some(id) if shared.is_pending(id) => resume(shared, id, parser, ended).await,
            _ => Ok(()),
        };
    }
    let body = read_body(resp, shared.opts.max_message_bytes).await?;
    if body.iter().all(u8::is_ascii_whitespace) {
        return match carries {
            Some(_) => Err(Error::Protocol("an empty answer to a request".into())),
            None => Ok(()),
        };
    }
    if !kind.starts_with("application/json") && carries.is_some() {
        return Err(Error::Protocol(format!(
            "an answer of type {:?}",
            jsonrpc::clip(&kind, 60)
        )));
    }
    let v: Value = serde_json::from_slice(&body)
        .map_err(|e| Error::Protocol(format!("an answer that is not JSON: {e}")))?;
    shared.dispatch(v);
    match carries {
        Some(id) if shared.is_pending(id) => Err(Error::Protocol(
            "the server's answer was not to this request".into(),
        )),
        _ => Ok(()),
    }
}

/// What a status that is not success says: a stateless server's JSON-RPC
/// error, or the status. `told` learns whether another revision would say so.
async fn refusal(
    shared: &Shared,
    resp: reqwest::Response,
    dressed: bool,
    told: &mut Told,
) -> Error {
    let status = resp.status().as_u16();
    // The door's own, whatever the body says: a key or a sign-in is wanted.
    let door = matches!(status, 401 | 403);
    let challenge = resp
        .headers()
        .get(reqwest::header::WWW_AUTHENTICATE)
        .filter(|_| door)
        .and_then(|v| v.to_str().ok())
        .map(|v| WwwAuthenticate::new(jsonrpc::clip(v, 2000)));
    let body = read_body(resp, 64 << 10).await.unwrap_or_default();
    let answer = serde_json::from_slice::<Value>(&body).unwrap_or_default();
    let code = answer["error"]["code"].as_i64();
    let newer = code.is_some_and(stateless::own_code);
    told.other_revision = match dressed {
        // Anything a stateless server does not say is an older one's: the
        // official ones answer -32000 and -32600 here.
        true => {
            use jsonrpc::code::{INVALID_PARAMS, METHOD_NOT_FOUND};
            let known = newer || matches!(code, Some(INVALID_PARAMS | METHOD_NOT_FOUND));
            code == Some(stateless::code::UNSUPPORTED_VERSION)
                || (!known && matches!(status, 400 | 404 | 405))
        }
        // The last is a missing `_meta`, or an older server's own bad request.
        false => newer || (status == 400 && code == Some(jsonrpc::code::INVALID_PARAMS)),
    };
    if let (Some(code), true) = (code, (newer || dressed) && !door) {
        let message = answer["error"]["message"].as_str().unwrap_or("");
        return Error::Rpc {
            code,
            message: jsonrpc::clip(message, 2000),
            data: answer["error"]["data"].clone(),
        };
    }
    let body = match shared.signed() {
        // A signed-in server's refusal is said by its standard code
        // alone: never its own words (issue 55).
        true => answer["error"]
            .as_str()
            .and_then(crate::oauth::standard_code)
            .map(|c| json!({ "error": c }).to_string())
            .unwrap_or_default(),
        false => jsonrpc::clip(String::from_utf8_lossy(&body).trim(), 500),
    };
    Error::Http {
        status,
        body,
        challenge,
    }
}

/// The server closed a request's stream before its answer. Ask for what
/// followed the last event id on a GET (resumable streams), up to three
/// times without progress; without an event id, the call's outcome is
/// unknown.
async fn resume(
    shared: &Arc<Shared>,
    id: i64,
    mut parser: sse::Parser,
    mut ended: Result<(), String>,
) -> Result<(), Error> {
    let mut fruitless = 0;
    loop {
        let last = parser.last_event_id().filter(|_| !shared.stateless());
        let Some(last) = last.map(String::from) else {
            let why = ended.err().map(|e| format!(" ({e})")).unwrap_or_default();
            return Err(Error::Closed(format!(
                "the server's stream ended before the answer{why}"
            )));
        };
        if fruitless >= 3 {
            return Err(Error::Closed(
                "the server's stream ended before the answer, and resuming it gave nothing".into(),
            ));
        }
        let wait = parser
            .retry()
            .unwrap_or(Duration::from_millis(500))
            .min(Duration::from_secs(10));
        tokio::select! {
            _ = shared.stop.cancelled() => return Ok(()),
            _ = tokio::time::sleep(wait) => {}
        }
        if !shared.is_pending(id) {
            return Ok(());
        }
        match get(shared, Some(&last)).await {
            Ok(r)
                if r.status().is_success() && content_type(&r).starts_with("text/event-stream") =>
            {
                parser.restart();
                ended = read_events(shared, r, &mut parser, Some(id)).await;
                if !shared.is_pending(id) {
                    return Ok(());
                }
                if parser.last_event_id() == Some(last.as_str()) {
                    fruitless += 1;
                } else {
                    fruitless = 0;
                }
            }
            Ok(r) => {
                return Err(Error::Closed(format!(
                    "the server's stream ended before the answer, and resuming it got HTTP {}",
                    r.status().as_u16()
                )))
            }
            Err(e) => {
                fruitless += 1;
                ended = Err(e.to_string());
            }
        }
    }
}

/// A GET on the endpoint: the server's own stream, or a resumed one. A
/// signed-in server's 401 renews its token once, as a POST's does.
async fn get(shared: &Shared, last_event_id: Option<&str>) -> Result<reqwest::Response, Error> {
    let http = shared.http.as_ref().expect("an HTTP connection");
    let mut renewed = false;
    loop {
        let (req, sent) = http.build(reqwest::Method::GET, false).await?;
        let mut req = req.header(ACCEPT, "text/event-stream");
        if let Some(id) = last_event_id {
            req = req.header("last-event-id", id);
        }
        let resp = req.send().await.map_err(|e| http.send_error(e))?;
        if resp.status() == reqwest::StatusCode::UNAUTHORIZED && !renewed {
            renewed = true;
            if renewed_after(http, sent.as_ref()).await {
                continue;
            }
        }
        return Ok(resp);
    }
}

/// Read a stream's events into `dispatch`, until it ends, fails, the
/// connection stops, or `carries` is answered.
async fn read_events(
    shared: &Arc<Shared>,
    resp: reqwest::Response,
    parser: &mut sse::Parser,
    carries: Option<i64>,
) -> Result<(), String> {
    let mut body = resp.bytes_stream();
    loop {
        let chunk = tokio::select! {
            _ = shared.stop.cancelled() => return Err("the connection was closed".into()),
            chunk = body.next() => chunk,
        };
        let bytes = match chunk {
            None => return Ok(()),
            Some(Err(e)) => return Err(chain(&e.without_url())),
            Some(Ok(b)) => b,
        };
        for ev in parser.feed(&bytes).map_err(|e| e.to_string())? {
            // A priming event (an id, and no data) carries no message.
            if ev.event != "message" || ev.data.trim().is_empty() {
                continue;
            }
            match serde_json::from_str::<Value>(&ev.data) {
                Ok(v) => shared.dispatch(v),
                Err(e) => {
                    tracing::warn!(error = %e, "mcp: an event from the server that is not JSON, skipped")
                }
            }
        }
        if let Some(id) = carries {
            if !shared.is_pending(id) {
                return Ok(());
            }
        }
    }
}

fn start_server_stream(shared: &Arc<Shared>) {
    let Some(http) = &shared.http else { return };
    let task = tokio::spawn(server_stream(shared.clone()));
    http.streams_in(task.abort_handle());
}

/// The server's own stream: what it sends unasked. Reopened when it ends,
/// from its last event id, after the server's retry time or a backoff. A
/// server that offers none (405), a session that is gone (404, until the
/// next `initialize` opens another), or a stream held elsewhere (409)
/// ends it.
async fn server_stream(shared: Arc<Shared>) {
    let mut parser = sse::Parser::new(shared.opts.max_message_bytes);
    let mut failures = 0u32;
    loop {
        let last = parser.last_event_id().map(String::from);
        let resp = tokio::select! {
            _ = shared.stop.cancelled() => return,
            resp = get(&shared, last.as_deref()) => resp,
        };
        let wait = match resp {
            Ok(r) if matches!(r.status().as_u16(), 404 | 405 | 409) => return,
            Ok(r)
                if r.status().is_success() && content_type(&r).starts_with("text/event-stream") =>
            {
                failures = 0;
                parser.restart();
                let life = shared.http.as_ref().map_or(CONNECTION_LIFE, |h| h.life);
                let reading = read_events(&shared, r, &mut parser, None);
                let _ = tokio::time::timeout(life, reading).await;
                parser.retry().unwrap_or(Duration::from_secs(1))
            }
            _ => {
                failures += 1;
                Duration::from_secs(1 << failures.min(5))
            }
        };
        tokio::select! {
            _ = shared.stop.cancelled() => return,
            _ = tokio::time::sleep(wait.min(Duration::from_secs(30))) => {}
        }
    }
}

async fn delete_session(shared: &Shared) {
    let Some(http) = &shared.http else { return };
    if http.session().is_none() {
        return;
    }
    // A lost sign-in sends nothing, and renews nothing.
    let Ok((req, _)) = http.build(reqwest::Method::DELETE, false).await else {
        return;
    };
    let _ = tokio::time::timeout(Duration::from_secs(5), req.send()).await;
}

fn content_type(r: &reqwest::Response) -> String {
    r.headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase()
}

async fn read_body(resp: reqwest::Response, max: usize) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    let mut body = resp.bytes_stream();
    while let Some(chunk) = body.next().await {
        let chunk = chunk.map_err(|e| Error::Closed(chain(&e.without_url())))?;
        if out.len() + chunk.len() > max {
            return Err(Error::Protocol(format!(
                "an answer larger than {max} bytes"
            )));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

/// The client to reach `url` with: by `rule` for a server that signs in, which
/// has none without it.
fn http_client(
    url: &reqwest::Url,
    rule: Option<Option<&crate::oauth::Rule>>,
    connect_timeout: Duration,
) -> Result<reqwest::Client, Error> {
    match rule {
        None => plain_client(url, connect_timeout),
        Some(Some(rule)) => signed_client(url, rule, connect_timeout),
        Some(None) => Err(Error::Unreachable(
            "a server that signs in is reached by the daemon's network rule, and none was given: \
             nothing was sent"
                .into(),
        )),
    }
}

/// What every client begins with. A connection with a stream open that says
/// nothing is asked for a sign of life, so a lost one is noticed: HTTP/2's own
/// ping, and the system's under HTTP/1.1.
fn kept(connect_timeout: Duration) -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .connect_timeout(connect_timeout)
        .tcp_keepalive(Duration::from_secs(60))
        .http2_keep_alive_interval(Duration::from_secs(30))
        .http2_keep_alive_timeout(Duration::from_secs(20))
}

/// The client of a server with a fixed key or none.
fn plain_client(url: &reqwest::Url, connect_timeout: Duration) -> Result<reqwest::Client, Error> {
    let mut builder = kept(connect_timeout);
    let loopback = url.host_str().is_some_and(|h| {
        let h = h.trim_start_matches('[').trim_end_matches(']');
        h.eq_ignore_ascii_case("localhost")
            || h.parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    });
    if loopback {
        // A proxy from the environment never sees a loopback server.
        builder = builder.no_proxy();
    }
    builder
        .build()
        .map_err(|e| Error::Unreachable(format!("the HTTP client: {}", chain(&e))))
}

/// The client of a server that signs in (issue 55), by the daemon's `rule`:
/// its address checked as written (https, a public host); every new
/// connection resolved by the rule's checking resolver and made to the very
/// answer it checked; no proxy; no redirect, so its token goes to this
/// address alone. One that cannot be built is a refusal, never a client
/// with fewer limits.
fn signed_client(
    url: &reqwest::Url,
    rule: &crate::oauth::Rule,
    connect_timeout: Duration,
) -> Result<reqwest::Client, Error> {
    if let Some(why) = rule.refuses(url) {
        return Err(Error::Unreachable(format!(
            "its address {why}, so it was not reached: nothing was sent"
        )));
    }
    kept(connect_timeout)
        .no_proxy()
        .dns_resolver(rule.resolver())
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| Error::Unreachable("its HTTP client could not start: nothing was sent".into()))
}

/// A failed send: nothing went out if it never connected.
fn send_error(e: reqwest::Error) -> Error {
    let connect = e.is_connect() || e.is_builder();
    let why = chain(&e.without_url());
    if connect {
        Error::Unreachable(why)
    } else {
        Error::Closed(why)
    }
}

/// An error and its causes, on one line.
fn chain(e: &dyn std::error::Error) -> String {
    let mut s = e.to_string();
    let mut next = e.source();
    while let Some(cause) = next {
        let c = cause.to_string();
        if !s.contains(&c) {
            s.push_str(": ");
            s.push_str(&c);
        }
        next = cause.source();
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn lines_are_bounded_and_resync() {
        let input: &[u8] = b"{\"a\":1}\r\n0123456789abcdef0123\n{\"b\":2}\ntail";
        let mut r = tokio::io::BufReader::with_capacity(4, input);
        let mut got = Vec::new();
        loop {
            match read_line(&mut r, 12).await.unwrap() {
                Line::Text(t) => got.push(String::from_utf8(t).unwrap()),
                Line::TooLong => got.push("<too long>".into()),
                Line::Eof => break,
            }
        }
        assert_eq!(got, ["{\"a\":1}\r", "<too long>", "{\"b\":2}", "tail"]);
    }

    #[test]
    fn a_tail_keeps_the_end_on_one_line() {
        let mut t = Tail::default();
        t.push(b"first line\n");
        t.push(&vec![b'x'; 5000]);
        t.push(b"\nError: boom\n  at main\n");
        assert_eq!(t.bytes.len(), Tail::MAX);
        assert_eq!(t.text(20), "Error: boom at main");
        assert_eq!(t.text(23), "xxx Error: boom at main");
    }

    #[test]
    fn events_from_notifications() {
        assert_eq!(
            Event::from_notification("notifications/tools/list_changed".into(), Value::Null),
            Event::ToolListChanged
        );
        assert_eq!(
            Event::from_notification(
                "notifications/progress".into(),
                json!({"progressToken": "t1", "progress": 2, "total": 4, "message": "half"})
            ),
            Event::Progress {
                token: json!("t1"),
                progress: 2.0,
                total: Some(4.0),
                message: Some("half".into())
            }
        );
        assert!(matches!(
            Event::from_notification("notifications/message".into(), json!({"level": "warning", "data": "x"})),
            Event::Log { level, .. } if level == "warning"
        ));
        assert!(matches!(
            Event::from_notification(
                "notifications/resources/updated".into(),
                json!({"uri": "a"})
            ),
            Event::Notification { .. }
        ));
    }

    #[test]
    fn a_target_never_shows_its_key() {
        let mut t = HttpTarget::new("http://127.0.0.1:1/mcp");
        t.bearer = Some("sekrit-key".into());
        let shown = format!("{t:?}");
        assert!(!shown.contains("sekrit") && shown.contains("(set)"));
    }
}
