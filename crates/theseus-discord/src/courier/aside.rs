//! The one post that leaves a DM or a private channel of the owner's for the notices place, so that they read as
//! conversations: the report of a task that succeeded and needs nothing from him, which the core marks
//! (`theseus_core::task::informs`). It has no button, and it is never lost:
//! - it goes only where a read made right before each request that writes it shows the owner and the bot alone
//!   ([`Lane::still_his`]);
//! - refused there, by that read or by Discord, it goes to its own place, also when an earlier send may have landed
//!   (`Lane::through_notices`): a second copy does no harm, and none at all does.

use serde_json::Value;

use super::{Lane, SendErr};

impl Lane {
    /// Where report `body`, the post `corr`, is written: the notices place, leaving `here` with the lane for a
    /// refusal, or `here`.
    pub(super) fn aside(&mut self, body: &Value, corr: &str, here: u64) -> u64 {
        let s = &self.shared;
        let target = |c: u64| format!("discord:channel:{c}");
        let leaves = theseus_core::outbox::announces(body)
            && !self.notices_refused(corr)
            && s.is_private(&self.target)
            && !s.is_tasks_own(here);
        let to = s.announcement_place().map(|(c, _)| c);
        let to = to.filter(|c| *c != here && s.binds(&target(*c)) && s.is_private(&target(*c)));
        let Some(to) = to.filter(|_| leaves) else {
            return here;
        };
        self.notices.dm = Some((here, self.target.clone()));
        self.notices.guarded = true;
        to
    }

    /// Whether a write in `channel` is of a report that left its place.
    pub(super) fn is_aside(&self, channel: u64) -> bool {
        self.notices.guarded && self.channel != Some(channel)
    }

    /// Asked right before each request that puts words in `channel`.
    pub(super) async fn still_his(&self, channel: u64) -> Result<(), SendErr> {
        if !self.is_aside(channel) {
            return Ok(());
        }
        match self.shared.not_his_alone(channel).await {
            None => Ok(()),
            Some(why) => Err(SendErr::refused(why)),
        }
    }
}
