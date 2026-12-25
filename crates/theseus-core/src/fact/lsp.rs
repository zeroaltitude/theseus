//! The language-server board's facts (issue 143): what the board
//! (`crate::lsp`) records of each server it connects to. Each is a row and
//! nothing else, as the index tender's are: a connection lives outside every
//! turn, so it has no notification, sentence, or span of its own. Its hook
//! writes each row off the runtime's workers (`Core::build`'s `lsp_ledger`).
//! A request a tool makes is the call's `lsp.request` span (`LspRequest`), in
//! its turn.

use std::path::Path;

use serde_json::{json, Value};
use theseus_protocol::{LedgerKind, Span};

use super::Fact;

/// A server connected to, at the first need of it, or again after its
/// connection dropped.
pub struct LspConnected<'a> {
    pub server: &'a str,
    pub root: &'a Path,
    /// Its broker's socket.
    pub address: &'a Path,
    /// The server's process, as its broker says.
    pub pid: Option<u32>,
    /// It had loaded its project already.
    pub ready: bool,
    /// The broker's version, and the hash of the settings it started the server with.
    pub broker: &'a str,
    pub settings: &'a str,
}

impl Fact for LspConnected<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::LspConnected);

    fn row(&self) -> Value {
        json!({"server": self.server, "root": self.root.display().to_string(),
            "address": self.address.display().to_string(), "pid": self.pid, "ready": self.ready,
            "broker": self.broker, "settings": self.settings})
    }
}

/// A server that could not be connected to (asked again a minute or more
/// later, and said once while the reason holds), or whose connection ended
/// unasked (`pid` is then its process, and the next call connects once more).
pub struct LspFailed<'a> {
    pub server: &'a str,
    pub root: &'a Path,
    pub address: &'a Path,
    pub pid: Option<u32>,
    pub why: &'a str,
}

impl Fact for LspFailed<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::LspFailed);

    fn row(&self) -> Value {
        json!({"server": self.server, "root": self.root.display().to_string(),
            "address": self.address.display().to_string(), "pid": self.pid, "why": self.why})
    }
}

/// A request a tool made got no answer in time: it was cancelled at the
/// server (`$/cancelRequest`), which was otherwise left alone.
pub struct LspTimeout<'a> {
    pub server: &'a str,
    pub root: &'a Path,
    pub pid: Option<u32>,
    pub method: &'a str,
    pub after_ms: u64,
}

impl Fact for LspTimeout<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::LspTimeout);

    fn row(&self) -> Value {
        json!({"server": self.server, "root": self.root.display().to_string(), "pid": self.pid,
            "method": self.method, "after_ms": self.after_ms})
    }
}

/// The `lsp.request` span of one request a tool call made, under the call's
/// span, with its server and method (`lsp.server`, `lsp.method`), placed on
/// the turn's clock by its caller. Telemetry's `theseus.lsp.request.duration`
/// reads these spans.
pub fn request_span(server: &str, method: &str, outcome: &str, start_us: u64, end_us: u64) -> Span {
    Span {
        name: "lsp.request".into(),
        kind: "lsp".into(),
        start_us,
        end_us: Some(end_us),
        attrs: json!({"lsp.server": server, "lsp.method": method, "outcome": outcome}),
        children: Vec::new(),
    }
}
