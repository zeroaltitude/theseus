//! Revision 2026-07-28 at `/mcp`: each request answered for itself, with no
//! handshake, no session and nothing remembered from the one before. It comes
//! here after every check of `server.rs` (the peer, the `Host`, the `Origin`,
//! the key, the rate), which ask the same of every revision. How a request is
//! held to the revision and an answer worded is [`stateless`]'s.

use super::*;
use crate::stateless;

/// Whether a message is this revision's.
pub(super) fn is(headers: &HeaderMap, m: &Incoming) -> bool {
    match m {
        Incoming::Request { params, .. } | Incoming::Notification { params, .. } => {
            stateless::is_stateless(headers, params)
        }
        Incoming::Response { .. } => stateless::is_stateless(headers, &Value::Null),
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
    let mut speaks = vec![crate::LATEST_PROTOCOL_VERSION];
    speaks.extend(crate::SUPPORTED_PROTOCOL_VERSIONS);
    let door = stateless::Door {
        server: &s.cfg.server_info,
        instructions: s.cfg.instructions.as_deref(),
        speaks: &speaks,
        tools: &tools,
    };
    let said = stateless::answer(&door, headers, &id, &method, &params);
    let client = stateless::client_of(&params);
    if said.as_ref().is_none_or(|(status, _)| *status == 200) {
        s.saw_alone(&client.name);
    }
    if let Some((status, body)) = said {
        let status = StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_REQUEST);
        return (status, json_answer(body, None)).into_response();
    }
    let caller = Caller {
        client_name: client.name,
        client_version: client.version,
        mcp_session: None,
        ends,
    };
    let mut body = call(s, caller, id, &params).await;
    stateless::finish(&mut body, &s.cfg.server_info);
    json_answer(body, None)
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
