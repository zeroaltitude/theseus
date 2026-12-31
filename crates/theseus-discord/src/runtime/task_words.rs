//! His words in a task's place always get an answer there (build 306). A child of `runtime`; `threads::join_task` calls it.
//!
//! A message in a task's thread or channel goes to the task, whose model answers it. Three times no model does, and the place
//! answers itself, at once:
//!
//! - **The task is over** ([`Shared::over`], by the kernel's own word: the board may not have told this place). The place says
//!   how it ended and where the message went, before the conversation that started it takes the message: that conversation may
//!   be in the middle of a long turn. A place that still stands as a running task's is closed with it ([`Shared::close_over`]).
//! - **The task took it and could not call its model**: it waits at a budget, or it is held ([`Shared::kept_line`]).
//! - **`close this`** ([`asks_to_close`]) from the owner. The whole message is the word, so nothing is read into a sentence, and
//!   a question is none. It counts in a private place alone. A task that works or waits is stopped as its Stop does; the place is closed. The first line of a
//!   task's channel says so, and its index post in the forum takes the word too ([`Shared::index_words`]).
//!
//! How a task ended is said only where its end may be written (`forum/ended.rs`, [`Shared::may_tell_end`]): in a private task's
//! place that others can read now, the answer says where the message went and no more.
//!
//! The conversation that started the task may have left its place (`/new`): then the one that is there now hears the message
//! ([`Shared::hearer`]), since an answer in a conversation without a place is read by nobody.

use std::sync::Arc;

use theseus_core::node::Body;
use theseus_kernel::ExecState;
use theseus_protocol::work::{WorkState, WorkView};

use super::threads::{Joined, Next, PlaceKind};
use super::Shared;

/// The hint in the first line of a task's channel. A thread and a post have the task's controls under their first message.
pub(super) const CLOSE_HINT: &str = "`close this` stops the task and closes this channel";

/// What a word to close is answered with where others can read it.
const NOT_HERE: &str = "-# Others can see this place, so `close this` does nothing here. In our DM, `/tasks` shows this task with its \
                        buttons.";

/// Whether all of `text` asks to close the place it is in.
pub(super) fn asks_to_close(text: &str) -> bool {
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .filter(|w| w != "please")
        .collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let asked = matches!(
        words.as_slice(),
        ["close"]
            | ["close", "it" | "this"]
            | ["close", "this" | "the", "task" | "channel" | "thread"]
    );
    asked && !text.contains('?')
}

/// How a task that is over ended, in words for its place.
fn how(state: WorkState) -> &'static str {
    match state {
        WorkState::Done => "it is done",
        WorkState::Cancelled => "it was stopped",
        _ => "it failed",
    }
}

impl Shared {
    /// How the task ended, by the kernel; none while it goes on.
    pub(super) fn over(&self, task: &str) -> Option<WorkState> {
        let e = theseus_store::blocking(|| self.core.kernel.execution(task));
        match e.ok().flatten()?.state {
            ExecState::Complete => Some(WorkState::Done),
            ExecState::Cancelled => Some(WorkState::Cancelled),
            ExecState::Failed | ExecState::BudgetExhausted => Some(WorkState::Failed),
            _ => None,
        }
    }

    /// What the place `target` says of a task that is over.
    fn over_line(&self, to: &Joined, state: WorkState, target: &str) -> String {
        let row = (self.task_threads.all().into_iter())
            .find(|m| m.task == to.task && target == format!("discord:channel:{}", m.thread));
        let place = match row.map(|m| (m.kind, m.ended_ms.is_some())) {
            Some((PlaceKind::Channel, false)) => " This channel goes under *done* now.",
            Some((PlaceKind::Channel, true)) => " This channel stands under *done*.",
            _ => "",
        };
        format!("This task is over: {}.{place}", how(state))
    }

    /// A message for the task, before anything takes it: when the task is over the place says so at once and is closed. Whether
    /// it is, and the conversation that hears the message then.
    pub(super) async fn told_if_over(
        self: &Arc<Self>,
        to: &Joined,
        target: &str,
        (channel, owner): (Option<u64>, bool),
    ) -> (bool, String) {
        let (hears, at) = self.hearer(to, channel, owner);
        let over = self.over(&to.task);
        if let Some(state) = over {
            let channel = target.strip_prefix("discord:channel:");
            let tells = channel
                .and_then(|c| c.parse().ok())
                .is_none_or(|c| self.may_tell_end(&to.task, c));
            match tells {
                true => self.say_over(to, state, (target, at.as_deref())),
                // A private place's task, where others read now: how it ended is not theirs to know.
                false => {
                    let line =
                        "-# ↪ Your message: sent to the conversation that started this task.";
                    self.say_to(target, line.into(), &to.session);
                }
            }
            self.close_over(to, state).await;
        }
        (over.is_some(), hears)
    }

    /// The task took the message of `author`, and the turn that heard it has ended. Where no model said a word after it, the
    /// place does.
    pub(super) fn took(&self, to: &Joined, target: &str, author: &str) {
        if let Some(line) = self.unanswered(to, author) {
            self.say_to(target, line, &to.session);
        }
    }

    /// What there is to say to `author`, whose message the task took and no model answered.
    pub(super) fn unanswered(&self, to: &Joined, author: &str) -> Option<String> {
        let line = self.kept_line(to);
        line.filter(|_| !self.answered(&to.session, author))
    }

    /// Whether the session holds text of its model's after the last message of `author`. What a turn said before his message
    /// joined it answers nothing.
    fn answered(&self, session: &str, author: &str) -> bool {
        let nodes = theseus_store::blocking(|| self.core.store.session_nodes(session));
        let nodes = nodes.unwrap_or_default();
        let after = nodes.iter().rev().take_while(|(_, n)| {
            !(matches!(n.body, Body::UserMessage { .. }) && n.author.as_deref() == Some(author))
        });
        let says = |b: &serde_json::Value| {
            let text = b["text"].as_str().filter(|_| b["type"] == "text");
            text.is_some_and(|t| !t.trim().is_empty())
        };
        after.into_iter().any(|(_, n)| match &n.body {
            Body::AssistantMessage { blocks, .. } => blocks.iter().any(says),
            _ => false,
        })
    }

    /// Say it, and where the message went: `heard` is the place of the conversation that takes it, if it has one.
    fn say_over(&self, to: &Joined, state: WorkState, (target, heard): (&str, Option<&str>)) {
        let at = match heard {
            Some(h) if h == target => String::new(),
            Some(h) => match h.strip_prefix("discord:channel:") {
                Some(c) => format!(" (<#{c}>), which answers there"),
                None => " (our DM), which answers there".into(),
            },
            None => String::new(),
        };
        let line = format!(
            "{}\n-# ↪ Your message: sent to the conversation that started it{at}.",
            self.over_line(to, state, target)
        );
        self.say_to(target, line, &to.session);
    }

    /// The conversation that hears a message for a task that is over, and its place: the one that started the task, else the one
    /// that is in that place now, else, for the owner's words alone, the one in his DM.
    pub(super) fn hearer(
        &self,
        to: &Joined,
        channel: Option<u64>,
        owner: bool,
    ) -> (String, Option<String>) {
        let outbox = &self.core.outbox;
        if let Some(at) = outbox.target(&to.parent_session) {
            return (to.parent_session.clone(), Some(at));
        }
        let started = channel.and_then(|c| self.made_from(c));
        let his = owner.then(|| self.owner_dm_place()).flatten();
        let places = started.into_iter().chain(his);
        for at in places {
            let key = at.strip_prefix("discord:").unwrap_or(&at);
            if let Ok(Some(session)) = outbox.place_session(key) {
                return (session, Some(at));
            }
        }
        (to.parent_session.clone(), None)
    }

    /// The place of a task that is over is closed, as its end closes it: nothing when that was done, or is under way.
    async fn close_over(self: &Arc<Self>, to: &Joined, state: WorkState) {
        let Some(v) = self.ended_view(to, state) else {
            return;
        };
        if let Next::Finish(m, mark) = self.task_threads.next(&v, None, false) {
            self.end_row(m, mark, v).await;
        }
    }

    /// The task's view as it is over: the board's own, put right where it was not told of the end.
    fn ended_view(&self, to: &Joined, state: WorkState) -> Option<WorkView> {
        let mut v = match self.tasks.view(&to.task) {
            Some(v) if v.state.ended() => return Some(v),
            Some(v) => v,
            // The board let it go.
            None => {
                let now = theseus_protocol::now_unix_ms();
                let bare = serde_json::json!({
                    "id": to.task, "kind": "task", "position": 0, "at_ms": now, "root": to.task,
                    "session_id": to.session, "title": to.title, "state": state,
                    "attention": {"level": "idle", "label": "", "since_ms": now},
                    "started_at_ms": 0, "state_since_ms": now,
                });
                match serde_json::from_value(bare) {
                    Ok(v) => v,
                    Err(e) => {
                        self.board.error("task place", Some(&to.session), e);
                        return None;
                    }
                }
            }
        };
        (v.state, v.question, v.doing) = (state, None, None);
        v.ended_at_ms = Some(theseus_protocol::now_unix_ms());
        Some(v)
    }

    /// `close this`: the task is stopped if it still goes on, and its place is closed.
    pub(super) async fn close_for_him(self: &Arc<Self>, to: &Joined, target: &str, by: &str) {
        let (line, over) = self.closing(to, target, by).await;
        self.say_to(target, line, &to.session);
        if let Some(state) = over {
            self.close_over(to, state).await;
        }
    }

    /// Stop the task for a word to close it in `target`, unless it is over: what the place says of it, and how the task ended.
    async fn closing(&self, to: &Joined, target: &str, by: &str) -> (String, Option<WorkState>) {
        // As the board's Stop: only from a place nobody else reads.
        if !self.is_private(target) {
            return (NOT_HERE.into(), None);
        }
        if let Some(state) = self.over(&to.task) {
            return (self.over_line(to, state, target), Some(state));
        }
        let stop = theseus_protocol::TaskCancelParams {
            task: to.session.clone(),
            author: Some(by.to_string()),
        };
        let stopped = self
            .rpc
            .call::<_, theseus_protocol::TaskCancelResult>(
                theseus_protocol::method::TASK_CANCEL,
                stop,
            )
            .await;
        match stopped {
            Ok(_) => ("Closed: I stopped this task.".into(), self.over(&to.task)),
            Err(e) => (format!("⚠️ I could not close this: {}", e.message), None),
        }
    }

    /// The owner's words in a task's index post, where no lane writes: `close` closes the task as in its own place, and of one
    /// that is over they are told so. None for a post whose task works on, or that no record names.
    pub(super) async fn index_words(
        self: &Arc<Self>,
        channel: u64,
        by: &str,
        close: bool,
    ) -> Option<String> {
        let guild = self.place_bits.trusted_guild()?;
        // The post of a task with a channel of its own is no place of the task's: known from its row, once it is asked about.
        if self.made_at(channel).is_none() {
            let task = self.task_posts.task_of_post(channel)?;
            let m = (self.task_threads.all().into_iter()).find(|m| m.task == task)?;
            let parent = self.made_from(m.thread)?;
            self.remember_post((&m.task, &m.session), channel, &parent, m.private);
        }
        let p = self.know_made_place(channel, guild).await?;
        let to = Joined {
            title: p.name,
            task: p.task,
            session: p.session,
            parent_session: p.parent_session,
        };
        let target = format!("discord:channel:{channel}");
        if close {
            let (line, over) = self.closing(&to, &target, by).await;
            if let Some(state) = over {
                self.close_over(&to, state).await;
            }
            return Some(line);
        }
        let state = self.over(&to.task)?;
        if !self.may_tell_end(&to.task, channel) {
            return None;
        }
        let at = match p.parent.strip_prefix("discord:channel:") {
            Some(c) => format!("<#{c}>"),
            None => "our DM".into(),
        };
        let over = self.over_line(&to, state, &target);
        let worked = (self.task_posts.index_of(channel).filter(|l| !l.is_empty()))
            .map(|l| format!(" It worked in {l}."))
            .unwrap_or_default();
        Some(format!("-# {over}{worked} Write in {at} about it."))
    }

    /// What the place says when the task took his message and its turn ended without a word: that it has it, what it waits for,
    /// and what lets it go on. None when nothing holds it.
    fn kept_line(&self, to: &Joined) -> Option<String> {
        theseus_store::blocking(|| {
            let e = self.core.kernel.execution(&to.task).ok().flatten()?;
            if e.state.is_terminal() {
                return None;
            }
            let pursued = theseus_core::pursuit::read(&self.core.store, &to.session);
            let asks = pursued.ok().flatten().filter(|p| p.is_open());
            let why = match asks.and_then(|p| p.question) {
                _ if e.budget.question.is_some() => {
                    "This task can call no model until you answer its card here: then it reads yours.".into()
                }
                Some(q) => format!(
                    "This task waits on you: {} ▶️ on a message here lets it go on, and it reads yours then.",
                    self.core.exits.text(q.trim()).0
                ),
                None if self.tasks.view(&to.task).is_some_and(|v| v.paused) => {
                    "This task is paused: ▶️ on a message here lets it go on, and it reads yours then.".into()
                }
                None => return None,
            };
            Some(format!(
                "I have your message. {why}\n-# `close this` stops the task."
            ))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::asks_to_close;

    #[test]
    fn a_word_to_close_is_the_whole_message_and_no_question() {
        for yes in [
            "close this",
            "Close this.",
            "close",
            "please close this channel",
            "Close the task, please!",
            "close it",
            "CLOSE THIS THREAD",
        ] {
            assert!(asks_to_close(yes), "{yes}");
        }
        for no in [
            "Is this closable?",
            "close this?",
            "close the reef on the chart",
            "do not close this",
            "close this when the reef is charted",
            "we are close",
            "",
        ] {
            assert!(!asks_to_close(no), "{no}");
        }
    }
}
