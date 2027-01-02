//! `task.rehome` (theseus-jid7t.2): a task's report goes to another
//! conversation from now on. A thread (`thread:<slug>`) is refused: threads
//! were retired on 2026-11-22 (issue 44).
//!
//! - **What moves** is where the report is posted: the task's record
//!   (`TaskOf.target`), its execution's `reports_to`, and the outbox's place
//!   for it (META `task.place.<session>`), in one frame with the
//!   `task.rehomed` row. A home with no place of its own (a terminal's
//!   conversation) leaves the report on the board and in its parent's next
//!   turn.
//! - **What stays** is the parent: the budget is carved from it, its
//!   reservation settles there, and its next turn still reads the report
//!   (`Execution.parent` never changes), as the answer says.
//! - **Refused**: an ended task; a home that does not exist, is retired, is
//!   or itself a task. Labels describe content, never restrict its destination.
//! - **Authority** is `task.start`'s (`Act::Task`): the owner, from a private
//!   place. No Discord code runs: the card follows the same records as any
//!   change from another surface.

use std::sync::Arc;

use serde_json::Value;
use theseus_kernel::SessionKind;
use theseus_protocol::method;
use theseus_protocol::ops::{TaskRehomeParams, TaskRehomeResult};
use theseus_store::{kinds, NewRecord};

use super::confirms::Act;
use super::project_attach::CARRIED;
use super::server::{route, Conn, RpcFailure};
use super::Core;
use crate::approval::{Answerer, Refusal};
use crate::fact;
use crate::session::SessionRecord;

/// Where a refused act says it is the owner's.
pub(super) fn task_failure(
    what: &'static str,
    m: &'static str,
) -> impl Fn(anyhow::Error) -> RpcFailure {
    move |e| match e.downcast::<Refusal>() {
        Ok(r) => RpcFailure {
            code: theseus_protocol::error_code::REFUSED,
            message: format!("{what} from {} does not count: {}", r.who, r.why),
            data: serde_json::json!({"who": r.who, "via": r.via, "why": r.why, "method": m}),
        },
        Err(e) => match e.downcast::<crate::task::NoSuchTask>() {
            Ok(n) => RpcFailure::new(theseus_protocol::error_code::NOT_FOUND, n.0),
            Err(e) => RpcFailure::invalid(e),
        },
    }
}

/// A home, resolved: the place its reports are posted at.
struct Home {
    target: Option<String>,
}

impl Core {
    pub(super) fn rpc_task_rehome(
        self: &Arc<Self>,
        params: Value,
        conn: Conn<'_>,
    ) -> Result<Value, RpcFailure> {
        route(params, |p: TaskRehomeParams| {
            let who = conn.answerer(p.author.clone(), p.discord.clone());
            self.task_rehome(&p, &who)
                .map_err(task_failure("a task's report home", method::TASK_REHOME))
        })
    }

    /// The conversation `home` names, if a report may go there.
    fn home_for(&self, home: &str) -> anyhow::Result<Home> {
        // Threads were retired on 2026-11-22 (issue 44): no report goes to one.
        anyhow::ensure!(
            !home.starts_with("thread:"),
            "threads are gone; name a conversation"
        );
        let rec = self
            .store
            .get_session::<SessionRecord>(home)?
            .ok_or_else(|| anyhow::anyhow!("no home {home}: name a conversation by its id"))?;
        anyhow::ensure!(
            rec.kind != SessionKind::Task && rec.task.is_none(),
            "{home} is itself a task, not a conversation"
        );
        anyhow::ensure!(rec.retired.is_none(), "{home} is retired");
        let session = Some(home.to_string());
        let target = session
            .as_deref()
            .and_then(|s| self.outbox.report_target(self.outbox.target(s)).0);
        Ok(Home { target })
    }

    /// Whether the task's requests have carried a project of the owner's: it is in one, it was in one once (`CARRIED`,
    /// kept past a detach), or it hangs under something he plans, whose line it is shown.
    fn shown_a_project(&self, rec: &SessionRecord) -> anyhow::Result<bool> {
        let sid = rec.session_id.as_str();
        if rec.project.is_some()
            || (self.store)
                .get_meta::<bool>(&format!("{CARRIED}{sid}"))?
                .is_some()
        {
            return Ok(true);
        }
        let tasks = crate::task_graph::all(&self.store)?;
        let own = tasks.iter().find(|t| t.session.as_deref() == Some(sid));
        Ok(own.is_some_and(|t| crate::project::planned::under_a_plan(&tasks, t)))
    }

    /// Give the task `p.task` the home `p.home`, for `who`.
    pub fn task_rehome(
        &self,
        p: &TaskRehomeParams,
        who: &Answerer,
    ) -> anyhow::Result<TaskRehomeResult> {
        let what = format!("Moving the report of task {} to {}", p.task, p.home);
        self.judge_act(who, Act::Task { what: &what })?;
        let tasks = self.kernel.tasks(None)?;
        let e = crate::task::resolve(&tasks, &p.task)
            .map_err(crate::task::NoSuchTask)?
            .clone();
        if e.state.is_terminal() {
            anyhow::bail!("Task {} has ended ({}).", e.session_id, e.state.as_str());
        }
        let home = self.home_for(&p.home)?;
        let sid = e.session_id.as_str();
        let by = who.label.as_str();
        let from = self
            .store
            .with_session(sid, |mut rec| {
                // What it was shown of a project it may say in its report, so the report stays private (issue 157).
                let shared = self.runner.place_rule.class(&self.cfg, home.target.as_deref())
                    == crate::places::PlaceClass::Shared;
                anyhow::ensure!(
                    !(shared && self.shown_a_project(&rec)?),
                    "Task {sid} was shown one of your projects, which are private, and others can read there: its \
                     report stays where you alone read it. Nothing changed."
                );
                let task = rec
                    .task
                    .as_mut()
                    .ok_or_else(|| anyhow::anyhow!("{sid} is not a task"))?;
                let from = std::mem::replace(&mut task.target, home.target.clone());
                let rehomed = fact::ops::TaskRehomed {
                    task: &e.id,
                    session_id: sid,
                    from: from.as_deref(),
                    to: home.target.as_deref(),
                    by,
                };
                let session = NewRecord::json(kinds::SESSION, Some(sid), &rec)?;
                let row = fact::row(&rehomed, Some(sid), None)?;
                let place = self.outbox.task_place_record(sid, home.target.as_deref())?;
                self.kernel.edit_task(&e.id, |ex| {
                    // It may have ended between the read and the lock.
                    anyhow::ensure!(!ex.state.is_terminal(), "Task {sid} has ended");
                    ex.reports_to = home.target.clone();
                    Ok(((), vec![session, row, place]))
                })?;
                // Before the lock is let go: an attach that waits for it reads where the report goes now (issue 157).
                match home.target.as_deref() {
                    Some(t) => self.outbox.task_bound(sid, t),
                    None => self.outbox.task_unbound(sid),
                }
                #[cfg(test)]
                if let Some(f) = AFTER_FRAME.lock().unwrap().take() {
                    f();
                }
                Ok(from)
            })?
            .ok_or_else(|| anyhow::anyhow!("nothing has the id {sid}"))?;
        self.rec_for(sid).announce(&fact::ops::TaskRehomed {
            task: &e.id,
            session_id: sid,
            from: from.as_deref(),
            to: home.target.as_deref(),
            by,
        });
        let parent = &e.parent;
        Ok(TaskRehomeResult {
            task: sid.to_string(),
            from,
            to: home.target,
            note: format!(
                "its budget stays carved from its original parent ({0}), and that parent's \
                 next turn still reads the report",
                parent.as_deref().unwrap_or("none")
            ),
        })
    }
}

/// Runs once, after a move's frame and before its lock is let go.
#[cfg(test)]
pub(crate) static AFTER_FRAME: std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>> =
    std::sync::Mutex::new(None);

#[cfg(test)]
#[path = "tests_task_rehome.rs"]
mod tests;
