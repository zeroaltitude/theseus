//! Who answers a running task's budget card (issue 90): money is the owner's own, as the budget
//! question's is (`approval::owners_alone`). A yes from an agent's process on the CLI or the web
//! page is refused, the question keeps waiting, and the owner's own yes counts. A no is anyone's
//! that the place rule lets answer at all.
//!
//! This is a check made after `judge_act`, which stays as it was: it can only refuse what
//! `judge_act` let through (the same shape as `sudo_card.rs`).

use anyhow::Result;
use theseus_kernel::Action;

use super::confirms::Act;
use super::Core;
use crate::approval::{Answerer, Refusal};

impl Core {
    /// `Err` when `who` may not approve `a`, a budget change's card; the refusal is ledgered and
    /// narrated as any refused answer is.
    pub(super) fn judge_budget_card(
        &self,
        who: &Answerer,
        a: &Action,
        approve: bool,
    ) -> Result<()> {
        let args = a.proposal.as_ref().map(|p| &p.args);
        if !approve
            || who.agent.is_none()
            || !crate::approval::owners_alone_call(
                &a.tool,
                args.unwrap_or(&serde_json::Value::Null),
            )
            || crate::approval::owners_alone(&a.tool)
        {
            return Ok(());
        }
        let r = Refusal {
            who: who.who(),
            via: who.via(),
            why: "this spends money, so only the owner answers it: press it in the DM, or answer \
                  from your own terminal"
                .into(),
        };
        self.refused(Act::Answer { action: a, approve }, who, &r)?;
        Err(r.into())
    }
}
