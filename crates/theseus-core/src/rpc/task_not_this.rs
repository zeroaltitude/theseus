//! `task.not_this`: the owner's "not this" on a task. Two things, in order:
//!
//! - **Cancels the task** with `task.cancel`'s own path (`task_cancel_by`); a
//!   task that has ended is left as it is, and the rest goes on.
//! - **Labels the offer** that produced the task wrong, when the origin
//!   session's ledger holds an acting `offer_task` judgment (the newest one).
//!   A task carries no link to its offer yet, so this is best effort.
//!
//! It promises nothing about later work: a rule for that is a line of the
//! owner's own instruction file, which he asks for in words.
//!
//! The owner's (`Act::Owners`), judged before anything
//! is cancelled, so a refusal leaves the task running.

use serde_json::json;
use theseus_protocol::task_not_this::{TaskNotThisParams, TaskNotThisResult};
use theseus_protocol::{error_code, method};

use super::confirms::Act;
use super::server::{parse, reply, Conn, RpcFailure};
use super::Core;
use crate::approval::{Answerer, Refusal};
use crate::ledger::LedgerRow;

/// How many of the ledger's newest rows are read for the task's offer.
const OFFER_SCAN: usize = 2_000;

/// A refusal on the wire is `REFUSED`, with its reason.
fn failure(e: anyhow::Error) -> RpcFailure {
    match e.downcast::<Refusal>() {
        Ok(r) => RpcFailure {
            code: error_code::REFUSED,
            message: format!(
                "\"not this\" from {} does not count: {}. The task goes on.",
                r.who, r.why
            ),
            data: json!({"who": r.who, "via": r.via, "why": r.why}),
        },
        Err(e) => RpcFailure::invalid(e),
    }
}

impl Core {
    /// `task.cancel` and `task.not_this`: the two that stop a task.
    pub(super) async fn task_stop(
        &self,
        m: &str,
        params: serde_json::Value,
        conn: Conn<'_>,
    ) -> Result<serde_json::Value, RpcFailure> {
        match m {
            method::TASK_NOT_THIS => reply(self.rpc_task_not_this(parse(params)?, conn).await?),
            _ => reply(self.task_cancel(parse(params)?, conn).await?),
        }
    }

    async fn rpc_task_not_this(
        &self,
        p: TaskNotThisParams,
        conn: Conn<'_>,
    ) -> Result<TaskNotThisResult, RpcFailure> {
        let who = conn.answerer(p.author.clone(), p.discord.clone());
        self.task_not_this(&p, who).await
    }

    /// Cancel, and label the offer.
    pub async fn task_not_this(
        &self,
        p: &TaskNotThisParams,
        who: Answerer,
    ) -> Result<TaskNotThisResult, RpcFailure> {
        let what = format!("not this, of the task {}", p.task);
        self.judge_act(
            &who,
            Act::Owners {
                method: method::TASK_NOT_THIS,
                what: &what,
            },
        )
        .map_err(failure)?;
        let cancelled = self
            .task_cancel_by(&p.task, &who.label)
            .await
            .map_err(|e| match e.downcast::<crate::task::NoSuchTask>() {
                Ok(n) => RpcFailure::new(error_code::NOT_FOUND, n.0),
                Err(e) => RpcFailure::invalid(e),
            })?;
        let labeled = self.label_offer(
            self.started_in(&cancelled.task).as_deref(),
            p.reason.as_deref(),
            &who,
        );
        Ok(TaskNotThisResult {
            task: cancelled.task,
            labeled,
        })
    }

    /// The session the task's creating call ran in.
    fn started_in(&self, task: &theseus_protocol::TaskInfo) -> Option<String> {
        let id = crate::task_graph::of_session(&task.task_id);
        let all = crate::task_graph::all(&self.store).ok()?;
        all.into_iter()
            .find(|t| t.id == id)
            .map(|t| t.origin.session)
    }

    /// The newest acting `offer_task` judgment of `session`, labelled false
    /// (the owner did not want it). Its id when the label was written.
    fn label_offer(
        &self,
        session: Option<&str>,
        reason: Option<&str>,
        who: &Answerer,
    ) -> Option<String> {
        let session = session?;
        let rows = self.store.ledger_tail::<LedgerRow>(OFFER_SCAN).ok()?;
        let judgment = rows.iter().rev().find_map(|(_, r)| {
            if r.kind != theseus_protocol::LedgerKind::JudgeCall.as_str()
                || r.session_id.as_deref() != Some(session)
            {
                return None;
            }
            let j: theseus_judge::Judgment = serde_json::from_value(r.data.clone()).ok()?;
            crate::judge::inbound::offer_answer(&j).then_some(j.id)
        })?;
        let label = theseus_protocol::learning::JudgeLabelParams {
            judgment: judgment.clone(),
            question: Some(crate::judge::inbound::OFFER_QUESTION.into()),
            label: json!(false),
            note: Some(
                reason
                    .map(|r| format!("not this: {r}"))
                    .unwrap_or_else(|| "not this".into()),
            ),
            discord: None,
        };
        match self.judge_label(&label, who.clone()) {
            Ok(_) => Some(judgment),
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "the offer was not labelled");
                None
            }
        }
    }
}

#[cfg(test)]
#[path = "tests_task_not_this.rs"]
mod tests;
