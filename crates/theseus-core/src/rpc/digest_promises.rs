//! The digest's promise line (issue 73): how many replies the harness held once
//! to back the promise they ended on (`promise.guarded`), and how many ended on
//! one that nothing their turn set keeps (`promise.unkept`), with those the
//! harness set a wake for. Counted from the window's own rows, as the Google
//! line is (`digest_google.rs`). A digest of named roots (a task's own
//! timeline) says nothing of them: the rows are the conversations'.

use theseus_protocol::{DigestPromises, LedgerKind};
use theseus_store::pages::ledger_kind;
use theseus_store::{kinds, Page};

use super::Core;
use crate::ledger::LedgerRow;

/// The rows of one kind one digest reads, at most: a promise row is a turn's,
/// one or two a week.
const MAX_ROWS: usize = 5_000;
const PAGE_ROWS: usize = 500;

impl Core {
    /// The window's `kind` rows after `since`, oldest first.
    fn promise_rows(&self, kind: LedgerKind, since: u64) -> Vec<LedgerRow> {
        let tag = ledger_kind(kind.as_str());
        let (mut rows, mut cursor) = (Vec::new(), since);
        while rows.len() < MAX_ROWS {
            let page = Page {
                kind: kinds::LEDGER,
                tags: vec![tag.clone()],
                after: Some(cursor),
                before: None,
                since_ms: None,
                until_ms: None,
                limit: PAGE_ROWS,
            };
            // The index's shape is built after serving: the tail stands in.
            let Ok(Some(out)) = self.store.ledger_page(&page) else {
                let tail: Vec<(u64, LedgerRow)> =
                    self.store.ledger_tail(MAX_ROWS).unwrap_or_default();
                return tail
                    .into_iter()
                    .filter(|(p, r)| *p > since && r.is_kind(kind.as_str()))
                    .map(|(_, r)| r)
                    .collect();
            };
            rows.extend(
                out.records
                    .iter()
                    .filter_map(|r| r.decode::<LedgerRow>().ok()),
            );
            match out.last {
                Some(l) if out.more => cursor = l,
                _ => break,
            }
        }
        rows
    }

    /// The promise line's counts for the window after `since` (and from
    /// `since_ms`, when the caller named a time): none for a digest of named
    /// roots, or when every count is 0.
    pub(crate) fn digest_promises(
        &self,
        since: u64,
        since_ms: Option<u64>,
        named: bool,
    ) -> Option<DigestPromises> {
        if named {
            return None;
        }
        let fresh = |r: &LedgerRow| since_ms.is_none_or(|ms| r.at_unix_ms >= ms);
        let guarded = self
            .promise_rows(LedgerKind::PromiseGuarded, since)
            .iter()
            .filter(|r| fresh(r))
            .count();
        let unkept: Vec<LedgerRow> = self
            .promise_rows(LedgerKind::PromiseUnkept, since)
            .into_iter()
            .filter(|r| fresh(r))
            .collect();
        let woken = unkept
            .iter()
            .filter(|r| r.data.get("wake").is_some_and(|w| !w.is_null()))
            .count();
        let p = DigestPromises {
            guarded: guarded as u32,
            unkept: unkept.len() as u32,
            woken: woken as u32,
        };
        (!p.is_empty()).then_some(p)
    }
}
