//! Servers attached by asking (issue 22, `config_change::mcp_attach`): the
//! owner named a server in chat, saw its card, and said yes, so the daemon
//! wrote `[mcp.servers.<name>]` and loaded it here with no restart.
//!
//! - **Loaded live** beside the configured servers (`ext.rs`'s list), under
//!   the server's own name, so its tools are the same ones a start from the
//!   file offers. Only the tools its trial listed, and the card showed, are
//!   offered until the next start, which offers what a configured server
//!   offers, everything it lists.
//! - **Who and when** are one META record, `mcp.attached`, written in the
//!   frame of the owner's answer; `theseus mcp` and health show it.
//! - **Detach** unloads a server that was loaded this way. A server the
//!   board started from the file stops at the next restart, and the card
//!   says so beforehand.
//! - **A server that fails** is told to the conversation that attached it
//!   (issue 54): one note its next turn reads, once per failure, saying how
//!   it refused in the daemon's words (the HTTP status and a standard code,
//!   never the server's own) and what the owner can do. A server from the
//!   file that no conversation attached tells none; health says it.
//! - **A server whose sign-in is lost** (issue 55: a refresh refused for
//!   good) is told the same way, once, with the one command that signs it in
//!   again: `theseus mcp login <name>`.
//! - **A server that is ready again** (issue 74) is told to that conversation
//!   once, with when, if the last thing it was told of the server is that it
//!   is not connected. That is read from the conversation's own notes in the
//!   store, not kept in memory, so a failure told before a restart is answered
//!   after it; and a conversation told nothing is told nothing. The notes of
//!   one server are written in order, one at a time.

use std::collections::BTreeMap;
use std::sync::{Arc, PoisonError, Weak};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{McpBoard, Server, StoredList, CRASHES_TO_FAIL};
use crate::config::McpServerConfig;
use crate::node::{Body, Node, Origin};

/// The META key of the record of who attached which server.
pub const META_KEY: &str = "mcp.attached";

/// The author of the note a failed server's conversation reads.
pub const NOTE_AUTHOR: &str = "mcp";

/// The OAuth error codes (RFC 6749 section 5.2, RFC 6750 section 3.1): the
/// only words of a refusal's body a note repeats.
const CODES: [&str; 11] = theseus_mcp::oauth::CODES;

/// What a conversation is told of a server it attached, after [`about`]:
/// that it is not connected (it failed, or its sign-in was lost) or that it is
/// connected again. The board reads a conversation's last note back by these
/// words ([`told_down`]), so every note is made from them here.
const DOWN: &str = "attached but not connected";
const UP: &str = "connected again";

/// The words of [`about`] that hold no server name: what a note's stored
/// bytes are searched for before one is decoded.
const ABOUT: &str = "this conversation attached is ";

/// The words every note about `server` begins with.
fn about(server: &str) -> String {
    format!("The MCP server `{server}` {ABOUT}")
}

/// How a server refused, in the daemon's words, from the client's error
/// (`theseus_mcp::Error`): the HTTP status and a standard code from its body,
/// or a JSON-RPC error's number. None for any other failure.
pub(crate) fn refusal(why: &str) -> Option<String> {
    if let Some(rest) = why.strip_prefix("HTTP ") {
        let (status, body) = rest.split_once(": ").unwrap_or((rest, ""));
        let status: u16 = status.parse().ok()?;
        let body: Value = serde_json::from_str(body).unwrap_or_default();
        let code = match &body["error"] {
            Value::String(c) => CODES
                .iter()
                .find(|k| **k == c.as_str())
                .map(|k| k.to_string()),
            e => e["code"].as_i64().map(|n| n.to_string()),
        };
        return Some(match code {
            Some(c) => format!("HTTP {status} ({c})"),
            None => format!("HTTP {status}"),
        });
    }
    let rest = why.strip_prefix("the server answered error ")?;
    let n: i64 = rest.split(':').next()?.parse().ok()?;
    Some(format!("JSON-RPC error {n}"))
}

/// The one line a conversation that attached `server` reads when it fails.
pub(crate) fn failed_note(server: &str, why: &str) -> String {
    let refused = refusal(why);
    let how = match &refused {
        Some(r) => format!("it refused the connection with {r}"),
        None => "its connection did not come up".to_string(),
    };
    let sign_in = match refused
        .as_deref()
        .is_some_and(|r| r.starts_with("HTTP 401"))
    {
        true => {
            format!(
                "; if it wants a sign-in in a browser, it is attached again with a sign-in \
                 (`oauth`), and the owner then signs in once with `theseus mcp login {server}`"
            )
        }
        false => String::new(),
    };
    format!(
        "{}{DOWN}: {how}, and Theseus stopped trying for now (after {CRASHES_TO_FAIL} tries in a row, or when \
         a retry that came up fell over again). It tries again on its own every 10 to 30 minutes, and the owner can start it at once from \
         their own conversation (the `mcp_restart` tool) or with `theseus mcp restart \
         {server}`{sign_in}.",
        about(server)
    )
}

/// The one line a conversation that attached `server` reads when its
/// sign-in is lost: `why` is the daemon's own words (`mcp::oauth`).
pub(crate) fn sign_in_note(server: &str, why: &str) -> String {
    format!(
        "{}{DOWN}: {why}, so it needs a sign-in again, and Theseus stopped trying. The owner \
         signs in once with `theseus mcp login {server}`, from their own terminal.",
        about(server)
    )
}

/// The one line a conversation that was told `server` is not connected reads
/// when it is ready again (issue 74), with when, on the daemon's clock.
pub(crate) fn connected_note(server: &str, since_ms: u64) -> String {
    let l = crate::wake::local(since_ms);
    format!(
        "{}{UP} since {:04}-{:02}-{:02} {:02}:{:02}: its tools are offered again, and the \
         earlier note that it was not connected no longer holds.",
        about(server),
        l.year,
        l.month,
        l.day,
        l.hour,
        l.minute
    )
}

/// Whether the last thing the conversation `session` was told of `server` is
/// that it is not connected: its newest note about the server, read from the
/// store, says so. False when it was told it is connected again, or nothing.
/// The board asks once per server and start, then keeps the answer
/// (`McpBoard::remembered`).
fn told_down(core: &crate::rpc::Core, session: &str, server: &str) -> anyhow::Result<bool> {
    #[cfg(test)]
    core.mcp
        .last_word_reads
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let store = &core.store;
    let about = about(server);
    let said = |n: &Node| -> Option<bool> {
        let rest = match (&n.body, n.author.as_deref(), n.origin) {
            (Body::UserMessage { text, .. }, Some(NOTE_AUTHOR), Origin::Harness) => {
                text.strip_prefix(about.as_str())?
            }
            _ => return None,
        };
        match (rest.starts_with(DOWN), rest.starts_with(UP)) {
            (true, _) => Some(true),
            (_, true) => Some(false),
            _ => None,
        }
    };
    let last = store.last_node_holding(session, ABOUT, |n| said(n).is_some())?;
    Ok(last.and_then(|n| said(&n)).unwrap_or(false))
}

/// How many seconds a note waits for a running turn of its conversation.
const NOTE_TRIES: u32 = 3_600;

/// Write `node` into `session` once no turn of it runs, tried each second, as
/// a publish waits, so a turn's own transcript stays the store's: true once
/// written. A failure or a lost sign-in gives up after `tries` seconds, as
/// on main; the note that a server is back (`tries` None) waits as long as
/// the turn runs, until the daemon stops (`stop`), since it is the note the
/// conversation needs and no other event would write it (issue 74).
async fn write_when_free(
    core: Arc<crate::rpc::Core>,
    session: String,
    node: Node,
    tries: Option<u32>,
    mut stop: tokio::sync::watch::Receiver<bool>,
) -> bool {
    let mut tried = 0u32;
    loop {
        let (c, s, n) = (core.clone(), session.clone(), node.clone());
        match tokio::task::spawn_blocking(move || write_note(&c, &s, &n)).await {
            Ok(Ok(true)) => return true,
            Ok(Ok(false)) => {}
            Ok(Err(e)) => {
                tracing::warn!(error = %format!("{e:#}"), "the note of an MCP server was not written");
                return false;
            }
            Err(_) => return false,
        }
        tried += 1;
        if tries.is_some_and(|t| tried >= t) {
            tracing::warn!(
                "the note of an MCP server was not written: its conversation's turn ran on"
            );
            return false;
        }
        tokio::select! {
            () = tokio::time::sleep(std::time::Duration::from_secs(1)) => {}
            _ = stop.wait_for(|stopped| *stopped) => return false,
        }
    }
}

/// Write `node` into `session`, in a frame of its execution: false while a
/// turn holds it, so the caller tries again.
pub(crate) fn write_note(
    core: &crate::rpc::Core,
    session: &str,
    node: &Node,
) -> anyhow::Result<bool> {
    let exec = core
        .store
        .get_session::<crate::session::SessionRecord>(session)?
        .and_then(|r| r.execution_id);
    let Some(exec) = exec else {
        core.store.append(&[node.record()?])?;
        return Ok(true);
    };
    let mut wrote = false;
    core.kernel.frame(&[&exec], |k| {
        if k.holds_turn(&exec) {
            return Ok(());
        }
        k.stage(&[node.record()?])?;
        wrote = true;
        Ok(())
    })?;
    Ok(wrote)
}

/// The most trials' lists kept at once.
const MAX_KEPT: usize = 16;

/// Who attached a server, and when.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Attached {
    /// Who answered the card with a yes.
    pub by: String,
    /// What they answered through.
    pub via: String,
    pub at_ms: u64,
    /// The conversation the server was asked for in.
    pub session_id: String,
}

/// Every attached server, by name.
pub type AttachedSet = BTreeMap<String, Attached>;

impl McpBoard {
    /// Load the server `name` of `cfg` live, offering `stored` at once and
    /// only the tools in `acked` (all it lists, when none), and start it if
    /// the board has started. One of that name already loaded is replaced.
    pub fn load_attached(
        self: &Arc<Self>,
        name: &str,
        cfg: McpServerConfig,
        stored: Option<StoredList>,
        acked: Option<Vec<String>>,
    ) {
        let server = Arc::new(Server {
            acked,
            ..Server::new(name, &cfg, stored)
        });
        // A sign-in loaded for an earlier server of that name is read again.
        self.signed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(name);
        self.put_loaded(name, server);
    }

    /// Whether a server of this name is on the board, configured or loaded.
    pub fn has_server(&self, name: &str) -> bool {
        self.servers.contains_key(name) || self.is_loaded(name)
    }

    /// Whether the server `name` was started from the file at the daemon's
    /// start, so that only a restart ends it.
    pub fn is_configured(&self, name: &str) -> bool {
        self.servers.contains_key(name)
    }

    /// Whether this daemon has loaded the `[secrets]` entry `name`: one added
    /// to the file since its start is not known to it until it restarts.
    pub fn knows_secret(&self, name: &str) -> bool {
        self.secrets.states().contains_key(name)
    }

    /// The names of the tools the server `name` offers now.
    pub fn offered_tools(&self, name: &str) -> Vec<String> {
        let found = self.servers.get(name).cloned().or(self.loaded_server(name));
        let Some(s) = found else { return Vec::new() };
        let tools = s.live().tools.clone();
        tools
            .into_iter()
            .filter(|t| s.offers(&t.name))
            .map(|t| t.name)
            .collect()
    }

    /// Keep what the trial of the server `name` listed, to offer at once when
    /// the owner says yes. In memory only, and few: a daemon that restarts
    /// before the answer loads the server and lists it again.
    pub fn keep_listed(&self, name: &str, list: StoredList) {
        let mut kept = self.listed.lock().unwrap_or_else(PoisonError::into_inner);
        if kept.len() >= MAX_KEPT {
            kept.clear();
        }
        kept.insert(name.to_string(), list);
    }

    /// What the trial of `name` listed, once.
    pub fn take_listed(&self, name: &str) -> Option<StoredList> {
        self.listed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(name)
    }

    /// Who attached which server, replacing what the board knew.
    pub fn note_attached(&self, set: AttachedSet) {
        *self.attached.lock().unwrap_or_else(PoisonError::into_inner) = set;
    }

    /// Tell the conversation that attached `server` that it failed, with
    /// `why` in the daemon's words ([`failed_note`]): a note in that session,
    /// as a keep card's end is told (`vault_keep::told`), written off the
    /// runtime's workers. A server no conversation attached tells none.
    pub(super) fn tell_failed(&self, server: &str, why: &str) {
        if self.signs_in(server) {
            return self.tell(server, failed_note(server, why));
        }
        // A server with no sign-in: stored and delivered exactly as on main,
        // in its turn among the server's notes.
        let Some(session) = self.attaching_session(server) else {
            return;
        };
        let Some(core) = self.core.get().and_then(Weak::upgrade) else {
            return;
        };
        let text = failed_note(server, why);
        let node = Node::relayed(&session, None, Origin::Harness, NOTE_AUTHOR, &text);
        let (board, name, told) = (core.clone(), server.to_string(), session);
        let write = move || match node.record().and_then(|r| core.store.append(&[r])) {
            Ok(_) => board.mcp.remember(&name, &told, true),
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "the note of a failed MCP server was not written");
            }
        };
        match tokio::runtime::Handle::try_current() {
            Ok(rt) => {
                let (before, done) = self.note_turn(server);
                rt.spawn(async move {
                    let _done = done;
                    if let Some(before) = before {
                        let _ = before.await;
                    }
                    let _ = tokio::task::spawn_blocking(write).await;
                });
            }
            Err(_) => write(),
        }
    }

    /// Keep what `session` was last told of `server` (`down`: that it is not
    /// connected), as a note about it is written.
    fn remember(&self, server: &str, session: &str, down: bool) {
        self.last_told
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(server.to_string(), (session.to_string(), down));
    }

    /// What `session` was last told of `server`, when this daemon knows it.
    fn remembered(&self, server: &str, session: &str) -> Option<bool> {
        self.last_told
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(server)
            .filter(|(s, _)| s == session)
            .map(|(_, down)| *down)
    }

    /// The conversation that attached `server`, when one did.
    fn attaching_session(&self, server: &str) -> Option<String> {
        let set = self.attached.lock().unwrap_or_else(PoisonError::into_inner);
        set.get(server)
            .map(|a| a.session_id.clone())
            .filter(|s| !s.is_empty())
    }

    /// A place in `server`'s line of notes, taken when a note is asked for: the
    /// end of the note before it to wait for, and this note's own end to give
    /// the next. So one server's notes are written in the order they were asked
    /// for, whichever task runs first, and a note that waits for a running turn
    /// holds the next behind it (issue 74). A note whose task ends any way at
    /// all, a panic included, lets the next go.
    fn note_turn(
        &self,
        server: &str,
    ) -> (
        Option<tokio::sync::oneshot::Receiver<()>>,
        tokio::sync::oneshot::Sender<()>,
    ) {
        let (done, next) = tokio::sync::oneshot::channel();
        let before = self
            .note_order
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(server.to_string(), next);
        (before, done)
    }

    /// Tell the conversation that attached `server` that it is connected again
    /// ([`connected_note`]), when the last thing it was told of the server is
    /// that it is not ([`told_down`]): once, since the note then says
    /// otherwise, and never for a server that comes up with nothing told. The
    /// last word is read from the conversation's notes in the store, so a
    /// failure a daemon told before it restarted is answered by the next one;
    /// it is read once per server and start, and kept as notes are written.
    /// The note waits for a running turn as long as the turn runs.
    pub(super) fn tell_ready(&self, server: &str) {
        let Some(session) = self.attaching_session(server) else {
            return;
        };
        let Some(core) = self.core.get().and_then(Weak::upgrade) else {
            return;
        };
        let text = connected_note(server, theseus_protocol::now_unix_ms());
        let node = Node::relayed(&session, None, Origin::Harness, NOTE_AUTHOR, &text);
        let server = server.to_string();
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            let down = self
                .remembered(&server, &session)
                .unwrap_or_else(|| told_down(&core, &session, &server).unwrap_or(false));
            if down && write_note(&core, &session, &node).unwrap_or(false) {
                self.remember(&server, &session, false);
            }
            return;
        };
        let (before, done) = self.note_turn(&server);
        let stop = self.stop.subscribe();
        rt.spawn(async move {
            let _done = done;
            if let Some(before) = before {
                let _ = before.await;
            }
            let down = match core.mcp.remembered(&server, &session) {
                Some(down) => down,
                None => {
                    let (c, s, n) = (core.clone(), session.clone(), server.clone());
                    match tokio::task::spawn_blocking(move || told_down(&c, &s, &n)).await {
                        Ok(Ok(down)) => down,
                        Ok(Err(e)) => {
                            tracing::warn!(error = %format!("{e:#}"), "the notes of an MCP server's conversation were not read");
                            return;
                        }
                        Err(_) => return,
                    }
                }
            };
            let back = !down || write_when_free(core.clone(), session.clone(), node, None, stop).await;
            if back {
                core.mcp.remember(&server, &session, false);
            }
        });
    }

    /// Whether the configured or loaded server `server` signs in (`oauth`):
    /// its notes wait for a running turn of their conversation (`tell`).
    fn signs_in(&self, server: &str) -> bool {
        self.servers
            .get(server)
            .cloned()
            .or_else(|| self.loaded_server(server))
            .is_some_and(|s| s.cfg.oauth.is_some())
    }

    /// Tell the conversation that attached `server` that its sign-in is lost
    /// ([`sign_in_note`]), as a failure is told.
    pub(super) fn tell_sign_in(&self, server: &str, why: &str) {
        self.tell(server, sign_in_note(server, why));
    }

    fn tell(&self, server: &str, text: String) {
        let Some(session) = self.attaching_session(server) else {
            return;
        };
        let Some(core) = self.core.get().and_then(Weak::upgrade) else {
            return;
        };
        let node = Node::relayed(&session, None, Origin::Harness, NOTE_AUTHOR, &text);
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            if write_note(&core, &session, &node).unwrap_or(false) {
                self.remember(server, &session, true);
            }
            return;
        };
        // A turn of that conversation may be running (a sign-in is most often
        // lost in a call of its own): the note waits for its end, as a publish
        // does, so the turn's own transcript stays the store's.
        let (before, done) = self.note_turn(server);
        let stop = self.stop.subscribe();
        let name = server.to_string();
        rt.spawn(async move {
            let _done = done;
            if let Some(before) = before {
                let _ = before.await;
            }
            let told = session.clone();
            if write_when_free(core.clone(), session, node, Some(NOTE_TRIES), stop).await {
                core.mcp.remember(&name, &told, true);
            }
        });
    }

    /// Health's and `theseus mcp`'s words for who attached `status`'s server.
    pub(super) fn mark_attached(&self, status: &mut theseus_protocol::mcp::McpServerStatus) {
        let set = self.attached.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(a) = set.get(&status.name) {
            status.attached_by = Some(format!("{} through {}", a.by, a.via));
            status.attached_at_ms = Some(a.at_ms);
        }
    }
}
