//! Which task records are of what the owner plans (issue 157; `project/acts.rs` has the rule that asks it).

use theseus_protocol::plan::INBOX;
use theseus_protocol::tasks::{TaskEvidence, TaskKind, TaskRecord};

/// The entry in a task's history that says it was taken up from a conversation's own list.
pub(super) const TAKEN_UP: &str = "taken up";
/// What such an entry says, whole: no tool writes one (`tools::close_in` refuses its name).
pub(super) const TAKEN_NOTE: &str = "taken up from a conversation's own list";
/// The same, of a part of a step: it had no number of its own in that list.
pub(super) const TAKEN_PART: &str = "taken up, a part";

pub(super) fn by_id<'a>(tasks: &'a [TaskRecord], id: &str) -> Option<&'a TaskRecord> {
    tasks.iter().find(|t| t.id == id)
}

/// Whether `t` is of what the owner plans (the module's first rule).
pub fn planned(tasks: &[TaskRecord], t: &TaskRecord) -> bool {
    planned_of(t, &|id| by_id(tasks, id))
}

/// `planned`, with the records read by `get`.
pub fn planned_of<'a>(t: &TaskRecord, get: &dyn Fn(&str) -> Option<&'a TaskRecord>) -> bool {
    let mut at = t;
    for _ in 0..64 {
        if at.session.is_some() {
            return false;
        }
        if at.kind != TaskKind::Item {
            return true;
        }
        match at.parent.as_deref() {
            Some(INBOX) => return true,
            Some(p) => match get(p) {
                Some(up) => at = up,
                None => return false,
            },
            None => return false,
        }
    }
    false
}

/// `planned`, for a parent by its id: the Inbox is one.
pub fn planned_under(tasks: &[TaskRecord], parent: &str) -> bool {
    parent == INBOX || by_id(tasks, parent).is_some_and(|t| planned(tasks, t))
}

/// Whether a run hangs, at any depth, from something planned: it was shown the owner's words.
pub fn under_a_plan(tasks: &[TaskRecord], run: &TaskRecord) -> bool {
    let mut at = run;
    for _ in 0..64 {
        let Some(p) = at.parent.as_deref() else {
            return false;
        };
        if planned_under(tasks, p) {
            return true;
        }
        let Some(up) = by_id(tasks, p) else {
            return false;
        };
        at = up;
    }
    false
}

/// `tasks` without what is planned: what a place that others read may name.
pub fn unplanned(tasks: Vec<TaskRecord>) -> Vec<TaskRecord> {
    let hidden: std::collections::HashSet<String> = tasks
        .iter()
        .filter(|t| planned(&tasks, t) || under_a_plan(&tasks, t))
        .map(|t| t.id.clone())
        .collect();
    tasks
        .into_iter()
        .filter(|t| !hidden.contains(&t.id))
        .collect()
}

/// Whether the owner took `t` up from a conversation's own list.
pub fn taken_up(t: &TaskRecord) -> bool {
    (t.evidence.iter()).any(|e| entry(e) && (e.identity == TAKEN_UP || e.identity == TAKEN_PART))
}

fn entry(e: &TaskEvidence) -> bool {
    e.node.is_none() && e.note.as_deref() == Some(TAKEN_NOTE)
}

/// Whether a tool's evidence calls itself by one of these names.
pub fn is_reserved(identity: &str) -> bool {
    identity.trim().starts_with(TAKEN_UP)
}

/// Whether it was a numbered step of that list: it keeps its number there.
pub fn was_a_step(t: &TaskRecord) -> bool {
    t.evidence
        .iter()
        .any(|e| entry(e) && e.identity == TAKEN_UP)
}

/// Whether a run is anywhere above `t`: it is a step the run keeps for itself.
pub fn of_a_run(tasks: &[TaskRecord], t: &TaskRecord) -> bool {
    let up = |t: &&TaskRecord| t.parent.as_deref().and_then(|p| by_id(tasks, p));
    std::iter::successors(Some(t), up)
        .take(64)
        .any(|x| x.session.is_some())
}

/// `parent`, when a run may start under it: not under a task that has ended. A run hangs under a run
/// however that stands (a check does, under what it checks).
pub fn takes_a_run(parent: &TaskRecord) -> Result<&TaskRecord, String> {
    match parent.state {
        _ if parent.session.is_some() => Ok(parent),
        _ if parent.owner == theseus_protocol::stage::THESEUS => Err(format!(
            "task {} is Theseus's to do, and its own run does it: what holds it is said on it, and `task_update` with \
             `owner` \"theseus\" asks for it again",
            parent.id
        )),
        s if s.is_closed() => Err(format!(
            "task {} is {}: nothing starts under it",
            parent.id,
            s.as_str()
        )),
        _ => Ok(parent),
    }
}
