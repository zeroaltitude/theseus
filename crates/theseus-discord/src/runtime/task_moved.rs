//! The owner's reply to a task's report that went to the notices place (`courier/aside.rs`): it is for the conversation
//! that started the task, as a reply in the task's own thread is once that is over. The report is found in the outbox's
//! record of where it was delivered, so a restart loses none, and a channel that was the notices place before still
//! takes one. **Only his**: anyone else's reply there is an ordinary message of that channel.

use theseus_core::outbox::{body_of, target_of};
use theseus_core::session::SessionRecord;
use twilight_model::channel::message::MessageReferenceType;

use super::threads::Joined;
use super::{Inbound, Place, Shared};
use crate::render::clip;

impl Shared {
    /// Whether `channel` is the task home or a task's own thread, which are no conversation of his.
    pub(crate) fn is_tasks_own(&self, channel: u64) -> bool {
        self.task_posts.home.is_home(channel) || self.task_threads.is_thread(channel)
    }

    /// The message `m` answers, when that may be a report that was moved here: an owner's reply in a private channel.
    pub(super) fn answers_here(&self, m: &twilight_model::channel::Message) -> Option<u64> {
        let r = m.reference.as_ref()?;
        let here = m.guild_id.is_some()
            && r.kind == MessageReferenceType::Default
            && r.channel_id.is_none_or(|c| c == m.channel_id);
        let his = !m.author.bot && self.is_owner(m.author.id.get());
        (here && his && self.is_private(&format!("discord:channel:{}", m.channel_id)))
            .then_some(r.message_id?.get())
    }

    /// The task whose report is `message` in `channel`, where that is not the report's own place.
    pub(super) fn moved_report(&self, channel: u64, message: u64) -> Option<Joined> {
        let (at, id) = (channel.to_string(), message.to_string());
        let posts = self.core.kernel.outbox_actions().ok()?;
        let post = posts.iter().rev().find(|a| {
            let sent = a.detail.as_ref().and_then(|d| d["messages"].as_array());
            body_of(a)["kind"] == "report"
                && target_of(a) != format!("discord:channel:{at}")
                && (sent.into_iter().flatten())
                    .any(|m| m["id"] == id.as_str() && m["channel"] == at.as_str())
        })?;
        let session = body_of(post)["task"].as_str()?.to_string();
        let rec: SessionRecord = self.core.store.get_session(&session).ok()??;
        let title = rec.title.unwrap_or_default();
        Some(Joined {
            task: body_of(post)["execution_id"].as_str()?.to_string(),
            session,
            parent_session: rec.task?.parent_session,
            title: clip(&self.core.exits.text(title.trim()).0, 80),
        })
    }
}

impl Place {
    /// `m`, taken to the conversation of the report it answers, or given back as the message it is.
    pub(super) async fn moved_reply(&mut self, m: Inbound) -> Option<Inbound> {
        let Some(answered) = m.answers else {
            return Some(m);
        };
        let (s, channel) = (self.shared.clone(), m.channel.get());
        let read = tokio::task::spawn_blocking(move || s.moved_report(channel, answered));
        match read.await.ok().flatten() {
            Some(to) => self.join_task(m, to, "task_reply"),
            None => return Some(m),
        }
        None
    }
}
