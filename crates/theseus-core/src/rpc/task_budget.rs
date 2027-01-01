//! `task.budget { task, limit_usd }` (issue 40): the owner gives a running task another budget from a surface, up or
//! down, with no model turn. The change is the kernel's (`Kernel::change_task_limit`, issue 90): the limit, the
//! parent's carve and one `budget.limit_changed` row, in one frame. `task.update` makes the same change on his
//! yes at a card (`task_graph/budget.rs`), and like there an open pursuit's own budget follows: here he named it, so it is
//! a limit he set, where the pursuit stops and asks.
//!
//! **Authority** is the owner's in person: `task.start`'s rule (`Act::Task`: a private place) and, since this is his money, no
//! agent's process behind the connection, whatever its surface (`owner_in_person_of`), as an agent's answer to a budget
//! question is not taken. The CLI refuses it inside a job (`client::OPERATORS`). A task that ended is refused by the kernel, in
//! words.

use std::sync::Arc;

use serde_json::Value;
use theseus_kernel::{micros_to_usd, usd, usd_to_micros};
use theseus_protocol::method;
use theseus_protocol::ops::{TaskBudgetParams, TaskBudgetResult};

use super::confirms::Act;
use super::server::{route, Conn, RpcFailure};
use super::task_rehome::task_failure;
use super::Core;
use crate::approval::Answerer;

/// The most a budget may be set to from a page: past it a typed figure is a slip.
pub(super) const MOST_USD: f64 = 10_000.0;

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
        let act = Act::Task { what: &what };
        self.judge_act(who, act)?;
        if let Err(why) = crate::places::owner_in_person_of(
            who,
            &self.runner.place_rule,
            &self.cfg,
            "a task's budget is the owner's own money: an agent asks for more with `budget.request`, which waits for him",
            "a task's budget is changed",
        ) {
            let r = crate::approval::Refusal {
                who: who.who(),
                via: who.via(),
                why,
            };
            self.refused(act, who, &r)?;
            return Err(r.into());
        }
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
        // The pursuit is read and written under its task's lock, as each of its writers holds it, and in the frame that
        // moves the task's limit: a sum he names is a limit he set, and the work stops and asks there (build 304), a pursuit
        // or not, with all below it (build 306).
        let _lock = self.store.lock_task(&crate::task_graph::id_from(&e.id));
        let pursuit = crate::pursuit::read(&self.store, &sid)?.filter(|p| p.is_open());
        let waits =
            (pursuit.as_ref()).is_some_and(|p| p.state == crate::pursuit::State::WaitingHuman);
        let more = crate::named_sum::set(&self.store, &sid, to)?;
        let c = self.kernel.change_task_limit_with(&e.id, to, &by, more)?;
        self.holds_changed();
        let note = match (c.unchanged, c.spent > c.to) {
            _ if waits => "it waits on you still: let it go on when you like".into(),
            (true, _) => format!("it has a budget of {} already", usd(c.to)),
            (_, true) => format!(
                "it has spent {} already, past the new budget: at its next step it stops and asks you",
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
