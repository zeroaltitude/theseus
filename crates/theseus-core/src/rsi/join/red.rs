//! A red gate on a merge is Theseus's own to go on with (build 318). Nothing about it is a person's to answer: main moves many
//! times a day, and what was red on one main is often green on the next. Such a change stood under "held for the owner" until
//! he typed a command, some for three weeks.
//!
//! - **Tried again by itself** ([`Core::self_red_again`], on the pipeline's tick): once main has moved, [`PAUSE_MS`] after the
//!   red, and one change at a time, so that what gathered is not all gated at once. Its pull request stays open meanwhile.
//! - **On [`MAINS`] different mains red, it is the change's**: its item goes back to its builder with the red as evidence
//!   ([`Run::red_on_merge`]), as a review's rejection does, and that is one of its tries (`backlog::attempts`).
//! - **Only where those are used up** is he told, in the one line every item ends with, that it was given up and why.
//!
//! His own `theseus self retry` counts anew. A guard's finding, a missing key and his no are not of this: those are his.

use std::sync::Arc;

use anyhow::Result;
use serde_json::{json, Value};
use theseus_protocol::tasks::{TaskEvidence, TaskState};

use super::{blocking, moved, remote_of, seen_in, Held, Run, Seen};
use crate::fact::rsi_join::{SelfJoinReopened, SelfJoinStopped};
use crate::rpc::Core;
use crate::rsi::pipeline::queues;
use crate::rsi::tree::Place;

/// On how many different mains a change may be red before it is its builder's again.
pub(crate) const MAINS: usize = 3;
/// How long after a red the next try is at the earliest.
pub(crate) const PAUSE_MS: u64 = 2 * 3_600_000;
/// One that was let in again and has not ended holds the next one back for this long: it may wait for an answer.
const AT_A_TIME_MS: u64 = 6 * 3_600_000;
/// Who lets a head in again, where it is not the owner.
pub(crate) const BY: &str = "self-pipeline";
/// The evidence of an item whose change was red on [`MAINS`] mains.
pub(crate) const RED_MERGE: &str = "red-merge:";

/// Whether a stop's row is a red gate on a merge that is still to be tried again.
pub(crate) fn tried_again(phase: &str, numbers: &Value) -> bool {
    phase == "gate"
        && numbers["held"] == true
        && numbers["returned"] != true
        && numbers["conflict"] != true
}

/// A red gate on the merge of a head, since his last word on it.
#[derive(Debug, Clone, Default)]
pub(super) struct Red {
    pub branch: String,
    pub head: String,
    pub at_ms: u64,
    /// The main the merge was made on; a row from before it was written has none.
    pub base: Option<String>,
}

impl Seen {
    /// The row of `kind` with `d`, as far as it is about a red on a merge.
    pub(super) fn reds_of(&mut self, kind: &str, d: &Value, at_ms: u64) {
        let s = |k: &str| d[k].as_str().unwrap_or_default().to_string();
        let (branch, head) = (s("branch"), s("head"));
        let same = |b: &str, h: &str| b == branch && h == head;
        match kind {
            "self.join.stopped" if d["numbers"]["held"] == true => {
                self.again.retain(|(b, h, _)| !same(b, h));
                if tried_again(&s("phase"), &d["numbers"]) {
                    let base = d["numbers"]["base"].as_str().map(str::to_string);
                    self.reds.push(Red {
                        branch,
                        head,
                        at_ms,
                        base,
                    });
                }
            }
            "self.joined" => self.again.retain(|(b, h, _)| !same(b, h)),
            "self.join.reopened" if d["by"] == BY => self.again.push((branch, head, at_ms)),
            // His own word: what was red before it counts no more.
            "self.join.reopened" => self.reds.retain(|r| !same(&r.branch, &r.head)),
            _ => {}
        }
    }

    fn reds_on<'a>(&'a self, h: &'a Held) -> impl Iterator<Item = &'a Red> {
        self.reds.iter().filter(|r| h.is(&r.branch, &r.head))
    }
}

impl Run<'_> {
    /// Main's gate was red on the merge with `base`, `why`: held until main has moved, or, after [`MAINS`] of them, back with its
    /// builder. What he builds himself stays with his session.
    pub(super) async fn red_on_merge(&mut self, why: &str, mut numbers: Value, base: &str) {
        numbers["base"] = json!(base);
        numbers["red"] = json!(self.reds + 1);
        if self.reds + 1 >= MAINS && !self.owners() {
            match self.red_back(why, numbers.clone()).await {
                Ok(()) => return,
                Err(e) => tracing::warn!(branch = %self.b.branch, error = %format!("{e:#}"),
                    "self-join: a change that stays red was not given back to its builder"),
            }
        }
        self.hold("gate", why, numbers);
    }

    /// The item's own part of [`Self::red_back`], in one step under the backlog's lock; whether it was still at this change.
    fn give_back(
        &self,
        why: &str,
        numbers: &Value,
        brought: Option<&crate::rsi::tree_main::Brought>,
    ) -> Result<bool> {
        let _one =
            (self.core.rsi.backlog.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
        let at_it = self.still_its_change()?;
        let t = crate::task_graph::get(&self.core.store, &self.b.item)?;
        let Some(mut t) = t.filter(|_| at_it) else {
            return Ok(false);
        };
        let now = theseus_protocol::now_unix_ms();
        let said = |identity: String, note: String| TaskEvidence {
            node: None,
            identity,
            note: Some(note),
            by: "self-join".into(),
            at_ms: now,
        };
        let log = numbers["log"].as_str().unwrap_or_default();
        let short = super::short(&self.b.head);
        t.state = TaskState::Proposed;
        t.session = None;
        t.version += 1;
        t.updated_at_ms = now;
        t.evidence.push(said("gate:red".into(), why.to_string()));
        t.evidence.push(said(
            format!("{RED_MERGE}{}@{short}", self.b.branch),
            format!("red on {MAINS} different mains, last: {why} (its log: {log})"),
        ));
        t.evidence
            .extend(brought.map(|b| moved::main_merged(b, now)));
        self.core.store.append(&[crate::task_graph::record(&t)?])?;
        Ok(true)
    }

    fn still_its_change(&self) -> Result<bool> {
        let t = crate::task_graph::get(&self.core.store, &self.b.item)?;
        t.map_or(Ok(false), |t| {
            queues::at_change(&self.core.store, &t, (&self.b.branch, &self.b.head))
        })
    }

    /// The item is its builder's again, with the red as evidence and as one of its tries: in its own working copy with main merged
    /// in, where that can be made.
    ///
    /// Only while the item is at this change: one that was dropped, set aside or built again while the gate ran stays as that word
    /// left it, and this attempt ends.
    async fn red_back(&mut self, why: &str, mut numbers: Value) -> Result<()> {
        numbers["held"] = json!(true);
        numbers["returned"] = json!(true);
        if !self.still_its_change()? {
            self.stop("gate", "its item is not at this change any more", numbers);
            return Ok(());
        }
        let brought = self.main_into_tree(&remote_of(&self.core.cfg)).await;
        // Asked again under the lock: making the copy took a while.
        if !self.give_back(why, &numbers, brought.as_ref())? {
            self.stop("gate", "its item is not at this change any more", numbers);
            return Ok(());
        }
        numbers["main_merged"] = json!(brought.is_some());
        if brought.is_none() {
            self.close_stale_tree(&mut String::new(), &mut numbers)
                .await;
        }
        let said = format!("{why}; red on {MAINS} different mains, so it is its builder's again");
        self.stop("gate", &said, numbers);
        self.core.rsi.pipeline.kick();
        Ok(())
    }
}

/// Main as this clone knows it: its commit, and when that was made.
fn main_known(p: &Place, remote: &str) -> Result<(String, u64)> {
    let at = format!("refs/remotes/{remote}/main");
    let said = p.git_ok(&p.repo, &["log", "-1", "--format=%H %ct", &at])?;
    let (commit, secs) = said.trim().split_once(' ').unwrap_or_default();
    Ok((commit.to_string(), secs.parse::<u64>()? * 1_000))
}

impl Core {
    /// Let one change in again whose merge was red, if one is due at `now_ms`: its branch.
    pub(in crate::rsi) async fn self_red_again(
        self: &Arc<Self>,
        place: &Place,
        now_ms: u64,
    ) -> Result<Option<String>> {
        let store = self.store.clone();
        let Some(seen) = blocking(move || seen_in(&store)).await? else {
            return Ok(None);
        };
        let recent = |at: u64| now_ms.saturating_sub(at) < AT_A_TIME_MS;
        if seen.again.iter().any(|(_, _, at)| recent(*at)) {
            return Ok(None);
        }
        let (p, r) = (place.clone(), remote_of(&self.cfg));
        let (main, made) = blocking(move || main_known(&p, &r)).await?;
        let mut held: Vec<(&Held, &Red, usize)> = (seen.held.iter())
            .filter(|h| h.again && !seen.joined.contains(&h.branch))
            .filter_map(|h| Some((h, seen.reds_on(h).last()?, seen.reds_on(h).count())))
            .collect();
        held.sort_by_key(|(_, r, _)| r.at_ms);
        for (h, red, n) in held {
            let Some(b) = seen.built.iter().rfind(|b| h.is(&b.branch, &b.head)) else {
                continue;
            };
            let item = crate::task_graph::get(&self.store, &b.item)?;
            let its = match &item {
                Some(t) => queues::join_held(&self.store, t)?,
                None => queues::Held::No,
            };
            match its {
                queues::Held::Index => return Ok(None),
                queues::Held::Yes { head, .. } if head == b.head => {}
                // Dropped, set aside or built again since: nothing more becomes of this one, and its pull request may be told.
                _ => {
                    self.rec(None).record(&SelfJoinStopped {
                        branch: b.branch.clone(),
                        head: b.head.clone(),
                        phase: "gate".into(),
                        why: "its item is not at this change any more".into(),
                        numbers: json!({"held": true, "returned": true, "red": n}),
                    });
                    continue;
                }
            }
            let moved = match &red.base {
                Some(base) => *base != main,
                None => made > red.at_ms,
            };
            if !moved || now_ms.saturating_sub(red.at_ms) < PAUSE_MS {
                continue;
            }
            self.rec(None).record(&SelfJoinReopened {
                item: b.item.clone(),
                branch: b.branch.clone(),
                head: b.head.clone(),
                by: BY.into(),
            });
            tracing::info!(branch = %b.branch, reds = n, %main, "self-join: main has moved; a change that was red on it is tried again");
            return Ok(Some(b.branch.clone()));
        }
        Ok(None)
    }
}
