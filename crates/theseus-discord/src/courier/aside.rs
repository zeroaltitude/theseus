//! The one post that leaves a DM or a private channel of the owner's for the notices place, so that they read as
//! conversations: the report of a task that succeeded and needs nothing from him, which the core marks
//! (`theseus_core::task::informs`). It has no button, his reaction on it does nothing, and it is never lost:
//! - it goes only where a read shows the owner and the bot alone. **One read stands for one transmission**
//!   ([`Lane::sent`]): the client repeats a request that met a busy Discord by itself, and may hold one back for its
//!   rate limit, so a repeat, and one that waited, is not made before the channel is read again;
//! - it goes only where his reply is heard;
//! - refused there, by that read or by Discord, it goes to its own place, also when an earlier send may have landed
//!   (`Lane::through_notices`): a second copy does no harm, and none at all does;
//! - a message of it that stands in another place than it goes to now is left as it is ([`Lane::leave_behind`]).

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::Value;
use theseus_core::outbox::kind_of;
use theseus_kernel::Action;
use tokio::time::Instant;
use twilight_http::error::ErrorType;
use twilight_http::response::ResponseFuture;
use twilight_http::{Error, Response};

use super::{Lane, SendErr, Write};

/// How long a request may wait after its channel was read: past it, the channel is read again.
const FRESH: Duration = Duration::from_secs(2);

/// How often a busy Discord is asked before the post waits aside.
const TRIES: u32 = 4;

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
        let Some(to) = to.filter(|c| leaves && s.is_heard(*c)) else {
            return here;
        };
        self.notices.dm = Some((here, self.target.clone()));
        self.notices.aside = Some(to);
        to
    }

    /// Whether a write in `channel` is of a post that left its place.
    pub(super) fn is_aside(&self, channel: u64) -> bool {
        self.notices.aside == Some(channel)
    }

    /// Before write `w` of post `a`: a message of it that stands in another channel is no longer its own. It may be
    /// where others read now, and it is not written over from here.
    pub(super) fn leave_behind(&mut self, a: &Action, w: &Write) {
        let moves = kind_of(a) == "report" && w.message.is_none();
        if moves && (self.msgs.get(&w.key)).is_some_and(|(c, _)| *c != w.channel) {
            self.msgs.remove(&w.key);
            self.sent.remove(&w.key);
        }
    }

    /// Send the request that `make` makes, which puts words in `channel`. For a post that left its place, each
    /// transmission of it has a read of its own that shows the channel to be his alone.
    pub(super) async fn sent<T: Unpin>(
        &self,
        channel: u64,
        make: impl Fn() -> Result<ResponseFuture<T>, Error>,
    ) -> Result<Response<T>, SendErr> {
        let made = || make().map_err(|e| SendErr::of(&e));
        if !self.is_aside(channel) {
            return made()?.await.map_err(|e| SendErr::of(&e));
        }
        for _ in 0..TRIES {
            if let Some(why) = self.shared.not_his_alone(channel).await {
                return Err(SendErr::refused(why));
            }
            let (mut request, read, went) = (made()?, Instant::now(), AtomicBool::new(false));
            let first = move || read.elapsed() < FRESH && !went.swap(true, Ordering::SeqCst);
            if !request.set_pre_flight(first) {
                return Err(SendErr::refused(
                    "its request cannot be held to one transmission",
                ));
            }
            match request.await {
                // Not made: it waited too long, or Discord was busy with the one before it, which did not land.
                Err(e) if matches!(e.kind(), ErrorType::RequestCanceled) => {}
                r => return r.map_err(|e| SendErr::of(&e)),
            }
        }
        Err(SendErr {
            away: true,
            unsure: false,
            gone: false,
            message: "Discord is busy".into(),
        })
    }
}
