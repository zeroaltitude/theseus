//! Which messages of a chat surface a session has taken in, by the surface's
//! own ids (build 313).
//!
//! A message a person types while the daemon is down, or in the moment before
//! it is killed, is read from Discord afterwards (`theseus-discord`'s
//! `runtime/missed.rs`). What tells that read a message it must not run again
//! is the record here: META `msg.taken.discord.<message id>`, **in the frame
//! that writes the message's node**, a steered one's too. So there is no
//! moment in which a message is in a session and not marked, or marked and in
//! no session. (`msg.origin.<node>` is the same fact the other way round, and
//! holds one message of the several a turn may take.)
//!
//! The binding ends a mark once everything up to its message is dealt with,
//! so the marks standing are those of the last few messages.

use anyhow::Result;
use theseus_store::{kinds, NewRecord};

use crate::store::Store;

const PREFIX: &str = "msg.taken.discord.";

fn key(message: &str) -> String {
    format!("{PREFIX}{message}")
}

/// The marks of `messages`, taken in by the node `node`, for the frame that
/// writes the node.
pub fn records(messages: &[String], node: &str) -> Vec<NewRecord> {
    messages
        .iter()
        .filter_map(|m| NewRecord::json(kinds::META, Some(&key(m)), &node).ok())
        .collect()
}

/// Whether a session has taken in the Discord message `message`.
pub fn is(store: &Store, message: u64) -> Result<bool> {
    let node: Option<String> = store.get_meta(&key(&message.to_string()))?;
    Ok(node.is_some())
}

/// The records that end the marks of `messages`.
pub fn ends(messages: &[u64]) -> Vec<NewRecord> {
    (messages.iter())
        .map(|m| NewRecord::delete_meta(&key(&m.to_string())))
        .collect()
}
