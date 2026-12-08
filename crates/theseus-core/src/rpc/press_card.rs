//! Who presses a card of the approve-button rule (issue 87, decision D-A;
//! `config_change::press`): the owner in person, as a `proc.sudo` card is
//! answered (`sudo_card.rs`). A yes from an agent's or a job's process
//! (anything `peer_proc` names) is refused whatever its surface, a Discord
//! channel is refused as a place, and the card keeps waiting: a change Theseus
//! proposes to the host list, AWS or a budget line is his own press. A yes in
//! words was already refused for every settings card (`judge_typed_settings`),
//! so a self session, a task or a job can never press one. A no is anyone's
//! that the place rule lets answer at all.
//!
//! This is a check made after `judge_act`, which stays as it was: it can only
//! refuse what `judge_act` let through.

use anyhow::Result;
use theseus_kernel::Action;

use super::confirms::Act;
use super::Core;
use crate::approval::{Answerer, Refusal};

impl Core {
    /// `Err` when `who` may not press `a`, a settings card that takes the
    /// owner's own press; the refusal is ledgered and narrated as any refused
    /// answer is.
    pub(super) fn judge_press_card(&self, who: &Answerer, a: &Action, approve: bool) -> Result<()> {
        if !approve || !crate::config_change::press::is_card(a) {
            return Ok(());
        }
        let verdict = crate::places::owner_in_person_of(
            who,
            &self.runner.place_rule,
            &self.cfg,
            crate::config_change::press::WHY,
            crate::config_change::press::GIVEN,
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
