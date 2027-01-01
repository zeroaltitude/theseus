//! A minimal tool set (issue 132; the owner, 2026-12-17: "Can't you use a minimal tool list with the cerebras
//! model?"). A turn's request carries the whole tool set its place offers, and on a small-window model that set is
//! the biggest part of the request. Three things may narrow what a turn is OFFERED, never what a tool may do once
//! called (the place, its ceiling, the gate and the floor still decide that):
//!
//! - **a profile's allowlist**, `[profiles.<name>] tools = [...]`: every turn that runs on the profile, a task's and
//!   a conversation's alike, is offered those tools and no other. Unset is the whole set, as before. A name that is
//!   not a tool is a config error (`Config::validate`).
//! - **a task's own list**, `profile.run`'s `tools`: the task handed to the profile is offered those tools, within
//!   the profile's own allowlist. It is kept under [`task_key`] in the frame that opens the task.
//! - **Jev's `tools` answer**: `reads` (route.v23) is a reply that only reads, and is offered [`READS`]: the files,
//!   the code and the conversation's own past, each read and never written.
//!
//! Each narrows the one before: the set a turn is offered is the place's, less what any of them leaves out. A
//! narrowed turn's tools are offered whole (no deferral: a small set has nothing to hide behind a search), and a
//! call the model makes to a tool outside the set is answered, not run, in words that say what the turn was offered
//! and why ([`Allowed::refusal`]).

use std::collections::BTreeSet;

use serde_json::Value;
use theseus_store::{kinds, NewRecord};

use crate::store::Store;
use crate::tool_set::Tools;

/// The small read-only set a reply Jev judged to read only is offered (issue 132, line 3): read a file, list a
/// folder, search files' text; the code tools that only read (`crate::lsp::READS`), since a question about code is
/// answered by reading; and the conversation's history, since a question about what was said is too. The place still
/// decides which of them exist there. A shell is not in it, even for a listing: it runs anything (the owner's call to
/// add).
pub const READS: &[&str] = &[
    "code.read",
    crate::view::history::HISTORY_TOOL,
    "fs.grep",
    "fs.list",
    "fs.read",
    "lsp.calls",
    "lsp.definition",
    "lsp.diagnostics",
    "lsp.hover",
    "lsp.implementations",
    "lsp.references",
    "lsp.symbols",
];

/// The tools the daemon registers that the config's catalog of `[policy.tools]` names does not list (issue 132): a
/// profile's `tools` may name them too. `config_change::tests_profile_run_tools` holds that every registered tool is a
/// name a profile may give.
pub const RUNTIME: &[&str] = &[
    crate::file_read::READ,
    crate::mcp::offer::OFFER,
    crate::proposals_offer::OFFER,
    crate::ask::OWNER_ASK,
    crate::policy::modes::PLAN_PRESENT,
    crate::policy::modes::PLAN_STEP,
    "tools.find",
    "tools.describe",
];

/// Why a turn's set was narrowed: each source that narrowed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum By {
    /// The profile's `tools`.
    Profile(String),
    /// The task's own list (`profile.run`'s `tools`).
    Task,
    /// Jev judged the reply to read only (route.v23's `tools = reads`).
    Reads,
}

/// The tools a turn may be offered, by canonical name, and what narrowed them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Allowed {
    pub names: BTreeSet<String>,
    pub by: Vec<By>,
}

impl Allowed {
    /// `prev` (None: nothing narrowed yet, the whole set) narrowed by `names`, for `why`.
    pub fn within(prev: Option<Self>, names: &[impl AsRef<str>], why: By) -> Option<Self> {
        let these: BTreeSet<String> = names.iter().map(|n| n.as_ref().to_string()).collect();
        Some(match prev {
            None => Self {
                names: these,
                by: vec![why],
            },
            Some(a) => Self {
                names: a.names.intersection(&these).cloned().collect(),
                by: a.by.into_iter().chain([why]).collect(),
            },
        })
    }

    /// Whether the tool `canonical` is in the set. The form of a verdict is: it does nothing but answer the harness's own
    /// question, it is put before a session that owes one alone, and a reviewer who may only read must be able to say no.
    pub fn has(&self, canonical: &str) -> bool {
        self.names.contains(canonical) || canonical == crate::verdict_form::TOOL
    }

    /// `tools` with only the definitions this set allows: `canonical` gives each definition's wire name its tool's
    /// name (none: not a tool this daemon knows, which is left out), sorted by wire name, so the bytes are the same
    /// for the same set every turn, and the cached prefix with them.
    pub fn narrow(&self, tools: &Tools, canonical: impl Fn(&str) -> Option<String>) -> Tools {
        let mut kept: Vec<Value> = (tools.iter())
            .filter(|d| {
                (d["name"].as_str())
                    .and_then(&canonical)
                    .is_some_and(|n| self.has(&n))
            })
            .cloned()
            .collect();
        // Sorted by wire name, whatever order the place's catalog and a turn's chat acts gave (an MCP tool follows
        // the built-ins until a chat act sorts the list): the same set is the same bytes every turn.
        kept.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
        Tools::from(kept)
    }

    /// This set without the names `tools` (what [`Self::narrow`] kept) does not hold, so that a refusal's words name
    /// what the turn was really offered: a place may have no language servers, or be one the history is not read in.
    pub fn held(mut self, tools: &Tools, canonical: impl Fn(&str) -> Option<String>) -> Self {
        let there: BTreeSet<String> = (tools.iter())
            .filter_map(|d| d["name"].as_str().and_then(&canonical))
            .collect();
        self.names.retain(|n| there.contains(n));
        self
    }

    /// What narrowed the set, in words: "the profile gpt_oss's `tools`", "this task's own list", "a reply judged to
    /// read only".
    pub fn why(&self) -> String {
        let parts: Vec<String> = (self.by.iter())
            .map(|b| match b {
                By::Profile(p) => format!("the profile {p}'s `tools`"),
                By::Task => "this task's own list".to_string(),
                By::Reads => "Jev's judgment that the reply only reads".to_string(),
            })
            .collect();
        parts.join(" and ")
    }

    /// The names, for words: "fs.grep, fs.list, fs.read", or "no tool".
    pub fn listed(&self) -> String {
        match self.names.is_empty() {
            true => "no tool".to_string(),
            false => self.names.iter().cloned().collect::<Vec<_>>().join(", "),
        }
    }

    /// The answer to a call of `tool` outside the set: not run, and said plainly.
    pub fn refusal(&self, tool: &str) -> String {
        let next = match self.by.contains(&By::Reads) {
            true => {
                "; if the work needs more than reading, say so in the reply, and the next turn is judged afresh"
            }
            false => "",
        };
        format!(
            "{tool} is not offered in this turn: it was offered {} only ({}){next}",
            self.listed(),
            self.why()
        )
    }
}

/// The set the kept sources give a session's turn on `profile`, or None for the whole set: the profile's `tools`, then,
/// for a task, its own list. Jev's `reads` is the turn's own and is not kept (`turn::narrow_step` adds it).
pub fn persisted(
    cfg: &crate::Config,
    store: &Store,
    session: &str,
    profile: Option<&str>,
    task: bool,
) -> Option<Allowed> {
    let own = profile.and_then(|p| (cfg.all_profiles().get(p)).and_then(|c| c.tools.as_deref()));
    let mut a = own.and_then(|l| {
        Allowed::within(
            None,
            l,
            By::Profile(profile.unwrap_or_default().to_string()),
        )
    });
    if task {
        if let Some(l) = task_list(store, session) {
            a = Allowed::within(a, &l, By::Task);
        }
    }
    a
}

/// The META key a task's own list is kept under.
pub fn task_key(task_session: &str) -> String {
    format!("task.tools.{task_session}")
}

/// The record of `task_session`'s own list, written in the frame that opens the task.
pub fn task_record(task_session: &str, names: &[String]) -> anyhow::Result<NewRecord> {
    NewRecord::json(kinds::META, Some(&task_key(task_session)), &names)
}

/// A task's own list, if it was given one.
pub fn task_list(store: &Store, task_session: &str) -> Option<Vec<String>> {
    store
        .get_meta::<Vec<String>>(&task_key(task_session))
        .ok()
        .flatten()
}

#[cfg(test)]
mod tests;
