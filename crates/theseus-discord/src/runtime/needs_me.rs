//! "What needs me", `/needs` and `/status` (build 325).
//!
//! The bot's line counts what waits for the owner, and a count must lead to the things it counts: five questions once stood
//! 12 to 21 hours up in his direct messages while the line said 5, and he could find none. So one word brings each card to
//! the bottom of his DM, once, with its buttons, and the copy far up says that it moved (`Outbox::bring_card`). What waits
//! and is no question (a task that asks by how it stands, a run that failed) has no card: it is listed, with what is
//! suggested. Both are read from the one list (`task.list`'s `needs`), so the number here is the number there.

use std::sync::Arc;

use theseus_protocol::needs_reason::NeedsReason;
use theseus_protocol::TaskListParams;

use super::{Place, Shared};

/// The answer where others read.
pub(super) const NOT_HERE: &str =
    "What waits for the owner is told in a place that is the owner's alone.";

/// A card posted this lately is still at the bottom: asked twice, he gets each card once.
const STILL_LOW_MS: u64 = 120_000;

/// Whether `text` is the word for it, whole: a sentence that holds it is a message for Theseus.
pub(super) fn words(text: &str) -> bool {
    let t = text.trim().trim_end_matches(['?', '!', '.']).to_lowercase();
    let t = t.replace('\u{2019}', "'");
    matches!(
        t.as_str(),
        "what needs me"
            | "needs me"
            | "what's waiting for me"
            | "what is waiting for me"
            | "what waits for me"
    )
}

/// The answer: how many cards came, and what has none. It fits one message.
fn answer(cards: usize, rest: &[NeedsReason]) -> String {
    let (failed, rest): (Vec<_>, Vec<_>) = rest.iter().partition(|r| r.failed);
    let mut out = match (cards, rest.len()) {
        (0, 0) => "Nothing waits for you.\n".into(),
        (0, _) => String::new(),
        (1, _) => "1 question waits for you; its card is below in our direct messages.\n".into(),
        (n, _) => {
            format!("{n} questions wait for you; their cards are below in our direct messages.\n")
        }
    };
    if !rest.is_empty() {
        out.push_str(&format!(
            "With no question to press, {} more:\n",
            rest.len()
        ));
    }
    let line = |r: &&NeedsReason| format!("- {}: {}\n", r.what, r.suggest);
    out.extend(rest.iter().map(line));
    if !failed.is_empty() {
        out.push_str(&format!("Failed, and not counted: {}\n", failed.len()));
        out.extend(failed.iter().map(line));
    }
    crate::render::clip(out.trim_end(), 1_900)
}

impl Shared {
    /// Bring every question that waits to the bottom of his DM, and say what else waits.
    pub(super) async fn needs_me(self: &Arc<Self>) -> String {
        let Some(dm) = self.owner_dm_place() else {
            return "No direct messages with you are set up, so there is no place for the cards: `theseus confirm` lists them.".into();
        };
        let core = self.core.clone();
        let read = tokio::task::spawn_blocking(move || -> Result<String, String> {
            let list = core
                .task_list(TaskListParams {
                    needs: true,
                    bare: true,
                    ..Default::default()
                })
                .map_err(|e| e.message)?;
            let (mut cards, mut rest) = (0, Vec::new());
            // Their ids are in the order they were asked: the newest lands lowest.
            for (id, why) in list.needs.unwrap_or_default() {
                match core.outbox.bring_card(&id, &dm, STILL_LOW_MS) {
                    Ok(true) => cards += 1,
                    Ok(false) => rest.push(why),
                    Err(e) => {
                        tracing::warn!(error = %format!("{e:#}"), question = %id, "a card was not brought to his DM");
                        rest.push(why);
                    }
                }
            }
            Ok(answer(cards, &rest))
        });
        match read.await {
            Ok(Ok(t)) => t,
            Ok(Err(e)) => format!("What waits for you could not be read: {e}"),
            Err(_) => "What waits for you could not be read.".into(),
        }
    }
}

impl Place {
    /// Whether the place is private and only owners are heard in it: what is said there is his, and his to read.
    pub(super) fn his_alone(&self) -> bool {
        self.shared.is_private(&self.target)
            && !self.users.is_empty()
            && self.users.iter().all(|u| self.shared.is_owner(*u))
    }

    /// `/status`: how the work stands, in a place that is his, and this conversation's own line.
    pub(super) async fn status(&self) -> String {
        let own = self.session_line().await;
        if !self.his_alone() {
            return own;
        }
        format!("{}-# {own}", self.shared.core.work_now().await)
    }

    async fn session_line(&self) -> String {
        if self.fresh {
            return format!(
                "No conversation yet here ({}): a fresh one starts with your next message.",
                self.label
            );
        }
        let Some(s) = self.shared.session_info(&self.session_id).await else {
            return format!("`{}` is not in the store.", self.session_id);
        };
        format!(
            "This place: `{}` ({}) · execution {} · {} turn(s) · ${:.4} · {} tool call(s) · {} waiting for approval{}",
            s.session_id,
            self.label,
            s.execution_state.as_deref().unwrap_or("?"),
            s.turns,
            s.cost_usd,
            s.tool_calls,
            s.pending_confirms,
            s.model.map(|m| format!(" · last model {m}")).unwrap_or_default()
        )
    }
}

#[cfg(test)]
#[path = "tests_needs_me.rs"]
mod tests;
