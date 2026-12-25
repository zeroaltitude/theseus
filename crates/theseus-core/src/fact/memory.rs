//! The memory pass's facts (M6 step 31a, design §2.6, §2.8): what a node
//! names (`memory.labeled`) and the gate's decision with the neighbours it
//! saw (`memory.gated`), each keyed by the node and scoped
//! `memory:<session>`, so a session's next pass reads what is done with one
//! scan of its own; what the judge said of it at night (`memory.sorted`, keyed `sorted:<node>`); and whether a recalled
//! item was used (`memory.used`), scoped `recall:<session>` with the session's recalls.
//! Rows only: the pass runs after the turn, and a surface reads them.

use serde::Serialize;
use serde_json::{json, Value};
use theseus_protocol::LedgerKind;

use super::Fact;
use crate::memory_pass::attribution::Use;

/// The scope of a session's labels and gate decisions.
pub fn scope(session_id: &str) -> String {
    format!("memory:{session_id}")
}

/// A node as memory took it in: what it names, and whose text it is. Rows from before issue 174's number 9 also hold
/// a kind, a durability, a volatile mark and a correction, read off lists of words.
pub struct MemoryLabeled<'a> {
    pub node_id: &'a str,
    pub position: u64,
    /// The node's kind as the index names it (`user_message`).
    pub body: &'a str,
    /// The entity field's terms (`path:…`, `commit:…`), from the tender.
    pub about: &'a [String],
    /// It holds outside text (DD5).
    pub external: bool,
    /// `None`: the tender named its entities; else why it could not.
    pub entities_unavailable: Option<&'a str>,
}

impl Fact for MemoryLabeled<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::MemoryLabeled);

    fn row(&self) -> Value {
        let mut v = json!({
            "node_id": self.node_id, "position": self.position, "body": self.body, "about": self.about,
            "trust": if self.external { "external" } else { "own" },
        });
        if let Some(why) = self.entities_unavailable {
            v["entities_unavailable"] = json!(why);
        }
        v
    }
}

/// The key of what the night said of `node`: with one it is not asked about again.
pub fn sorted_key(node: &str) -> String {
    format!("sorted:{node}")
}

/// What the judge said of a thing memory took in ([`crate::memory_pass::night`]).
pub struct MemorySorted<'a> {
    pub node_id: &'a str,
    /// `high` (kept at hand), `medium`, or `floor` (let go), which the index reads.
    pub durability: &'a str,
    /// The older node it sets right.
    pub corrects: Option<&'a str>,
    pub judgment: &'a str,
}

impl Fact for MemorySorted<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::MemorySorted);

    fn row(&self) -> Value {
        json!({
            "node_id": self.node_id, "durability": self.durability, "corrects": self.corrects,
            "judgment": self.judgment,
        })
    }
}

/// One neighbour the gate saw.
#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize)]
pub struct Seen {
    pub node_id: String,
    pub session_id: String,
    pub kind: String,
    pub cosine: f64,
}

/// The gate's decision for a node, and the neighbours it saw.
pub struct MemoryGated<'a> {
    pub node_id: &'a str,
    /// `store`, `same_entity`, or `unavailable` (`supersedes` in rows from before issue 174's number 9).
    pub decision: &'a str,
    /// The edge's other end.
    pub to: Option<&'a str>,
    pub neighbours: &'a [Seen],
    /// The science and its parameters (`baseline@…`), whose thresholds
    /// decided.
    pub science: &'a str,
    pub merge_cosine: f32,
    pub supersede_cosine: f32,
    /// Why the gate did not run.
    pub why: Option<&'a str>,
}

impl Fact for MemoryGated<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::MemoryGated);

    fn row(&self) -> Value {
        json!({
            "node_id": self.node_id, "decision": self.decision, "to": self.to,
            "neighbours": self.neighbours,
            "science": self.science, "merge_cosine": self.merge_cosine,
            "supersede_cosine": self.supersede_cosine, "why": self.why,
        })
    }
}

/// A recalled item's attribution: whether the turn used it, and why.
pub struct MemoryUsed<'a> {
    pub recall_id: &'a str,
    pub arm: &'a str,
    /// The recalled node, and its session.
    pub node_id: &'a str,
    pub source_session: &'a str,
    pub used: &'a Use,
    pub entities_unavailable: Option<&'a str>,
}

impl Fact for MemoryUsed<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::MemoryUsed);

    fn row(&self) -> Value {
        json!({
            "recall_id": self.recall_id, "arm": self.arm, "node_id": self.node_id,
            "source_session": self.source_session, "used": self.used.used, "by": self.used.by,
            "entities_unavailable": self.entities_unavailable,
        })
    }
}

/// One memory read by an MCP client (theseus-02i1h), or by the owner's
/// terminal through `history.read` (issue 44): who asked, with which tool, a
/// digest of the words (never the words), and how many hits answered.
/// Scoped `memory.read`; the principal is `mcp`, or `cli` for the terminal.
pub struct MemoryRead<'a> {
    pub principal: &'a str,
    pub client: Option<&'a str>,
    /// `context_history`; an older row may name `memory_search` or
    /// `memory_get`, the MCP tools that went (issue 46).
    pub tool: &'a str,
    /// The first 16 hex digits of the SHA-256 of the words, the id or the
    /// session asked for.
    pub digest: &'a str,
    pub hits: u64,
    pub ok: bool,
}

impl Fact for MemoryRead<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::MemoryRead);

    fn row(&self) -> Value {
        json!({
            "principal": self.principal, "client": self.client, "tool": self.tool,
            "digest": self.digest, "hits": self.hits, "ok": self.ok,
        })
    }
}

/// A reply's citation (theseus-ejdk): a handle the reply wrote that the
/// turn's recall gave, resolved to the node it names. One row a handle,
/// scoped `recall:<session>` beside the turn's `memory.used` rows. A handle
/// the turn was not given is no citation and has no row.
pub struct MemoryCited<'a> {
    pub recall_id: &'a str,
    /// `m:a1b2c3`, as the reply wrote it between brackets.
    pub handle: &'a str,
    pub node_id: &'a str,
    pub source_session: &'a str,
}

impl Fact for MemoryCited<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::MemoryCited);

    fn row(&self) -> Value {
        json!({
            "recall_id": self.recall_id, "handle": self.handle, "node_id": self.node_id,
            "source_session": self.source_session,
        })
    }
}
