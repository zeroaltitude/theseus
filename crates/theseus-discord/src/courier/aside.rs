//! What leaves a DM or a private channel of the owner's for the notices place, so that they read as conversations:
//! - the report of a task that succeeded and needs nothing from him, which the core marks (`theseus_core::task::informs`);
//! - a note that only tells him of a task: that it began, a guest's comment on it, how far it is, a call it made that he
//!   is told of (`outbox::BESIDE_KEY`);
//! - what was changed of his tasks, of which his DM keeps one line with the Undo ([`Lane::tell_beside`]).
//!
//! **Each is plain**: no button, and his reaction on it does nothing. What has a button that counts, what asks, fails,
//! stops or runs out of money stays where it was. And each of them is his alone, and never lost:
//! - it goes only where a read shows the owner and the bot alone. **One read stands for one transmission**
//!   ([`Lane::sent`]): the client repeats a request that met a busy Discord by itself, and may hold one back for its
//!   rate limit, so a repeat, and one that waited, is not made before the channel is read again;
//! - it goes only where his reply is heard;
//! - refused there, by that read or by Discord, it goes to its own place with all it had, also when an earlier send may
//!   have landed (`Lane::through_notices`): a second copy does no harm, and none at all does;
//! - a message of it that stands in another place than it goes to now is left as it is ([`Lane::leave_behind`]).

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::Value;
use theseus_core::outbox::{self, body_of, kind_of};
use theseus_kernel::Action;
use tokio::time::Instant;
use twilight_http::error::ErrorType;
use twilight_http::response::ResponseFuture;
use twilight_http::{Error, Response};

use super::{Lane, Plan, SendErr, Write};
use crate::render::Buttons;

/// How long a request may wait after its channel was read: past it, the channel is read again.
const FRESH: Duration = Duration::from_secs(2);

/// How often a busy Discord is asked before the post waits aside.
const TRIES: u32 = 4;

impl Lane {
    /// Where report `body`, the post `corr`, is written: the notices place, leaving `here` with the lane for a
    /// refusal, or `here`.
    pub(super) fn aside(&mut self, body: &Value, corr: &str, here: u64) -> u64 {
        self.leave(theseus_core::outbox::announces(body), corr, here)
    }

    /// The same of a note of the place's own lane, which says that it only tells him (`outbox::BESIDE_KEY`).
    pub(super) fn note_here(&mut self, body: &Value, corr: &str, here: u64) -> u64 {
        self.leave(outbox::beside(body).is_some(), corr, here)
    }

    /// Where an operator's note goes whose own place is `dm`: a task's own note as [`Lane::note_here`] has it, any other
    /// as an FYI does ([`Lane::informed`]).
    pub(super) fn note_at(
        &mut self,
        kind: &str,
        body: &Value,
        corr: &str,
        dm: (u64, String),
    ) -> (u64, String) {
        if outbox::beside(body).is_none() {
            return self.informed(kind, body, body["text"].as_str().unwrap_or(""), dm);
        }
        let to = self.his_place_beside(dm.0);
        let Some(to) = to.filter(|_| !self.notices_refused(corr)) else {
            return dm;
        };
        self.notices.dm = Some(dm);
        self.notices.aside = Some(to);
        (to, format!("discord:channel:{to}"))
    }

    fn leave(&mut self, leaves: bool, corr: &str, here: u64) -> u64 {
        let leaves = leaves
            && !self.notices_refused(corr)
            && self.shared.is_private(&self.target)
            && !self.shared.is_tasks_own(here);
        let Some(to) = self.his_place_beside(here).filter(|_| leaves) else {
            return here;
        };
        self.notices.dm = Some((here, self.target.clone()));
        self.notices.aside = Some(to);
        to
    }

    /// The notices place, where it is another than `here`, bound private, and one he is heard in. Who can view it is read
    /// at each request ([`Lane::sent`]).
    fn his_place_beside(&self, here: u64) -> Option<u64> {
        let s = &self.shared;
        let (to, _) = s.announcement_place()?;
        let target = format!("discord:channel:{to}");
        (to != here && s.binds(&target) && s.is_private(&target) && s.is_heard(to)).then_some(to)
    }

    /// What was changed of his tasks, post `a`: its words go to the notices place, plain, and `plan`'s one message, in his
    /// DM, becomes a silent line that says where they are, with the Undo, which counts there alone. Refused there, or with
    /// Discord away, nothing is different: the message has its words. The message that was written, for the record.
    pub(super) async fn tell_beside(
        &mut self,
        a: &Action,
        plan: &mut Plan,
    ) -> Option<(String, u64, u64)> {
        let body = body_of(a);
        if kind_of(a) != "plan_told" || outbox::beside(body).is_none() {
            return None;
        }
        let [line] = &mut plan.writes[..] else {
            return None;
        };
        let to = self.his_place_beside(line.channel)?;
        let detail = Write {
            key: format!("{}:beside", line.key),
            channel: to,
            buttons: Buttons::Keep,
            ping: false,
            ..line.clone()
        };
        self.leave_behind(a, &detail);
        self.notices.aside = Some(to);
        let wrote = self.write(&detail).await;
        self.notices.aside = None;
        match wrote {
            Ok(Some((c, m))) => {
                let said = match body["back"].is_string() {
                    true => "I changed your tasks",
                    false => "That change of your tasks was taken back",
                };
                // Its own message, by its link: several changes one after another each have their line here.
                let at = match self.shared.place_bits.guild_of(c) {
                    Some(g) => crate::render::cite::jump_link(Some(&g), c, &m.to_string()),
                    None => format!("<#{c}>"),
                };
                (line.content, line.ping) = (format!("✏️ {said}: {at}"), false);
                Some((detail.key, c, m))
            }
            Ok(None) => None,
            Err(e) => {
                tracing::info!(error = %e.message, "a change of his tasks was not told beside his DM: it is told whole there");
                self.msgs.remove(&detail.key);
                self.sent.remove(&detail.key);
                None
            }
        }
    }

    /// Whether a write in `channel` is of a post that left its place.
    pub(super) fn is_aside(&self, channel: u64) -> bool {
        self.notices.aside == Some(channel)
    }

    /// Before write `w` of post `a`: a message of it that stands in another channel is no longer its own. It may be
    /// where others read now, and it is not written over from here.
    pub(super) fn leave_behind(&mut self, a: &Action, w: &Write) {
        let moves = kind_of(a) == "report" || outbox::beside(body_of(a)).is_some();
        let moves = moves && w.message.is_none();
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
