//! The digest's count of what Theseus told the owner unasked in the last day, by kind (issue 163): a kind that says too much is
//! seen, and can be made to say less. Counted from the posts' own `action.planned` rows, whose `kind` is the post's, newest
//! first; a reply, which he asked for, and an edit of a message that stands are not counted. The read is bounded, as the flagged
//! line's is (`digest_flagged.rs`): every tool call writes a row of the kind too, so it stops after [`MAX_SCANNED`] of them and
//! says so.

use std::collections::BTreeMap;

use theseus_kernel::OUTBOX_TOOL;
use theseus_protocol::{DigestLabel, DigestTold};
use theseus_store::pages::ledger_kind;
use theseus_store::{kinds, Page};

use super::Core;
use crate::ledger::LedgerRow;
use crate::store::Store;

/// The rows one digest pages through at most: a busy day has a few thousand.
const MAX_SCANNED: usize = 10_000;
const PAGE_ROWS: usize = 500;
const DAY_MS: u64 = 86_400_000;

/// What the owner calls a post of `kind`; none for one that is no word unasked.
fn word(kind: &str) -> Option<&str> {
    Some(match kind {
        // An answer, part of one, or an edit of what stands.
        "" | "reply" | "settle" | "subagent" | "glide" | "hands" | "jev_labeled" | "offer" => {
            return None
        }
        "report" => "reports",
        "failed" => "failed turns",
        "card" | "needs_you" | "card_question" | "proposal_card" => "questions",
        "reminder" => "reminders",
        "spend_ceiling" => "money",
        "jev_notice" | "content_label" | "content_flag" | "defcon" => "warnings",
        "digest" | "initiative" => "digests",
        k if k.starts_with("self_") => "its own improvement",
        "disk" | "restarted" | "mcp_changed" | "mcp_prompt_changed" | "hands_alert" => {
            "the machine"
        }
        _ => "notices",
    })
}

impl Core {
    pub(crate) fn digest_told(&self, named: bool) -> Option<DigestTold> {
        let since = self.kernel.now_ms().saturating_sub(DAY_MS);
        match named {
            true => None,
            false => told(&self.store, since, MAX_SCANNED),
        }
    }
}

fn told(store: &Store, since_ms: u64, max_scanned: usize) -> Option<DigestTold> {
    let mut per: BTreeMap<String, u32> = BTreeMap::new();
    let (mut scanned, mut before, mut capped) = (0usize, None, false);
    loop {
        if scanned >= max_scanned {
            capped = true;
            break;
        }
        let page = Page {
            kind: kinds::LEDGER,
            tags: vec![ledger_kind("action.planned")],
            after: None,
            before,
            since_ms: Some(since_ms),
            until_ms: None,
            limit: PAGE_ROWS.min(max_scanned - scanned),
        };
        let out = store.ledger_page(&page).ok().flatten()?;
        scanned += out.records.len();
        for r in &out.records {
            let Ok(row) = r.decode::<LedgerRow>() else {
                continue;
            };
            if row.data["tool"] != OUTBOX_TOOL {
                continue;
            }
            if let Some(w) = row.data["kind"].as_str().and_then(word) {
                *per.entry(w.to_string()).or_default() += 1;
            }
        }
        match (out.more, out.first) {
            (true, Some(first)) => before = Some(first),
            _ => break,
        }
    }
    let mut kinds: Vec<DigestLabel> = (per.into_iter())
        .map(|(label, calls)| DigestLabel { label, calls })
        .collect();
    kinds.sort_by(|a, b| b.calls.cmp(&a.calls).then_with(|| a.label.cmp(&b.label)));
    (!kinds.is_empty()).then_some(DigestTold { kinds, capped })
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use theseus_protocol::LedgerKind;
    use theseus_store::NewRecord;

    use super::*;

    #[test]
    fn what_was_told_is_counted_by_kind_and_a_reply_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("store")).unwrap();
        let row = |tool: &str, kind: &str| {
            let data = json!({"tool": tool, "kind": kind, "correlation_id": "out_1"});
            let row = LedgerRow::new(LedgerKind::ActionPlanned, Some("ses_heron"), None, data);
            NewRecord::json(kinds::LEDGER, None, &row).unwrap()
        };
        let kinds_sent = [
            "report",
            "reply",
            "notice",
            "report",
            "settle",
            "self_join",
            "self_digest",
            "report",
        ];
        let mut frame: Vec<NewRecord> = kinds_sent.iter().map(|k| row(OUTBOX_TOOL, k)).collect();
        frame.push(row("proc.run", "report"));
        store.append(&frame).unwrap();
        let t = told(&store, 0, 100).unwrap();
        assert_eq!(
            t.line().unwrap(),
            "📣 Theseus wrote to you 6 times in the last day: reports 3 · its own improvement 2 · notices 1"
        );
        let cut = told(&store, 0, 2).unwrap();
        assert!(cut.capped && cut.line().unwrap().contains("at least"));
        assert_eq!(told(&store, u64::MAX, 100), None);
    }
}
