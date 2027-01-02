//! Revision 2026-07-28 at `/mcp`: each request answered for itself, with no
//! handshake, no session and nothing remembered from the one before. It comes
//! here after every check of `server.rs` (the peer, the `Host`, the `Origin`,
//! the key, the rate), which ask the same of every revision.
//!
//! The server sends nothing unasked, so it has no `subscriptions/listen`, and
//! its tools are the same as long as the daemon runs: a client may keep the
//! list for [`HOLDS_MS`].

use super::*;
use crate::stateless::{self, code as own};

/// How long a client may keep what it read of this server: a new daemon may
/// offer other tools.
const HOLDS_MS: u64 = 300_000;

/// Whether a message is this revision's: it says its version in `_meta`, or
/// this one in its header.
pub(super) fn is(headers: &HeaderMap, m: &Incoming) -> bool {
    let says = match m {
        Incoming::Request { params, .. } | Incoming::Notification { params, .. } => {
            !params["_meta"][stateless::VERSION].is_null()
        }
        Incoming::Response { .. } => false,
    };
    says || text(headers, "mcp-protocol-version") == Some(crate::LATEST_PROTOCOL_VERSION)
}

/// What this server speaks, the newest first: this revision, and the
/// handshake's.
fn speaks() -> Vec<&'static str> {
    let mut all = vec![crate::LATEST_PROTOCOL_VERSION];
    all.extend(crate::SUPPORTED_PROTOCOL_VERSIONS);
    all
}

fn text<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

/// Why a request is not taken: its JSON-RPC error.
fn refused(headers: &HeaderMap, method: &str, params: &Value) -> Result<(), (i64, String, Value)> {
    let meta = &params["_meta"];
    let none = |why: &str| (code::INVALID_PARAMS, why.to_string(), Value::Null);
    let asked = meta[stateless::VERSION]
        .as_str()
        .ok_or_else(|| none("_meta needs io.modelcontextprotocol/protocolVersion"))?;
    for (header, body) in [
        ("mcp-protocol-version", Some(asked)),
        ("mcp-method", Some(method)),
        ("mcp-name", stateless::name_of(method, params)),
    ] {
        let Some(body) = body else { continue };
        let said = text(headers, header).and_then(stateless::decode);
        if said.as_deref() != Some(body) {
            let why = format!("Header mismatch: {header} does not say what the body says");
            return Err((own::HEADER_MISMATCH, why, Value::Null));
        }
    }
    if asked != crate::LATEST_PROTOCOL_VERSION {
        return Err((
            own::UNSUPPORTED_VERSION,
            "Unsupported protocol version".into(),
            json!({"supported": speaks(), "requested": clip(asked, 40)}),
        ));
    }
    match meta[stateless::CAPABILITIES].is_object() {
        true => Ok(()),
        false => Err(none(
            "_meta needs io.modelcontextprotocol/clientCapabilities",
        )),
    }
}

pub(super) async fn answer<C: CoreClient>(
    s: &Arc<Shared<C>>,
    ends: Ends,
    headers: &HeaderMap,
    m: Incoming,
) -> Response {
    let Incoming::Request { id, method, params } = m else {
        return StatusCode::ACCEPTED.into_response();
    };
    if let Err((code, why, data)) = refused(headers, &method, &params) {
        let mut body = jsonrpc::error_response(id, code, &why);
        if !data.is_null() {
            body["error"]["data"] = data;
        }
        return (StatusCode::BAD_REQUEST, json_answer(body, None)).into_response();
    }
    let client: Implementation =
        serde_json::from_value(params["_meta"][stateless::CLIENT_INFO].clone()).unwrap_or_default();
    let caller = Caller {
        client_name: clip(&client.name, 64),
        client_version: clip(&client.version, 32),
        mcp_session: None,
        ends,
    };
    s.saw_alone(&caller.client_name);
    let mut answer = match method.as_str() {
        stateless::DISCOVER => {
            let mut r = json!({
                "supportedVersions": speaks(),
                "capabilities": { "tools": {} },
            });
            if let Some(i) = &s.cfg.instructions {
                r["instructions"] = json!(i);
            }
            jsonrpc::response(id, held(r))
        }
        "tools/list" => jsonrpc::response(id, held(json!({ "tools": tools() }))),
        "tools/call" => call(s, caller, id, &params).await,
        _ => {
            let why = format!("this server offers no {}", clip(&method, 80));
            let body = jsonrpc::error_response(id, code::METHOD_NOT_FOUND, &why);
            return (StatusCode::NOT_FOUND, json_answer(body, None)).into_response();
        }
    };
    if let Some(r) = answer.get_mut("result") {
        r["resultType"] = json!("complete");
        r["_meta"] = json!({ stateless::SERVER_INFO: s.cfg.server_info });
    }
    json_answer(answer, None)
}

/// A result a client may keep: for itself alone, since it is behind a key.
fn held(mut r: Value) -> Value {
    r["ttlMs"] = json!(HOLDS_MS);
    r["cacheScope"] = json!("private");
    r
}

impl<C> Shared<C> {
    /// A client without a session, for health: kept by its name, and no more
    /// of them than sessions.
    fn saw_alone(&self, name: &str) {
        let mut seen = lock(&self.alone);
        seen.retain(|_, at| at.elapsed() < self.cfg.session_idle);
        if seen.insert(name.to_string(), Instant::now()).is_none() {
            self.opened.fetch_add(1, Ordering::Relaxed);
            *lock(&self.last_client) = Some(name.to_string());
        }
        if seen.len() > self.cfg.max_sessions.max(1) {
            let oldest = seen.iter().min_by_key(|(_, at)| **at);
            if let Some(name) = oldest.map(|(n, _)| n.clone()) {
                seen.remove(&name);
            }
        }
    }

    /// Their names, those seen within `session_idle`.
    pub(super) fn seen_alone(&self) -> Vec<String> {
        let mut seen = lock(&self.alone);
        seen.retain(|_, at| at.elapsed() < self.cfg.session_idle);
        seen.keys().cloned().collect()
    }
}
