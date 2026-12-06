//! The tools a server lists that are not offered (issue 71, lines 2 and 3).
//!
//! A provider that cannot take one tool's schema refuses the whole request, and names the tool only by its place in
//! the request (`tools.17.custom.input_schema: ...`). The refusal is not transient, so every later turn that offered
//! the tool failed the same way, in every private place, and nothing said which tool or why. Now a tool is set
//! aside, and the others carry on, in either of two ways:
//!
//! - **A provider's 400 names it** (line 2): [`named`] reads the places a 400 names, [`McpCatalog::refuse`] sets that
//!   one tool aside, and the turn that met the 400 goes on without it (`turn/aside_step.rs`).
//! - **Its listing breaks a rule the providers hold** (line 3): when a server lists its tools the catalog is rebuilt,
//!   and a tool whose schema `schema_check::check` says no to is left out of it, with the reason.
//!
//! Either way the catalog stops offering the tool to every session, the owner is told once (the tool's name and why,
//! never its place in a request), and `theseus mcp` and health say which tools are set aside and why.
//!
//! One a provider refused is held while its server lists it with the definition that was refused: a changed listing
//! offers it again, and a restart forgets it (the first request that carries it meets the 400 again). One the
//! listing check refused is read again at every listing, so it is offered again as soon as the listing passes.
//!
//! Only an MCP tool is set aside by a provider, and only for a 400 about the tool's own definition (its schema, name
//! or description): a 400 about anything else in the request is not this tool's, and fails the turn as it did.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use theseus_protocol::mcp::McpToolAside;

use super::{Listed, McpBoard, McpCatalog, McpTool};
use crate::fact::mcp::McpToolSetAside;

/// The most tools one turn sets aside before it fails as it did: a provider names one tool a 400, so a server whose
/// tools it refuses one at a time costs a refused call each, and a server with hundreds must not make a turn of them.
pub const PER_TURN: usize = 16;

/// The most characters of the provider's words about a tool that are kept.
const WORDS_MAX: usize = 300;

/// The most characters of a tool's own name that are said (a server chooses it, and a name is rarely over 64).
const NAME_MAX: usize = 100;

/// The most tools of one server one listing says a row and a log line of: a server may list thousands the providers
/// refuse, and the owner is told once, with their number, and finds each in `theseus mcp`.
pub const SAY_MAX: usize = 20;

/// What stands for a tool's name where something its server said of it holds a value Theseus keeps.
pub const WITHHELD_NAME: &str = "(withheld)";

/// What is said in place of the words about such a tool.
pub const WITHHELD: &str = "not shown: its definition holds a value Theseus keeps";

/// The most tools said already that are remembered (see [`Said`]).
const SAID_MAX: usize = 4_096;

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

/// `text` as a notice, a row and a log say it: one line, at most `max` characters, and masked of every value Theseus
/// keeps (`McpTool::masked`).
fn shown(tool: &McpTool, text: &str, max: usize) -> String {
    let one_line: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    tool.masked(&crate::scrub::safe::head_marked(one_line.trim(), max))
}

/// The tools the listing check left out that were said, each by a digest of its name and its reason: a server that
/// lists a tool with a new reason every time costs a few bytes each, and never more than [`SAID_MAX`] of them (past
/// it the memory starts again, and a tool still left out is said once more).
#[derive(Default)]
pub struct Said(Mutex<BTreeSet<u64>>);

impl Said {
    /// Whether `wire` left out for `why` is new, and so now said.
    pub fn first(&self, wire: &str, why: &str) -> bool {
        let mut seen = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if seen.len() >= SAID_MAX {
            seen.clear();
        }
        let digest = Sha256::digest(format!("{wire}\n{why}").as_bytes());
        seen.insert(u64::from_be_bytes(
            digest[..8].try_into().unwrap_or_default(),
        ))
    }

    /// How many are remembered (a test's count).
    pub fn len(&self) -> usize {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// The digest of a tool's definition as its server listed it: its name, description and schema. A refusal holds only
/// while the listing says this.
pub fn definition_digest(t: &Listed) -> String {
    let one = json!([t.name, t.description, t.input_schema]);
    hex::encode(&Sha256::digest(one.to_string().as_bytes())[..8])
}

/// Who set a tool aside.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    /// Its schema breaks a rule the providers hold, read when its server listed it.
    Listing,
    /// A provider's 400 named it.
    Provider,
}

impl By {
    pub fn as_str(self) -> &'static str {
        match self {
            By::Listing => "listing",
            By::Provider => "provider",
        }
    }
}

/// A tool a server lists that is not offered.
#[derive(Debug, Clone, PartialEq)]
pub struct Aside {
    pub server: String,
    /// The tool's own name, at its server.
    pub tool: String,
    /// `mcp__<server>__<tool>`.
    pub wire: String,
    pub by: By,
    /// What the provider said of it, or what is wrong with it, in words.
    pub why: String,
    /// When the provider refused it, in ms since the epoch: none for a listing's.
    pub at_ms: Option<u64>,
    /// The digest of the definition it was set aside under ([`definition_digest`]).
    pub digest: String,
}

impl Aside {
    /// What follows "<tool> is not offered": the clause that says why.
    pub fn summary(&self) -> String {
        match self.by {
            By::Provider => format!("the provider refused it ({})", self.why),
            By::Listing => format!("its schema breaks a rule the providers hold ({})", self.why),
        }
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
            by: self.by.as_str().into(),
            why: self.why.clone(),
            at_ms: self.at_ms,
        }
    }

    /// The row and the narrative line that say it was set aside.
    pub fn fact(&self) -> McpToolSetAside {
        McpToolSetAside {
            server: self.server.clone(),
            tool: self.tool.clone(),
            wire: self.wire.clone(),
            by: self.by.as_str(),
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

impl Aside {
    /// A tool the listing check left out, for `why` (`schema_check::check`'s words).
    pub(super) fn unfit(tool: &McpTool, why: &str) -> Aside {
        Aside::of(tool, By::Listing, why, None)
    }

    /// `tool` set aside by `by`, for `why`. Every word that says so is one line, bounded and masked of what Theseus
    /// keeps, whoever chose it (the tool's name and its fields are a server's, and the provider echoes some). Where
    /// anything the server said of the tool holds such a value, no word derived from it is shown at all: a name made
    /// of a value is changed on its way to a wire name, and a reason quotes a field one line and cut, so what is
    /// left of it matches no value to mask and shows most of it (the review of round 2). The tool is known by a
    /// digest of its definition instead, and what is said is that it is withheld.
    fn of(tool: &McpTool, by: By, why: &str, at_ms: Option<u64>) -> Aside {
        let digest = definition_digest(&tool.listed);
        let (name, wire, why) = match tool.holds_a_kept_value() {
            true => (
                WITHHELD_NAME.to_string(),
                theseus_mcp::names::wire_name(tool.server(), &format!("withheld_{}", &digest[..8])),
                WITHHELD.to_string(),
            ),
            false => (
                shown(tool, &tool.listed.name, NAME_MAX),
                shown(tool, &tool.wire, NAME_MAX),
                shown(tool, why, WORDS_MAX),
            ),
        };
        Aside {
            server: tool.server().to_string(),
            tool: name,
            wire,
            by,
            why,
            at_ms,
            digest,
        }
    }
}

impl McpBoard {
    /// Say each tool the listing check left out, once for a tool and a reason: a row and a line of the daemon's log
    /// each, and the owner, once a server (an `mcp_changed` notice that words it as a tool that is not offered, and
    /// counts the server's others), so that a server that lists many such tools is one notice, not many. Nothing
    /// is said before the board has a core to say it to (the stored lists are read as it is built): the rebuild at
    /// the server's first listing says it.
    pub(super) fn say_unfit(&self, asides: &[Aside]) {
        if asides.is_empty() || self.core.get().and_then(Weak::upgrade).is_none() {
            return;
        }
        let mut new: BTreeMap<&str, Vec<&Aside>> = BTreeMap::new();
        for a in asides {
            if self.aside_said.first(&a.wire, &a.why) {
                new.entry(&a.server).or_default().push(a);
            }
        }
        for (server, tools) in new {
            for a in tools.iter().take(SAY_MAX) {
                tracing::warn!(server = %a.server, tool = %a.wire, why = %a.why,
                    "an MCP tool's schema breaks a rule the providers hold, so it is not offered (issue 71)");
                self.record(a.fact());
            }
            if tools.len() > SAY_MAX {
                tracing::warn!(server, tools = tools.len() - SAY_MAX,
                    "more MCP tools of this server break a rule the providers hold, and are not offered either; \
                     `theseus mcp` lists each (issue 71)");
            }
            let mut body = tools[0].notice();
            if tools.len() > 1 {
                body["summary"] = Value::String(format!(
                    "{}; {} more tools of {server} are not offered either",
                    tools[0].summary(),
                    tools.len() - 1
                ));
            }
            self.notice(body);
        }
    }
}

/// What a provider's refusal of a tool did.
#[derive(Debug, Clone, PartialEq)]
pub enum Refusal {
    /// The tool is set aside now: tell the owner, and leave it out of the turn's request.
    New(Aside),
    /// It was set aside already (another turn's request carried a copy made before), its server no longer lists it,
    /// or lists it differently since the request was sent: leave it out of the turn's request, and say nothing.
    Held,
    /// Not an MCP tool of this board: not this lane's to set aside.
    Other,
}

/// What a catalog has set aside.
#[derive(Default)]
pub struct Asides(Mutex<Held>);

#[derive(Default)]
struct Held {
    /// What the last rebuild found wrong with the listings (`schema_check`), all of it every time.
    listing: Vec<Aside>,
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
        let held = self.aside.held();
        let mut all: Vec<Aside> = held
            .listing
            .iter()
            .chain(held.provider.values())
            .cloned()
            .collect();
        all.sort_by(|a, b| (&a.server, &a.tool).cmp(&(&b.server, &b.tool)));
        all
    }

    /// A provider refused the tool whose definition a request sent as `sent` (its `tools[n]`), in words of its own.
    /// It is set aside, and the catalog stops offering it at once, if it is still offered as that definition: a
    /// server that listed it differently since (a corrected one) has a tool the refusal says nothing of, and is
    /// left offered. The words are shown one line, bounded, and masked of every value Theseus keeps.
    pub fn refuse(&self, sent: &Value, words: &str, at_ms: u64) -> Refusal {
        let Some(wire) = sent["name"].as_str() else {
            return Refusal::Other;
        };
        let mut held = self.aside.held();
        let all = self.all();
        let Some(tool) = all.iter().find(|t| t.wire == wire) else {
            return match held.provider.contains_key(wire) || wire.starts_with(WIRE_PREFIX) {
                true => Refusal::Held,
                false => Refusal::Other,
            };
        };
        if !tool.offers_as(sent) {
            return Refusal::Held;
        }
        let aside = Aside::of(tool, By::Provider, words, Some(at_ms));
        held.provider.insert(wire.to_string(), aside.clone());
        self.set(all.iter().filter(|t| t.wire != wire).cloned().collect());
        Refusal::New(aside)
    }

    /// The tools a rebuild made, less those a provider refused and the listing still says as it did (a refusal of
    /// a tool the listing now says differently, or no longer lists, is forgotten), and the tools its check left out.
    pub(super) fn offer(&self, tools: Vec<Arc<McpTool>>, listing: Vec<Aside>) {
        let mut held = self.aside.held();
        let (refused, offered): (Vec<_>, Vec<_>) = tools.into_iter().partition(|t| {
            held.provider
                .get(&t.wire)
                .is_some_and(|a| a.digest == definition_digest(&t.listed))
        });
        held.provider
            .retain(|wire, _| refused.iter().any(|t| &t.wire == wire));
        held.listing = listing;
        self.set(offered);
    }
}

#[cfg(test)]
#[path = "tests_aside.rs"]
mod tests;
