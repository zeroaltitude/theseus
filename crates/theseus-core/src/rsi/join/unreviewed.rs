//! A change that no second model reads, because the model that handed it in decided so (`rsi::review_choice`).
//!
//! What is left out is the reviewer's paid turn. Every check by code runs as before a review: a fixer's commit that nobody
//! approved, a session of another job than a builder's, what may be public with its secrets, and the planted revert
//! ([`Run::unreviewed`]); and after it the join's own, up to the owner's card. The verdict's row says [`WORD`], which is no
//! accept: a yes that stands without a card reads accepts alone (`contribute`), and so does whoever counts them.

use anyhow::Result;
use serde_json::Value;

use super::{blocking, remote_of, rows_of, Run, Said};
use crate::rpc::Core;
use crate::rsi::review_choice::{tests_named, Choice};

/// The verdict of a change that had no review.
pub(crate) const WORD: &str = "not-reviewed";
/// Who sent such a change back.
const CHECKS: &str = "Theseus's own checks, with no reviewer asked";

/// Whether `verdict` lets a change go on to the owner's card.
pub(crate) fn goes_on(verdict: &str) -> bool {
    verdict == "accept" || verdict == WORD
}

/// Whether a verdict's row is of a review that a model made, and not of a check before one.
fn read_by_a_model(d: &Value) -> bool {
    let proof = d["planted_revert"].as_str().unwrap_or_default();
    matches!(proof, "failed" | "build-broke" | "test-only") && d["verdict"] != WORD
}

impl Run<'_> {
    /// What was said of this head before, and what its review asked to repair.
    pub(super) fn said_before(&mut self, v: &super::Prior) -> (String, Vec<String>) {
        self.unread = v.verdict == WORD;
        (v.verdict.clone(), v.reasons.clone())
    }

    /// The choice by which this very head has no review, if it still counts: a test it does not answer for, or a commit a
    /// fixer added to it since, and it is reviewed.
    pub(super) async fn chosen_unread(&self) -> Result<Option<Choice>> {
        let Some(c) = self.b.choice.clone().filter(|c| c.skips(&self.b.head, &[])) else {
            return Ok(None);
        };
        let (p, r, h) = (
            self.place.clone(),
            remote_of(&self.core.cfg),
            self.b.head.clone(),
        );
        let named = blocking(move || tests_named(&p, &r, &h)).await?;
        if !c.skips(&self.b.head, &named) {
            tracing::info!(branch = %self.b.branch,
                "self-join: no review was chosen, but a changed test has no answer, so it is reviewed");
            return Ok(None);
        }
        Ok(Some(c))
    }

    /// Every check by code that comes before a review, and then the row that says there is none.
    pub(super) async fn unreviewed(&mut self, c: Choice) -> Result<Option<String>> {
        self.unread = true;
        let said = |verdict, planted, reasons| Said {
            reviewer: match verdict {
                WORD => "none".into(),
                _ => CHECKS.into(),
            },
            model: String::new(),
            asked: String::new(),
            verdict,
            planted,
            checked: None,
            tests: vec![],
            lines: None,
            reasons,
            cost_usd: 0.0,
        };
        if let Some(why) = self.not_a_builders().await {
            self.verdict(said("reject", "not-run", vec![why]))?;
            return Ok(Some("reject".into()));
        }
        if let Err(ended) = self.public_or_back().await? {
            return Ok(ended.map(str::to_string));
        }
        // Only a review reads it whole, so nothing of this one counts for a standing yes.
        self.public = None;
        let Some(planted) = self.planted().await else {
            return Ok(None);
        };
        if let Some(why) = planted.reason() {
            self.verdict(said("reject", planted.name(), vec![why]))?;
            return Ok(Some("reject".into()));
        }
        self.verdict(Said {
            tests: c.tests.clone(),
            ..said(WORD, planted.name(), vec![c.why])
        })?;
        Ok(Some(WORD.into()))
    }
}

/// What a card says of a proof that only a reader could have checked.
fn proof(name: &str) -> &'static str {
    match name {
        "build-broke" => {
            "\nIts proof is a weak one, and nobody has looked at it: with the fix taken out its tests no longer build, which does \
             not show that they check what the fix does."
        }
        "test-only" => {
            "\nIt changes tests alone, so no run could prove it, and nobody else has read whether they hold less than they did."
        }
        _ => "",
    }
}

impl Core {
    /// What the owner's card opens with, below the two lines, of a change that had no review: who decided so and why, and
    /// what nobody has looked at. Empty for one that a review accepted.
    pub(in crate::rsi) fn unreviewed_words(&self, branch: &str, head: &str) -> Result<String> {
        let rows = rows_of(&self.store, &["self.review.verdict"])?.unwrap_or_default();
        let mut rows = rows.into_iter().rev().map(|r| r.data);
        let mut later = rows
            .by_ref()
            .filter(|d| d["branch"] == branch && d["head"] == head);
        let Some(own) = later.next().filter(|d| d["verdict"] == WORD) else {
            return Ok(String::new());
        };
        let mut out = match serde_json::from_value::<Choice>(own["choice"].clone()) {
            Ok(c) => c.words(),
            Err(_) => "⚠️ Review: none. No second model has read this change.".into(),
        };
        out.push_str(proof(own["planted_revert"].as_str().unwrap_or_default()));
        // The last word of a review on this item, where it was no.
        let item = own["item"].as_str().unwrap_or_default();
        let last = rows.find(|d| !item.is_empty() && d["item"] == item && read_by_a_model(d));
        if let Some(no) = last.filter(|d| d["verdict"] == "reject" || d["verdict"] == "fix") {
            let why = no["reasons"][0].as_str().unwrap_or("it gave no reason");
            out.push_str(&format!(
                "\n⚠️ An earlier version of it was sent back by its review ({}): {}",
                no["reviewer"].as_str().unwrap_or("a second model"),
                crate::scrub::safe::head(why, 300).0
            ));
        }
        Ok(out)
    }
}
