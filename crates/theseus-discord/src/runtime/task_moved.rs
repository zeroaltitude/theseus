//! The owner's reply to a task's report that went to the notices place (`courier/aside.rs`): it is for the conversation
//! that started the task, as a reply in the task's own thread is once that is over. The report is found in the outbox's
//! record of where it was delivered, so a restart loses none, and a channel that was the notices place before still
//! takes one. **Only his**: anyone else's reply there is an ordinary message of that channel.
//!
//! **Never where others read**: the conversation that hears him is the first one above the task, whatever tasks stand
//! between, while it answers in a private place; else the one of the place the report was for; else his DM's
//! ([`Shared::hears_privately`]). What is said of a reply that went elsewhere, or nowhere, is said in his DM.

use anyhow::Result;
use theseus_core::outbox::{body_of, target_of};
use theseus_core::session::SessionRecord;
use theseus_protocol::{method, TurnSubmitParams, TurnSubmitResult};
use twilight_model::channel::message::MessageReferenceType;

use super::threads::Joined;
use super::{Inbound, Place, Shared};
use crate::render::{board_v2, clip};

/// The most tasks between a task and its conversation that are walked.
const DEEPEST: usize = 64;

/// A report that was moved: its task, and the place it was for.
pub(super) struct Moved {
    task: Joined,
    place: String,
}

/// The conversation that hears his reply, and why it is not the one that started the task.
struct Hears {
    session: String,
    why: Option<&'static str>,
}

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

    /// The report that is `message` in `channel`, where that is not the report's own place. An error is no answer: the
    /// record could not be read.
    pub(super) fn moved_report(&self, channel: u64, message: u64) -> Result<Option<Moved>> {
        let (at, id) = (channel.to_string(), message.to_string());
        let posts = self.core.kernel.outbox_actions()?;
        let post = posts.iter().rev().find(|a| {
            let sent = a.detail.as_ref().and_then(|d| d["messages"].as_array());
            body_of(a)["kind"] == "report"
                && target_of(a) != format!("discord:channel:{at}")
                && (sent.into_iter().flatten())
                    .any(|m| m["id"] == id.as_str() && m["channel"] == at.as_str())
        });
        let Some((post, session)) = post.and_then(|p| Some((p, body_of(p)["task"].as_str()?)))
        else {
            return Ok(None);
        };
        let rec = self.core.store.get_session::<SessionRecord>(session)?;
        let rec = rec.ok_or_else(|| anyhow::anyhow!("no session {session}"))?;
        let title = rec.title.unwrap_or_default();
        let task = body_of(post)["execution_id"].as_str().unwrap_or_default();
        Ok(Some(Moved {
            task: Joined {
                task: task.to_string(),
                session: session.to_string(),
                parent_session: rec.task.map(|t| t.parent_session).unwrap_or_default(),
                title: clip(&self.core.exits.text(title.trim()).0, 80),
            },
            place: target_of(post).to_string(),
        }))
    }

    /// Whether a reply to `message` in `channel` goes alone, whatever else he wrote beside it: it is for a task.
    pub(super) fn is_to_a_moved_report(&self, channel: u64, message: u64) -> bool {
        theseus_store::blocking(|| self.moved_report(channel, message))
            .map_or(true, |m| m.is_some())
    }

    /// The conversation that hears his words about what `of` told him.
    fn hears_privately(&self, of: &Moved) -> Result<Option<Hears>> {
        let (store, outbox) = (&self.core.store, &self.core.outbox);
        let mut at = of.task.parent_session.clone();
        let mut above = None;
        for _ in 0..DEEPEST {
            let Some(rec) = store.get_session::<SessionRecord>(&at)? else {
                break;
            };
            match rec.task {
                Some(t) => at = t.parent_session,
                None => {
                    above = Some(at);
                    break;
                }
            }
        }
        let place = match &above {
            Some(session) => outbox.try_target(session)?,
            None => None,
        };
        let why = match (above, &place) {
            (Some(session), Some(p)) if self.is_private(p) => {
                return Ok(Some(Hears { session, why: None }))
            }
            (_, Some(_)) => "others can read where that task was started",
            _ => "the conversation that started that task has no place any more",
        };
        for p in [Some(of.place.clone()), self.owner_dm_place()] {
            let Some(p) = p.filter(|p| self.is_private(p)) else {
                continue;
            };
            let key = p.strip_prefix("discord:").unwrap_or(&p);
            if let Some(session) = outbox.place_session(key)? {
                let why = Some(why);
                return Ok(Some(Hears { session, why }));
            }
        }
        Ok(None)
    }
}

impl Place {
    /// `m`, taken to the conversation of the report it answers, or given back as the message it is.
    pub(super) async fn moved_reply(&mut self, m: Inbound) -> Option<Inbound> {
        let Some(answered) = m.answers else {
            return Some(m);
        };
        let (s, channel) = (self.shared.clone(), m.channel.get());
        let read = tokio::task::spawn_blocking(move || {
            let of = s.moved_report(channel, answered)?;
            let to = of.as_ref().map(|of| s.hears_privately(of)).transpose()?;
            anyhow::Ok(of.zip(to))
        });
        let found = read.await.map_err(anyhow::Error::from).and_then(|r| r);
        match found {
            Ok(None) => return Some(m),
            Ok(Some((of, Some(to)))) => self.pass_on(m, of.task, to),
            Ok(Some((_, None))) => self.not_passed("no conversation of yours could take it"),
            Err(e) => {
                self.shared
                    .board
                    .error("moved reply", None, format!("{e:#}"));
                self.not_passed("I could not read which task it is about");
            }
        }
        None
    }

    fn not_passed(&self, why: &str) {
        self.shared.say_in_dm(&self.target, format!("-# ⚠️ Your reply in the notify channel did not reach anyone: {why}. Say it here instead."));
    }

    fn pass_on(&mut self, m: Inbound, of: Joined, to: Hears) {
        self.came_in(&m, Some("task_reply"));
        let (rpc, shared, target) = (
            self.shared.rpc.clone(),
            self.shared.clone(),
            self.target.clone(),
        );
        let speaking = theseus_protocol::threads::Speaking {
            discord: m.origin(),
            answer_at: None,
        };
        let mut receipt = m.receipt;
        tokio::spawn(async move {
            let messages: Vec<String> = receipt.send().into_iter().collect();
            let mut attachments = Vec::new();
            if let Some(p) = m.files {
                attachments = p.wait().await;
            }
            let named = theseus_protocol::work::task_redirect_line(
                &of.title,
                board_v2::short(&of.task),
                "the task is over",
            );
            let p = TurnSubmitParams {
                session_id: Some(to.session),
                input: format!("{named}{}", m.text),
                author: Some(format!("discord:{}", m.author)),
                attachments,
                speaking: Some(speaking),
                messages,
                ..Default::default()
            };
            let sent = rpc
                .call::<_, TurnSubmitResult>(method::TURN_SUBMIT, p)
                .await;
            let line = match (sent, to.why) {
                (Ok(_), None) => return,
                (Ok(_), Some(why)) => format!(
                    "-# ↪ Your reply about “{}” was answered in another conversation: {why}.",
                    of.title
                ),
                (Err(e), _) => format!(
                    "-# ⚠️ Your reply about “{}” did not reach anyone: {}",
                    of.title, e.message
                ),
            };
            shared.say_in_dm(&target, line);
        });
    }
}

impl Shared {
    /// Said to him alone: in his DM, else in the place `here`.
    fn say_in_dm(&self, here: &str, line: String) {
        let dm = self.owner_dm_place();
        self.say_to(dm.as_deref().unwrap_or(here), line, "");
    }
}
