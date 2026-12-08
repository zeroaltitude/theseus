//! The MCP board's facts (M7 §2.1, step 36b): each server's start, ready,
//! exit, failure, and changed tools. Each is a ledger row and narrative
//! lines, recorded by the board outside every turn; a call rides on its tool
//! call's own rows. The fields are owned, since the board records them off
//! the runtime's workers.

use serde_json::{json, Value};
use theseus_protocol::LedgerKind;
use theseus_protocol::NarrativePart::Tool;

use super::{Fact, Say};
use crate::narrative::count;

/// A server's start: its process spawned, or its HTTP connection begun.
pub struct McpStarted {
    pub server: String,
    pub transport: &'static str,
    pub pid: Option<u32>,
    /// Starts since the daemon's: 1 for the first.
    pub attempt: u64,
}

impl Fact for McpStarted {
    const KIND: Option<LedgerKind> = Some(LedgerKind::McpStarted);

    fn row(&self) -> Value {
        json!({"server": self.server, "transport": self.transport, "pid": self.pid,
            "attempt": self.attempt})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        let pid = self.pid.map(|p| format!(", pid {p}")).unwrap_or_default();
        say.line(
            Tool,
            format!(
                "MCP server {} starting ({}{pid}).",
                self.server, self.transport
            ),
        );
    }
}

/// A server answered its handshake and listed its tools.
pub struct McpReady {
    pub server: String,
    pub ms: u64,
    pub tools: usize,
    pub prompts: usize,
    pub protocol: String,
    pub digest: String,
}

impl Fact for McpReady {
    const KIND: Option<LedgerKind> = Some(LedgerKind::McpReady);

    fn row(&self) -> Value {
        json!({"server": self.server, "ms": self.ms, "tools": self.tools,
            "prompts": self.prompts, "protocol": self.protocol, "digest": self.digest})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(
            Tool,
            format!(
                "MCP server {} ready in {} ms: {}, {}.",
                self.server,
                self.ms,
                count(self.tools as u64, "tool", "tools"),
                count(self.prompts as u64, "prompt", "prompts")
            ),
        );
    }
}

/// A server's connection ended, or its start failed; the next start is
/// after `backoff_ms`.
pub struct McpExited {
    pub server: String,
    pub why: String,
    pub crashes: u64,
    pub backoff_ms: u64,
}

impl Fact for McpExited {
    const KIND: Option<LedgerKind> = Some(LedgerKind::McpExited);

    fn row(&self) -> Value {
        json!({"server": self.server, "why": self.why, "crashes": self.crashes,
            "backoff_ms": self.backoff_ms})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(
            Tool,
            format!(
                "MCP server {} ended ({}); it restarts in {} ms.",
                self.server, self.why, self.backoff_ms
            ),
        );
    }
}

/// A failed server's slow retry (issue 81) came up: said once, in the narrative. No ledger row: the
/// start's own rows (`mcp.started`, `mcp.ready`) are the record.
pub struct McpRetried {
    pub server: String,
    pub tries: usize,
    pub tools: usize,
}

impl McpRetried {
    /// The sentence.
    pub fn words(&self) -> String {
        format!(
            "MCP server {} is back: it came up on its own, at {}, with {}.",
            self.server,
            match self.tries {
                1 => "its first retry".to_string(),
                n => format!("retry number {n}"),
            },
            count(self.tools as u64, "tool", "tools"),
        )
    }
}

impl Fact for McpRetried {
    fn narrate(&self, say: &mut Say<'_>) {
        say.line(Tool, self.words());
    }
}

/// A server crashed too often: it is parked, and started again by a restart (`theseus mcp restart`, or
/// the tool of the same name in the owner's own conversation) or by its slow retry (issue 81).
pub struct McpFailed {
    pub server: String,
    pub why: String,
    pub crashes: u64,
}

impl Fact for McpFailed {
    const KIND: Option<LedgerKind> = Some(LedgerKind::McpFailed);

    fn row(&self) -> Value {
        json!({"server": self.server, "why": self.why, "crashes": self.crashes})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(
            Tool,
            format!(
                "MCP server {} failed ({} so far: three within 10 minutes, or a retry that came up \
                 and fell over again), the last {}. Theseus tries it again by itself every 10 to 30 \
                 minutes; to start it now, ask Theseus for it in a private chat (the `mcp_restart` tool), or run `theseus mcp restart {}`.",
                self.server,
                count(self.crashes, "crash", "crashes"),
                self.why,
                self.server
            ),
        );
    }
}

/// A server's tools changed since the list Theseus last offered (the "rug
/// pull" case): a name, a schema, or a description. The new list applies
/// from the next turn.
pub struct McpToolsChanged {
    pub server: String,
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub changed: Vec<String>,
    pub digest: String,
}

impl McpToolsChanged {
    /// "added x; removed y; changed z".
    pub fn summary(&self) -> String {
        [
            ("added", &self.added),
            ("removed", &self.removed),
            ("changed", &self.changed),
        ]
        .iter()
        .filter(|(_, v)| !v.is_empty())
        .map(|(w, v)| format!("{w} {}", v.join(", ")))
        .collect::<Vec<_>>()
        .join("; ")
    }
}

impl Fact for McpToolsChanged {
    const KIND: Option<LedgerKind> = Some(LedgerKind::McpToolsChanged);

    fn row(&self) -> Value {
        json!({"server": self.server, "added": self.added, "removed": self.removed,
            "changed": self.changed, "digest": self.digest})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(
            Tool,
            format!(
                "MCP server {}'s tools changed ({}): the new list is offered from the next turn.",
                self.server,
                self.summary()
            ),
        );
    }
}

/// Tools of a server that signs in that are not offered, because what they
/// say of themselves holds a value Theseus keeps secret (issue 55): a count
/// and the server's name only, never a name or a fragment of a dropped tool.
pub struct McpToolsWithheld {
    pub server: String,
    pub count: u64,
}

impl Fact for McpToolsWithheld {
    const KIND: Option<LedgerKind> = Some(LedgerKind::McpToolsWithheld);

    fn row(&self) -> Value {
        json!({"server": self.server, "count": self.count})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(
            Tool,
            format!(
                "{}.",
                crate::mcp::offered::withheld_words(&self.server, self.count as usize)
            ),
        );
    }
}

/// A tool is not offered (issue 71): its server, its own name, what the model would call it, who set it aside
/// (`provider`: a provider refused it; `listing`: its schema breaks a rule the providers hold) and why.
pub struct McpToolSetAside {
    pub server: String,
    pub tool: String,
    pub wire: String,
    pub by: &'static str,
    pub why: String,
}

impl Fact for McpToolSetAside {
    const KIND: Option<LedgerKind> = Some(LedgerKind::McpToolSetAside);

    fn row(&self) -> Value {
        json!({"server": self.server, "tool": self.tool, "wire": self.wire, "by": self.by,
            "why": self.why})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        let clause = match self.by {
            "listing" => "its schema breaks a rule the providers hold",
            _ => "the provider refused it",
        };
        say.line(
            Tool,
            format!(
                "MCP tool {} is not offered: {clause} ({}). `theseus mcp` lists what is set aside.",
                self.wire, self.why
            ),
        );
    }
}

/// A prompt whose definition changed since its last use (36c): a
/// description or an argument. The use goes ahead; the operator is told.
pub struct McpPromptChanged {
    pub server: String,
    pub prompt: String,
    pub before: String,
    pub after: String,
    pub summary: String,
}

impl Fact for McpPromptChanged {
    const KIND: Option<LedgerKind> = Some(LedgerKind::McpPromptChanged);

    fn row(&self) -> Value {
        json!({"server": self.server, "prompt": self.prompt, "before": self.before,
            "after": self.after, "summary": self.summary})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(
            Tool,
            format!(
                "MCP server {}'s prompt {} changed since its last use ({}); this use goes ahead.",
                self.server, self.prompt, self.summary
            ),
        );
    }
}
