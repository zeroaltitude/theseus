//! A milestone's date reminds (theseus-n5ui2): each open milestone with a date
//! holds two notice wakes (`Purpose::Remind`, `WakeRun::Notice`), their ids
//! made from the milestone's, so a sync finds them again with no record of
//! its own:
//!
//! - **due** at the date: `⚑ due today: Harbour survey, milestone 2: Chart the
//!   moorings`, an Interrupt like any reminder, with its four answers;
//! - **overdue** a grace later (`[projects] overdue_after_minutes`, a day),
//!   while the milestone is still open: `⚑ overdue: …`, one Interrupt with no
//!   sound (`notices::Why::Overdue`), once: a one-shot wake.
//!
//! A plain task holds one: `⚑ Buy milk`, while it is open and not Theseus's (whose date is when it starts, `drive.rs`) and he
//! does not hold it. When, or that it has none, is [`reminds_at`]'s to say: the time he chose, its date, or, for a task that is
//! only kept, never (issue 167).
//!
//! `sync` makes the wakes match the records: a date that moved moves them (a
//! changed title or ordinal rewrites them), a closed milestone, or one whose
//! project closed, cancels them, and a date already past sets none (it fired,
//! or was set too late to mean anything). Each is one kernel frame under the
//! execution's lock, so a plain turn, which has no milestone, writes none.
//!
//! The wakes live in the owner's Home, whoever changed the milestone (`acts.rs`); one a conversation set before that rule
//! moves there at the next change.

use anyhow::Result;
use theseus_kernel::{wake_id, Kernel, NewWake, Purpose, WakeRun};
use theseus_protocol::help::Apart;
use theseus_protocol::notices::{MILESTONE_MARK, OVERDUE_MARK};
use theseus_protocol::stage::ToDo;
use theseus_protocol::tasks::{TaskKind, TaskRecord, TaskState};

use super::progress::milestones;
use super::project_of;
use crate::wake::MAX_NOTE_CHARS;

/// The lock a milestone's reminders are read and set under; taken with no other held.
pub const LOCK: &str = "plan.reminders";

/// Where a sync sets a wake that does not exist yet: an execution, and the
/// place its note posts to (`Outbox::target`), when it has one.
#[derive(Debug, Clone)]
pub struct Place {
    pub execution_id: String,
    pub target: Option<String>,
}

/// The due wake's id for a milestone: `wak_` and the milestone's id's tail,
/// then `d`.
pub fn due_id(milestone: &str) -> String {
    wake_id(&format!("act_{}d", tail(milestone)))
}

/// The overdue wake's id.
pub fn overdue_id(milestone: &str) -> String {
    wake_id(&format!("act_{}o", tail(milestone)))
}

fn tail(id: &str) -> &str {
    id.split_once('_').map_or(id, |(_, t)| t)
}

/// Whether a notice is of the plan: a milestone's, or a dated task's.
pub fn is_milestones(w: &theseus_kernel::PendingWake) -> bool {
    w.note.starts_with(MILESTONE_MARK) || w.note.starts_with(OVERDUE_MARK)
}

/// When `t` reminds him: the one answer that setting, moving, delivering and promising a reminder go by.
pub fn reminds_at(store: &crate::store::Store, t: &TaskRecord) -> Result<Option<u64>> {
    let more = super::more::get(store, &t.id)?;
    Ok(of(more.help.as_ref(), t))
}

/// The same, with what is done about it at hand. The date of a task of Theseus's is when it starts, and no reminder; a time
/// that he named holds, whoever does the task.
pub fn of(help: Option<&theseus_protocol::help::Help>, t: &TaskRecord) -> Option<u64> {
    use theseus_protocol::help::RemindAt;
    let named = help.is_some_and(|h| h.remind.and_then(RemindAt::at_ms).is_some());
    let his = ToDo::of(&t.owner) != ToDo::Theseus;
    theseus_protocol::help::reminds_at(help, t.due_at_ms).filter(|_| his || named)
}

/// The plain task whose reminder the wake `id` is.
pub fn task_of(store: &crate::store::Store, id: &str) -> Result<Option<TaskRecord>> {
    let all = crate::task_graph::all(store)?;
    let mut items = all.into_iter().filter(|t| t.kind == TaskKind::Item);
    Ok(items.find(|t| due_id(&t.id) == id))
}

/// What a task's reminder says; none where it has none: it ended, or he holds it.
fn task_note(store: &crate::store::Store, t: &TaskRecord) -> Result<Option<String>> {
    let open = !t.state.is_closed() && t.state != TaskState::Suspended;
    let more = super::more::get(store, &t.id)?;
    let says = more.help.and_then(|h| h.says);
    let says = says.map_or(String::new(), |s| format!(": {}", s.trim()));
    let text = format!("{MILESTONE_MARK} {}{says}", t.title);
    Ok((open && t.kind == TaskKind::Item).then(|| {
        crate::scrub::safe::head(&text, MAX_NOTE_CHARS)
            .0
            .to_string()
    }))
}

/// What a due notice says at `now`, or none when it is not so any more: a milestone's says it of a milestone and a project
/// that are open, and by the names they have now. Any other notice says its own words.
/// A date that was moved or a close that was written a moment ago may not have reached its wake yet, so the caller holds
/// the plan's lock until what it posts is written.
pub fn says(
    store: &crate::store::Store,
    w: &theseus_kernel::PendingWake,
    now: u64,
    overdue_after_ms: u64,
) -> Result<Option<String>> {
    if !is_milestones(w) {
        return Ok(Some(w.note.clone()));
    }
    let tasks = crate::task_graph::all(store)?;
    let of = |t: &&TaskRecord| due_id(&t.id) == w.id || overdue_id(&t.id) == w.id;
    if let Some(t) = tasks.iter().filter(|t| t.kind == TaskKind::Item).find(of) {
        // One whose date was moved a moment ago says nothing: the new date has a wake of its own.
        let come = reminds_at(store, t)?.is_some_and(|d| d <= now);
        return Ok(task_note(store, t)?.filter(|_| come));
    }
    let Some(m) = (tasks.iter())
        .filter(|t| t.kind == TaskKind::Milestone)
        .find(of)
    else {
        return Ok(Some(w.note.clone()));
    };
    let late = overdue_id(&m.id) == w.id;
    let open = |t: &TaskRecord| !t.state.is_closed();
    let grace = if late { overdue_after_ms } else { 0 };
    let come = m.due_at_ms.is_some_and(|d| d + grace <= now);
    let Some(p) = project_of(&tasks, m).filter(|p| open(p) && open(m)) else {
        return Ok(None);
    };
    // Where the wake has followed the plan, its time is right, also one that he has moved himself.
    let owed = super::kept::owed(store)?;
    let follows = !owed.contains_key(&m.id) && !owed.contains_key(&p.id);
    Ok((follows || come).then(|| note(&tasks, p, m, late)))
}

/// A reminder's note: `⚑ due today: …` or `⚑ overdue: …`. The milestone's
/// ordinal is its place among the project's milestones in the order they were
/// made, which a moved date does not change.
pub fn note(tasks: &[TaskRecord], project: &TaskRecord, m: &TaskRecord, overdue: bool) -> String {
    let mut made: Vec<&TaskRecord> = milestones(tasks, &project.id);
    made.sort_by(|a, b| (a.created_at_ms, &a.id).cmp(&(b.created_at_ms, &b.id)));
    let n = made.iter().position(|x| x.id == m.id).map_or(1, |i| i + 1);
    let lead = if overdue {
        OVERDUE_MARK
    } else {
        concat!("⚑", " due today")
    };
    let text = format!("{lead}: {}, milestone {n}: {}", project.title, m.title);
    debug_assert!(text.starts_with(MILESTONE_MARK));
    crate::scrub::safe::head(&text, MAX_NOTE_CHARS)
        .0
        .to_string()
}

/// What a sync did, for the caller's row or test.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Synced {
    pub set: u32,
    pub moved: u32,
    pub cancelled: u32,
}

/// Make milestone `m`'s wakes match the records at `now_ms`.
pub fn sync_milestone(
    kernel: &Kernel,
    tasks: &[TaskRecord],
    m: &TaskRecord,
    (place, by): (&Place, &str),
    overdue_after_ms: u64,
) -> Result<Synced> {
    let mut done = Synced::default();
    let project = project_of(tasks, m).filter(|p| p.id != m.id);
    let live = project.is_some_and(|p| !p.state.is_closed()) && !m.state.is_closed();
    let due = m.due_at_ms.filter(|_| live);
    let now = kernel.now_ms();
    let pending = kernel.pending_wakes()?;
    for (id, at, overdue) in [
        (due_id(&m.id), due, false),
        (overdue_id(&m.id), due.map(|d| d + overdue_after_ms), true),
    ] {
        let existing = pending.iter().find(|(_, w)| w.id == id);
        let want = match (at, project) {
            (Some(at), Some(p)) => Some((at, note(tasks, p, m, overdue))),
            _ => None,
        };
        match (existing, want) {
            (Some((e, w)), Some((at, text))) => {
                // One a conversation set, wherever that is read, moves to the place given: the words are his.
                if w.note != text || e.id != place.execution_id {
                    kernel.cancel_wake(&e.id, &id, by)?;
                    set(kernel, place, (&id, at, &text), by)?;
                    done.moved += 1;
                } else if w.due_at_ms != at {
                    kernel.snooze_wake(&e.id, &id, at, false, by)?;
                    done.moved += 1;
                }
            }
            (None, Some((at, text))) if at > now => {
                set(kernel, place, (&id, at, &text), by)?;
                done.set += 1;
            }
            (Some((e, _)), None) => {
                kernel.cancel_wake(&e.id, &id, by)?;
                done.cancelled += 1;
            }
            _ => {}
        }
    }
    Ok(done)
}

/// When the reminder `id` comes, and whether he has paused it; none where it is not to come any more.
pub fn pending(kernel: &Kernel, id: &str) -> Option<(u64, bool)> {
    let all = kernel.pending_wakes().ok()?;
    let (_, w) = all.into_iter().find(|(_, w)| w.id == id)?;
    Some((w.due_at_ms, w.paused_at_ms.is_some()))
}

/// A conversation's reminder as it stands now; none where it has come, or was cancelled.
pub fn still(a: Apart, pending: &dyn Fn(&str) -> Option<(u64, bool)>) -> Option<Apart> {
    let (at_ms, held) = pending(&a.wake)?;
    Some(Apart { at_ms, held, ..a })
}

/// Make a plain task's wake match its record. A date that came while nobody could set the wake (a stop between the act and
/// this) is told now: it was ahead when the task was last changed, so its reminder has not gone out.
fn sync_task(
    kernel: &Kernel,
    t: &TaskRecord,
    (reminds, note): (Option<u64>, Option<String>),
    (place, by): (&Place, &str),
) -> Result<Synced> {
    let (id, now) = (due_id(&t.id), kernel.now_ms());
    let pending = kernel.pending_wakes()?;
    let there = pending.iter().find(|(_, w)| w.id == id);
    let mut done = Synced::default();
    match (there, reminds.zip(note)) {
        (Some((e, w)), Some((at, text))) if w.due_at_ms == at && e.id == place.execution_id => {
            // The same time in other words: they are what his lists show and his desktop says. One that he paused stays
            // paused, and one that is due by now is left to come.
            if w.note != text && at > now {
                kernel.cancel_wake(&e.id, &id, by)?;
                set(kernel, place, (&id, at, &text), by)?;
                if w.paused_at_ms.is_some() {
                    kernel.pause_wake(&place.execution_id, &id, None, by)?;
                }
                done.moved += 1;
            }
        }
        (Some((e, _)), Some((at, text))) => {
            kernel.cancel_wake(&e.id, &id, by)?;
            set(kernel, place, (&id, at.max(now + 1000), &text), by)?;
            done.moved += 1;
        }
        (None, Some((at, text))) if at > now || at >= t.updated_at_ms => {
            set(kernel, place, (&id, at.max(now + 1000), &text), by)?;
            done.set += 1;
        }
        (Some((e, _)), None) => {
            kernel.cancel_wake(&e.id, &id, by)?;
            done.cancelled += 1;
        }
        (None, _) => {}
    }
    Ok(done)
}

fn set(
    kernel: &Kernel,
    place: &Place,
    (id, due_at_ms, note): (&str, u64, &str),
    by: &str,
) -> Result<()> {
    kernel.create_wake(
        &place.execution_id,
        Some(id.to_string()),
        NewWake {
            due_at_ms,
            note: note.to_string(),
            target: place.target.clone(),
            repeat: None,
            purpose: Purpose::Remind,
            run: WakeRun::Notice,
        },
        by,
    )?;
    Ok(())
}

/// After a change to `changed`: sync its wakes if it is a milestone, or every
/// milestone of the project if it is one (it may have closed). Any other task
/// costs a kind test and nothing else.
pub fn sync_after(
    kernel: &Kernel,
    store: &crate::store::Store,
    changed: &TaskRecord,
    (place, by): (&Place, &str),
    overdue_after_ms: u64,
) -> Result<Synced> {
    let tasks = crate::task_graph::all(store)?;
    let fresh = |t: &TaskRecord| tasks.iter().find(|x| x.id == t.id).unwrap_or(t).clone();
    if changed.kind == TaskKind::Item {
        let t = fresh(changed);
        let when = (reminds_at(store, &t)?, task_note(store, &t)?);
        return sync_task(kernel, &t, when, (place, by));
    }
    let mut total = Synced::default();
    let mut add = |s: Synced| {
        total.set += s.set;
        total.moved += s.moved;
        total.cancelled += s.cancelled;
    };
    match changed.kind {
        TaskKind::Milestone => {
            add(sync_milestone(
                kernel,
                &tasks,
                &fresh(changed),
                (place, by),
                overdue_after_ms,
            )?);
        }
        _ => {
            for m in milestones(&tasks, &changed.id) {
                add(sync_milestone(
                    kernel,
                    &tasks,
                    m,
                    (place, by),
                    overdue_after_ms,
                )?);
            }
        }
    }
    Ok(total)
}
