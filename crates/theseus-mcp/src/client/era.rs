//! Which revision a server speaks, and what 2026-07-28 asks of a client that
//! the handshake's revisions do not.
//!
//! - **Found out once.** `server/discover` goes first. A server that answers
//!   it in the revision's own terms is spoken to statelessly; any other answer
//!   (an unknown method, a 400 about a session, a closed connection over HTTP)
//!   is an older server's, and `initialize` follows. One that stays silent for
//!   [`PATIENCE`] is sent `initialize` too, and the first good answer counts:
//!   an old server that ignores what it does not know, or any server that is
//!   slow to start. Who connects may say it is known to be an older one
//!   ([`super::Options::handshake`]): then `initialize` goes first.
//! - **Found out again** over HTTP when a refusal hints that the revision is
//!   another one now ([`changed`]): the server was updated, or put back. It is
//!   asked, and only its own answer counts; a session is kept until then.
//! - **A server's process that ends on the question** (some old ones exit on
//!   any request before `initialize`) is started again by whoever started it.
//! - **A connection that serves the server's own requests** (an extension's
//!   `hands.*`) keeps the handshake: the stateless revision has no such
//!   requests.
//! - **The lists' changes** come on one `subscriptions/listen` request, open
//!   as long as the connection, and asked again when it ends; what changed in
//!   between is unknown, so the lists are read again then. A server that
//!   announces no change may say how long its list holds (`ttlMs`): the first
//!   call after that has the list read again. No list is polled.

use super::*;
use crate::stateless;

/// How long a server may say nothing to `server/discover` before it is sent
/// `initialize` beside it.
const PATIENCE: Duration = Duration::from_secs(5);

/// How often one request is made again for a server that gives it a state to
/// bring back and asks for nothing.
const MAX_ROUNDS: usize = 5;

/// The request the server's own stream is the answer to, and that stream's
/// first message.
pub(super) const LISTEN: &str = "subscriptions/listen";
pub(super) const ACKNOWLEDGED: &str = "notifications/subscriptions/acknowledged";

/// What a stateless server's lists are, as far as the client must know.
#[derive(Default)]
pub(super) struct Lists {
    /// Until when its tool list holds by its own word, once.
    pub(super) tools_until: Option<tokio::time::Instant>,
    /// A `subscriptions/listen` was acknowledged once.
    heard: bool,
    /// HTTP: the arguments that ride as headers, by tool.
    pub(super) param_headers: HashMap<String, Vec<stateless::ParamHeader>>,
}

impl Shared {
    pub(super) fn stateless(&self) -> bool {
        self.stateless.load(Ordering::SeqCst)
    }

    pub(super) fn lists(&self) -> std::sync::MutexGuard<'_, Lists> {
        self.lists.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The server says when its tools change, and was asked to.
    fn announces_tools(&self) -> bool {
        let info = self.server.read().unwrap_or_else(PoisonError::into_inner);
        let says = |i: &Arc<ServerInfo>| lists_change(&i.capabilities.tools);
        self.lists().heard && info.as_ref().is_some_and(says)
    }

    /// After a call: a tool list past its own word is read again.
    pub(super) fn tools_may_have_changed(&self) {
        let now = tokio::time::Instant::now();
        let over = self.lists().tools_until.take_if(|t| *t <= now).is_some();
        if over && !self.announces_tools() {
            self.event(Event::ToolListChanged);
        }
    }

    /// A subscription began. One begun again missed what came between, unless
    /// the list still holds by the server's word.
    pub(super) fn acknowledged(&self) {
        let now = tokio::time::Instant::now();
        let (again, holds) = {
            let mut l = self.lists();
            let again = std::mem::replace(&mut l.heard, true);
            (again, l.tools_until.is_some_and(|t| t > now))
        };
        if again && !holds {
            self.event(Event::ToolListChanged);
            self.event(Event::PromptListChanged);
        }
    }

    /// `msg` as this server wants it: a request to a stateless one says its
    /// client in `_meta`. None for any other message, which goes as it is.
    pub(super) fn dressed(&self, msg: &Value) -> Option<Value> {
        let method = msg["method"].as_str()?;
        let wants =
            method == stateless::DISCOVER || (self.stateless() && method != super::INITIALIZE);
        (wants && msg.get("id").is_some()).then(|| {
            let mut m = msg.clone();
            m["params"] = stateless::with_meta(&msg["params"], &self.opts.client_info);
            m
        })
    }
}

/// Find out what the server speaks, and begin. `old`: it is known to be an
/// older one, until it says otherwise.
pub(super) async fn begin(shared: &Arc<Shared>, old: bool) -> Result<ServerInfo, Error> {
    if shared.opts.serve.is_some() {
        return initialize(shared).await;
    }
    if old {
        match initialize(shared).await {
            Err(
                Error::Rpc { .. }
                | Error::UnsupportedVersion { .. }
                | Error::Http {
                    status: 400 | 404 | 405,
                    ..
                },
            ) => {}
            r => return r,
        }
    }
    let wait = shared.opts.request_timeout;
    let asked = request_once(shared, stateless::DISCOVER, Value::Null, wait);
    tokio::pin!(asked);
    let first = match tokio::time::timeout(PATIENCE, &mut asked).await {
        Ok(answer) => answer,
        Err(_) => {
            let older = initialize(shared);
            tokio::pin!(older);
            tokio::select! {
                r = &mut older => match r {
                    Ok(info) => return Ok(info),
                    Err(e) => return read(shared, asked.await)?.ok_or(e),
                },
                answer = &mut asked => match read(shared, answer) {
                    Ok(Some(info)) => return Ok(info),
                    _ => return older.await,
                },
            }
        }
    };
    match read(shared, first)? {
        Some(info) => Ok(info),
        None => initialize(shared).await,
    }
}

/// After a request of the revision `was` was refused in a way another would
/// refuse it: ask the server, and begin again if it speaks another now. Whether
/// the connection does, since that request.
pub(super) async fn changed(shared: &Arc<Shared>, was: bool) -> bool {
    let Some(http) = &shared.http else {
        return false;
    };
    let _only = http.reinit.lock().await;
    if shared.stateless() != was {
        return true;
    }
    let wait = shared.opts.request_timeout;
    let answer = request_once(shared, stateless::DISCOVER, Value::Null, wait).await;
    let info = match read(shared, answer) {
        Ok(Some(info)) if !was => info,
        Ok(None) if was => match initialize(shared).await {
            Ok(info) => info,
            Err(_) => return false,
        },
        _ => return false,
    };
    began(shared, info);
    http.begun.fetch_add(1, Ordering::SeqCst);
    shared.event(Event::Reinitialized);
    true
}

/// What an answer to `server/discover` says: a stateless server, and the
/// connection is set to it; None, an older one; or why to stop here.
fn read(shared: &Shared, answer: Result<Value, Error>) -> Result<Option<ServerInfo>, Error> {
    let newest = crate::LATEST_PROTOCOL_VERSION;
    // A list with an older revision, or no list: the handshake settles it.
    let other = |speaks: &Value| match speaks.as_array() {
        Some(all) if !all.iter().filter_map(Value::as_str).any(crate::supports) => Err(shared
            .guard(Error::UnsupportedVersion {
                offered: newest.into(),
                answered: jsonrpc::clip(&speaks.to_string(), 200),
            })),
        _ => Ok(None),
    };
    let keyed = (shared.http.as_ref()).is_some_and(|h| h.token.is_some() || h.bearer.is_some());
    let v = match answer {
        Ok(v) => v,
        Err(Error::Rpc { code, data, .. }) if code == stateless::code::UNSUPPORTED_VERSION => {
            return other(&data["supported"])
        }
        Err(e @ Error::Unreachable(_)) => return Err(e),
        // Its key was refused, whatever it speaks.
        Err(e @ Error::Http { status: 401, .. }) if keyed => return Err(e),
        // The process is gone: nothing is left to ask.
        Err(e @ Error::Closed(_)) if shared.http.is_none() => return Err(e),
        Err(_) => return Ok(None),
    };
    let speaks = &v["supportedVersions"];
    if !speaks.is_array() {
        return Ok(None);
    }
    if !speaks
        .as_array()
        .is_some_and(|a| a.contains(&json!(newest)))
    {
        return other(speaks);
    }
    let part = |v: &Value| (!v.is_null()).then(|| v.clone());
    let info = ServerInfo {
        protocol_version: newest.into(),
        server: part(&v["_meta"][stateless::SERVER_INFO])
            .and_then(|s| serde_json::from_value(s).ok())
            .unwrap_or_default(),
        capabilities: part(&v["capabilities"])
            .and_then(|c| serde_json::from_value(c).ok())
            .unwrap_or_default(),
        instructions: v["instructions"].as_str().map(String::from),
    };
    if let Some(http) = &shared.http {
        http.set_session(None);
        http.had_session.store(false, Ordering::SeqCst);
    }
    shared.stateless.store(true, Ordering::SeqCst);
    Ok(Some(info))
}

/// A request to a stateless server: an answer that only gives a state to
/// bring back is asked again with it. One that asks for input (the client
/// says it gives none) is an error the model reads.
pub(super) async fn rounds(
    shared: &Arc<Shared>,
    method: &str,
    mut params: Value,
    timeout: Duration,
) -> Result<Value, Error> {
    let deadline = tokio::time::Instant::now() + timeout;
    for _ in 0..MAX_ROUNDS {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        let v = request_once(shared, method, params.clone(), left).await?;
        match v["resultType"].as_str() {
            None | Some("complete") => return Ok(v),
            Some("input_required") => {}
            Some(_) => {
                return Err(Error::Protocol(
                    "an answer of a kind this client does not know (resultType)".into(),
                ))
            }
        }
        let asks = v["inputRequests"].as_object();
        if let Some(first) = asks.and_then(|a| a.values().next()) {
            let what = first["method"].as_str().unwrap_or("something");
            return Err(shared.guard(Error::Protocol(format!(
                "it did nothing yet and asks for more first ({}), which Theseus does not give \
                 an MCP server",
                jsonrpc::clip(what, 60)
            ))));
        }
        let Some(state) = v.get("requestState") else {
            return Err(Error::Protocol(
                "it did nothing yet, and says neither what it wants nor a state to bring back"
                    .into(),
            ));
        };
        params["requestState"] = state.clone();
    }
    Err(Error::Protocol(format!(
        "it asked for the same request again more than {MAX_ROUNDS} times"
    )))
}

fn lists_change(c: &Option<crate::types::ListCapability>) -> bool {
    c.as_ref().is_some_and(|l| l.list_changed)
}

/// Ask for what the server sends unasked, as its revision gives it.
pub(super) fn listen(shared: &Arc<Shared>, info: &ServerInfo) {
    shared.lists().heard = false;
    let (tools, prompts) = (
        lists_change(&info.capabilities.tools),
        lists_change(&info.capabilities.prompts),
    );
    if shared.http.as_ref().is_some_and(|h| !h.server_stream) {
        return;
    }
    if !shared.stateless() {
        start_server_stream(shared);
    } else if tools || prompts {
        let filter = json!({"toolsListChanged": tools, "promptsListChanged": prompts});
        let task = tokio::spawn(subscription(shared.clone(), filter));
        if let Some(http) = &shared.http {
            http.streams_in(task.abort_handle());
        }
    }
}

/// One `subscriptions/listen` after another, until the connection ends or the
/// server says it has none.
async fn subscription(shared: Arc<Shared>, filter: Value) {
    let life = shared.http.as_ref().map_or(CONNECTION_LIFE, |h| h.life);
    let mut short = 0u32;
    loop {
        let began = tokio::time::Instant::now();
        let params = json!({ "notifications": filter });
        let ended = request_once(&shared, LISTEN, params, life).await;
        let none = match ended {
            Err(Error::Rpc { .. }) => true,
            Err(Error::Http { status, .. }) => status < 500 && status != 429,
            _ => false,
        };
        if none {
            shared.lists().heard = false;
            return;
        }
        short = match began.elapsed() > Duration::from_secs(60) {
            true => 0,
            false => (short + 1).min(5),
        };
        tokio::select! {
            _ = shared.stop.cancelled() => return,
            _ = tokio::time::sleep(Duration::from_secs(1 << short)) => {}
        }
    }
}
