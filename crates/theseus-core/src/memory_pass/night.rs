//! What memory took in, sorted at night (issue 174, number 9). Everything is taken in as it is; once a night, in the
//! pass that also runs the dream (`consolidate::tender`), the judge is asked about what is new, a few things a call: is
//! it worth knowing later, and does it set right what was said before (`judge::keep`).
//!
//! - **What is asked about**: the messages, replies and summaries the pass wrote down since the last night
//!   (`memory.labeled`), and the notes of an agent the owner brought in. A tool's result is not: it says what one call gave.
//!   Nor is a note of a partner's (`partner-confidential`): it stays as it was taken in.
//! - **What an answer does**: a `memory.sorted` row, which the index reads: the owner's words and an agent's notes that are
//!   sure to be worth keeping stay at hand (`high`), what is sure not to be is let go (`floor`; never a text
//!   too long to be read whole), anything else is
//!   `medium`. When the owner's words set an older thing right that the gate saw beside them, a `supersedes`
//!   edge ends the older one.
//! - **Once**: a thing with its row is never asked about again. With no answer (the judge is off, down, or at its day's
//!   limit) the night stops there and the next one goes on from that thing; until then it stays as it is.
//! - **Whose words**: a message is the person's by its mark (`exchange::OwnerMark`); anybody else's never stays at hand
//!   and sets nothing right. What was withdrawn, erased or carries an injection label is not asked about, looked at again
//!   just before each call and before what it answers is written.
//! - **What it costs** is the judge's, inside its day's limit. Each call's rows are one frame, written between turns.

use theseus_judge::builders::{RerankNote, NOTE_CHARS};
use theseus_memory::science::{Fresh, GateDecision, Neighbour};
use theseus_protocol::LedgerKind;
use theseus_store::pages::ledger_kind;
use theseus_store::{kinds, NewRecord, Page, Store as _};

use crate::fact::memory::{scope, sorted_key, MemorySorted, Seen};
use crate::graph::{Edge, EdgeKind, VIA_MEMORY};
use crate::import::{episode::NOTES_SOURCE, write};
use crate::judge::keep::TOGETHER;
use crate::ledger::LedgerRow;
use crate::node::{Body, Node, Origin};
use crate::rpc::Core;
use crate::view::{sources_store::author_of, Author};

/// META: when the last thing a night has sorted was taken in.
pub const SORTED_TO: &str = "memory.sorted_to";
/// META: when a night last came to its end with everything asked about (349).
const SORTED_AT: &str = "memory.sorted_at";
/// The first night looks back this far.
const FIRST_MS: u64 = 86_400_000;

/// What one night did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Sorted {
    pub asked: usize,
    pub high: usize,
    pub floor: usize,
    pub corrected: usize,
    /// Nobody answered: the rest waits for the next night.
    pub stopped: bool,
}

/// A thing to ask about: its node, and when memory took it in.
type Taken = (String, u64);

fn sorted_to(at: u64) -> anyhow::Result<NewRecord> {
    NewRecord::json(kinds::META, Some(SORTED_TO), &at)
}

impl Core {
    /// Sort what memory took in since the last night.
    pub(crate) async fn sort_memory(&self, now: u64) -> anyhow::Result<Sorted> {
        let since = match self.store.get_meta::<u64>(SORTED_TO)? {
            Some(at) => at,
            None => {
                // Written before anything is asked: a first night nobody answers is made up for by the next.
                let at = now.saturating_sub(FIRST_MS);
                let _between = self.runner.pass.writing().await;
                theseus_store::blocking(|| self.store.append(&[sorted_to(at)?]))?;
                at
            }
        };
        let taken = theseus_store::blocking(|| self.taken_in(since))?;
        let mut out = Sorted::default();
        let mut rest = &taken[..];
        while !rest.is_empty() {
            let part = &rest[..rest.len().min(TOGETHER)];
            let nodes = theseus_store::blocking(|| {
                (part.iter())
                    .filter_map(|(id, _)| self.to_sort(id).transpose())
                    .collect::<anyhow::Result<Vec<Node>>>()
            })?;
            if nodes.is_empty() {
                rest = &rest[part.len()..];
                continue;
            }
            let items = (nodes.iter())
                .map(|n| RerankNote {
                    key: n.id.clone(),
                    text: format!("{}: {}", self.who(n), crate::recall::text_of(n)),
                })
                .collect();
            let Some(kept) = self.runner.judge.judge_kept(items).await else {
                out.stopped = true;
                break;
            };
            let between = self.runner.pass.writing().await;
            let mut records = Vec::new();
            for k in &kept {
                // It may have been erased or withdrawn while the judge read it.
                let Some(n) = theseus_store::blocking(|| self.to_sort(&k.key))? else {
                    continue;
                };
                let who = self.who(&n);
                let his = matches!(who, "the person" | "an agent's note");
                // A long text is read by its beginning: that it is nothing is then not known.
                let whole = crate::recall::text_of(&n).chars().count() + 40 < NOTE_CHARS;
                let durability = match k.keeps {
                    Some(true) if his => "high",
                    Some(false) if whole => "floor",
                    _ => "medium",
                };
                let older = match k.corrects && who == "the person" {
                    true => self.set_right(&n)?,
                    false => None,
                };
                let f = MemorySorted {
                    node_id: &n.id,
                    durability,
                    corrects: older.as_deref(),
                    judgment: &k.judgment,
                };
                let mut row = crate::fact::row(&f, Some(&n.session_id), n.turn_id.as_deref())?;
                row.key = Some(sorted_key(&n.id));
                records.push(row.scoped(&scope(&n.session_id)));
                if let Some(o) = &older {
                    records.push(Edge::new(EdgeKind::Supersedes, &n.id, o, VIA_MEMORY).record()?);
                }
                out.asked += 1;
                out.high += usize::from(durability == "high");
                out.floor += usize::from(durability == "floor");
                out.corrected += usize::from(older.is_some());
            }
            // A call holds what fits: the night goes on from the first thing it was not asked about.
            let asked = |id: &str| kept.iter().any(|k| k.key == id);
            let left = |(id, _): &Taken| nodes.iter().any(|n| n.id == *id) && !asked(id);
            let done = part.iter().position(left).unwrap_or(part.len());
            let Some((_, at)) = part[..done].last() else {
                out.stopped = true;
                break;
            };
            records.push(sorted_to(*at)?);
            let written = theseus_store::blocking(|| self.store.append(&records));
            drop(between);
            written?;
            rest = &rest[done..];
        }
        if !out.stopped {
            let at = NewRecord::json(
                kinds::META,
                Some(SORTED_AT),
                &theseus_protocol::now_unix_ms(),
            )?;
            let _between = self.runner.pass.writing().await;
            theseus_store::blocking(|| self.store.append(&[at]))?;
        }
        Ok(out)
    }

    /// When memory was last sorted to the end, for health. Before the first such night: up to when what it took in is sorted.
    pub(crate) fn sorted_ms(&self) -> Option<u64> {
        let mark = |key| self.store.get_meta::<u64>(key).ok().flatten();
        theseus_store::blocking(|| mark(SORTED_AT).or_else(|| mark(SORTED_TO)))
    }

    /// Who said it, as the judge reads it.
    fn who(&self, n: &Node) -> &'static str {
        match &n.body {
            Body::Imported { .. } => "an agent's note",
            Body::Summary { .. } => "a summary",
            Body::AssistantMessage { .. } => "the assistant",
            _ if n.origin == Origin::Operator
                && matches!(author_of(&self.store, &n.id), Author::His { .. }) =>
            {
                "the person"
            }
            _ => "somebody else",
        }
    }

    /// What was taken in since `since` and is not sorted yet, oldest first.
    fn taken_in(&self, since: u64) -> anyhow::Result<Vec<Taken>> {
        let page = Page {
            kind: kinds::LEDGER,
            tags: vec![ledger_kind(LedgerKind::MemoryLabeled.as_str())],
            since_ms: Some(since),
            limit: usize::MAX / 2,
            ..Page::default()
        };
        let mut out = Vec::new();
        let Some(page) = self.store.inner().page(&page)? else {
            anyhow::bail!("the index's shape is being built: the next night then");
        };
        for r in &page.records {
            let r: LedgerRow = r.decode()?;
            if r.data["body"] != "tool_result" {
                let id = r.data["node_id"].as_str().unwrap_or_default();
                if self.to_sort(id)?.is_some() {
                    out.push((id.to_string(), r.at_unix_ms));
                }
            }
        }
        for tag in write::list(&self.store)?.tags {
            if !tag.sources.contains_key(NOTES_SOURCE) {
                continue;
            }
            let sessions = write::sessions_of_tag(&self.store, &tag.tag, &|| false)?;
            for (sid, rec) in sessions.unwrap_or_default() {
                let Some(i) = rec.imported.filter(|i| i.source == NOTES_SOURCE) else {
                    continue;
                };
                if i.imported_at_ms < since || i.erased.is_some() || i.a_partners() {
                    continue;
                }
                if let Some((_, n)) = self.store.first_node(&sid)? {
                    if self.to_sort(&n.id)?.is_some() {
                        out.push((n.id, i.imported_at_ms));
                    }
                }
            }
        }
        out.sort_by_key(|(_, at)| *at);
        Ok(out)
    }

    /// `id`'s node, unless a night has asked about it, it is gone or says nothing, somebody withdrew it, or it carries
    /// an injection label: what recall would not lay.
    fn to_sort(&self, id: &str) -> anyhow::Result<Option<Node>> {
        if self.store.ledger_by_key(&sorted_key(id))?.is_some()
            || self.runner.memory.labeled(&self.store)?.contains(id)
        {
            return Ok(None);
        }
        let node = self.store.get_node(id)?.map(|(_, n)| n);
        Ok(node.filter(|n| {
            super::eligible(n) && !crate::recall::node_injected(&self.store, &n.id, &n.session_id)
        }))
    }

    /// The older thing `n` sets right: the nearest of those the gate saw beside it, when it is near enough.
    fn set_right(&self, n: &Node) -> anyhow::Result<Option<String>> {
        let row = self.store.ledger_by_key(&n.id)?;
        let Some(row) = row.and_then(|r| r.decode::<LedgerRow>().ok()) else {
            return Ok(None);
        };
        let seen: Vec<Seen> =
            serde_json::from_value(row.data["neighbours"].clone()).unwrap_or_default();
        let near: Vec<Neighbour> = (seen.into_iter())
            .map(|s| Neighbour {
                node_id: s.node_id,
                cosine: s.cosine as f32,
            })
            .collect();
        let fresh = Fresh {
            node_id: n.id.clone(),
            correction: true,
        };
        Ok(match self.runner.memory.science().gate(&fresh, &near) {
            GateDecision::Supersedes(t) => Some(t),
            _ => None,
        })
    }
}

#[cfg(test)]
#[path = "tests_night.rs"]
mod tests;
