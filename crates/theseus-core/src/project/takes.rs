//! **A project from which Theseus takes the next task by itself** (issue 157): the owner says for how much in all and how
//! many at once (`PlanAct::Take`), and the engine (`drive.rs`) takes them one after another in the order of what comes next.
//!
//! - **What it may take** is what stands as *Ready, in its turn* (`Why::Turn`): `stage.rs` says it, once, for the list and
//!   for the engine. Nobody said whose the task is, and he said yes to it as it is now (`kept::has_yes`): as he gave the
//!   budget, or as he wrote it or put it there himself. What a model, another agent or a review wrote or changed since is
//!   asked about.
//! - **The budget is a promise:** what is left is the budget less what its tasks have spent (`more::pot`, one account a budget)
//!   and less what those that have not ended may still spend. A task gets no more than that.
//! - **How many at once** counts every task it took for the project whose run has not ended, whichever budget that came out of,
//!   one he paused among them. A task is taken in the frame that opens its run.
//! - From then on it is a task of Theseus's like any other: its run, its two tries, its questions and its end.

use std::collections::HashMap;

use anyhow::Result;
use theseus_protocol::plan::Takes;
use theseus_protocol::projects::TakesInfo;
use theseus_protocol::stage::{Why, THESEUS};
use theseus_protocol::tasks::TaskRecord;

use super::doing::{self, Doing, Taken};
use super::drive;
use super::more::{self, Beside};
use super::next;
use super::stage::Tree;
use crate::rpc::Core;
use crate::store::Store;

/// How far the budget `takes` of `project` has gone.
fn info(
    store: &Store,
    all: &[TaskRecord],
    kept: &HashMap<String, Doing>,
    (project, takes): (&str, &Takes),
) -> Result<TakesInfo> {
    let mut i = TakesInfo {
        budget_micros: takes.budget_micros,
        spent_micros: more::pot(store, &takes.id)?,
        at_once: takes.at_once,
        ..TakesInfo::default()
    };
    let of = |t: &&TaskRecord| {
        let d = kept.get(&t.id)?;
        let taken = d.taken.as_ref().filter(|of| of.project == project)?;
        Some((d, taken))
    };
    for t in all {
        let Some((d, taken)) = of(&t) else { continue };
        let at_work = d.at_work().is_some();
        i.running += u32::from(at_work);
        // Its run is at work, or it is tried again by itself: it may spend what is left of its own. One that waits for his word
        // holds nothing: his word gives it a budget of its own.
        let goes_on =
            !t.state.is_closed() && t.owner == THESEUS && d.left.is_none() && d.first.is_none();
        let holds = at_work || goes_on;
        if holds && taken.budget == takes.id {
            let own = d.budget_micros.unwrap_or(0);
            i.held_micros += own.saturating_sub(d.spent_micros);
        }
    }
    Ok(i.worded())
}

/// How far the budget of `project` has gone, where Theseus takes its next task by itself.
pub fn info_of(store: &Store, all: &[TaskRecord], project: &str) -> Result<Option<TakesInfo>> {
    match more::get(store, project)?.takes {
        Some(t) => info(store, all, &doing::all(store)?, (project, &t)).map(Some),
        None => Ok(None),
    }
}

/// Whether a place is free for another try of a task that was taken so (`d`): one that waited for it, or that he held meanwhile,
/// is not begun beside as many others as he allowed. Where the project takes no more, what it had begun goes on.
pub(super) fn place_free(store: &Store, d: &Doing, task: &str) -> Result<bool> {
    let Some(of) = &d.taken else {
        return Ok(true);
    };
    let Some(takes) = more::get(store, &of.project)?.takes else {
        return Ok(true);
    };
    let kept = doing::all(store)?;
    let others = kept.iter().filter(|(id, k)| {
        let same = k.taken.as_ref().is_some_and(|t| t.project == of.project);
        id.as_str() != task && same && k.at_work().is_some()
    });
    Ok(others.count() < takes.at_once as usize)
}

/// Whether the project has still money for a task; none for one of which Theseus takes nothing by itself. Money that is kept
/// for one at work may come back, and is not used up.
pub fn pot(store: &Store, project: &str) -> Option<bool> {
    let read = || -> Result<Option<bool>> {
        let Some(t) = more::get(store, project)?.takes else {
            return Ok(None);
        };
        let i = TakesInfo {
            budget_micros: t.budget_micros,
            spent_micros: more::pot(store, &t.id)?,
            ..TakesInfo::default()
        };
        Ok(Some(!i.used_up()))
    };
    read().unwrap_or_else(|e| {
        // What cannot be read starts nothing: the task is asked about.
        tracing::warn!(error = %format!("{e:#}"), project, "what a project may spend was not read");
        None
    })
}

/// The next task that a project gives Theseus, or when the clock may bring one.
pub(super) enum Turn {
    Next {
        task: String,
        /// Where it stands in the order.
        at: usize,
        of: Taken,
        budget_micros: u64,
    },
    /// None, until then where a time is known.
    None(Option<u64>),
}

impl Core {
    /// The first task, in the order of what comes next over all of them, whose turn it is in a project that has a place and
    /// money for it. The caller holds the plan's lock.
    pub(super) fn next_taken(
        &self,
        all: &[TaskRecord],
        tree: &Tree<'_>,
        (beside, order): (&Beside, &[String]),
    ) -> Result<Turn> {
        let kept = doing::all(&self.store)?;
        let mut open: HashMap<&str, (String, TakesInfo)> = HashMap::new();
        for p in all
            .iter()
            .filter(|p| super::is_project(p) && !p.state.is_closed())
        {
            if let Some(t) = beside.of(&p.id).and_then(|m| m.takes.as_ref()) {
                let i = info(&self.store, all, &kept, (&p.id, t))?;
                open.insert(p.id.as_str(), (t.id.clone(), i));
            }
        }
        let mut soonest: Option<u64> = None;
        if open.is_empty() {
            return Ok(Turn::None(None));
        }
        let by: HashMap<&str, &TaskRecord> = all.iter().map(|t| (t.id.as_str(), t)).collect();
        let get = |id: &str| by.get(id).copied();
        for (at, t) in (order.iter().enumerate()).filter_map(|(i, id)| Some((i, get(id)?))) {
            let place = next::place_of(t, &get);
            let Some((budget, i)) = open.get(place.as_str()) else {
                continue;
            };
            match self.with_reads(|r| r.why(tree, t, kept.get(&t.id))) {
                Why::Turn(_) if i.may_take() => {
                    return Ok(Turn::Next {
                        task: t.id.clone(),
                        at,
                        budget_micros: drive::budget(&self.kernel).min(i.left_micros()),
                        of: Taken {
                            budget: budget.clone(),
                            project: place,
                        },
                    });
                }
                Why::Dated(_) => {
                    let at = beside.of(&t.id).and_then(|m| m.start_at_ms).or(t.due_at_ms);
                    soonest = soonest.into_iter().chain(at).min();
                }
                _ => {}
            }
        }
        Ok(Turn::None(soonest))
    }
}
