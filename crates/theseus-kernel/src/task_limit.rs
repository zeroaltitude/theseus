//! A running task's budget, changed (issue 90): the owner's word that a task
//! may go to double, or that it has had enough. Up or down, in one frame: the
//! task's limit, its parent's carve, and one `budget.limit_changed` row that
//! names the old and the new limit and who asked.
//!
//! - **The carve follows.** A task's carve in its parent is what the task can
//!   still spend (`carry`: its limit less its spend), so a raise adds the
//!   difference to the parent's reservation and a cut takes it back; the
//!   carve is the parent's spend as the task spends it, past the parent's own
//!   limit or not.
//! - **Under a limit that notifies** (`overdraws`), a raise is whatever the
//!   owner said; the parent's limit and room are not asked, as they are not
//!   asked when a task opens. A cut below what the task has spent is allowed:
//!   it only notifies, at the next check. The hard multiple (`overdraw.rs`)
//!   reads the new limit and the chain above, so a figure however large does
//!   not lift the stop of the conversation the task is under.
//! - **Under a limit that asks**, a raise is carved from what the parent has
//!   left, as a task opens, and is refused with the figures when it has less.
//! - **In flight is kept.** A cut never gives the parent back what the task has dispatched
//!   (its reserved calls and unknown holds): the carve keeps that much until the calls settle,
//!   and `carry` then trims it to what is left.
//! - A task that ended has no budget to change. A change to the figure the task has is no change:
//!   nothing is written (`unchanged`), so a call run again after a crash writes only its own records.

use anyhow::{bail, Result};
use serde_json::json;
use theseus_store::NewRecord;

use crate::kernel::{exec_record, Kernel, KernelError};
use crate::tasks::carve_key;
use crate::types::*;

/// What `change_task_limit` did.
#[derive(Debug, Clone)]
pub struct LimitChanged {
    /// The task as written.
    pub task: Execution,
    pub from: Micros,
    pub to: Micros,
    /// The task's spend when it changed.
    pub spent: Micros,
    /// The new limit is past its parent's.
    pub past_parent: bool,
    /// A budget question the raise withdrew, so the task goes on.
    pub withdrew: Option<String>,
    /// The task already had that limit: nothing was written, so a call run
    /// again after a crash finds its change made and writes only its own
    /// records.
    pub unchanged: bool,
}

impl Kernel {
    /// Give the running task `task_id` the limit `to`, which `by` (the call
    /// that asked) is recorded as having changed. One frame under the locks of
    /// the task and every execution above it; nothing is written when it
    /// refuses.
    pub fn change_task_limit(&self, task_id: &str, to: Micros, by: &str) -> Result<LimitChanged> {
        self.change_task_limit_with(task_id, to, by, vec![])
    }

    /// [`Kernel::change_task_limit`], with `more` of the caller's records in the same frame, and in a frame of their
    /// own when the task has that limit already.
    pub fn change_task_limit_with(
        &self,
        task_id: &str,
        to: Micros,
        by: &str,
        more: Vec<NewRecord>,
    ) -> Result<LimitChanged> {
        let changed = self.change_limit(task_id, to, by, more)?;
        // A task below that asked about this sum goes on with it (build 306).
        if changed.to > changed.from {
            self.questions_let_go(false)?;
        }
        Ok(changed)
    }

    fn change_limit(
        &self,
        task_id: &str,
        to: Micros,
        by: &str,
        more: Vec<NewRecord>,
    ) -> Result<LimitChanged> {
        self.require_accepting()?;
        if to == 0 {
            bail!("a task's budget is more than $0");
        }
        let _w = self.lock_family(task_id)?;
        let mut task = self
            .execution(task_id)?
            .ok_or_else(|| KernelError::UnknownExecution(task_id.into()))?;
        if task.kind != SessionKind::Task {
            bail!("{task_id} is not a task: only a task's budget is changed this way");
        }
        if task.state.is_terminal() {
            bail!(
                "task {task_id} has ended ({}): a task that ended has no budget to change",
                task.state.as_str()
            );
        }
        let parent_id = task
            .parent
            .clone()
            .ok_or_else(|| KernelError::UnknownExecution(format!("the parent of {task_id}")))?;
        let mut parent = self
            .execution(&parent_id)?
            .ok_or_else(|| KernelError::UnknownExecution(parent_id.clone()))?;
        let from = task.budget.limit_micros;
        if to == from {
            if !more.is_empty() {
                self.commit(&more)?;
            }
            return Ok(LimitChanged {
                spent: task.budget.spent_micros,
                past_parent: !parent.budget.unlimited() && to > parent.budget.limit_micros,
                task,
                from,
                to,
                withdrew: None,
                unchanged: true,
            });
        }
        if to > from && !self.overdraws(&task) {
            let room = self.room(&parent);
            if to - from > room {
                bail!(
                    "task {task_id}'s budget is {} and cannot go to {}: its parent has {} left to \
                     carve, and a limit that asks gives a task no more than that",
                    usd(from),
                    usd(to),
                    usd(room)
                );
            }
        }
        let now = self.now_ms();
        // The parent's carve is what the task can still spend, and never less than what it holds in
        // flight: a cut does not give back money a dispatched call may still settle at.
        let key = carve_key(&task.id);
        let old = parent.budget.reservations.get(&key).copied().unwrap_or(0);
        let in_flight = task
            .budget
            .reserved_micros
            .saturating_add(task.budget.held_unknown_micros);
        let still = to.saturating_sub(task.budget.spent_micros).max(in_flight);
        let carved = match to > from {
            true => old.saturating_add(to - from).min(still),
            false => old.min(still),
        };
        parent.budget.reserved_micros = parent
            .budget
            .reserved_micros
            .saturating_sub(old)
            .saturating_add(carved);
        match carved {
            0 => {
                parent.budget.reservations.remove(&key);
            }
            n => {
                parent.budget.reservations.insert(key, n);
            }
        }
        parent.updated_at_ms = now;
        let past_parent = !parent.budget.unlimited() && to > parent.budget.limit_micros;
        let extra = json!({
            "by": by,
            "parent": parent.id,
            "carve_before_usd": micros_to_usd(old),
            "carve_after_usd": micros_to_usd(carved),
            "parent_limit_usd": micros_to_usd(parent.budget.limit_micros),
            "past_parent_limit": past_parent,
        });
        let (followed, rows) = self.limit_to_by(&mut task, to, now, "task_update", Some(extra))?;
        let mut frame: Vec<NewRecord> = vec![exec_record(&task)?, exec_record(&parent)?];
        frame.extend(rows);
        frame.extend(more);
        self.commit(&frame)?;
        Ok(LimitChanged {
            spent: task.budget.spent_micros,
            task,
            from,
            to,
            past_parent,
            withdrew: followed.withdrew,
            unchanged: false,
        })
    }
}
