//! The budget question (theseus-0sg): a reservation that did not fit asks
//! the operator whether the execution's spend may go back to $0, and the
//! answer resets it. Moved out of kernel.rs whole (theseus-kp20), unchanged.
//!
//! **A question whose answer is a raise** (build 306): where a reset could not
//! make the call fit, or where a sum the owner named is what stops it, the
//! core asks with `args.call.raise` (what it raises, from what, to what), and
//! his yes is [`Kernel::raise_for`]: that limit goes up and the call goes on,
//! its spend untouched.

use anyhow::Result;
use serde_json::{json, Value};
use theseus_protocol::LedgerKind;
use theseus_store::NewRecord;

use crate::gate::{digest_proposal, Proposal};
use crate::kernel::*;
use crate::types::*;

impl Kernel {
    /// A reservation did not fit (`OverBudget`): ask the operator whether
    /// the execution's spend may go back to $0 (theseus-0sg). Requires the
    /// held turn. The question is a planned `budget.reset` action with no
    /// reservation that keeps its proposal, like every action that waits for
    /// the operator, answered through the confirm path: `reset_budget` on an
    /// approval, `decline_action` otherwise. The turn then ends waiting on
    /// `Wake::Budget`. An earlier question still open is superseded in the
    /// same frame, so one is open at a time.
    pub fn ask_budget(&self, guard: &TurnGuard, needed_micros: Micros) -> Result<Action> {
        self.ask_budget_for(guard, needed_micros, Value::Null)
    }

    /// `ask_budget`, with what the core knows of the call that did not fit
    /// (`call`: its profile, model, and output cap) kept in the question's
    /// proposal as `args.call`, so every surface that renders the question
    /// later can name them (theseus-kks). `Null` keeps the proposal as
    /// `ask_budget` writes it. The `budget.asked` row says `exceeds_limit`
    /// when the call alone needs more than the whole limit: no reset can
    /// make it fit.
    pub fn ask_budget_for(
        &self,
        guard: &TurnGuard,
        needed_micros: Micros,
        call: Value,
    ) -> Result<Action> {
        let _w = self.lock(&[&guard.execution_id]);
        let mut e = self
            .execution(&guard.execution_id)?
            .ok_or_else(|| KernelError::UnknownExecution(guard.execution_id.clone()))?;
        require_turn(&e)?;
        let now = self.now_ms();
        let mut frame = Vec::new();
        if let Some(old) = e.budget.question.take() {
            if let Some(mut q) = self.action(&old)? {
                if q.state == ActionState::Planned {
                    q.state = ActionState::Cancelled;
                    q.settled_at_ms = Some(now);
                    q.resolution = Some("superseded by a newer budget question".into());
                    frame.push(action_record(&q)?);
                    frame.push(self.ledger(
                        LedgerKind::ActionDeclined,
                        Some(&q.session_id),
                        json!({"correlation_id": q.correlation_id, "tool": q.tool, "by": "harness", "reason": "superseded by a newer budget question"}),
                    )?);
                }
            }
        }
        // What the limit judged: a conversation's spend in its window (issue 75).
        let spent = self.limit_spent(&e);
        let window_hours = self.limit_window_ms(&e) / 3_600_000;
        let b = &e.budget;
        let mut args = json!({"spent_micros": spent, "limit_micros": b.limit_micros, "needed_micros": needed_micros, "resets": b.resets});
        if !call.is_null() {
            args["call"] = call;
        }
        let proposal = Proposal {
            tool: BUDGET_TOOL.into(),
            args,
            resource: None,
            policy_context: json!({}),
        };
        let q = Action {
            correlation_id: new_id("act"),
            schema: SCHEMA,
            execution_id: e.id.clone(),
            session_id: e.session_id.clone(),
            tool: BUDGET_TOOL.into(),
            args_digest: digest_proposal(&proposal),
            proposal: Some(proposal),
            resource: None,
            retry_class: RetryClass::NonRepeatable,
            state: ActionState::Planned,
            deadline_at_ms: now + self.config().confirm_ttl_ms,
            planned_at_ms: now,
            authorized_at_ms: None,
            dispatched_at_ms: None,
            settled_at_ms: None,
            external_op_id: None,
            result_ref: None,
            confirm: None,
            cancel: None,
            verdict: None,
            reservation_id: None,
            reserved_micros: 0,
            resolution: None,
            completions_seen: 0,
            detail: None,
            parent: None,
        };
        let asked = json!({
            "execution_id": e.id,
            "correlation_id": q.correlation_id,
            "spent_usd": micros_to_usd(spent),
            "limit_usd": micros_to_usd(b.limit_micros),
            "needed_usd": micros_to_usd(needed_micros),
            "available_usd": left_usd(b.available_with(spent)),
            "window_hours": window_hours,
            "resets": b.resets,
            "exceeds_limit": !b.unlimited() && needed_micros > b.limit_micros,
            // What a reset leaves held (theseus-6g6): when the call cannot
            // fit once the spend is $0, the question says so, and no reset
            // answers it.
            "reserved_usd": micros_to_usd(b.reserved_micros),
            "held_unknown_usd": micros_to_usd(b.held_unknown_micros),
            "fits_after_reset": needed_micros <= b.available_after_reset(),
        });
        e.budget.question = Some(q.correlation_id.clone());
        e.budget.question_needs_micros = needed_micros;
        e.updated_at_ms = now;
        frame.push(exec_record(&e)?);
        frame.push(action_record(&q)?);
        frame.push(self.ledger(
            LedgerKind::ActionPlanned,
            Some(&q.session_id),
            json!({"execution_id": q.execution_id, "correlation_id": q.correlation_id, "tool": q.tool, "args_digest": q.args_digest, "retry_class": q.retry_class, "deadline_at_ms": q.deadline_at_ms, "reserved_usd": 0.0}),
        )?);
        frame.push(self.ledger(LedgerKind::BudgetAsked, Some(&e.session_id), asked)?);
        self.commit(&frame)?;
        Ok(q)
    }

    /// The operator approved a budget question: the execution's spend goes
    /// back to $0 and the waiting call proceeds (theseus-0sg). One frame: the
    /// question settles `Succeeded`; `spent_micros` becomes zero while the
    /// reservations and held amounts stay (they are calls in flight, or not
    /// yet accounted for); `resets` counts one more; the question joins the
    /// results the next turn consumes; and a waiting execution is queued for
    /// the driver. `budget.reset` records who approved
    /// it, the spend before, and the limit. This is the only transition that
    /// lowers spend. Returns the execution and the spend before.
    pub fn reset_budget(&self, correlation_id: &str, by: &str) -> Result<(Execution, Micros)> {
        let (_w, mut q) = self.locked_known_action(correlation_id)?;
        if q.tool != BUDGET_TOOL || q.state != ActionState::Planned {
            return Err(KernelError::ActionState {
                correlation_id: q.correlation_id.clone(),
                state: q.state.as_str(),
                expected: "a planned budget question",
            }
            .into());
        }
        let mut e = self
            .execution(&q.execution_id)?
            .ok_or_else(|| KernelError::UnknownExecution(q.execution_id.clone()))?;
        if e.state.is_terminal() {
            return Err(KernelError::NotRunnable {
                id: e.id.clone(),
                state: e.state.as_str(),
            }
            .into());
        }
        let now = self.now_ms();
        let before = e.budget.spent_micros;
        // A burn-rate brake's question (theseus-9e02) resumes the session:
        // its spend stays, and its ten-minute window starts empty.
        let brake = q
            .proposal
            .as_ref()
            .is_some_and(|p| !p.args["call"]["brake"].is_null());
        q.state = ActionState::Succeeded;
        q.settled_at_ms = Some(now);
        q.resolution = Some(match brake {
            true => format!("approved by {by}: resumed, its burn window cleared"),
            false => format!("approved by {by}: spend reset from {} to $0", usd(before)),
        });
        if !brake {
            e.budget.spent_micros = 0;
            e.budget.resets += 1;
        }
        e.budget.question = None;
        e.budget.question_needs_micros = 0;
        if !e.queued_results.contains(&q.correlation_id) {
            e.queued_results.push(q.correlation_id.clone());
        }
        // Approved means go on: a waiting execution is queued whatever it
        // waits on (after a crash between asking and parking, it may wait on
        // input with the question still open).
        let woke = e.state == ExecState::Waiting;
        if woke {
            e.state = ExecState::Queued;
            e.wake = None;
            e.resume_pending = true;
        }
        e.updated_at_ms = now;
        let mut reset_row = json!({
            "execution_id": e.id,
            "correlation_id": q.correlation_id,
            "by": by,
            "spent_before_usd": micros_to_usd(before),
            "limit_usd": micros_to_usd(e.budget.limit_micros),
            "reserved_usd": micros_to_usd(e.budget.reserved_micros),
            "held_unknown_usd": micros_to_usd(e.budget.held_unknown_micros),
            "resets": e.budget.resets,
        });
        if brake {
            reset_row["brake"] = json!(true);
        }
        let mut frame = vec![
            action_record(&q)?,
            exec_record(&e)?,
            self.ledger(LedgerKind::BudgetReset, Some(&e.session_id), reset_row)?,
        ];

        if woke {
            frame.push(self.ledger(
                LedgerKind::ExecutionQueued,
                Some(&e.session_id),
                json!({"execution_id": e.id, "why": "budget_reset"}),
            )?);
        }
        self.commit(&frame)?;
        if brake {
            self.ceiling.burn_clear(&e.id);
        }
        Ok((e, before))
    }

    /// The operator let a call go on that no reset could make fit: the limit of `of` (the execution that asked, or one
    /// above it, whose sum it was) goes up to `to`, and the waiting call proceeds. In one frame, under the locks of the one
    /// that asked and all above it: the question settles, each limit's `budget.limit_changed` row, the carve above, `more`
    /// of the caller's records, and the wake. The spend of each stays what it is. The owner's own word, so it is not asked
    /// what the parent has left. A limit already as high is left as it is.
    pub fn raise_for(
        &self,
        correlation_id: &str,
        (of, to): (&str, Micros),
        by: &str,
        more: Vec<NewRecord>,
    ) -> Result<Execution> {
        let raised = self.raise_one(correlation_id, (of, to), by, more)?;
        // Another task that asked about the same sum goes on with it.
        self.questions_let_go(false)?;
        Ok(raised)
    }

    fn raise_one(
        &self,
        correlation_id: &str,
        (of, to): (&str, Micros),
        by: &str,
        more: Vec<NewRecord>,
    ) -> Result<Execution> {
        let asked = self
            .action(correlation_id)?
            .ok_or_else(|| KernelError::UnknownAction(correlation_id.into()))?;
        let _w = self.lock_family(&asked.execution_id)?;
        let mut q = self
            .action(correlation_id)?
            .ok_or_else(|| KernelError::UnknownAction(correlation_id.into()))?;
        if q.tool != BUDGET_TOOL || q.state != ActionState::Planned {
            return Err(KernelError::ActionState {
                correlation_id: q.correlation_id.clone(),
                state: q.state.as_str(),
                expected: "a planned budget question",
            }
            .into());
        }
        // The one that asked first, then upwards.
        let mut all: Vec<Execution> = Vec::new();
        for id in self.family(&q.execution_id)? {
            all.push(
                self.execution(&id)?
                    .ok_or(KernelError::UnknownExecution(id))?,
            );
        }
        let Some(at) = all.iter().position(|x| x.id == of) else {
            anyhow::bail!("{of} is not {} nor above it", q.execution_id);
        };
        if all[0].state.is_terminal() {
            return Err(KernelError::NotRunnable {
                id: all[0].id.clone(),
                state: all[0].state.as_str(),
            }
            .into());
        }
        let now = self.now_ms();
        q.state = ActionState::Succeeded;
        q.settled_at_ms = Some(now);
        q.resolution = Some(format!("approved by {by}: it may spend up to {}", usd(to)));
        let e = &mut all[0];
        e.budget.question = None;
        e.budget.question_needs_micros = 0;
        if !e.queued_results.contains(&q.correlation_id) {
            e.queued_results.push(q.correlation_id.clone());
        }
        let woke = e.state == ExecState::Waiting;
        if woke {
            e.state = ExecState::Queued;
            e.wake = None;
            e.resume_pending = true;
        }
        e.updated_at_ms = now;
        let mut changed = std::collections::BTreeSet::from([0, at]);
        let mut rows = Vec::new();
        let from = all[at].budget.limit_micros;
        if to > from {
            let why = Some(json!({"by": by, "correlation_id": q.correlation_id}));
            let (_, more) = self.limit_to_by(&mut all[at], to, now, "owner_answer", why)?;
            rows.extend(more);
            // What a task may still spend is its parent's carve, so that grows with it.
            if let Some(up) = all.get_mut(at + 1).filter(|p| !p.state.is_terminal()) {
                let held = (up.budget.reservations)
                    .entry(crate::tasks::carve_key(of))
                    .or_insert(0);
                *held = held.saturating_add(to - from);
                up.budget.reserved_micros = up.budget.reserved_micros.saturating_add(to - from);
                up.updated_at_ms = now;
                changed.insert(at + 1);
            }
        }
        let mut frame = vec![action_record(&q)?];
        for i in changed {
            frame.push(exec_record(&all[i])?);
        }
        frame.extend(rows);
        if woke {
            frame.push(self.ledger(
                LedgerKind::ExecutionQueued,
                Some(&all[0].session_id),
                json!({"execution_id": all[0].id, "why": "budget_raised"}),
            )?);
        }
        frame.extend(more);
        self.commit(&frame)?;
        Ok(all.swap_remove(at))
    }

    /// The open questions of tasks that nothing stops any more (build 306): each withdrawn, and its task queued to go on, as a
    /// raised limit would (theseus-3pj). One about a sum the owner named, of the task or of one above it, once that is higher
    /// than it was when it asked; and with `own` (a start's), one a build before asked about a task's own limit, which only
    /// notifies now. A burn-rate pause and a
    /// conversation's own question stay. Each is a frame of its own, under the task's lock; what they were.
    pub fn questions_let_go(&self, own: bool) -> Result<Vec<Execution>> {
        let mut out = Vec::new();
        for e in self.tasks(None)? {
            if e.budget.question.is_none() {
                continue;
            }
            let _w = self.lock(&[&e.id]);
            let Some(mut e) = self.execution(&e.id)? else {
                continue;
            };
            let Some(mut q) = (match &e.budget.question {
                Some(id) => self.action(id)?,
                None => None,
            }) else {
                continue;
            };
            let call = (q.proposal.as_ref())
                .map(|p| p.args["call"].clone())
                .unwrap_or_default();
            let raise = &call["raise"];
            let asks = match raise["his"].as_bool() {
                Some(true) => {
                    let of = raise["of"].as_str().unwrap_or_default();
                    let now = self.execution(of)?.map_or(0, |x| x.budget.limit_micros);
                    now <= raise["at_micros"].as_u64().unwrap_or(u64::MAX)
                }
                _ => !own || !call["brake"].is_null() || !self.overdraws(&e),
            };
            if asks || q.state != ActionState::Planned || e.state.is_terminal() {
                continue;
            }
            let now = self.now_ms();
            q.state = ActionState::Cancelled;
            q.settled_at_ms = Some(now);
            q.resolution = Some("withdrawn: nothing stops it any more, so it goes on".into());
            e.budget.question = None;
            e.budget.question_needs_micros = 0;
            if !e.queued_results.contains(&q.correlation_id) {
                e.queued_results.push(q.correlation_id.clone());
            }
            let mut frame = vec![action_record(&q)?];
            if e.state == ExecState::Waiting {
                e.state = ExecState::Queued;
                e.wake = None;
                e.resume_pending = true;
                frame.push(self.ledger(
                    LedgerKind::ExecutionQueued,
                    Some(&e.session_id),
                    json!({"execution_id": e.id, "why": "budget_notifies"}),
                )?);
            }
            e.updated_at_ms = now;
            frame.push(exec_record(&e)?);
            self.commit(&frame)?;
            out.push(e);
        }
        Ok(out)
    }
}
