//! `project.close` (issue 37): the owner's end of a project, by the older call: `project.act`'s Close (`rpc/plan.rs`)
//! with its answer in counts. It ends the project record and its open milestones in one frame, and
//! sends its open tasks where he says; it stops what the project set going, its weekly review and its milestones'
//! reminders. It is refused for a project closed already, for the self loop's container (which is no project), and
//! while a task carries the project or one of what it holds: it never stops running work. An undo opens it again, without its review.

use theseus_protocol::method;
use theseus_protocol::plan::{PlanAct, PlanActParams};
use theseus_protocol::projects::{ProjectCloseParams, ProjectCloseResult};
use theseus_protocol::tasks::{TaskClaim, TaskKind, TaskRecord};

use super::server::RpcFailure;
use super::Core;
use crate::approval::Answerer;
use crate::task_graph as graph;

/// A reason is one short line.
const MAX_REASON: usize = 200;

pub(super) fn invalid(e: impl std::fmt::Display) -> RpcFailure {
    RpcFailure::new(theseus_protocol::error_code::INVALID_PARAMS, e.to_string())
}

/// How people name a task: the last six characters of its id.
fn short(id: &str) -> &str {
    &id[id.len().saturating_sub(6)..]
}

/// What stands in the way of closing `project` among `tasks` (read as the board reads them): a task that runs
/// the work of a record under it, or that holds a claim on one, named with the command that stops it. `live`
/// says whether a record is a running task's own, `held` whether a claim's holder still runs. None when the
/// project may end. A task that was cancelled or ran out of budget carries nothing, though its record stays open
/// to be resumed, and neither does a claim whose holder has ended, though its lease has not lapsed.
pub(crate) fn carried_by(
    tasks: &[TaskRecord],
    project: &TaskRecord,
    live: &dyn Fn(&TaskRecord) -> bool,
    held: &dyn Fn(&TaskClaim) -> bool,
) -> Option<String> {
    let under = graph::subtree(tasks, &project.id);
    let under = || {
        under
            .iter()
            .filter(|t| t.id != project.id && !t.state.is_closed())
    };
    let task_words = |id: &str, title: &str| {
        let named = if title.is_empty() {
            format!("task {id}")
        } else {
            format!("task {id} (\"{title}\")")
        };
        format!(
            "{named} still carries part of this project: cancel it (`theseus cancel {id}`) or let \
             it finish first, since closing a project does not stop a task that carries part of it"
        )
    };
    if let Some(t) = under().find(|t| live(t)) {
        return Some(task_words(short(&t.id), &t.title));
    }
    let c = under().find_map(|t| t.claim.as_ref().filter(|c| held(c)))?;
    // The holder of a claim is a task, which `theseus cancel` stops, or a conversation, which it does not
    // know: nothing of the owner's releases a claim, so the answer for a conversation is when it frees.
    Some(
        match tasks
            .iter()
            .find(|t| t.session.as_deref() == Some(c.session.as_str()))
        {
            Some(holder) => task_words(short(&c.session), &holder.title),
            None => format!(
                "a conversation (…{}) holds a claim on a step of this project until {}: close the \
                 project after that, since closing a project does not stop a conversation that holds part of it",
                short(&c.session),
                crate::push::hm(c.until_ms)
            ),
        },
    )
}

impl Core {
    /// `project.close`.
    pub async fn project_close(
        &self,
        p: &ProjectCloseParams,
        who: impl Into<Answerer>,
    ) -> Result<ProjectCloseResult, RpcFailure> {
        let who = who.into();
        let reason = match p.reason.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
            Some(r) if r.chars().count() > MAX_REASON || r.contains('\n') => {
                return Err(invalid(format!(
                    "a reason is one line of at most {MAX_REASON} characters"
                )))
            }
            r => r.map(str::to_string),
        };
        let what = format!("the close of the project {}", p.project);
        let hand = self.plan_hand(&who, method::PROJECT_CLOSE, &what)?;
        let tasks = graph::all(&self.store)?;
        let found = graph::resolve(&tasks, &p.project);
        if found
            .is_ok_and(|t| crate::rsi::backlog::container(&self.store).as_deref() == Some(&t.id))
        {
            return Err(invalid(
                "that record is the self-improvement backlog's own list, not a project: its items \
                 are managed with `theseus self backlog`, `theseus self drop` and \
                 `theseus self set-aside`",
            ));
        }
        let act = PlanAct::Close {
            id: super::project_items::project_by(&tasks, &p.project)?
                .id
                .clone(),
            how: p.how,
            open: p.open,
            reason,
            seen: p.seen.clone(),
        };
        let out = self.plan_act(&PlanActParams::of(act), (&hand, &who))?;
        let closed = out
            .closed
            .ok_or_else(|| invalid("the project was not closed"))?;
        // The close is written, whatever becomes of this.
        let review = self.review_stopped(&closed, &who).await;
        if let Err(e) = &review {
            tracing::warn!(error = %e.message, "a closed project's review was not stopped");
        }
        let ended = |k: TaskKind| {
            (out.changed.iter())
                .filter(|(_, t, _)| t.id != closed.id && t.kind == k && t.state.is_closed())
                .count() as u32
        };
        let tasks = graph::all(&self.store)?;
        let now = tasks.iter().find(|t| t.id == closed.id).unwrap_or(&closed);
        Ok(ProjectCloseResult {
            project: self.project_info(&tasks, now),
            how: p.how,
            items_ended: ended(TaskKind::Item),
            items_moved: (out.changed.iter())
                .filter(|(_, t, _)| !t.state.is_closed())
                .count() as u32,
            milestones_ended: ended(TaskKind::Milestone),
            review_left: review.is_err(),
            review_stopped: review.ok().flatten(),
            reminders_cancelled: out.reminders,
        })
    }

    /// Whether a task's execution is still alive: it runs, waits or is blocked.
    pub(super) fn runs(&self, t: &TaskRecord) -> bool {
        graph::execution_of(t)
            .and_then(|id| self.kernel.execution(&id).ok().flatten())
            .is_some_and(|e| !e.state.is_terminal())
    }

    /// Whether a claim's holder, an execution, is still alive.
    pub(super) fn holds(&self, c: &TaskClaim) -> bool {
        self.kernel
            .execution(&c.by)
            .ok()
            .flatten()
            .is_some_and(|e| !e.state.is_terminal())
    }
}
