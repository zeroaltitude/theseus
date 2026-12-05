//! The digest's flagged line (issue 72): the calls whose security judgment put one of Jev's labels in its
//! act band in the window, the bar a label's notice is sent at, and how many each label took. Counted from
//! the window's own `judge.call` rows in `judge:security`, newest first, as the promise line is counted
//! from its rows (`digest_promises.rs`); a row of another pack's is passed over by its scope, undecoded. A
//! label never changed any of these calls: the line says what Jev saw, not what was stopped. A digest of
//! named roots (a task's own timeline) says nothing of them.

use std::collections::BTreeMap;

use theseus_protocol::{DigestFlagged, DigestLabel};
use theseus_store::pages::ledger_kind;
use theseus_store::{kinds, Page};

use super::Core;
use crate::judge::labels::{in_act_band, LABELS};
use crate::judge::notice::SCOPE;
use crate::ledger::LedgerRow;

/// The security judgments one digest reads at most, newest first: about two weeks of them. A window
/// longer than that is counted over its newest judgments, and the line says so.
const MAX_JUDGMENTS: usize = 2_000;
const PAGE_ROWS: usize = 500;

impl Core {
    /// The flagged line's counts for the window after position `since` (and from `since_ms`, when the
    /// caller named a time): none for a digest of named roots, while the index's shape is being built, or
    /// when no call was flagged.
    pub(crate) fn digest_flagged(
        &self,
        since: u64,
        since_ms: Option<u64>,
        named: bool,
    ) -> Option<DigestFlagged> {
        if named {
            return None;
        }
        let mut per: BTreeMap<&str, u32> = BTreeMap::new();
        let (mut calls, mut read, mut capped, mut before) = (0u32, 0usize, false, None);
        'pages: loop {
            let page = Page {
                kind: kinds::LEDGER,
                tags: vec![ledger_kind("judge.call")],
                after: None,
                before,
                since_ms,
                until_ms: None,
                limit: PAGE_ROWS,
            };
            let out = self.store.ledger_page(&page).ok()??;
            for r in out.records.iter().rev() {
                if r.position <= since {
                    break 'pages;
                }
                if r.scope.as_deref() != Some(SCOPE) {
                    continue;
                }
                if read == MAX_JUDGMENTS {
                    capped = true;
                    break 'pages;
                }
                read += 1;
                let Ok(row) = r.decode::<LedgerRow>() else {
                    continue;
                };
                let hit = in_act_band(&row.data["answers"]);
                if hit.is_empty() {
                    continue;
                }
                calls += 1;
                for label in hit {
                    *per.entry(label).or_default() += 1;
                }
            }
            match (out.more, out.first) {
                (true, Some(first)) => before = Some(first),
                _ => break,
            }
        }
        (calls > 0).then(|| DigestFlagged {
            calls,
            labels: LABELS
                .iter()
                .filter_map(|l| {
                    per.get(l).map(|n| DigestLabel {
                        label: (*l).into(),
                        calls: *n,
                    })
                })
                .collect(),
            capped,
        })
    }
}
