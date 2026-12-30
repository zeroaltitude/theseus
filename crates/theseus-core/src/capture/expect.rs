//! Which messages are the owner's own (theseus-slvl.5): `turn.submit` notes a
//! message that came from the CLI, the web UI or a binding by a person, and
//! the turn's inbound point takes the note. A message a job sent
//! (`opened_from`), one through the MCP server or an unnamed surface, a
//! prompt's, or one with files is never noted, so it is never captured: the
//! pack is not asked about it. The same rule the owner's route corrections
//! follow (`rpc/route_correct.rs`). In memory, and a minute long: a note no
//! turn took is dropped.

use std::sync::Mutex;
use std::time::{Duration, Instant};

const LIFE: Duration = Duration::from_secs(60);
/// How long a message's settings question is remembered: past the longest an
/// early judgment waits for its turn and then answers.
const ACT_LIFE: Duration = Duration::from_secs(600);

/// The messages noted and not yet taken: (session, text, noted at).
#[derive(Default)]
pub struct Expected(
    Mutex<Vec<(String, String, Instant)>>,
    Mutex<Vec<(String, String, Instant)>>,
    Mutex<Vec<(String, String)>>,
);

/// The turns whose own input node is kept, newest.
const INPUTS_KEPT: usize = 256;

impl Expected {
    pub fn note(&self, session: &str, text: &str) {
        let mut v = self.0.lock().unwrap_or_else(|e| e.into_inner());
        v.retain(|(_, _, at)| at.elapsed() < LIFE);
        v.push((session.to_string(), text.to_string(), Instant::now()));
    }

    /// Whether this message was noted; the note is spent.
    pub fn take(&self, session: &str, text: &str) -> bool {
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

impl Expected {
    /// `node` is the owner's own message that began turn `turn` (written after
    /// the turn's catch-up, never a message steered in while it ran): what a
    /// settings question of that turn puts to rest (`settled.rs`). In memory.
    pub fn note_input(&self, turn: &str, node: &str) {
        let mut v = self.2.lock().unwrap_or_else(|e| e.into_inner());
        v.retain(|(t, _)| t != turn);
        v.push((turn.to_string(), node.to_string()));
        if v.len() > INPUTS_KEPT {
            v.remove(0);
        }
    }

    /// The node of the owner's message that began `turn`, if it began with one.
    pub fn input_of(&self, turn: &str) -> Option<String> {
        let v = self.2.lock().unwrap_or_else(|e| e.into_inner());
        v.iter().find(|(t, _)| t == turn).map(|(_, n)| n.clone())
    }
}

impl Expected {
    /// The turn of this message put a settings question to the owner (issue
    /// 22): its words are an act asked, so capture leaves them be.
    pub fn note_act(&self, session: &str, node: &str) {
        let mut v = self.1.lock().unwrap_or_else(|e| e.into_inner());
        v.retain(|(_, _, at)| at.elapsed() < ACT_LIFE);
        v.push((session.to_string(), node.to_string(), Instant::now()));
    }

    /// Whether this message's turn put a settings question to the owner.
    pub fn acted_on(&self, session: &str, node: &str) -> bool {
        let mut v = self.1.lock().unwrap_or_else(|e| e.into_inner());
        v.retain(|(_, _, at)| at.elapsed() < ACT_LIFE);
        v.iter().any(|(s, n, _)| s == session && n == node)
    }
}
