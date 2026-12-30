//! **Everything that waits for the owner, once**: the rows of the web console's "Needs you", each with why and what is
//! suggested (`theseus_protocol::needs_reason`). They quote runs and records of every conversation, so they go to his page alone.
//!
//! A row is a question that can be answered, a change to a task whose question has gone, a record listed under what needs him
//! (`shelves`: an item that waits for a person is no question and no task's run, and stands only there), or a run that
//! ended badly and was not dismissed. A thing asked about on a card is that card's row, and not a second one.
//!
//! The words of the record are masked before the rules read them: those change and cut words, and a mask that comes after
//! would no longer find what it looks for.

use std::collections::{BTreeMap, HashSet};

use anyhow::Result;
use theseus_protocol::needs_reason::{self as why, Fell, Filed, NeedsReason};
use theseus_protocol::stage::{Stage, TaskStage, Why};
use theseus_protocol::tasks::{TaskKind, TaskRecord, TaskState};
use theseus_protocol::work::shelf::Shelf;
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
        let held = crate::rsi::backlog::held(&self.store)?;
        Ok(rows(
            (&confirms, &views),
            (records, tasks),
            (shelves, stages),
            &|t| filed_as(t, &held),
            &mask,
        ))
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
    filed: &dyn Fn(&TaskRecord) -> Option<Filed>,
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
        let Some(p) = t.proposal.as_ref().filter(|_| !t.state.is_closed()) else {
            continue;
        };
        // One with its question is that question's row, and has been told.
        if told.insert(&p.card) {
            let his = t.session.is_none() && !filed_by_loop(t);
            out.push(NeedsRow {
                id: p.card.clone(),
                reason: why::of_change(p.abandon, false, his),
            });
        }
        told.insert(&t.id);
        waits.extend(t.session.as_deref());
    }
    for t in records {
        if told.contains(t.id.as_str()) || shelves.get(&t.id) != Some(&Shelf::NeedsYou) {
            continue;
        }
        let stage = stages.get(&t.id);
        let reason = of_record(t, stage, filed(t), mask);
        out.push(NeedsRow {
            id: t.id.clone(),
            reason,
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
        if is_told || other || v.dismissed || v.shelf != Some(Shelf::NeedsYou) {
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

/// A record that is listed there: by its evidence where it waits for a person, else by how it stands.
fn of_record(
    t: &TaskRecord,
    stage: Option<&TaskStage>,
    filed: Option<Filed>,
    mask: &dyn Fn(&str) -> String,
) -> NeedsReason {
    let waits = matches!(t.state, TaskState::WaitingHuman | TaskState::Proposed);
    if t.kind == TaskKind::Project && !waits {
        return why::of_project();
    }
    let said = stage.and_then(|s| s.reason.clone());
    // A run at work under it asks for itself; else such a record waits for what its evidence says.
    let runs = stage.is_some_and(|s| s.run.is_some());
    let by_evidence = || {
        let mut m = t.clone();
        for e in &mut m.evidence {
            e.note = e.note.as_deref().map(mask);
        }
        why::of_waiting(&m, filed)
    };
    if waits && !(runs && said.is_some()) {
        return by_evidence();
    }
    said.or_else(|| {
        // A milestone and another's failure have no stage of their own.
        let note = t.evidence.iter().rev().find_map(|e| e.note.clone());
        let failed = t.state == TaskState::Failed;
        failed
            .then(|| Why::Ended(Stage::Failed, note.unwrap_or_default()))
            .and_then(|w| w.reason(&t.title, mask))
            // It has none of a task's answers: what is suggested is what can be pressed.
            .map(|r| match t.kind == TaskKind::Milestone {
                true => r.suggesting(
                    "Read why it failed. If it is still wanted, ask Theseus in a conversation to open it again.",
                    None,
                ),
                false => r.suggesting("Read why it failed, where its run is shown.", None),
            })
    })
    .unwrap_or_else(by_evidence)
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
