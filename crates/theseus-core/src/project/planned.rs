//! Whose a task's record is ([`whose`]), and which of the owner's hang in his plan ([`planned`]).
//!
//! **[`whose`] is the one question** (issue 169): what a list of the owner's shows (`shelves.rs`, for every surface) and
//! which way a change goes (`project/asked.rs`) both ask it, so nothing that stands in his Inbox can be changed without his
//! being told. [`planned`] is narrower, and asks where a record hangs: what hangs in a project or in the Inbox is of his
//! own words, and is in no place that others read. A task a conversation noted for itself (*loose*) is his and is not
//! planned: it stands in his Inbox, and in that conversation's checklist too.

use theseus_protocol::plan::INBOX;
use theseus_protocol::tasks::{TaskEvidence, TaskKind, TaskRecord, TaskState};

use crate::rsi::backlog::filed_by_loop;
use crate::task_graph::{steps::own_step, AGENT};

/// The entry in a task's history that says it was taken up from a conversation's own list.
pub(super) const TAKEN_UP: &str = "taken up";
/// What such an entry says, whole: no tool writes one (`tools::close_in` refuses its name).
pub(super) const TAKEN_NOTE: &str = "taken up from a conversation's own list";
/// The same, of a part of a step: it had no number of its own in that list.
pub(super) const TAKEN_PART: &str = "taken up, a part";

/// Whose a task's record is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Whose {
    /// The owner's, whoever wrote it down: it stands in his lists, an act on it is told him, and he can take that back.
    His,
    /// A run, or a step a run wrote for itself, which its card tells.
    Runs,
    /// No person's: the self loop's list (also where it asks him something, on a card of its own), and what an agent's conversation noted for itself and that asks him nothing.
    Agents,
}

/// Whether the record itself waits for the owner: a change or the whole of it is proposed to him, it waits for a person,
/// or it failed. The self loop files its items as proposed to itself, and tries what failed again; so does a session of
/// its own, which is with Agents. A conversation of his that carries the loop's principal, a fork, does neither.
pub fn waits(t: &TaskRecord, agents: &dyn Fn(&str) -> bool) -> bool {
    let to_itself = || {
        filed_by_loop(t)
            || (t.origin.principal == crate::rsi::SELF_PRINCIPAL && agents(&t.origin.session))
    };
    t.proposal.is_some()
        || t.state == TaskState::WaitingHuman
        || (matches!(t.state, TaskState::Proposed | TaskState::Failed) && !to_itself())
}

/// **Whose `t` is.** `get` reads the records above it; `agents` says whether a session is with Agents (`started::of`).
pub fn whose<'a>(
    t: &TaskRecord,
    get: &dyn Fn(&str) -> Option<&'a TaskRecord>,
    agents: &dyn Fn(&str) -> bool,
) -> Whose {
    if t.session.is_some() || own_step(t, get).is_some() {
        return Whose::Runs;
    }
    let up = |t: &&TaskRecord| t.parent.as_deref().and_then(get);
    let filed = || {
        std::iter::successors(Some(t), up)
            .take(64)
            .any(filed_by_loop)
    };
    // One he took over is his to do, whoever wrote it. What an agent's own asks him is his to answer; what the self loop's
    // asks him is answered on the loop's own card, and the loop keeps its list.
    let nobodys = t.owner == AGENT
        && (filed()
            || (t.origin.by_model
                && !planned_of(t, get)
                && agents(&t.origin.session)
                && !waits(t, agents)));
    match nobodys {
        true => Whose::Agents,
        false => Whose::His,
    }
}

/// `whose`, by the records alone: whose an agent's own is, is not asked, and is taken for his.
pub fn whose_by_record(all: &[TaskRecord], t: &TaskRecord) -> Whose {
    whose(t, &|id| by_id(all, id), &|_| false)
}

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
    use std::collections::HashSet;
    // A run of the plan was told his words, and so was whatever it wrote or started, wherever that hangs.
    let mut runs: HashSet<String> = HashSet::new();
    let mut hidden: HashSet<String> = HashSet::new();
    loop {
        let known = hidden.len();
        for t in &tasks {
            let of_one = runs.contains(&t.origin.session);
            if of_one || planned(&tasks, t) || under_a_plan(&tasks, t) {
                hidden.insert(t.id.clone());
                runs.extend(t.session.clone());
            }
        }
        if hidden.len() == known {
            break;
        }
    }
    (tasks.into_iter())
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
        TaskState::Suspended => Err(format!(
            "task {} is paused by the owner: nothing starts under it",
            parent.id
        )),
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
