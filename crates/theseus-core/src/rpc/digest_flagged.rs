//! The digest's flagged line (issue 72): the calls whose security judgment put one of Jev's labels in its
//! act band in the window, the bar a label's notice is sent at, and how many each label took. Counted from
//! the window's own `judge.call` rows in `judge:security`, newest first, as the promise line is counted
//! from its rows (`digest_promises.rs`); a row of another pack's is passed over by its scope, undecoded. A
//! label never changed any of these calls: the line says what Jev saw, not what was stopped. A digest of
//! named roots (a task's own timeline) says nothing of them.
//!
//! **What it reads is bounded, not only what it counts.** Every pack's judgments share the `judge.call`
//! kind (the route pack's alone are several hundred a day), so the walk stops after [`MAX_SCANNED`] rows of
//! the kind, each page no larger than what is left of that budget, and after [`MAX_JUDGMENTS`] security
//! judgments; either way the line says its counts are the newest judgments' (`capped`). A digest with no
//! start (`since` 0, no time) costs the same as one over the last few days.

use std::collections::BTreeMap;

use theseus_protocol::{DigestFlagged, DigestLabel};
use theseus_store::pages::ledger_kind;
use theseus_store::{kinds, Page};

use super::Core;
use crate::judge::labels::{in_act_band, LABELS};
use crate::judge::notice::SCOPE;
use crate::ledger::LedgerRow;
use crate::store::Store;

/// The security judgments one digest reads at most, newest first: about two weeks of them.
const MAX_JUDGMENTS: usize = 2_000;
/// The `judge.call` rows of every pack one digest pages through at most: some days of them.
const MAX_SCANNED: usize = 5_000;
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
        flagged(&self.store, since, since_ms, (MAX_JUDGMENTS, MAX_SCANNED)).0
    }
}

/// The counts, and how many `judge.call` rows the walk fetched: at most `max_judgments` security judgments
/// read and `max_scanned` rows of the kind fetched, newest first, back to position `since`.
pub(crate) fn flagged(
    store: &Store,
    since: u64,
    since_ms: Option<u64>,
    (max_judgments, max_scanned): (usize, usize),
) -> (Option<DigestFlagged>, usize) {
    let mut per: BTreeMap<&str, u32> = BTreeMap::new();
    let (mut calls, mut read, mut scanned, mut capped) = (0u32, 0usize, 0usize, false);
    let mut before = None;
    'pages: loop {
        if scanned >= max_scanned {
            capped = true;
            break;
        }
        let page = Page {
            kind: kinds::LEDGER,
            tags: vec![ledger_kind("judge.call")],
            after: None,
            before,
            since_ms,
            until_ms: None,
            limit: PAGE_ROWS.min(max_scanned - scanned),
        };
        let Ok(Some(out)) = store.ledger_page(&page) else {
            return (None, scanned);
        };
        scanned += out.records.len();
        for r in out.records.iter().rev() {
            if r.position <= since {
                break 'pages;
            }
            if r.scope.as_deref() != Some(SCOPE) {
                continue;
            }
            if read == max_judgments {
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
    let f = (calls > 0).then(|| DigestFlagged {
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
    });
    (f, scanned)
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use theseus_protocol::LedgerKind;
    use theseus_store::NewRecord;

    use super::*;

    /// A `judge.call` row of `pack`, scoped as the sink scopes it, with `secrets` in its act band or not.
    fn judged(pack: &str, id: &str, flagged: bool) -> NewRecord {
        let band = |v: f64, b: &str| json!({"band": b, "top": {"kind": "noul", "value": v >= 0.5}, "value": v});
        let answers = match flagged {
            true => json!([{"question": "secrets", "band": band(0.95, "act")}]),
            false => json!([{"question": "secrets", "band": band(0.10, "act")}]),
        };
        let row = LedgerRow::new(
            LedgerKind::JudgeCall,
            Some("ses_heron"),
            None,
            json!({"id": id, "pack": pack, "answers": answers}),
        );
        let mut r = NewRecord::json(kinds::LEDGER, Some(id), &row).unwrap();
        r.key = Some(id.into());
        let scope = format!("judge:{}", pack.split('.').next().unwrap());
        r.scoped(&scope)
    }

    /// Issue 72's review (round 1, finding 3): what the walk fetches is bounded by its own budget, not by
    /// the security judgments it finds, so a long history of other packs' judgments costs a digest with no
    /// start no more than the budget, and the line says its counts are the newest; with room, it counts.
    #[test]
    fn the_walk_fetches_its_budget_and_no_more_whatever_the_history() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("store")).unwrap();
        // Two flagged security calls and one not, oldest: the gate pack's (`security.v5` since issue 77),
        // and one of v4's, the version before it, since the walk counts every security version's
        // judgments in `judge:security`. Then 1,200 judgments of another pack.
        let mut frame = vec![
            judged("security.v4", "jdg_s1", true),
            judged("security.v5", "jdg_s2", true),
            judged("security.v5", "jdg_s3", false),
        ];
        for i in 0..1_200 {
            frame.push(judged("route.v14", &format!("jdg_r{i}"), false));
            if frame.len() >= 400 {
                store.append(&frame).unwrap();
                frame.clear();
            }
        }
        store.append(&frame).unwrap();
        let (none, fetched) = flagged(&store, 0, None, (2_000, 300));
        assert_eq!(none, None, "the security judgments lie past the budget");
        assert_eq!(fetched, 300, "the walk fetched its budget and no more");
        let (counted, fetched) = flagged(&store, 0, None, (2_000, 5_000));
        let f = counted.expect("counted with room");
        assert_eq!((f.calls, f.capped), (2, false));
        assert_eq!(
            f.labels,
            [DigestLabel {
                label: "secrets".into(),
                calls: 2
            }]
        );
        assert_eq!(fetched, 1_203);
        // The judgment budget alone caps it too, and says so: the newest two are read (one flagged).
        let (capped, _) = flagged(&store, 0, None, (2, 5_000));
        let c = capped.expect("the newest two security judgments");
        assert_eq!((c.calls, c.capped), (1, true));
    }
}
