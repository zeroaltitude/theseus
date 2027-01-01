//! The owner's reply to a post that went to the notices place (`courier/aside.rs`). About a task, it is for the task
//! while that goes on, and for the conversation above it once it is over, as a reply in the task's own thread is. About
//! what was changed of his tasks, it is for the conversation it was changed in. The post is found in the outbox's record
//! of where it was delivered, so a restart loses none, and a channel that was the notices place before still takes one.
//! **Only his**: anyone else's reply there is an ordinary message of that channel.
//!
//! **Never where others read**: the task hears him only where it answers him alone. The conversation is the first one above
//! the task, whatever tasks stand between, while it answers him alone; else the one of the place the post was for; else his
//! DM's ([`Shared::hears_privately`]). Each is asked of Discord as his reply comes ([`Shared::is_his_alone`]): a place that
//! is bound private may be read by others, and one whose readers are not known takes nothing. What is said of a reply that
//! went elsewhere, or nowhere, is said in an owner's DM, and with none bound no word of it is said where another could read
//! it ([`Shared::say_to_him`]).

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

/// Of what cannot be said, where another may read it.
const UNSAID: &str = "-# ⚠️ There is something to tell the owner about a reply here, and no place that is shown to be his alone to say it in.";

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
        let rec = rec.ok_or_else(|| anyhow::anyhow!("nothing has the id {session}"))?;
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

    /// The conversation above the session `from`, whatever tasks stand between, and the place it answers in.
    fn conversation_above(&self, from: &str) -> Result<Option<(String, String)>> {
        let mut at = from.to_string();
        for _ in 0..DEEPEST {
            let Some(rec) = self.core.store.get_session::<SessionRecord>(&at)? else {
                break;
            };
            match rec.task {
                Some(t) => at = t.parent_session,
                None => return Ok(self.core.outbox.try_target(&at)?.map(|p| (at, p))),
            }
        }
        Ok(None)
    }

    /// The conversation that hears his words about what `of` told him.
    async fn hears_privately(&self, of: &Moved) -> Result<Option<Hears>> {
        let why = match theseus_store::blocking(|| self.conversation_above(&of.from))? {
            Some((session, p)) if self.is_his_alone(&p).await => {
                return Ok(Some(Hears { session, why: None }))
            }
            Some(_) => "where it began is not shown to be yours alone",
            None => "the one it began in has no place any more",
        };
        for p in [Some(of.place.clone()), self.own_dm_place()] {
            let Some(p) = p else { continue };
            let key = p.strip_prefix("discord:").unwrap_or(&p);
            let outbox = &self.core.outbox;
            let session = theseus_store::blocking(|| outbox.place_session(key))?;
            // It answers there, and not in a place it was taken to since.
            let session = session.filter(|s| outbox.target(s).is_none_or(|t| t == p));
            let Some(session) = session else { continue };
            if self.is_his_alone(&p).await {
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
        let read = tokio::task::spawn_blocking(move || s.moved_post(channel, answered));
        let found = read.await.map_err(anyhow::Error::from).and_then(|r| r);
        match found {
            Ok(None) => return Some(m),
            Ok(Some(of)) => self.pass_on(m, of),
            Err(e) => {
                let (shared, here) = (self.shared.clone(), self.target.clone());
                shared.board.error("moved reply", None, format!("{e:#}"));
                let why = "I could not read which task it is about";
                tokio::spawn(async move { shared.not_passed(&here, why).await });
            }
        }
        None
    }

    fn pass_on(&mut self, m: Inbound, of: Moved) {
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
            let lost = |e: String| format!("-# ⚠️ Your reply about {about} got no answer: {e}");
            // The task itself hears him while it goes on, where it answers him alone.
            let live = match &of.task {
                Some(t) if shared.takes_his_words(t).await => Some(t),
                _ => None,
            };
            if let Some(t) = live {
                words.session_id = Some(t.session.clone());
                match shared.submitted(words.clone()).await {
                    Ok(()) => {
                        if let Some(line) = shared.unanswered(t, &author) {
                            shared.say_to_him(&here, line, &t.session).await;
                        }
                        return;
                    }
                    Err(e) if !e.over => {
                        return shared.say_to_him(&here, lost(e.words), "").await;
                    }
                    Err(_) => {}
                }
            }
            let to = match shared.hears_privately(&of).await {
                Ok(Some(to)) => to,
                Ok(None) => {
                    let why = "no conversation of yours could take it";
                    return shared.not_passed(&here, why).await;
                }
                Err(e) => {
                    shared.board.error("moved reply", None, format!("{e:#}"));
                    let why = "I could not read which conversation it is for";
                    return shared.not_passed(&here, why).await;
                }
            };
            let named = match &of.task {
                Some(t) => {
                    let over = shared.over(&t.task).is_some();
                    let why = if over {
                        "the task is over"
                    } else {
                        "the task answers where others may read"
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
            shared.say_to_him(&here, line, "").await;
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
    /// Whether the task `t` goes on, and he alone reads where it answers: in its own place, else where it reports.
    async fn takes_his_words(&self, t: &Joined) -> bool {
        if self.over(&t.task).is_some() {
            return false;
        }
        match self.core.outbox.try_target(&t.session) {
            Ok(Some(at)) => self.is_his_alone(&at).await,
            _ => false,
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
    async fn not_passed(&self, here: &str, why: &str) {
        let line = format!("-# ⚠️ Your reply in the notify channel did not reach anyone: {why}. Say it in a conversation of yours instead.");
        self.say_to_him(here, line, "").await;
    }

    /// Said to him alone, of the session `from`: in an owner's DM, else in the place `here` while that is his alone. Else
    /// `here` has only that there was something to say.
    async fn say_to_him(&self, here: &str, line: String, from: &str) {
        if let Some(dm) = self.own_dm_place() {
            self.say_to(&dm, line, from);
        } else if self.is_his_alone(here).await {
            self.say_to(here, line, from);
        } else {
            self.say_to(here, UNSAID.into(), "");
        }
    }
}
