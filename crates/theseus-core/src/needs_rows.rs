//! **Everything that waits for the owner, once**: the rows of the web console's "Needs you", each with why and what is
//! suggested (`theseus_protocol::needs_reason`). They quote runs and records of every conversation, so they go to his page alone.
//!
//! A row is a question that is open, a task of his that asks by how it stands, or a run that ended badly and was not dismissed;
//! and **each has an answer he can press where it is shown** (build 318; `theseus_protocol::work::waiting`). What has none is no
//! row: a project is not one beside the thing in it that waits, a change whose card is over waits for nothing, and what the self
//! loop holds is the loop's to go on with, until it asks him by a card of its own ([`own_held`] says why such a one stands
//! still, wherever it is opened, and is counted nowhere). A thing asked about on a card is that card's row, and not a second
//! one.
//!
//! **This is the one list**: the badge on every page, the Ops page and the Work page show these ids and this number.
//!
//! The words of the record are masked before the rules read them: those change and cut words, and a mask that comes after
//! would no longer find what it looks for.

use std::collections::{BTreeMap, HashSet};

use anyhow::Result;
use theseus_protocol::needs_reason::{self as why, Fell, NeedsReason};
use theseus_protocol::stage::TaskStage;
use theseus_protocol::tasks::{TaskProposal, TaskRecord, TaskState};
use theseus_protocol::work::shelf::Shelf;
use theseus_protocol::work::waiting::answers_on;
use theseus_protocol::work::{QuestionKind, WorkKind, WorkView};
use theseus_protocol::{ConfirmRequest, Level, TaskInfo};

use crate::rpc::Core;
use crate::rsi::backlog::{filed_as, filed_by_loop};

/// One thing that waits for the owner.
#[derive(Debug, Clone)]
pub(crate) struct NeedsRow {
    /// Its question's id, its record's, or its run's (its view's id): what the console finds it by.
    pub id: String,
    pub reason: NeedsReason,
}

impl Core {
    /// Every row, from what the caller has read.
    pub(crate) fn needs_rows(
        &self,
        records: &[TaskRecord],
        tasks: &[TaskInfo],
        shelves: &BTreeMap<String, Shelf>,
        stages: &BTreeMap<String, TaskStage>,
    ) -> Result<Vec<NeedsRow>> {
        let confirms = self.confirm_list()?;
        let (_, views, _) =
            (self.push).work_snapshot_with(0, 0, &crate::push::WorkScope::default());
        let mask = |t: &str| self.tools.scrubber.scrub(t).0;
        Ok(rows(
            (&confirms, &views),
            (records, tasks),
            (shelves, stages),
            &mask,
        ))
    }

    /// What stands still on the self loop's own list, by its record: why, and what can be done about it.
    pub(crate) fn own_held(&self, records: &[TaskRecord]) -> Result<Vec<NeedsRow>> {
        let mask = |t: &str| self.tools.scrubber.scrub(t).0;
        let held = crate::rsi::backlog::held(&self.store)?;
        Ok((records.iter())
            .filter(|t| t.state == TaskState::WaitingHuman && filed_by_loop(t))
            .map(|t| {
                let mut m = t.clone();
                for e in &mut m.evidence {
                    e.note = e.note.as_deref().map(mask);
                }
                NeedsRow {
                    id: t.id.clone(),
                    reason: why::of_waiting(&m, filed_as(t, &held)),
                }
            })
            .collect())
    }
}

impl Core {
    /// The changes to tasks that wait for his yes on a card that is over, let go of: a stop came between the card's end and the
    /// change's, or a build before 318 refused a change that he had said yes to and left it standing. Such a one was a dead
    /// end: it said that it waited for him, and there was nothing to press. At a start, once; what ends a card since clears
    /// its change itself (`toolrun::complete`).
    pub(crate) fn dead_changes_over(&self) {
        match self.dead_changes_let_go() {
            Ok(0) => {}
            Ok(n) => tracing::info!(n, "changes to tasks whose card is over are let go of"),
            Err(e) => tracing::warn!(error = %format!("{e:#}"), "changes whose card is over"),
        }
    }

    fn dead_changes_let_go(&self) -> Result<usize> {
        let mut n = 0;
        for t in crate::task_graph::all(&self.store)? {
            let Some(p) = &t.proposal else { continue };
            let Some(a) = self.kernel.action(&p.card)? else {
                continue;
            };
            if a.state.is_settled() {
                let rec = self.session_rec(&a.session_id);
                crate::toolrun::ToolRuntime::proposal_withdrawn(&self.store, &rec, &a);
                n += 1;
            }
        }
        Ok(n)
    }
}

/// **What is one thing.** A question is its own id, a change its card's, a record its id, a run its execution's. A run that
/// waits for a question is that question's row; a run that failed asks for nothing more, and is a row of its own whatever
/// else is asked in its conversation. The console lists by the same ids (`queue.ts`, `workset.ts`).
#[allow(clippy::too_many_lines)] // one pass for each kind of row, in the order they are told
fn rows(
    (confirms, views): (&[ConfirmRequest], &[WorkView]),
    (records, tasks): (&[TaskRecord], &[TaskInfo]),
    (shelves, stages): (&BTreeMap<String, Shelf>, &BTreeMap<String, TaskStage>),
    mask: &dyn Fn(&str) -> String,
) -> Vec<NeedsRow> {
    let mut out = Vec::new();
    // The ids that have a row.
    let mut told: HashSet<&str> = HashSet::new();
    // The runs that wait for a question, and the conversations of a run whose own change waits.
    let mut waits: HashSet<&str> = HashSet::new();
    let asks: HashSet<&str> = (views.iter())
        .filter_map(|v| v.question.as_ref())
        .filter(|q| q.kind == QuestionKind::Ask)
        .map(|q| q.id.as_str())
        .collect();
    for c in confirms {
        told.insert(&c.correlation_id);
        waits.insert(&c.execution_id);
        let ask = asks.contains(c.correlation_id.as_str());
        out.push(NeedsRow {
            id: c.correlation_id.clone(),
            reason: why::of_question(&masked_question(c, mask), ask),
        });
    }
    for t in records {
        // One whose card is over is no question any more, and is let go of (`Core::dead_changes_let_go`).
        let asked = |p: &&TaskProposal| !t.state.is_closed() && told.contains(p.card.as_str());
        if t.proposal.as_ref().filter(asked).is_none() {
            continue;
        }
        told.insert(&t.id);
        waits.extend(t.session.as_deref());
    }
    // A run that asks, or failed, is its own row: the task it works on is no second one.
    let runs: HashSet<&str> = (views.iter())
        .filter(|v| v.shelf == Some(Shelf::NeedsYou) && !answers_on(v).is_empty())
        .filter_map(|v| v.session_id.as_deref())
        .chain(confirms.iter().map(|c| c.session_id.as_str()))
        .collect();
    for t in records {
        let Some(stage) = stages.get(&t.id).filter(|s| s.asks) else {
            continue;
        };
        let by_its_run = stage.run.as_deref().is_some_and(|r| runs.contains(r));
        let listed = shelves.get(&t.id) == Some(&Shelf::NeedsYou);
        if told.contains(t.id.as_str()) || by_its_run || !listed {
            continue;
        }
        out.push(NeedsRow {
            id: t.id.clone(),
            reason: of_record(t, stage, mask),
        });
        told.insert(&t.id);
    }
    for v in views {
        // Only a task's or a conversation's run is what waits: a job, a routine or a watch in the same conversation is a
        // thing of its own.
        let runs = matches!(v.kind, WorkKind::Task | WorkKind::Conversation);
        let session = v.session_id.as_deref().filter(|_| runs);
        let waiting = !theseus_protocol::is_failure(v)
            && (waits.contains(v.id.as_str()) || session.is_some_and(|s| waits.contains(s)));
        let is_told = told.contains(v.id.as_str()) || waiting;
        // A record's step and a project are told as records; a question that has no card is one that is over.
        let other = matches!(
            v.kind,
            WorkKind::Step | WorkKind::Project | WorkKind::Question | WorkKind::System
        );
        let mute = v.shelf != Some(Shelf::NeedsYou) || answers_on(v).is_empty();
        if is_told || other || mute {
            continue;
        }
        let mut m = v.clone();
        m.attention.label = mask(&m.attention.label);
        if let Some(r) = m.report.as_mut() {
            r.reason = r.reason.as_deref().map(mask);
            r.first_line = r.first_line.as_deref().map(mask);
        }
        told.insert(&v.id);
        let reason = why::of_view(&m);
        out.push(NeedsRow {
            id: v.id.clone(),
            reason,
        });
    }
    // A failure that the board holds no view of is still one to dismiss (issue 155).
    for t in tasks {
        let id = t.execution_id.as_str();
        let is_told = told.contains(id) || views.iter().any(|v| v.id == id);
        let asks = (t.attention.as_ref()).is_some_and(|a| a.level == Level::NeedsYou);
        let Some(how) = Fell::named(&t.state).filter(|_| asks && !is_told) else {
            continue;
        };
        let ended = t.ended_reason.as_deref().map(mask);
        let reason = why::of_failure(WorkKind::Task, how, ended.as_deref(), Some(t.limit_usd));
        out.push(NeedsRow {
            id: t.execution_id.clone(),
            reason,
        });
    }
    out
}

/// A task of his that asks: why, by how it stands; one that an old mark holds, by its evidence.
fn of_record(t: &TaskRecord, stage: &TaskStage, mask: &dyn Fn(&str) -> String) -> NeedsReason {
    (stage.reason.clone()).unwrap_or_else(|| {
        let mut m = t.clone();
        for e in &mut m.evidence {
            e.note = e.note.as_deref().map(mask);
        }
        why::of_waiting(&m, None)
    })
}

fn masked_question(c: &ConfirmRequest, mask: &dyn Fn(&str) -> String) -> ConfirmRequest {
    let mut c = c.clone();
    c.reason = mask(&c.reason);
    if let Some(p) = c.plain.as_mut() {
        p.why = mask(&p.why);
        p.held = mask(&p.held);
    }
    c
}

#[cfg(test)]
#[path = "tests_needs_rows.rs"]
mod tests;
