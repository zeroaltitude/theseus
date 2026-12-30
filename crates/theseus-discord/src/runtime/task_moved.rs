//! The owner's reply to a post that went to the notices place (`courier/aside.rs`). About a task, it is for the task
//! while that goes on, and for the conversation above it once it is over, as a reply in the task's own thread is. About
//! what was changed of his tasks, it is for the conversation it was changed in. The post is found in the outbox's record
//! of where it was delivered, so a restart loses none, and a channel that was the notices place before still takes one.
//! **Only his**: anyone else's reply there is an ordinary message of that channel.
//!
//! **Never where others read**: the task hears him only where it answers him alone. The conversation is the first one above
//! the task, whatever tasks stand between, while it answers in a private place; else the one of the place the post was
//! for; else his DM's ([`Shared::hears_privately`]). What is said of a reply that went elsewhere, or nowhere, is said in his DM.

use anyhow::Result;
use theseus_core::outbox::{self, body_of, target_of};
use theseus_core::session::SessionRecord;
use theseus_protocol::{method, TurnSubmitParams, TurnSubmitResult};
use twilight_model::channel::message::MessageReferenceType;

use super::threads::Joined;
use super::{Inbound, Place, Shared};
use crate::render::{board_v2, clip};

/// The most tasks between a task and its conversation that are walked.
const DEEPEST: usize = 64;

/// A post that was moved: the task it is about, if it is about one, the session above which his reply is heard, and the
/// place it was for.
pub(super) struct Moved {
    task: Option<Joined>,
    from: String,
    place: String,
    /// The first of its words, for a reply that is about no task.
    said: String,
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

    /// The post that is `message` in `channel`, where that is one that left its own place for this one. An error is no
    /// answer: the record could not be read.
    pub(super) fn moved_post(&self, channel: u64, message: u64) -> Result<Option<Moved>> {
        let (at, id) = (channel.to_string(), message.to_string());
        let posts = self.core.kernel.outbox_actions()?;
        let post = posts.iter().rev().find(|a| {
            let sent = a.detail.as_ref().and_then(|d| d["messages"].as_array());
            let moves = body_of(a)["kind"] == "report" || outbox::beside(body_of(a)).is_some();
            moves
                && target_of(a) != format!("discord:channel:{at}")
                && (sent.into_iter().flatten())
                    .any(|m| m["id"] == id.as_str() && m["channel"] == at.as_str())
        });
        let Some(post) = post else {
            return Ok(None);
        };
        let (body, place) = (body_of(post), target_of(post).to_string());
        let said = body["text"].as_str().unwrap_or_default();
        let said = clip(&self.core.exits.text(said.trim()).0, 200);
        let work = match body["kind"] == "report" {
            true => body["execution_id"].as_str(),
            false => outbox::beside(body),
        };
        let work = work.unwrap_or_default();
        let session = match (body["task"].as_str(), work.strip_prefix("exe_")) {
            (Some(session), _) => session.to_string(),
            // What was changed of his tasks: the conversation it was changed in.
            (None, None) => {
                let (task, from) = (None, work.to_string());
                return Ok(Some(Moved {
                    task,
                    from,
                    place,
                    said,
                }));
            }
            (None, Some(_)) => {
                let e = self.core.kernel.execution(work)?;
                e.ok_or_else(|| anyhow::anyhow!("no work {work}"))?
                    .session_id
            }
        };
        let rec = self.core.store.get_session::<SessionRecord>(&session)?;
        let rec = rec.ok_or_else(|| anyhow::anyhow!("no session {session}"))?;
        let title = rec.title.unwrap_or_default();
        let above = rec.task.map(|t| t.parent_session).unwrap_or_default();
        Ok(Some(Moved {
            from: above.clone(),
            task: Some(Joined {
                task: work.to_string(),
                session,
                parent_session: above,
                title: clip(&self.core.exits.text(title.trim()).0, 80),
            }),
            place,
            said,
        }))
    }

    /// Whether a reply to `message` in `channel` goes alone, whatever else he wrote beside it: it is for a task.
    pub(super) fn is_to_a_moved_post(&self, channel: u64, message: u64) -> bool {
        theseus_store::blocking(|| self.moved_post(channel, message)).map_or(true, |m| m.is_some())
    }

    /// The conversation that hears his words about what `of` told him.
    fn hears_privately(&self, of: &Moved) -> Result<Option<Hears>> {
        let (store, outbox) = (&self.core.store, &self.core.outbox);
        let mut at = of.from.clone();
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
            (_, Some(_)) => "others can read where it began",
            _ => "the one it began in has no place any more",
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
            let of = s.moved_post(channel, answered)?;
            let to = of.as_ref().map(|of| s.hears_privately(of)).transpose()?;
            anyhow::Ok(of.zip(to))
        });
        let found = read.await.map_err(anyhow::Error::from).and_then(|r| r);
        match found {
            Ok(None) => return Some(m),
            Ok(Some((of, Some(to)))) => self.pass_on(m, of, to),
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

    fn pass_on(&mut self, m: Inbound, of: Moved, to: Hears) {
        self.came_in(&m, Some("task_reply"));
        let (shared, here) = (self.shared.clone(), self.target.clone());
        let author = format!("discord:{}", m.author);
        let discord = m.origin();
        let mut receipt = m.receipt;
        tokio::spawn(async move {
            let mut words = TurnSubmitParams {
                input: m.text.clone(),
                author: Some(author.clone()),
                speaking: Some(theseus_protocol::threads::Speaking {
                    discord,
                    answer_at: None,
                }),
                messages: receipt.send().into_iter().collect(),
                ..Default::default()
            };
            if let Some(p) = m.files {
                words.attachments = p.wait().await;
            }
            let about = match &of.task {
                Some(t) => format!("“{}”", t.title),
                None => "your tasks".to_string(),
            };
            let lost =
                |e: String| format!("-# ⚠️ Your reply about {about} did not reach anyone: {e}");
            // The task itself hears him while it goes on, where it answers him alone.
            if let Some(t) = of.task.as_ref().filter(|t| shared.takes_his_words(t)) {
                words.session_id = Some(t.session.clone());
                match shared.submitted(words.clone()).await {
                    Ok(()) => {
                        let dm = shared.owner_dm_place().unwrap_or(here);
                        return shared.took(t, &dm, &author);
                    }
                    Err(e) if !e.over => return shared.say_in_dm(&here, lost(e.words)),
                    Err(_) => {}
                }
            }
            let named = match &of.task {
                Some(t) => {
                    let over = shared.over(&t.task).is_some();
                    let why = if over {
                        "the task is over"
                    } else {
                        "the task answers where others read"
                    };
                    theseus_protocol::work::task_redirect_line(
                        &t.title,
                        board_v2::short(&t.task),
                        why,
                    )
                }
                None => format!(
                    "[Written in reply to what you told me of my tasks: “{}”] ",
                    of.said
                ),
            };
            words.session_id = Some(to.session);
            words.input = format!("{named}{}", m.text);
            let line = match (shared.submitted(words).await, to.why) {
                (Ok(()), None) => return,
                (Ok(()), Some(why)) => {
                    format!("-# ↪ Your reply about {about} was answered in another conversation: {why}.")
                }
                (Err(e), _) => lost(e.words),
            };
            shared.say_in_dm(&here, line);
        });
    }
}

/// Why his words were not taken.
struct NotTaken {
    /// The session's work is over: another may take them.
    over: bool,
    words: String,
}

impl Shared {
    /// Whether the task `t` goes on, and answers in no place that others read.
    fn takes_his_words(&self, t: &Joined) -> bool {
        self.over(&t.task).is_none()
            && match self.core.outbox.try_target(&t.session) {
                Ok(at) => at.is_none_or(|at| self.is_private(&at)),
                Err(_) => false,
            }
    }

    async fn submitted(&self, words: TurnSubmitParams) -> Result<(), NotTaken> {
        let sent = self
            .rpc
            .call::<_, TurnSubmitResult>(method::TURN_SUBMIT, words)
            .await;
        let Err(e) = sent else { return Ok(()) };
        let class = e.data.get("class").and_then(serde_json::Value::as_str);
        let over = e.code == theseus_protocol::error_code::NOT_FOUND
            || class.is_some_and(|c| c.starts_with("execution_"));
        Err(NotTaken {
            over,
            words: e.message,
        })
    }
}

impl Shared {
    /// Said to him alone: in his DM, else in the place `here`.
    fn say_in_dm(&self, here: &str, line: String) {
        let dm = self.owner_dm_place();
        self.say_to(dm.as_deref().unwrap_or(here), line, "");
    }
}
