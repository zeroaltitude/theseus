//! `task.budget { task, limit_usd }` (issue 40): the owner gives a running task another budget from a surface, up or
//! down, with no model turn. The change is the kernel's (`Kernel::change_task_limit`, issue 90): the limit, the
//! parent's carve and one `budget.limit_changed` row, in one frame. `task.update` makes the same change from his words
//! in a conversation (`task_graph/budget.rs`), and like there an open pursuit's own budget follows.
//!
//! **Authority** is `task.start`'s (`Act::Task`): the owner, from a private place, and refused by the CLI inside a job
//! (`client::OPERATORS`). A task that ended is refused by the kernel, in words.

use std::sync::Arc;

use serde_json::Value;
use theseus_kernel::{micros_to_usd, usd, usd_to_micros};
use theseus_protocol::method;
use theseus_protocol::ops::{TaskBudgetParams, TaskBudgetResult};
use theseus_store::Store as _;

use super::confirms::Act;
use super::server::{route, Conn, RpcFailure};
use super::task_rehome::task_failure;
use super::Core;
use crate::approval::Answerer;

/// The most a budget may be set to from a page: past it a typed figure is a slip.
const MOST_USD: f64 = 10_000.0;

impl Core {
    pub(super) fn rpc_task_budget(
        self: &Arc<Self>,
        params: Value,
        conn: Conn<'_>,
    ) -> Result<Value, RpcFailure> {
        route(params, |p: TaskBudgetParams| {
            let who = conn.answerer(p.author.clone(), p.discord.clone());
            self.task_budget(&p, &who)
                .map_err(task_failure("a task's budget", method::TASK_BUDGET))
        })
    }

    /// Give the task `p.task` the budget `p.limit_usd`, for `who`.
    pub fn task_budget(
        &self,
        p: &TaskBudgetParams,
        who: &Answerer,
    ) -> anyhow::Result<TaskBudgetResult> {
        let what = format!("Changing the budget of task {}", p.task);
        self.judge_act(who, Act::Task { what: &what })?;
        anyhow::ensure!(
            p.limit_usd.is_finite() && p.limit_usd >= 0.01 && p.limit_usd <= MOST_USD,
            "a task's budget is from $0.01 to {}",
            usd(usd_to_micros(MOST_USD))
        );
        let to = usd_to_micros(p.limit_usd);
        let tasks = self.kernel.tasks(None)?;
        let e = crate::task::resolve(&tasks, &p.task).map_err(crate::task::NoSuchTask)?;
        let sid = e.session_id.clone();
        let by = format!("task.budget by {}", who.label);
        let c = self.kernel.change_task_limit(&e.id, to, &by)?;
        if let Some(mut pursuit) = crate::pursuit::read(&self.store, &sid)?.filter(|p| p.is_open())
        {
            if pursuit.budget_micros != to {
                pursuit.budget_micros = to;
                self.store.append(&[pursuit.record()?])?;
            }
        }
        let note = match (c.unchanged, c.spent > c.to) {
            (true, _) => format!("it has a budget of {} already", usd(c.to)),
            (_, true) => format!(
                "it has spent {} already, past the new budget: at its next check it says so, or asks where its limit asks",
                usd(c.spent)
            ),
            _ if c.withdrew.is_some() => "its question about the budget is withdrawn, and it goes on".into(),
            _ => "it goes on with the new budget".into(),
        };
        Ok(TaskBudgetResult {
            task: sid,
            from_usd: micros_to_usd(c.from),
            to_usd: micros_to_usd(c.to),
            spent_usd: micros_to_usd(c.spent),
            changed: !c.unchanged,
            note,
        })
    }
}
