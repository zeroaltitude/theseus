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
//!   a question is none. A task that works or waits is stopped as its Stop does; the place is closed. The first line of a
//!   task's channel says so.
//!
//! The conversation that started the task may have left its place (`/new`): then the one that is there now hears the message
//! ([`Shared::hearer`]), since an answer in a conversation without a place is read by nobody.

use std::sync::Arc;

use theseus_kernel::ExecState;
use theseus_protocol::work::{WorkState, WorkView};

use super::threads::{Joined, Next, PlaceKind};
use super::Shared;

/// The hint in the first line of a task's channel.
pub(super) const CLOSE_HINT: &str = "`close this` stops the task and closes this channel";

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

    /// Say it, and where the message went: `heard` is the place of the conversation that takes it, if it has one.
    pub(super) fn say_over(
        &self,
        to: &Joined,
        state: WorkState,
        (target, heard): (&str, Option<&str>),
    ) {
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
    pub(super) async fn close_over(self: &Arc<Self>, to: &Joined, state: WorkState) {
        let Some(v) = self.ended_view(to, state) else {
            return;
        };
        if let Next::Finish(m, mark) = self.task_threads.next(&v, None, false) {
            self.finish_task_thread(m, mark, v).await;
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
        if let Some(state) = self.over(&to.task) {
            self.say_to(target, self.over_line(to, state, target), &to.session);
            return self.close_over(to, state).await;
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
        let line = match &stopped {
            Ok(_) => "Closed: I stopped this task.".to_string(),
            Err(e) => format!("⚠️ I could not close this: {}", e.message),
        };
        self.say_to(target, line, &to.session);
        if let Some(state) = self.over(&to.task) {
            self.close_over(to, state).await;
        }
    }

    /// What the place says when the task took his message and its turn ended without a word: that it has it, what it waits for,
    /// and what lets it go on. None when nothing holds it.
    pub(super) fn kept_line(&self, to: &Joined) -> Option<String> {
        theseus_store::blocking(|| {
            let e = self.core.kernel.execution(&to.task).ok().flatten()?;
            if e.state.is_terminal() {
                return None;
            }
            let pursued = theseus_core::pursuit::read(&self.core.store, &to.session);
            let asks = pursued.ok().flatten().filter(|p| p.is_open());
            let why = match asks.and_then(|p| p.question) {
                _ if e.budget.question.is_some() => {
                    "This task can call no model until you answer its card here: then it reads it.".into()
                }
                Some(q) => format!(
                    "This task waits on you: {} It reads it when it goes on (▶️ on a message here).",
                    self.core.exits.text(q.trim()).0
                ),
                None if self.tasks.view(&to.task).is_some_and(|v| v.paused) => {
                    "This task is paused: it reads it when it goes on (▶️ on a message here).".into()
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
