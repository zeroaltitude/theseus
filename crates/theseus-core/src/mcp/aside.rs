//! The tools a server lists that are not offered (issue 71, line 2).
//!
//! A provider that cannot take one tool's schema refuses the whole request, and names the tool only by its place in
//! the request (`tools.17.custom.input_schema: ...`). The refusal is not transient, so every later turn that offered
//! the tool failed the same way, in every private place, and nothing said which tool or why. Now:
//!
//! - **A provider's 400 that names a tool of the request it refused** sets that one tool aside ([`named`] reads the
//!   places, [`McpCatalog::refuse`] sets it aside). The catalog stops offering it, from the next request of every
//!   session, and the turn that met the 400 goes on without it (`turn/aside_step.rs`). The owner is told once, naming
//!   the tool; `theseus mcp` and health say which tools are set aside and why.
//! - **It is offered again** when its server lists it with a different definition, since the listing is the one thing
//!   that can have changed what the provider refused. A restart forgets it, and the first request that carries it
//!   meets the 400 again, which sets it aside again.
//!
//! Only an MCP tool is set aside, and only for a 400 about the tool's own definition (its schema, name or
//! description): a 400 about anything else in the request is not this tool's, and fails the turn as it did.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use theseus_protocol::mcp::McpToolAside;

use super::{Listed, McpCatalog, McpTool};
use crate::fact::mcp::McpToolSetAside;

/// The most tools one turn sets aside before it fails as it did: a provider names one tool a 400, so a server whose
/// tools it refuses one at a time costs a refused call each, and a server with hundreds must not make a turn of them.
pub const PER_TURN: usize = 16;

/// The most characters of the provider's words about a tool that are kept.
const WORDS_MAX: usize = 300;

/// What a server that signs in is shown in place of words that hold a value Theseus keeps.
pub const WITHHELD: &str = "the words are not shown: they hold a value Theseus keeps secret";

/// What every MCP tool's wire name starts with (`theseus_mcp::names`).
const WIRE_PREFIX: &str = "mcp__";

/// The parts of a tool's own definition a provider names in a 400 that is about the tool.
const OWN_PARTS: [&str; 3] = ["input_schema", "name", "description"];

/// A tool a provider's 400 names in the request it refused: its place in the request's `tools`, and what the
/// provider said about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    pub index: usize,
    /// The provider's words after `tools.<n>.` (and its `custom.`), on one line, cut at [`WORDS_MAX`].
    pub words: String,
}

/// The tools of the request a provider's 400 names in a part of their own definition: `tools.17.custom.input_schema:
/// ...`, or the same without `custom.`. A path that goes anywhere else (`tools.2.cache_control`), a number that is
/// part of another word (`mytools.3.`), and a message with no such path name nothing, in the order named, each tool
/// once.
pub fn named(error: &str) -> Vec<Named> {
    let mut out: Vec<Named> = Vec::new();
    for (at, _) in error.match_indices("tools.") {
        let joined = error[..at]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.');
        let rest = &error[at + "tools.".len()..];
        let digits = rest.chars().take_while(char::is_ascii_digit).count();
        let after = rest[digits..].strip_prefix('.');
        let (false, true, Some(after)) = (joined, digits > 0, after) else {
            continue;
        };
        let after = after.strip_prefix("custom.").unwrap_or(after);
        let own = OWN_PARTS.iter().any(|part| {
            after.strip_prefix(*part).is_some_and(|r| {
                !r.chars()
                    .next()
                    .is_some_and(|c| c.is_alphanumeric() || c == '_')
            })
        });
        let Ok(index) = rest[..digits].parse::<usize>() else {
            continue;
        };
        if own && !out.iter().any(|n| n.index == index) {
            out.push(Named {
                index,
                words: words(after),
            });
        }
    }
    out
}

/// The provider's words on one line, bounded.
fn words(s: &str) -> String {
    let one_line: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    crate::scrub::safe::head_marked(one_line.trim(), WORDS_MAX)
}

/// The digest of a tool's definition as its server listed it: its name, description and schema. A refusal holds only
/// while the listing says this.
pub fn definition_digest(t: &Listed) -> String {
    let one = json!([t.name, t.description, t.input_schema]);
    hex::encode(&Sha256::digest(one.to_string().as_bytes())[..8])
}

/// A tool a server lists that is not offered.
#[derive(Debug, Clone, PartialEq)]
pub struct Aside {
    pub server: String,
    /// The tool's own name, at its server.
    pub tool: String,
    /// `mcp__<server>__<tool>`.
    pub wire: String,
    /// What the provider said of it, or what is wrong with it, in words.
    pub why: String,
    /// When the provider refused it, in ms since the epoch.
    pub at_ms: u64,
    /// The digest of the definition it was set aside under ([`definition_digest`]).
    pub digest: String,
}

impl Aside {
    /// What follows "<tool> is not offered": the clause that says why.
    pub fn summary(&self) -> String {
        format!("the provider refused it ({})", self.why)
    }

    /// One sentence, as the ledger's narrative and the log say it.
    pub fn words(&self) -> String {
        format!("{} is not offered: {}", self.wire, self.summary())
    }

    /// As `mcp.list` and `theseus mcp` carry it.
    pub fn info(&self) -> McpToolAside {
        McpToolAside {
            server: self.server.clone(),
            tool: self.tool.clone(),
            wire_name: self.wire.clone(),
            by: "provider".into(),
            why: self.why.clone(),
            at_ms: Some(self.at_ms),
        }
    }

    /// The row and the narrative line that say it was set aside.
    pub fn fact(&self) -> McpToolSetAside {
        McpToolSetAside {
            server: self.server.clone(),
            tool: self.tool.clone(),
            wire: self.wire.clone(),
            why: self.why.clone(),
        }
    }

    /// The notice the owner is told it by, once (`mcp_changed`, which the Discord binding words as a tool set
    /// aside when it carries `aside`).
    pub fn notice(&self) -> Value {
        json!({"kind": "mcp_changed", "server": self.server, "aside": self.wire,
            "summary": self.summary()})
    }
}

/// What a provider's refusal of a tool did.
#[derive(Debug, Clone, PartialEq)]
pub enum Refusal {
    /// The tool is set aside now: tell the owner, and leave it out of the turn's request.
    New(Aside),
    /// It was set aside already (another turn's request carried a copy made before), or its server no longer lists
    /// it: leave it out of the turn's request, and say nothing.
    Held,
    /// Not an MCP tool of this board: not this lane's to set aside.
    Other,
}

/// What a catalog has set aside.
#[derive(Default)]
pub struct Asides(Mutex<Held>);

#[derive(Default)]
struct Held {
    /// What providers refused, by wire name, kept while the listing's definition is the one refused.
    provider: BTreeMap<String, Aside>,
}

impl Asides {
    fn held(&self) -> std::sync::MutexGuard<'_, Held> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl McpCatalog {
    /// Everything set aside now, by server and tool.
    pub fn aside(&self) -> Vec<Aside> {
        let mut all: Vec<Aside> = self.aside.held().provider.values().cloned().collect();
        all.sort_by(|a, b| (&a.server, &a.tool).cmp(&(&b.server, &b.tool)));
        all
    }

    /// A provider refused the tool offered as `wire`, in words of its own. It is set aside, and the catalog stops
    /// offering it at once (`words` are shown as they are, but for a server that signs in, which never shows a value
    /// Theseus keeps: [`WITHHELD`] takes their place).
    pub fn refuse(&self, wire: &str, words: &str, at_ms: u64) -> Refusal {
        let mut held = self.aside.held();
        let all = self.all();
        let Some(tool) = all.iter().find(|t| t.wire == wire) else {
            return match held.provider.contains_key(wire) || wire.starts_with(WIRE_PREFIX) {
                true => Refusal::Held,
                false => Refusal::Other,
            };
        };
        let aside = Aside {
            server: tool.server().to_string(),
            tool: tool.listed.name.clone(),
            wire: tool.wire.clone(),
            why: tool.safe_words(words),
            at_ms,
            digest: definition_digest(&tool.listed),
        };
        held.provider.insert(wire.to_string(), aside.clone());
        self.set(all.iter().filter(|t| t.wire != wire).cloned().collect());
        Refusal::New(aside)
    }

    /// The tools a rebuild made, less those a provider refused and the listing still says as it did; a refusal of
    /// a tool the listing now says differently, or no longer lists, is forgotten.
    pub(super) fn offer(&self, tools: Vec<Arc<McpTool>>) {
        let mut held = self.aside.held();
        let (refused, offered): (Vec<_>, Vec<_>) = tools.into_iter().partition(|t| {
            held.provider
                .get(&t.wire)
                .is_some_and(|a| a.digest == definition_digest(&t.listed))
        });
        held.provider
            .retain(|wire, _| refused.iter().any(|t| &t.wire == wire));
        self.set(offered);
    }
}

#[cfg(test)]
#[path = "tests_aside.rs"]
mod tests;
