//! How a session's previous turn ran (theseus-8euum): the effort it ran at
//! and whether it failed, read from the session's own ledger rows. Nothing is
//! stored for it: the turn's `route.decided` row says its level, and a
//! `turn.failed` row with the same turn says it ended in an error. A turn the
//! person stopped wrote no `turn.failed`, so it is not one that failed.
//!
//! The effort question is told both (`RouteFacts::previous_turn`, which `effort.v1`'s state carries): the
//! owner's ruling is to tell the small model and let it choose (2026-11-14 13:54), so nothing here changes
//! its answer.

use theseus_judge::builders::PreviousTurn;
use theseus_store::pages::ledger_kind_session;
use theseus_store::{kinds, Page, Store as _};

use super::{self as effort};
use crate::config::Effort;
use crate::ledger::LedgerRow;

/// How the session's previous turn ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Previous {
    /// The level it ran at.
    pub level: Effort,
    /// It ended in an error (`turn.failed`) that is a failed attempt: see [`is_attempt`].
    pub failed: bool,
}

/// Whether a `turn.failed` row of `class` says the attempt failed, the thing a higher effort might
/// address. A rate limit, an overload, a timeout and a cancel count too: the class tells them
/// apart, but the owner ruled only on the limits and the window, so they are kept. These do not
/// count: a refusal by a money limit or the day's ceiling, by the context window, a secret that did
/// not resolve, a credential the provider refused, a turn the stop ended or one that stopped for a
/// fault of Theseus's own: more effort fixes none of them, and costs more. Any other class counts,
/// and so does a row from before the row carried its class (it says nothing, so it is not told apart).
pub fn is_attempt(class: Option<&str>) -> bool {
    const NOT: &[&str] = &[
        "over_limit",
        "spend_hard_stop",
        "daily_ceiling",
        "daily_runaway",
        "self_budget",
        "unpriced",
        "context_window",
        // A row written before the overage took the window's class.
        "context_overage",
        "context_unadmitted",
        "context_unreadable",
        "secret_failed",
        "secret_resolving",
        "auth",
        "stopped",
        "stopping",
        "kernel",
        "internal",
        "data_gate",
    ];
    !class.is_some_and(|c| NOT.contains(&c))
}

/// The newest row of `kind` in `session`, none while the index is being built.
fn newest(store: &crate::store::Store, kind: &str, session: &str) -> Option<LedgerRow> {
    let page = Page {
        kind: kinds::LEDGER,
        tags: vec![ledger_kind_session(kind, session)],
        limit: 1,
        ..Page::default()
    };
    let got = store.inner().page(&page).ok()??;
    got.records.last()?.decode().ok()
}

/// The previous turn of `session`: the level its newest `route.decided` row
/// says it ran at (the level sent when the sticky rule held one, else the
/// level it ran), and whether that turn wrote `turn.failed`. None when the
/// session has no such row, or the level is not one.
pub fn previous_turn(store: &crate::store::Store, session: &str) -> Option<Previous> {
    let decided = newest(store, "route.decided", session)?;
    let level = ["effort_sent", "effort_ran"]
        .iter()
        .find_map(|k| decided.data.get(*k)?.as_str())
        .and_then(effort::parse)?;
    let failed = newest(store, "turn.failed", session).is_some_and(|f| {
        f.turn_id.is_some()
            && f.turn_id == decided.turn_id
            && is_attempt(f.data.get("class").and_then(|c| c.as_str()))
    });
    Some(Previous { level, failed })
}

/// The newest turn's own first compile estimate, its `route.decided` row's
/// `est_tokens`: what this message's request will carry, near enough, where the
/// last request's prompt overstates it (route.v13; `judge::route_facts::Prefix`).
/// A checkpoint's row (`source` a turn's or a task's checkpoint) is passed over:
/// it carries a later loop's compile, which the turn's tool results inflate, the
/// very thing this replaces. Read from the session's newest [`SCAN`] rows; none
/// when none of them is a turn's own, or its row says 0.
pub fn previous_compile(store: &crate::store::Store, session: &str) -> Option<u64> {
    newest_rows(store, "route.decided", session, SCAN)
        .into_iter()
        .rev()
        .find(|r| !is_checkpoint(r))?
        .data
        .get("est_tokens")?
        .as_u64()
        .filter(|n| *n > 0)
}

/// How many of a session's newest `route.decided` rows [`previous_compile`]
/// reads for a turn's own: a turn writes one, and its checkpoints at most one
/// per `min_loops_between` loops.
pub const SCAN: usize = 32;

/// A checkpoint's `route.decided` row: its `source` names a checkpoint.
fn is_checkpoint(r: &LedgerRow) -> bool {
    r.data
        .get("source")
        .and_then(|s| s.as_str())
        .is_some_and(|s| s.contains("checkpoint"))
}

/// The newest `limit` rows of `kind` in `session`, oldest first; none while
/// the index is being built.
fn newest_rows(
    store: &crate::store::Store,
    kind: &str,
    session: &str,
    limit: usize,
) -> Vec<LedgerRow> {
    let page = Page {
        kind: kinds::LEDGER,
        tags: vec![ledger_kind_session(kind, session)],
        limit,
        ..Page::default()
    };
    let Ok(Some(got)) = store.inner().page(&page) else {
        return Vec::new();
    };
    got.records.iter().filter_map(|r| r.decode().ok()).collect()
}

/// What the route is told of it.
pub fn told(p: Previous) -> PreviousTurn {
    PreviousTurn {
        effort: effort::name(p.level).to_string(),
        failed: p.failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A failure counts unless one of the named classes: the money limits, the window,
    /// secrets, a refused credential, a stop and Theseus's own faults do not; a provider's error and
    /// a row from before the row had a class do.
    #[test]
    fn only_a_failed_attempt_counts() {
        for c in [
            "over_limit",
            "spend_hard_stop",
            "daily_ceiling",
            "context_window",
            "secret_failed",
            "auth",
            "stopped",
            "internal",
        ] {
            assert!(!is_attempt(Some(c)), "{c}");
        }
        for c in ["invalid_request", "server", "timeout", "refusal"] {
            assert!(is_attempt(Some(c)), "{c}");
        }
        assert!(is_attempt(None), "a row with no class says nothing");
    }

    /// The previous turn's own first compile, not a later loop's: a checkpoint's
    /// row, of the same kind and newer, is passed over (route.v13's review, B4).
    /// A steered turn's row is a turn's own; a row that says 0 says nothing; and
    /// a turn's own row past [`SCAN`] newer checkpoint rows is not found.
    #[test]
    fn the_previous_compile_is_the_turns_own_and_not_a_checkpoints() {
        let dir = crate::scratch::tempdir();
        let store = crate::store::Store::open(&dir.path().join("store")).unwrap();
        assert!(store.inner().shaped(), "a new store's index is whole");
        let row = |session: &str, turn: &str, est: u64, source: Option<&str>| {
            let mut data = serde_json::json!({ "est_tokens": est });
            if let Some(s) = source {
                data["source"] = s.into();
            }
            let r = LedgerRow::named("route.decided", Some(session), Some(turn), data);
            store.append_ledger(&r).unwrap();
        };
        assert_eq!(previous_compile(&store, "ses_a"), None, "no row");
        row("ses_a", "trn_1", 60_000, None);
        row(
            "ses_a",
            "trn_1",
            160_000,
            Some("turn checkpoint: tool_results"),
        );
        row("ses_a", "trn_1", 170_000, Some("turn checkpoint"));
        assert_eq!(
            previous_compile(&store, "ses_a"),
            Some(60_000),
            "the turn's own, under its checkpoints"
        );
        row("ses_a", "trn_2", 70_000, Some("correction"));
        row("ses_a", "trn_2", 200_000, Some("task checkpoint"));
        assert_eq!(previous_compile(&store, "ses_a"), Some(70_000));
        assert_eq!(previous_compile(&store, "ses_b"), None, "another session's");
        row("ses_a", "trn_3", 0, None);
        assert_eq!(previous_compile(&store, "ses_a"), None, "0 says nothing");
        row("ses_c", "trn_4", 90_000, None);
        for _ in 1..SCAN {
            row("ses_c", "trn_4", 300_000, Some("turn checkpoint"));
        }
        assert_eq!(
            previous_compile(&store, "ses_c"),
            Some(90_000),
            "in the window"
        );
        row("ses_c", "trn_4", 300_000, Some("turn checkpoint"));
        assert_eq!(previous_compile(&store, "ses_c"), None, "past the window");
    }
}
