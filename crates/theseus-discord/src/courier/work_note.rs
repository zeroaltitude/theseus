//! One message a piece of work (build 325). What only tells the owner of a task (`outbox::BESIDE_KEY`) was a message each:
//! that it began, each task under it, how far it is. Now a piece of work, which is the task at the top with all that stands
//! under it, has one message, written over by what is told of it next: a line of how the whole stands, which code makes from
//! the board, and the newest word. The report of a task under another goes there too where it asks nothing
//! (`outbox::announces`). An edit never pings, so **the top task's own report is a message of its own**: it is the result he
//! waits for. So is all that fails or asks.
//!
//! The message is found by its key in the outbox's own record of what was delivered, so each lane that tells of the work
//! writes over the same one, and a restart loses none.

use serde_json::Value;
use theseus_core::outbox;
use theseus_protocol::work::{WorkKind, WorkView};

use super::{Lane, Write};
use crate::render::{clip, DISCORD_LIMIT};

/// Deeper than any task starts tasks.
const DEEPEST: usize = 16;

/// The line of how the whole stands.
fn head(top: &WorkView) -> String {
    let cost = (top.cost.as_ref()).map(|c| {
        format!(
            " · {}",
            theseus_protocol::spent_of(c.spent_usd, c.limit_usd)
        )
    });
    format!(
        "**{}** · {}{}",
        clip(&top.title, 80),
        clip(&top.attention.label, 80),
        cost.unwrap_or_default()
    )
}

impl Lane {
    /// The task at the top of the piece of work that `work` (`exe_…`) is part of, when that is another.
    pub(super) fn piece_of(&self, work: &str) -> Option<WorkView> {
        let core = &self.shared.core;
        let up = |id: &str| core.work_view(id).filter(|v| v.kind == WorkKind::Task);
        theseus_store::blocking(|| {
            let mut top = up(work)?;
            for _ in 0..DEEPEST {
                match top.parent.as_deref().and_then(up) {
                    Some(above) => top = above,
                    None => break,
                }
            }
            (top.id != work).then_some(top)
        })
    }

    /// The message a note is written to, where it is not one of its own: its piece of work's, where its producer says that it
    /// is quiet, so that a key that was used and an address that was read stay told; not what a person said (`apart`). Or the
    /// one that tells him in a turn how the work stands.
    pub(super) fn note_key(&mut self, body: &Value, w: &mut Write) {
        let passing = body["quiet"] == true && body["apart"] != true;
        if let Some(work) = outbox::beside(body).filter(|e| passing && e.starts_with("exe_")) {
            (w.key, w.content) = self.work_note(work, &w.content);
        }
        if let Some(turn) = body["status"].as_str() {
            w.key = format!("status:{turn}");
        }
    }

    /// The key and the words of what is told of `work`: its piece's message. A word of the top task's own says by itself what
    /// it is of.
    pub(super) fn work_note(&mut self, work: &str, said: &str) -> (String, String) {
        let (key, text) = match self.piece_of(work) {
            Some(top) => {
                let text = format!("{}\n{said}", self.shared.core.exits.text(&head(&top)).0);
                (format!("work:{}", top.id), clip(&text, DISCORD_LIMIT))
            }
            None => (format!("work:{work}"), said.to_string()),
        };
        if !self.msgs.contains_key(&key) {
            if let Some(at) = theseus_store::blocking(|| self.delivered(&key)) {
                self.touch(&key);
                self.msgs.insert(key.clone(), at);
            }
        }
        (key, text)
    }

    /// The message that was last delivered under `key`, by any lane.
    fn delivered(&self, key: &str) -> Option<(u64, u64)> {
        let posts = self.shared.core.kernel.outbox_actions().ok()?;
        posts.iter().rev().find_map(|a| {
            let m =
                (a.detail.as_ref()?["messages"].as_array()?.iter()).find(|m| m["key"] == key)?;
            let id = |k: &str| m[k].as_str()?.parse().ok();
            Some((id("channel")?, id("id")?))
        })
    }
}
