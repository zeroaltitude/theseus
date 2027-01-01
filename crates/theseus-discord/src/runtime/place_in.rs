//! What a place's actor is told first: a task thread's message, an index
//! card's, a reply to a task's mirror, or the usual; and the quiet notices a
//! task's thread and its place post. A child of `runtime`, apart from it for
//! the shape budget's file ceiling.

use serde_json::json;
use twilight_model::id::marker::ChannelMarker;
use twilight_model::id::Id;

use super::{LaneMsg, Place, PlaceMsg, Shared};

impl Shared {
    /// A quiet notice in `channel`'s place: the lane writes it, in order with
    /// the place's other posts, and it pings no one.
    pub(super) fn say_pointer(&self, channel: u64, text: String, from: &str) -> Option<String> {
        self.say_to(&format!("discord:channel:{channel}"), text, from)
    }

    /// A quiet notice in the place `target` (a channel's, a thread's, a DM's).
    /// The post's id, whose message lands under the key `note:<id>`.
    pub(super) fn say_to(&self, target: &str, text: String, from: &str) -> Option<String> {
        self.say_body(
            target,
            json!({"kind": "notice", "text": text, "quiet": true}),
            from,
        )
    }

    /// A line that only tells him of the task whose work is `task`: it goes beside his conversation (`courier/aside.rs`).
    pub(super) fn say_beside(&self, target: &str, text: String, (from, task): (&str, &str)) {
        let beside = theseus_core::outbox::BESIDE_KEY;
        let body = json!({"kind": "notice", "text": text, "quiet": true, beside: task});
        self.say_body(target, body, from);
    }

    /// [`Shared::say_beside`] of what a person said: a message of its own, which no later word of the work is written over.
    pub(super) fn say_beside_apart(&self, target: &str, text: String, (from, task): (&str, &str)) {
        let beside = theseus_core::outbox::BESIDE_KEY;
        let body =
            json!({"kind": "notice", "text": text, "quiet": true, beside: task, "apart": true});
        self.say_body(target, body, from);
    }

    fn say_body(&self, target: &str, body: serde_json::Value, from: &str) -> Option<String> {
        match self.core.outbox.post(from, "", target, body) {
            Ok(a) => Some(a.correlation_id),
            Err(e) => {
                self.board.error("post pointer", None, format!("{e:#}"));
                None
            }
        }
    }
}

impl Place {
    /// A message for the place's actor: a task thread's, or the usual.
    pub(super) async fn handle_in(&mut self, m: PlaceMsg) {
        let m = match m {
            PlaceMsg::Inbound(i) => match self.moved_reply(i).await {
                Some(i) => PlaceMsg::Inbound(i),
                None => return,
            },
            m => m,
        };
        match m {
            PlaceMsg::Inbound(i) if self.shared.task_threads.is_thread(i.channel.get()) => {
                self.task_message(i);
            }
            // The announcement channel: `notify …` is said there; nothing else starts anything.
            PlaceMsg::Inbound(i) if self.shared.task_posts.notify.is_it(i.channel.get()) => {
                self.in_notify_channel(&i).await;
            }
            // An index card in the default forum, and the task home, start nothing.
            PlaceMsg::Inbound(i)
                if self.shared.task_posts.index_of(i.channel.get()).is_some()
                    || self.shared.task_posts.home.is_home(i.channel.get()) =>
            {
                self.index_pointer(&i);
            }
            // A reply to a Follow mirror of a task that has a session joins it.
            PlaceMsg::Inbound(i) if self.mirrors_a_task(&i) => self.task_reply(i),
            // A bot's message never joins a turn already running here (issue
            // 76): it waits for the turn to end and runs as a turn of its own.
            PlaceMsg::Inbound(i) if i.bot && self.turning() => {
                self.shared.bots.wait(&self.key, i);
            }
            // A task's thread is the task's own conversation: `/new` would
            // take it off the task (theseus-i3do6).
            PlaceMsg::Control {
                cmd: super::Control::New,
                reply,
                ..
            } if self
                .channel
                .is_some_and(|c| self.shared.task_threads.is_thread(c.get())) =>
            {
                let _ = reply.send(
                    "A task's thread is the task's own: it cannot start a new conversation.".into(),
                );
            }
            PlaceMsg::Missed(batch) => self.missed_together(batch).await,
            PlaceMsg::Fold(ask) => self.fold_asked(*ask),
            PlaceMsg::FoldShow(ask) => self.fold_show(*ask).await,
            PlaceMsg::Planning(ask) => self.plan_asked(*ask),
            PlaceMsg::Note(n) => self.note_asked(n),
            PlaceMsg::LaneBack => self.lane_back(),
            m => self.handle(m).await,
        }
    }

    /// The DM's channel, once a message came from it.
    pub(super) fn dm_channel(&mut self, c: Id<ChannelMarker>) {
        if self.channel != Some(c) {
            self.channel = Some(c);
            let _ = self.lane.send(LaneMsg::Channel(c.get()));
            let mut r = self.shared.routes.lock().unwrap();
            r.by_channel.insert(c.get(), self.tx.clone());
            r.users.insert(c.get(), self.users.clone());
            r.dm_channel.insert(self.users[0], c.get());
            drop(r);
            self.report();
        }
    }
}
