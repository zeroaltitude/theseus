//! The weekly digest (theseus-pw1q.4): "What Theseus changed about itself
//! this week", made from `self.log`'s rows of the week: counts by kind,
//! each join with its numbers and its undo, the switch's moves, what it
//! cost, and every change, newest first. `theseus self digest` prints it;
//! the Discord binding posts it to the owner's DM once a week while
//! `[self] mode = "act"` and `digest = "weekly"` (`SelfImproveConfig::posts_digest`),
//! and never while the mode is off. The morning's notice of what the night
//! landed is [`notice`] (theseus-pw1q.21.8), posted the same way.

pub(crate) mod notice;
pub use notice::NOTICE_KEY;
pub(crate) mod outcomes;
pub(crate) mod runs;
pub use outcomes::Outcomes;
#[cfg(test)]
mod tests_digest;
#[cfg(test)]
mod tests_notice;

use std::collections::BTreeMap;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::json;
use theseus_protocol::rsi::{SelfDigestParams, SelfDigestResult, SelfLogRow, SelfState};
use theseus_store::{kinds, NewRecord};

use crate::rpc::Core;

/// A week.
pub const WEEK_MS: u64 = 7 * 86_400_000;

/// The most ledger rows a digest reads, and the most log entries it lists one by one.
const MAX_ROWS: usize = 2_000;
const LISTED: usize = 40;

/// The META record of the digest's last post to the owner's DM.
pub const DIGEST_KEY: &str = "self.digest.posted";

/// The most of a digest one Discord post carries.
const POST_CHARS: usize = 1_800;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Posted {
    at_ms: u64,
}

/// The week that ends at `until_ms`: `(since, until)`.
pub fn week_of(until_ms: u64) -> (u64, u64) {
    (until_ms.saturating_sub(WEEK_MS), until_ms)
}

impl Core {
    /// The digest of the week that ends at `p.until_ms` (default now).
    pub fn self_digest(&self, p: &SelfDigestParams) -> Result<SelfDigestResult> {
        let (since, until) = week_of(p.until_ms.unwrap_or_else(theseus_protocol::now_unix_ms));
        let (rows, more, building) =
            super::log::read(&self.store, Some(since), Some(until), MAX_ROWS)?;
        // The outcomes are read whole, not from the capped page above.
        let outcomes = match super::join::rows_of(
            &self.store,
            &[
                "self.branch.built",
                "self.joined",
                "self.reverted",
                "self.vetoed",
                "self.fix.made",
                "self.fix.verdict",
                "self.fix.refused",
                "self.base.red",
                "self.backlog.dropped",
            ],
        )? {
            Some(all) => Outcomes::of_rows(&all, since, until),
            None => Outcomes::default(),
        };
        let mut text = digest_text(&rows, &outcomes, more, since, until, &self.self_state());
        // The loop's own runs, bare and watched (issue 99): how many, and what each reached.
        if let Some(all) = super::join::rows_of(&self.store, &["self.run"])? {
            text.push_str(&runs::Runs::of_rows(&all, since, until).lines());
        }
        // DEFCON's week (issue 87): its worsenings and how each ended.
        text.push_str(&self.defcon_week(since, until));
        if more {
            text.push_str(&format!(
                "\n(Read the newest {MAX_ROWS} ledger rows of the week; there are more, so every \
                 count of ledger rows below, and the cost, is a floor; the outcome counts above \
                 are exact. `theseus self log` pages the rest.)"
            ));
        }
        if building {
            text.push_str(
                "\n(The ledger's index is still being built after a start: nothing could be \
                 read yet. Ask again in a minute.)",
            );
        }
        Ok(SelfDigestResult {
            since_ms: since,
            until_ms: until,
            text,
            rows: rows.len() as u64,
        })
    }
}

impl Core {
    /// The driver's tick: post the week's digest to the owner's DM once a
    /// week while `[self]` posts it (`mode = "act"`, `digest = "weekly"`),
    /// and a DM with the owner is bound. Nothing at all while the mode is
    /// off: no read, no write. The first week starts when posting is first
    /// on (that tick writes its mark and posts nothing). Whether it posted.
    pub fn post_self_digest_if_due(&self) -> bool {
        // The same tick posts the morning's notice (theseus-pw1q.21.8).
        self.post_self_notice_if_due();
        if !self.cfg.self_improve.posts_digest() || !self.runner.place_rule.owner_dm_bound() {
            return false;
        }
        let now = theseus_protocol::now_unix_ms();
        let mut at = self
            .rsi
            .digest_at
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let last = match *at {
            Some(a) => a,
            None => match self.store.get_meta::<Posted>(DIGEST_KEY) {
                Ok(Some(p)) => p.at_ms,
                Ok(None) => {
                    // The first week starts now.
                    let mark = posted(now).and_then(|r| self.store.append(&[r]).map(drop));
                    if let Err(e) = mark {
                        tracing::warn!(error = %format!("{e:#}"), "self digest: its mark was not written");
                        return false;
                    }
                    *at = Some(now);
                    return false;
                }
                Err(e) => {
                    tracing::warn!(error = %format!("{e:#}"), "self digest: its mark could not be read");
                    return false;
                }
            },
        };
        *at = Some(last);
        if now < last.saturating_add(WEEK_MS) {
            return false;
        }
        let written = (|| -> Result<()> {
            let d = self.self_digest(&SelfDigestParams {
                until_ms: Some(now),
            })?;
            let body = json!({"kind": "self_digest", "text": week_post(&d)});
            let (a, mut frame) = self.outbox.stage_to_operator(None, body)?;
            frame.push(posted(now)?);
            self.store.append(&frame)?;
            self.outbox.posted(&a);
            Ok(())
        })();
        // A failed post waits a week too: the log has it all meanwhile.
        *at = Some(now);
        if let Err(e) = written {
            tracing::warn!(error = %format!("{e:#}"), "self digest: the week's post was not written");
            return false;
        }
        true
    }
}

/// The digest's mark at `at_ms`.
fn posted(at_ms: u64) -> Result<NewRecord> {
    NewRecord::json(kinds::META, Some(DIGEST_KEY), &Posted { at_ms })
}

/// A digest cut to one post, saying where the rest is (the weekly post's
/// cut, and the Discord word `self digest`'s, theseus-pw1q.19).
pub fn capped(text: &str) -> String {
    if text.chars().count() <= POST_CHARS {
        return text.to_string();
    }
    let cuts = crate::scrub::Cuts::live();
    let (cut, _) = crate::scrub::safe::head_with(&cuts, text, POST_CHARS);
    let cut = cut.rsplit_once('\n').map_or(cut, |(head, _)| head);
    // The line end, checked again on the whole text: a known value may hold
    // the line break.
    let cut = &text[..cuts.before(text, cut.len())];
    format!("{cut}\n… the rest: `theseus self digest`.")
}

/// The week's post (theseus-x8b9k): the digest under its head, its own first
/// line (the title and the dates) folded into it, cut to one post.
pub fn week_post(d: &SelfDigestResult) -> String {
    let rest = d.text.split_once('\n').map_or("", |(_, r)| r);
    let trigger = format!(
        "the weekly self digest, {} to {}",
        date(d.since_ms),
        date(d.until_ms)
    );
    capped(&crate::owner_note::note(
        crate::owner_note::Kind::Fyi,
        "What Theseus changed about itself this week",
        &trigger,
        rest,
    ))
}

/// A day's date, on this machine's clock: `2026-10-09`.
fn date(ms: u64) -> String {
    let l = crate::wake::local(ms);
    format!("{:04}-{:02}-{:02}", l.year, l.month, l.day)
}

/// What a row cost, from its numbers: a cost, a writer's cost, or a spend.
fn cost_of(r: &SelfLogRow) -> f64 {
    ["cost_usd", "writer_usd", "spent_usd"]
        .iter()
        .filter_map(|k| r.numbers[*k].as_f64())
        .fold(0.0, |a, c| a + c)
}

/// A row in a line: its time, what, its numbers and its undo (the digest's,
/// and the Discord word `self log`'s).
pub fn line(r: &SelfLogRow) -> String {
    let mut l = format!("- {} {}: {}", date(r.at_unix_ms), r.kind, r.what);
    if let Some(w) = &r.why {
        l.push_str(&format!(" ({w})"));
    }
    if !r.numbers.is_null() {
        l.push_str(&format!(" [{}]", r.numbers));
    }
    if let Some(u) = &r.undo {
        l.push_str(&format!(" undo: `{u}`"));
    }
    l
}

/// The week's text: the outcomes first (exact, from their own rows), then
/// the ledger rows read, which are bookkeeping and are called what they are.
/// `capped` is whether the read stopped at [`MAX_ROWS`]: every count of rows
/// is then a floor, and says so.
pub fn digest_text(
    rows: &[SelfLogRow],
    outcomes: &Outcomes,
    capped: bool,
    since: u64,
    until: u64,
    state: &SelfState,
) -> String {
    let mut out = format!(
        "What Theseus changed about itself this week ({} to {})\n",
        date(since),
        date(until)
    );
    out.push_str(&format!(
        "Self-improvement: mode {}, {}.\n",
        match state.mode {
            theseus_protocol::rsi::SelfMode::Off => "off",
            theseus_protocol::rsi::SelfMode::Act => "act",
        },
        if state.halted { "halted" } else { "running" }
    ));
    if rows.is_empty() && outcomes.is_empty() {
        out.push_str("Nothing changed.\n");
        return out;
    }
    // From 0.0: an empty f64 sum is -0.0, which prints "$-0.00".
    let cost: f64 = rows.iter().map(cost_of).fold(0.0, |a, c| a + c);
    out.push_str(&outcomes.lines(cost, capped));
    for (title, kinds) in [
        (
            "Joins",
            &["self.joined", "self.reverted", "self.vetoed"][..],
        ),
        ("The kill switch", &["self.halted", "self.resumed"][..]),
    ] {
        let of: Vec<&SelfLogRow> = rows
            .iter()
            .filter(|r| kinds.contains(&r.kind.as_str()))
            .collect();
        if !of.is_empty() {
            out.push_str(&format!("{title}:\n"));
            for r in of {
                out.push_str(&line(r));
                out.push('\n');
            }
        }
    }
    // Bookkeeping, below the outcomes: ledger rows are not work done.
    let mut counts: BTreeMap<&str, u64> = BTreeMap::new();
    for r in rows {
        *counts.entry(r.kind.as_str()).or_default() += 1;
    }
    let counts: Vec<String> = counts.iter().map(|(k, n)| format!("{n} {k}")).collect();
    let floor = if capped { "at least " } else { "" };
    out.push_str(&format!(
        "Ledger rows read (bookkeeping, not work done): {floor}{}: {}.\n",
        rows.len(),
        counts.join(", ")
    ));
    out.push_str("Log entries, newest first:\n");
    for r in rows.iter().take(LISTED) {
        out.push_str(&line(r));
        out.push('\n');
    }
    if rows.len() > LISTED {
        out.push_str(&format!(
            "and {}{} more: `theseus self log --since 7d`.\n",
            if capped { "at least " } else { "" },
            rows.len() - LISTED
        ));
    }
    out
}
