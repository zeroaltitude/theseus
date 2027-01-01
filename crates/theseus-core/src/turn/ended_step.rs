//! A turn whose execution was ended under it: a cancel, which ends the execution, or a `/stop`, which marks it
//! (W1). The kernel refuses the turn's next step either way, wherever that step is: a tool call it plans, a later
//! call of the same response, its next model call. The refusal is somebody's word, not a fault of the turn, so the
//! turn closes as a stopped one does: its books kept, no reply, no `turn.failed` row. The calls it leaves unanswered
//! are answered where they always were: after a cancel, by `ToolRuntime::answer_after_cancel` once the turn has
//! ended; after a stop, by the session's next turn.

use super::*;

/// Who cancelled the turn's execution, if a cancel landed while the turn ran.
pub(super) fn cancelled_by(tc: &TurnCtx<'_>) -> Result<Option<String>> {
    let e = tc.kernel.execution(tc.execution_id)?;
    Ok(e.filter(|e| e.state == ExecState::Cancelled).map(|e| {
        let why = e.ended_reason.unwrap_or_default();
        why.strip_prefix("cancelled by ").unwrap_or(&why).into()
    }))
}

/// Who ended the turn's execution, by a stop or by a cancel.
pub(super) fn ended_by(tc: &TurnCtx<'_>) -> Result<Option<String>> {
    match stopped_by(tc)? {
        Some(by) => Ok(Some(by)),
        None => cancelled_by(tc),
    }
}

/// Who ended the turn, when `e` is the kernel's refusal of a step because its own execution was ended. `None` for
/// any other error, and for a refusal about another execution: those are faults.
pub(super) fn refused_by(tc: &TurnCtx<'_>, e: &anyhow::Error) -> Option<String> {
    match e.downcast_ref::<KernelError>()? {
        KernelError::Stopped { id, by } if id == tc.execution_id => Some(by.clone()),
        KernelError::NoTurn { id, .. } | KernelError::NotRunnable { id, .. }
            if id == tc.execution_id =>
        {
            cancelled_by(tc).ok().flatten()
        }
        _ => None,
    }
}

impl TurnRunner {
    /// The end of a turn whose body returned `e`: as a stopped turn's when a stop or a cancel is why (`refused_by`),
    /// else a fault.
    pub(super) async fn ended_or_fault(
        &self,
        mut t: Turn<'_>,
        session: &mut SessionRecord,
        e: anyhow::Error,
    ) -> Result<Inner> {
        let Some(by) = refused_by(&t.tc, &e) else {
            return Err(Self::fault(t, session, e));
        };
        Self::stopped(&mut t, &by);
        self.finish_pursued(t, session).await
    }
}
