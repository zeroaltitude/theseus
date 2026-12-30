//! Which messages are the owner's own words, for what reads them after the turn has begun: the card's observer
//! (`card/observe.rs`, theseus-6f8t0) and `todo.v1`, whose heard mentions become tasks of his (issue 167).
//!
//! `turn.submit` notes a message (`rpc/own_words.rs`): one a person sent from the CLI, the web UI or a binding, never
//! one a job sent (`opened_from`), a prompt's, one with files, or one through the MCP server or an unnamed surface. The
//! turn's inbound point takes the note. In memory, and a minute long: a note no turn took is dropped.

use std::collections::{HashSet, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::places::PlaceClass;

const LIFE: Duration = Duration::from_secs(60);
/// The owner's own message nodes kept, newest.
const OWNED_KEPT: usize = 8192;

/// The one rule for whose words these are: the CLI and the web UI (no place)
/// and a DM with an owner (a DM's class is private only for an owner's). A
/// guild channel bound private is not one: anyone it lets in writes there.
pub fn owner_alone(class: PlaceClass, place: Option<&str>) -> bool {
    class == PlaceClass::Private && place.is_none_or(|p| p.starts_with("discord:dm:"))
}

/// Messages noted and not yet taken: (session, text, noted at).
#[derive(Default)]
struct Notes(Mutex<Vec<(String, String, Instant)>>);

impl Notes {
    fn note(&self, session: &str, text: &str) {
        let mut v = self.0.lock().unwrap_or_else(|e| e.into_inner());
        v.retain(|(_, _, at)| at.elapsed() < LIFE);
        v.push((session.to_string(), text.to_string(), Instant::now()));
    }

    /// Whether this message was noted; the note is spent.
    fn take(&self, session: &str, text: &str) -> bool {
        let mut v = self.0.lock().unwrap_or_else(|e| e.into_inner());
        v.retain(|(_, _, at)| at.elapsed() < LIFE);
        match v.iter().position(|(s, t, _)| s == session && t == text) {
            Some(i) => {
                v.remove(i);
                true
            }
            None => false,
        }
    }
}

/// The nodes of the owner's own messages: a node does not say
/// whether a job sent it, so the exchange-end observer reads only the ones
/// the inbound step marked. In memory: after a restart the earlier ones are
/// not marked, and the observer leaves them out rather than guess.
#[derive(Default)]
struct Owned {
    order: VecDeque<String>,
    set: HashSet<String>,
}

/// The owner's own messages, as noted and as marked.
#[derive(Default)]
pub struct OwnWords {
    /// For the observer.
    owner: Notes,
    owned: Mutex<Owned>,
    /// For `todo.v1`.
    his: Notes,
}

impl OwnWords {
    /// A message that is the owner's own by the rule above, for the observer.
    pub fn note_owner(&self, session: &str, text: &str) {
        self.owner.note(session, text);
    }

    /// Whether this message was noted for the observer; the note is spent.
    pub fn take_owner(&self, session: &str, text: &str) -> bool {
        self.owner.take(session, text)
    }

    /// The node written for a message taken by [`OwnWords::take_owner`].
    pub fn mark_owner(&self, node: &str) {
        let mut o = self.owned.lock().unwrap_or_else(|e| e.into_inner());
        if o.set.insert(node.to_string()) {
            o.order.push_back(node.to_string());
            if o.order.len() > OWNED_KEPT {
                if let Some(old) = o.order.pop_front() {
                    o.set.remove(&old);
                }
            }
        }
    }

    /// Whether `node` is a marked owner message.
    pub fn is_owner(&self, node: &str) -> bool {
        self.owned
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set
            .contains(node)
    }

    /// A message the owner typed himself, wherever he is known to be himself (issue 167): a channel too, where the platform says
    /// that it is he. What he mentions there becomes a task of his.
    pub fn note_his(&self, session: &str, text: &str) {
        self.his.note(session, text);
    }

    /// Whether this message was noted by [`OwnWords::note_his`]; the note is spent.
    pub fn take_his(&self, session: &str, text: &str) -> bool {
        self.his.take(session, text)
    }
}
