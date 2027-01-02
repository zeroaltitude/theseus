//! The digest's count of what Theseus told the owner unasked in the last day, by kind (issue 163): a kind that says too much is
//! seen, and can be made to say less. Counted from the rows that say a post was delivered (`action.succeeded` with the receipt
//! `posted`), by when it was, newest first, to his direct messages, his notices place and the private places; one that waits or
//! could not be sent is not counted. Nor is a reply, which he asked for, or an edit of a message that stands. The read is bounded, as the flagged
//! line's is (`digest_flagged.rs`): every tool call writes a row of the kind too, so it stops after [`MAX_SCANNED`] of them and
//! says so.

use std::collections::BTreeMap;

use theseus_kernel::OUTBOX_TOOL;
use theseus_protocol::outbox::Receipt;
use theseus_protocol::PlaceClass;
use theseus_protocol::{DigestLabel, DigestTold};
use theseus_store::pages::ledger_kind;
use theseus_store::{kinds, Page};

use super::Core;
use crate::ledger::LedgerRow;
use crate::outbox::OPERATOR_TARGET;
use crate::store::Store;

/// The rows one digest pages through at most: a busy day has a few thousand.
const MAX_SCANNED: usize = 10_000;
const PAGE_ROWS: usize = 500;
const DAY_MS: u64 = 86_400_000;

/// What the owner calls a post of `kind`; none for one that is no word unasked.
fn word(kind: &str) -> Option<&'static str> {
    Some(match kind {
        // An answer, part of one, or an edit of what stands.
        "" | "reply" | "his_words" | "answer" | "settle" | "subagent" | "glide" | "hands"
        | "jev_labeled" | "offer" => return None,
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
            false => told(&self.store, since, MAX_SCANNED, |row| self.word_of(row)),
        }
    }

    /// What the owner calls the post that `row` says was delivered to him; none for any other row.
    fn word_of(&self, row: &LedgerRow) -> Option<&'static str> {
        let d = &row.data;
        if d["tool"] != OUTBOX_TOOL || d["receipt"] != Receipt::Posted.as_str() {
            return None;
        }
        let target = d["outbox"].as_str()?;
        let his = target == OPERATOR_TARGET
            || self.runner.place_rule.class(&self.cfg, Some(target)) == PlaceClass::Private;
        let id = d["correlation_id"].as_str().filter(|_| his)?;
        let post = self.kernel.outbox_action(id).ok().flatten()?;
        word(crate::outbox::kind_of(&post))
    }
}

fn told(
    store: &Store,
    since_ms: u64,
    max_scanned: usize,
    word_of: impl Fn(&LedgerRow) -> Option<&'static str>,
) -> Option<DigestTold> {
    let mut per: BTreeMap<&str, u32> = BTreeMap::new();
    let (mut scanned, mut before, mut capped) = (0usize, None, false);
    loop {
        if scanned >= max_scanned {
            capped = true;
            break;
        }
        let page = Page {
            kind: kinds::LEDGER,
            tags: vec![ledger_kind("action.succeeded")],
            after: None,
            before,
            since_ms: Some(since_ms),
            until_ms: None,
            limit: PAGE_ROWS.min(max_scanned - scanned),
        };
        let out = store.ledger_page(&page).ok().flatten()?;
        scanned += out.records.len();
        for r in &out.records {
            if let Some(w) = r.decode::<LedgerRow>().ok().and_then(|row| word_of(&row)) {
                *per.entry(w).or_default() += 1;
            }
        }
        match (out.more, out.first) {
            (true, Some(first)) => before = Some(first),
            _ => break,
        }
    }
    let mut kinds: Vec<DigestLabel> = (per.into_iter())
        .map(|(label, calls)| DigestLabel {
            label: label.to_string(),
            calls,
        })
        .collect();
    kinds.sort_by(|a, b| b.calls.cmp(&a.calls).then_with(|| a.label.cmp(&b.label)));
    (!kinds.is_empty()).then_some(DigestTold { kinds, capped })
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use theseus_kernel::Outcome;

    use super::*;

    /// What reached him is counted by kind; what waits, what could not be sent, a reply and a post to a shared place are not.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_reached_him_is_counted_by_kind_and_nothing_else() {
        let r = crate::tests_judge::rig_with(vec![], None, |_| {});
        let o = &r.core.outbox;
        let send = |target: &str, kind: &str, receipt: Option<Receipt>| {
            let body = json!({"kind": kind, "text": "ℹ️ FYI · the tide\nis in"});
            let a = o.post("", "", target, body).unwrap();
            let Some(receipt) = receipt else { return };
            o.dispatch(&a.correlation_id).unwrap();
            let outcome = match receipt {
                Receipt::TransportFailed => Outcome::Failed,
                _ => Outcome::Succeeded,
            };
            o.settle(&a.correlation_id, outcome, receipt, None, json!({}), "test")
                .unwrap();
        };
        let posted = Some(Receipt::Posted);
        for kind in [
            "report",
            "reply",
            "notice",
            "report",
            "settle",
            "self_join",
            "self_digest",
            "report",
        ] {
            send(OPERATOR_TARGET, kind, posted);
        }
        send(OPERATOR_TARGET, "notice", None);
        send(OPERATOR_TARGET, "notice", Some(Receipt::TransportFailed));
        send("discord:channel:900000000000000123", "report", posted);
        assert_eq!(
            r.core.digest_told(false).unwrap().line().unwrap(),
            "📣 Theseus wrote to you 6 times in the last day: reports 3 · its own improvement 2 · notices 1"
        );
        assert_eq!(r.core.digest_told(true), None);
        let cut = told(&r.core.store, 0, 5, |row| r.core.word_of(row)).unwrap();
        assert!(cut.capped && cut.line().unwrap().contains("at least"));
        assert_eq!(
            told(&r.core.store, u64::MAX, 100, |_| Some("reports")),
            None
        );
    }
}
