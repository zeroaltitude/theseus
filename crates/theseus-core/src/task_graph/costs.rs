//! What a task cost, kept on its record (366): its own, and with its parts; and what a project cost in all.
//!
//! - **The sums are the Money river's**: a conversation's turns (`SessionRecord::cost_usd`) and what it paid outside their
//!   books (`beside.rs`).
//! - **[`super::written`] is the one way a record is written**, so no end can be written without the number: in the frame that ends a
//!   task, what is booked by then. The turn that ends it books itself after that, as a late call does.
//! - **[`Core::keep_task_costs`]** puts every record right, each minute and for the past at the first start: it works all of
//!   them out anew and writes those that differ. So nothing is added up twice, and nothing drifts.

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use theseus_kernel::{usd_to_micros, SessionKind};
use theseus_protocol::tasks::{Dollars, TaskKind, TaskRecord};

use crate::project::planned::{whose_by_record, Whose};
use crate::rpc::Core;
use crate::session::SessionRecord;
use crate::store::Store;

/// What the turns of `session` booked; none for one there is no record of.
fn booked(store: &Store, session: &str) -> Option<u64> {
    let rec: SessionRecord = store.get_session(session).ok()??;
    Some(usd_to_micros(rec.cost_usd))
}

/// Whether `t` is a step of a run, whose turns paid for it among other things.
fn part_of_a_run(store: &Store, t: &TaskRecord) -> Result<bool> {
    let up = t
        .parent
        .as_deref()
        .map(|p| super::get(store, p))
        .transpose()?;
    Ok(up.flatten().is_some_and(|p| p.session.is_some()))
}

/// `t` as it is written: one that has ended says what it cost itself, as far as it is booked.
pub(super) fn ended(store: &Store, t: &TaskRecord) -> Result<TaskRecord> {
    let mut t = t.clone();
    if !t.state.is_closed() || t.kind != TaskKind::Item {
        return Ok(t);
    }
    let own = match &t.session {
        Some(s) => booked(store, s),
        None if part_of_a_run(store, &t)? => None,
        None => {
            let all = super::all(store)?;
            let runs = all.iter().filter(|r| r.parent.as_ref() == Some(&t.id));
            let runs: Vec<&String> = runs.filter_map(|r| r.session.as_ref()).collect();
            (runs.iter().map(|s| booked(store, s)))
                .sum::<Option<u64>>()
                .filter(|_| !runs.is_empty())
        }
    };
    // Never less than is known already: what was paid outside the turns' books is not in this sum yet.
    t.cost_usd = (own.map(Dollars::of_micros).into_iter().chain(t.cost_usd)).reduce(|a, b| {
        if b > a {
            b
        } else {
            a
        }
    });
    Ok(t)
}

/// Both numbers of every task, by its record's id.
struct Sums<'a> {
    own: HashMap<&'a str, u64>,
    parts: HashMap<&'a str, Vec<&'a str>>,
    /// The runs made for a planned task: the same money as its own.
    runs: HashSet<&'a str>,
}

impl Sums<'_> {
    /// `id` with its parts: none where nobody can say what any of it cost.
    fn whole(&self, id: &str, deep: usize) -> Option<u64> {
        let parts = self.parts.get(id).into_iter().flatten();
        let parts = parts.filter_map(|p| self.whole(p, deep.checked_sub(1)?));
        let own = self.own.get(id).copied();
        own.into_iter().chain(parts).reduce(u64::saturating_add)
    }

    /// What `id` cost itself: of a planned task, its runs.
    fn itself(&self, id: &str) -> Option<u64> {
        let runs = self.parts.get(id).into_iter().flatten();
        let runs = runs.filter(|r| self.runs.contains(*r));
        let runs = runs.filter_map(|r| self.own.get(r).copied());
        let own = self.own.get(id).copied();
        own.into_iter().chain(runs).reduce(u64::saturating_add)
    }
}

fn costs(t: &TaskRecord) -> [Option<Dollars>; 4] {
    [
        t.cost_usd,
        t.cost_with_parts_usd,
        t.cost_tasks_usd,
        t.cost_discussions_usd,
    ]
}

impl Core {
    /// Every record that has ended, and every project, with what it cost: how many were put right. None while what was paid
    /// outside the turns' books is not read to its end.
    pub(crate) fn keep_task_costs(&self) -> Result<Option<usize>> {
        let Some(beside) = self.beside.by_session() else {
            return Ok(None);
        };
        let all = super::all(&self.store)?;
        let by: HashMap<&str, &TaskRecord> = all.iter().map(|t| (t.id.as_str(), t)).collect();
        // Who a run works for: the run that launched it, else what its record hangs under. A project's weekly review is the
        // project's.
        let launched: HashMap<String, String> = (self.kernel.tasks(None)?.into_iter())
            .filter_map(|e| Some((e.session_id, e.parent?)))
            .collect();
        let run_of = |s: &str| {
            self.store
                .get_session::<SessionRecord>(s)
                .ok()??
                .execution_id
        };
        let reviews = all
            .iter()
            .filter_map(|t| Some((run_of(t.review.as_deref()?)?, t)));
        let reviews: HashMap<String, &TaskRecord> = reviews.collect();
        let mut sums = Sums {
            own: HashMap::new(),
            parts: HashMap::new(),
            runs: HashSet::new(),
        };
        let of = |s: &str| Some(booked(&self.store, s)? + beside.get(s).copied().unwrap_or(0));
        for t in &all {
            let session = t.session.as_deref().or(t.review.as_deref());
            if let Some(micros) = session.and_then(of) {
                sums.own.insert(&t.id, micros);
            }
            let by_whom = t.session.as_deref().and_then(|s| launched.get(s));
            let up = match by_whom.map(|id| (id, self.kernel.execution(id))) {
                Some((_, Ok(Some(e)))) if e.kind == SessionKind::Task => {
                    by.get(super::of_session(&e.session_id).as_str()).copied()
                }
                Some((id, _)) => reviews.get(id).copied(),
                None => None,
            };
            let up = (up)
                .or_else(|| by.get(t.parent.as_deref()?).copied())
                // Started for it, from a conversation that is attached to it.
                .or_else(|| by.get(t.origin.project.as_deref()?).copied());
            if let Some(up) = up {
                sums.parts.entry(&up.id).or_default().push(&t.id);
                if t.session.is_some() && up.session.is_none() && up.kind == TaskKind::Item {
                    sums.runs.insert(&t.id);
                }
            }
        }
        let mut said: HashMap<String, u64> = HashMap::new();
        for (_, s) in self.beside.said() {
            if let Some(p) = s.project {
                *said.entry(p).or_default() += s.micros;
            }
        }
        let mut kept = 0;
        for t in &all {
            let project = t.kind == TaskKind::Project;
            if !t.state.is_closed() && !project {
                continue;
            }
            let parts = sums.whole(&t.id, 64);
            // One whose last talk he took out of it says zero.
            let none_left = t.cost_discussions_usd.map(|_| 0);
            let now = match (project, said.get(&t.id).copied().or(none_left)) {
                (false, _) => [sums.itself(&t.id), parts, None, None],
                (true, said) => [
                    parts.into_iter().chain(said).reduce(u64::saturating_add),
                    None,
                    parts,
                    said,
                ],
            };
            let now = now.map(|m| m.map(Dollars::of_micros));
            if now == costs(t) || now == [None; 4] {
                continue;
            }
            // The lock every writer of it takes, and the record as it is by then.
            let _held = self.store.lock_task(match whose_by_record(&all, t) {
                Whose::His => crate::project::acts::LOCK,
                _ => &t.id,
            });
            let Some(mut t) = super::get(&self.store, &t.id)? else {
                continue;
            };
            if t.state.is_closed() || project {
                [
                    t.cost_usd,
                    t.cost_with_parts_usd,
                    t.cost_tasks_usd,
                    t.cost_discussions_usd,
                ] = now;
                self.store.append(&[super::as_it_is(&t)?])?;
                kept += 1;
            }
        }
        Ok(Some(kept))
    }
}
