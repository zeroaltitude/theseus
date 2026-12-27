//! The owner's two words on money the kernel holds or has stopped (issue 6; theseus-x3m9, theseus-cv3v).
//!
//! **Reopen** (`execution.reopen`): an execution that ended at its dollar limit (`budget_exhausted`)
//! was a dead end: only the old unit budget's executions were ever reopened, once, at startup
//! (`reopen.rs`). The owner gives it a new limit, above what it has spent, and it waits on input
//! again; that limit is its own (pinned), so the config's does not take it back, and no default
//! changes. One row, `budget.reopened`, names who, and the old and new limits.
//!
//! **Settle** (`action.settle`): a call whose outcome is unknown holds its reservation as unknown spend
//! (`held_unknown`), which shrinks its execution's room for good, since a reset leaves held what it
//! cannot free, and no verb released it. The owner says what it cost (from the provider's bill) or
//! forgives it (counts it as nothing); the held amount is released into that cost, and one row,
//! `action.resolved`, says who, how much, and that it was the owner's word. Its outcome stays unknown:
//! only the money is settled, and the call reads as counted at that figure, as an earlier process's
//! booked call does, so a result that arrives later adds only what it costs above it.

use anyhow::{bail, Result};
use serde_json::json;
use theseus_protocol::LedgerKind;

use crate::kernel::{action_record, exec_record, Kernel, KernelError};
use crate::types::*;

/// What `a` holds as unknown spend, which the owner may settle: none when its outcome is known, or it is counted
/// already, or it reserved nothing.
pub fn held_unknown(a: &Action) -> Option<Micros> {
    let held = a.state == ActionState::OutcomeUnknown && !crate::earlier::booked(a);
    (held && a.reserved_micros > 0).then_some(a.reserved_micros)
}

/// The figures the owner read on a card before he pressed: what the work had spent, and its limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeenBudget {
    pub spent: Micros,
    pub limit: Micros,
}

impl Kernel {
    /// Reopen an execution that ended at its dollar limit with the new limit `to`, which must be
    /// above what it has spent. It waits on input; its limit is pinned to the owner's.
    pub fn reopen_exhausted(&self, execution_id: &str, to: Micros, by: &str) -> Result<Execution> {
        self.reopen_exhausted_seen(execution_id, to, by, None)
    }

    /// [`Self::reopen_exhausted`], held under the lock to the figures the owner `seen` on his card: a late bill
    /// booked since refuses it, and nothing is written.
    pub fn reopen_exhausted_seen(
        &self,
        execution_id: &str,
        to: Micros,
        by: &str,
        seen: Option<SeenBudget>,
    ) -> Result<Execution> {
        self.require_accepting()?;
        let _w = self.lock_family(execution_id)?;
        let mut e = self
            .execution(execution_id)?
            .ok_or_else(|| KernelError::UnknownExecution(execution_id.into()))?;
        if e.state != ExecState::BudgetExhausted {
            bail!(
                "{execution_id} is {}: only an execution that ended at its dollar limit can be reopened",
                e.state.as_str()
            );
        }
        let now = SeenBudget {
            spent: e.budget.spent_micros,
            limit: e.budget.limit_micros,
        };
        if let Some(seen) = seen.filter(|s| *s != now) {
            bail!(
                "this changed since the card was made: {execution_id} had spent {} against {}, and has now spent {} \
                 against {}",
                usd(seen.spent),
                usd(seen.limit),
                usd(now.spent),
                usd(now.limit)
            );
        }
        if to <= e.budget.spent_micros {
            bail!(
                "the new limit, {}, must be above what {execution_id} has spent, {}",
                usd(to),
                usd(e.budget.spent_micros)
            );
        }
        let was = e.budget.limit_micros;
        let ended = e.ended_reason.take();
        e.budget.limit_micros = to;
        e.budget.pinned = true;
        e.state = ExecState::Waiting;
        e.wake = Some(Wake::Input);
        e.resume_pending = false;
        e.updated_at_ms = self.now_ms();
        let row = self.ledger(
            LedgerKind::BudgetReopened,
            Some(&e.session_id),
            json!({"execution_id": e.id, "state": e.state, "wake": e.wake, "by": by,
                   "spent_usd": micros_to_usd(e.budget.spent_micros),
                   "was_limit_usd": micros_to_usd(was), "limit_usd": micros_to_usd(to),
                   "ended_reason": ended}),
        )?;
        self.commit(&[exec_record(&e)?, row])?;
        Ok(e)
    }

    /// Settle a call whose outcome is unknown and whose reservation is held as unknown spend: it counts
    /// as `cost` (nothing, to forgive it), and the held amount is released. Returns the action and the
    /// amount that was held.
    pub fn settle_held_spend(
        &self,
        correlation_id: &str,
        cost: Micros,
        by: &str,
    ) -> Result<(Action, Micros)> {
        self.require_accepting()?;
        let (_w, mut a) = self.locked_known_action(correlation_id)?;
        if a.state != ActionState::OutcomeUnknown {
            return Err(KernelError::ActionState {
                correlation_id: a.correlation_id,
                state: a.state.as_str(),
                expected: "outcome_unknown",
            }
            .into());
        }
        // A reservation of nothing holds nothing to release.
        let Some(held) = held_unknown(&a) else {
            bail!(
                "{correlation_id}'s spend is not held as unknown: it is counted already, or was settled, so there is nothing to settle"
            );
        };
        let day = crate::day_ceiling::Effect::resolved(&a, Some(cost));
        let mut e = self
            .execution(&a.execution_id)?
            .ok_or_else(|| KernelError::UnknownExecution(a.execution_id.clone()))?;
        let spent_before = e.budget.spent_micros;
        // The books' sums saturate: a cost they cannot hold would be written as one amount and counted as another. It is
        // carried into every execution above (`carry_to_parent`), so each total it raises must hold it, or none is.
        for id in self.family(&e.id)? {
            let spent = self.execution(&id)?.map_or(0, |e| e.budget.spent_micros);
            if spent.checked_add(cost).is_none() {
                bail!(
                    "{} is more than the books can hold on top of what {id} has spent",
                    usd(cost)
                );
            }
        }
        crate::earlier::resolve_in(&mut e.budget, &a, Some(cost));
        e.updated_at_ms = self.now_ms();
        // The call now reads as counted at `cost`, as an earlier process's booked call does: a result
        // that arrives later adds only what it costs above that, and a second settle finds it counted.
        a.reserved_micros = cost;
        crate::earlier::mark_booked(&mut a);
        let mut detail = match a.detail.take() {
            Some(serde_json::Value::Object(m)) => m,
            _ => serde_json::Map::new(),
        };
        detail.insert(
            "settled_by_owner".into(),
            json!({"by": by, "cost_usd": micros_to_usd(cost), "held_usd": micros_to_usd(held)}),
        );
        if a.tool == PROVIDER_TOOL {
            // The day's cautious basis never decreases when the owner forgives a bill.
            detail.insert("day_counted_micros".into(), held.max(cost).into());
        }
        a.detail = Some(serde_json::Value::Object(detail));
        let mut frame = vec![exec_record(&e)?];
        self.carry_to_parent(&e, spent_before, &mut frame)?;
        frame.push(action_record(&a)?);
        let mut data = json!({"correlation_id": a.correlation_id, "execution_id": e.id, "outcome": "unknown",
                   "owner": true, "by": by, "cost_usd": micros_to_usd(cost),
                   "held_usd": micros_to_usd(held), "forgiven": cost == 0});
        crate::day_ceiling::Effect::stamp(&mut data, &day);
        frame.push(self.ledger(LedgerKind::ActionResolved, Some(&a.session_id), data)?);
        self.commit(&frame)?;
        self.day_after(day);
        Ok((a, held))
    }
}
