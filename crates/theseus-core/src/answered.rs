//! An answer given beside a turn that no turn has written yet (build 314; `docs/design/an-answer-at-once.md`): the message
//! and its answer as one record, META `answered.<session>.<answer's node>`, **in the frame that posts the answer**. The
//! frame that writes the two into the conversation ends it.
//!
//! So what he has read is never lost to the conversation:
//!
//! - **A live message holds its own record** ([`Hold`]) for as long as its request waits, and whichever turn takes the
//!   message in writes both.
//! - **One no request holds** (the daemon was killed, or the request went away) is written by the session's next turn,
//!   before anything else that turn reads (`turn/catch_up.rs`). The message is marked as taken in with it
//!   (`crate::taken`), so the same message brought again opens no turn. One brought again before that finds its record
//!   ([`find`]) and is not answered twice; the reader of missed messages
//!   leaves it to the turn of another that comes with it ([`of_message`]).
//! - **History shows it meanwhile** (`session.history`, its newest page): the surfaces that read history have the answer
//!   while the turn still works.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use theseus_store::{kinds, NewRecord, Store as _};

use crate::exchange::OwnerMark;
use crate::node::Node;
use crate::store::Store;

const PREFIX: &str = "answered.";

/// His message, and the answer he has read.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Answered {
    /// As a turn would write it, but for the turn.
    pub message: Node,
    pub answer: Node,
    /// The work still owes the message something.
    pub more: bool,
    /// The surface's messages it is made of (`crate::taken`).
    pub messages: Vec<String>,
    /// Its submission's mark (issue 44).
    pub mark: Option<OwnerMark>,
}

fn key(session: &str, answer: &str) -> String {
    format!("{PREFIX}{session}.{answer}")
}

impl Answered {
    fn key(&self) -> String {
        key(&self.answer.session_id, &self.answer.id)
    }

    pub fn record(&self) -> Result<NewRecord> {
        let r = NewRecord::json(kinds::META, Some(&self.key()), self)?;
        Ok(r.scoped(&self.answer.session_id))
    }
}

/// The record that ends it: the conversation holds `answer` now.
pub fn end(session: &str, answer: &str) -> NewRecord {
    NewRecord::delete_meta(&key(session, answer))
}

/// Those of `session`, oldest first, each with its place in the store.
pub fn of(store: &Store, session: &str) -> Result<Vec<(u64, Answered)>> {
    let mut out = Vec::new();
    for r in (store.inner()).latest_with_prefix(kinds::META, &format!("{PREFIX}{session}."))? {
        match r.decode::<Answered>() {
            Ok(a) => out.push((r.position, a)),
            Err(e) => {
                tracing::warn!(session_id = %session, error = %e, "an answer given beside a turn could not be read back");
            }
        }
    }
    out.sort_by_key(|(at, _)| *at);
    Ok(out)
}

/// The record, by its key, that holds the surface's message `message`: messages of one record are brought again together.
pub fn of_message(store: &Store, message: &str) -> Result<Option<String>> {
    let all = store.inner().latest_with_prefix(kinds::META, PREFIX)?;
    let mut all = all.iter().filter_map(|r| r.decode::<Answered>().ok());
    let its = all.find(|a| a.messages.iter().any(|m| m == message));
    Ok(its.map(|a| a.key()))
}

/// The records that a waiting request, or the turn that writes one, holds.
#[derive(Debug, Default)]
pub struct Held(Mutex<HashSet<String>>);

/// One record's hold: it is its holder's until this drops.
#[derive(Debug)]
pub struct Hold {
    held: Arc<Held>,
    key: String,
}

impl Held {
    /// Hold `a`; none where somebody does already.
    pub fn hold(self: &Arc<Self>, a: &Answered) -> Option<Hold> {
        let key = a.key();
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        held.insert(key.clone()).then(|| Hold {
            held: self.clone(),
            key,
        })
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        let mut held = self.held.0.lock().unwrap_or_else(PoisonError::into_inner);
        held.remove(&self.key);
    }
}

/// The answer that the message made of just `messages`, brought again, has had, held. One that comes with others is not
/// told by its answer: the next turn writes it by itself, before them.
pub fn find(
    store: &Store,
    held: &Arc<Held>,
    session: &str,
    messages: &[String],
) -> Result<Option<(Answered, Hold)>> {
    if messages.is_empty() {
        return Ok(None);
    }
    let all = of(store, session)?.into_iter().map(|(_, a)| a);
    let its = |a: &Answered| {
        a.messages.len() == messages.len() && a.messages.iter().all(|m| messages.contains(m))
    };
    Ok(all
        .filter(its)
        .find_map(|a| held.hold(&a).map(|hold| (a, hold))))
}
