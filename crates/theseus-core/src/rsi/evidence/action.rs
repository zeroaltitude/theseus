//! `self.evidence` kind `action` (issue 116): one action by its id, as the
//! night's cause rows name it (`action "act_…" failed after …`), so a self
//! session never searches the store for it. Its tool, when it was planned,
//! ran and settled, its state, and how it ended: the failure's class from its
//! `action.failed` row, or that it was declined or stopped. No conversation
//! text: not its arguments, not its result, not an error's words, and not a
//! decline's note.

use anyhow::Result;
use theseus_kernel::Action;
use theseus_store::pages::ledger_kind;
use theseus_store::Store as _;
use theseus_store::{kinds, Page};

use crate::ledger::LedgerRow;
use crate::store::Store;

/// How far past its settling an action's `action.failed` row is looked for.
const ROW_WINDOW_MS: u64 = 10 * 60 * 1000;

/// An action's id as a listing or a cause row gives it: quotes and spaces
/// around it are not part of it.
fn id_of(raw: &str) -> Option<&str> {
    let id = raw.trim().trim_matches('"').trim();
    let plain = !id.is_empty()
        && id.len() <= 200
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ':' | '.'));
    plain.then_some(id)
}

/// The action's lines, or why there are none.
pub(super) fn look(store: &Store, raw: &str) -> Result<String, String> {
    let id = id_of(raw).ok_or_else(|| format!("`{raw}` is not an action's id"))?;
    let rec = store
        .inner()
        .as_ref()
        .latest_by_key(kinds::ACTION, id)
        .map_err(|e| format!("the store could not be read just now: {e:#}"))?;
    let Some(rec) = rec else {
        return Ok(format!("no action `{id}` in the record"));
    };
    let a: Action = rec
        .decode()
        .map_err(|e| format!("action `{id}` could not be read: {e:#}"))?;
    let class = match a.settled_at_ms {
        Some(at) if a.state == theseus_kernel::ActionState::Failed => failure_class(store, id, at)
            .map_err(|e| format!("the ledger could not be read just now: {e:#}"))?,
        _ => Class::None,
    };
    let failure = match class {
        Class::Found(c) => Some(c),
        Class::None => None,
        Class::NotReadable => {
            Some("its class is not readable yet: the ledger's index is still being built".into())
        }
    };
    Ok(lines(&a, failure.as_deref()))
}

/// What the action's `action.failed` row says of it: its class (`timeout`, `exit`, `refused`, …),
/// read from the rows of its settling's minutes, page by page until it is found or the window
/// ends; or that the ledger's index is still being built, so the class could not be read.
enum Class {
    Found(String),
    None,
    NotReadable,
}

fn failure_class(store: &Store, id: &str, settled: u64) -> Result<Class> {
    let mut before = None;
    loop {
        let page = Page {
            kind: kinds::LEDGER,
            tags: vec![ledger_kind("action.failed")],
            after: None,
            before,
            since_ms: Some(settled.saturating_sub(ROW_WINDOW_MS)),
            until_ms: Some(settled.saturating_add(ROW_WINDOW_MS)),
            limit: 256,
        };
        let Some(got) = store.ledger_page(&page)? else {
            return Ok(Class::NotReadable);
        };
        let found = got
            .records
            .iter()
            .filter_map(|r| r.decode::<LedgerRow>().ok())
            .find(|row| row.data["correlation_id"].as_str() == Some(id));
        if let Some(row) = found {
            let class = row.data["failure"].as_str().unwrap_or("failed");
            return Ok(Class::Found(plain(class)));
        }
        match (got.more, got.first) {
            (true, Some(first)) => before = Some(first),
            _ => return Ok(Class::None),
        }
    }
}

/// How it ended, in words with no conversation text in them.
fn ended(a: &Action, failure: Option<&str>) -> String {
    if let Some(who) = a.stopped_by() {
        return format!("stopped by {}", plain(who));
    }
    if a.declined_note().is_some() {
        return "declined".into();
    }
    match (a.state.as_str(), failure) {
        ("failed", Some(f)) => format!("failed ({f})"),
        (s, _) => s.to_string(),
    }
}

/// A name as plain letters, so no stored text rides along.
fn plain(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ':' | ' '))
        .take(40)
        .collect()
}

fn lines(a: &Action, failure: Option<&str>) -> String {
    let at = |ms: Option<u64>| ms.map_or_else(|| "-".to_string(), super::clock);
    format!(
        "action `{}`\n- tool: {}\n- planned {}, ran {}, settled {}\n- ended: {}",
        a.correlation_id,
        plain(&a.tool),
        at(Some(a.planned_at_ms)),
        at(a.dispatched_at_ms),
        at(a.settled_at_ms),
        ended(a, failure)
    )
}

#[cfg(test)]
mod tests;
