//! Who answers a `proc.sudo` card (lane D): the owner in person, as an MCP
//! server's card is answered (`mcp_card.rs`). A yes from an agent's or a job's
//! process (anything `peer_proc` names) is refused whatever its surface, a
//! Discord channel is refused as a place, and the card keeps waiting: a
//! command run as root is his own to allow. A no is anyone's that the place
//! rule lets answer at all.
//!
//! This is a check made after `judge_act`, which stays as it was: it can only
//! refuse what `judge_act` let through. A yes typed or spoken in words is
//! refused by `judge_typed_settings` (`crate::sudo::BY_PRESS`).

use anyhow::Result;
use theseus_kernel::Action;

use super::confirms::Act;
use super::Core;
use crate::approval::{Answerer, Refusal};

impl Core {
    /// `Err` when `who` may not approve `a`, a sudo call's card; the refusal
    /// is ledgered and narrated as any refused answer is.
    pub(super) fn judge_sudo_card(&self, who: &Answerer, a: &Action, approve: bool) -> Result<()> {
        if !approve || a.tool != crate::sudo::TOOL {
            return Ok(());
        }
        let verdict = crate::places::owner_in_person_of(
            who,
            &self.runner.place_rule,
            &self.cfg,
            "a command run as root is the owner's own to allow",
            "a command is allowed to run as root",
        );
        let Err(why) = verdict else {
            return Ok(());
        };
        let r = Refusal {
            who: who.who(),
            via: who.via(),
            why,
        };
        self.refused(Act::Answer { action: a, approve }, who, &r)?;
        Err(r.into())
    }
}
