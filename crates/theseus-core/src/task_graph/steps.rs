//! A run's own steps end with the run (issue 164). A task lists its work as plan items (`PLAN_GUIDE`) and closes each as
//! it goes; one that ended with some still open left them standing as planned work of the owner's for good. So the frame
//! that ends a run closes them too, `abandoned`, with [`LEFT_OPEN`] as the evidence, and they are told on the run's card
//! and nowhere else. Those that stood before this are closed the same way, once (`once.rs`).
//!
//! **Which steps are a run's own** ([`run_of`]): a plan item its session wrote, of its own words, that hangs under the run
//! (or, like a mode's plan, under nothing). One the owner added, one that is part of a project, and one that anyone else has
//! put evidence on or taken over is not the run's, and is never touched here.

use std::collections::HashMap;

use theseus_kernel::Execution;
use theseus_protocol::tasks::{TaskEvidence, TaskKind, TaskRecord, TaskState};

use super::{of_session, AGENT};

/// The evidence note of a step its run left open.
pub const LEFT_OPEN: &str = "left open by the run";
/// Who that evidence is by.
const BY: &str = "run";

/// The session of the run whose own step `t` is, if it is one. `all` holds the records above it.
pub fn run_of<'a>(t: &'a TaskRecord, all: &HashMap<&str, &TaskRecord>) -> Option<&'a str> {
    own_step(t, &|id| all.get(id).copied())
}

/// `run_of`, with the records read by `get`.
pub fn own_step<'a, 'b>(
    t: &'a TaskRecord,
    get: &dyn Fn(&str) -> Option<&'b TaskRecord>,
) -> Option<&'a str> {
    let session = t.origin.session.as_str();
    let run = of_session(session);
    // Only a task session's record makes it a run: a conversation's plan is the owner's to keep.
    if get(run.as_str())?.session.as_deref() != Some(session) || !wrote_itself(t, session) {
        return None;
    }
    let mut at = t.parent.as_deref();
    for _ in 0..32 {
        match at {
            None => return Some(session),
            Some(p) if p == run => return Some(session),
            Some(p) => {
                let up = get(p).filter(|x| wrote_itself(x, session))?;
                at = up.parent.as_deref();
            }
        }
    }
    None
}

pub(super) fn wrote_itself(t: &TaskRecord, session: &str) -> bool {
    t.session.is_none()
        && t.kind == TaskKind::Item
        && t.origin.by_model
        && t.origin.session == session
        && t.owner == AGENT
        && t.proposal.is_none()
        // Another session's claim is a takeover (39b): it works on it now.
        && t.claim.as_ref().is_none_or(|c| c.session == session)
        // That somebody held it for a while leaves it the run's.
        && (t.evidence.iter()).all(|e| {
            e.by == session || e.by == BY || e.identity == theseus_protocol::tasks::LET_GO
        })
}

/// The steps of the run in `session` that are still open, the oldest first.
pub fn open_of<'a>(all: &'a [TaskRecord], session: &str) -> Vec<&'a TaskRecord> {
    let by = crate::shelves::by_id(all);
    all.iter()
        .filter(|t| t.origin.session == session && !t.state.is_closed())
        .filter(|t| run_of(t, &by).is_some())
        .collect()
}

/// The step `t` as its run's end leaves it.
pub fn left_open(t: &TaskRecord, now_ms: u64) -> TaskRecord {
    let mut t = t.clone();
    t.version += 1;
    t.state = TaskState::Abandoned;
    t.claim = None;
    t.updated_at_ms = now_ms;
    t.evidence.push(TaskEvidence {
        node: None,
        identity: format!("run_ended:{}", t.origin.session),
        note: Some(LEFT_OPEN.into()),
        by: BY.into(),
        at_ms: now_ms,
    });
    t
}

fn left_key(session: &str) -> String {
    format!("task.steps_left.{session}")
}

/// The titles of the steps a run left open, for its card, in the frame that closes them: none for a run that left none.
pub fn left_record(
    session: &str,
    closed: &[crate::fact::task_graph::Change],
) -> anyhow::Result<Option<theseus_store::NewRecord>> {
    let titles: Vec<&str> = closed.iter().map(|c| c.task.title.as_str()).collect();
    let key = left_key(session);
    let kind = theseus_store::kinds::META;
    (!titles.is_empty())
        .then(|| theseus_store::NewRecord::json(kind, Some(&key), &titles))
        .transpose()
}

/// The titles of the steps the run in `session` left open.
pub fn left_of(store: &crate::store::Store, session: &str) -> Vec<String> {
    let kept = store.get_meta::<Vec<String>>(&left_key(session));
    kept.ok().flatten().unwrap_or_default()
}

/// Whether `t` is a step its run left open.
#[cfg(test)]
pub fn was_left_open(t: &TaskRecord) -> bool {
    (t.evidence.last()).is_some_and(|e| e.by == BY && e.note.as_deref() == Some(LEFT_OPEN))
}

/// The steps that stand open under runs that ended before this, closed as the runs' ends would have closed them: once for a
/// store (`once.rs`), each with its own `task.closed` row, and the list of them in the start's log.
pub(crate) fn end_standing(take: &crate::once::Take) -> anyhow::Result<serde_json::Value> {
    let all = super::all(&take.core()?.store)?;
    let by = crate::shelves::by_id(&all);
    let runs: std::collections::BTreeSet<&str> = (all.iter())
        .filter(|t| !t.state.is_closed())
        .filter_map(|t| run_of(t, &by))
        .collect();
    let mut closed = Vec::new();
    for session in runs {
        let core = take.core()?;
        let run = of_session(session);
        let exec = by.get(run.as_str()).and_then(|r| super::execution_of(r));
        let over = |e: Execution| e.state.is_terminal();
        let e = exec.map(|id| core.kernel.execution(&id)).transpose()?;
        // A run whose execution is gone is over too.
        if !e.flatten().is_none_or(over) {
            continue;
        }
        let (_locks, steps) = super::tools::StepsEnd::hold(&core.store, Some(session));
        core.store.append(&steps.records(core.kernel.now_ms())?)?;
        let changes = steps.into_changes();
        for c in &changes {
            closed.push(serde_json::json!({"task": c.task.id, "title": c.task.title, "run": run}));
        }
        super::tools::announce_closed(&core.session_rec(session), changes);
    }
    Ok(serde_json::json!({"outcome": "closed", "steps": closed.len(), "closed": closed}))
}
