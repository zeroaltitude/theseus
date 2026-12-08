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
//! A call the floor holds is the owner's press in person too: Theseus's settings
//! file is on the floor, so a file tool's write to it is held there, and that
//! hold must not be a road around the card (review r1's B2).
//!
//! It is called from `judge_act` (keel's `owner-reach`), once that has let the
//! answer through: it can only refuse more. This file is on the keel list.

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
        use crate::config_change::press;
        if !approve {
            return Ok(());
        }
        let (why, given) = match (press::is_card(a), self.is_floor_hold(a)) {
            (true, _) => (press::WHY, press::GIVEN),
            (false, true) => (press::FLOOR_WHY, press::FLOOR_GIVEN),
            (false, false) => return Ok(()),
        };
        // An agent's process at a floor hold is refused by the floor's own rule, in its own words and
        // after the second proof has recorded the try (`judge_typed_settings`): what is new here is
        // the place, a guild channel, which that rule lets through.
        if !press::is_card(a) && who.agent.is_some() {
            return Ok(());
        }
        let verdict =
            crate::places::owner_in_person_of(who, &self.runner.place_rule, &self.cfg, why, given);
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
