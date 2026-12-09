//! Groups of similar calls (issue 98): one answered card covers a conversation's calls of one kind like one call,
//! for some hours, so a review loop is not asked forty times for what is, in substance, one decision.
//!
//! - **What a group is.** A conversation or a task (one session, and no other), a kind (`call_kind.v1`'s answer:
//!   posts on pull requests, or plain pushes with posts; never work on this machine alone), and the one call the
//!   owner allowed, whole. It covers a later call only when Jev, asked about that later call with the group's own
//!   call beside it, says at each question's confirm bar that it is of the same kind, the same as the group's call,
//!   in the same repository, and nothing beyond it, and that no step of it is beyond recall. The group's call never changes: a
//!   covered call does not become the group's call, so a group cannot drift a call at a time.
//! - **What it covers.** Undo's raise of a program call, and nothing else: [`ToolRuntime::grouped`] is asked only
//!   where `undo` would raise the order's own decision to a card. The floor, a place's ceiling, a tightening, a
//!   granted secret, `[policy.tools]`, the GitHub acts' own ask, `proc.sudo` and every other layer keep their word,
//!   and a session the `injection` flag marks is covered by no group. A covered call runs with a notice that names
//!   the group and how to end it.
//! - **What it never covers.** A call of kind `other`, a call any step of which is judged final (a merge, a forced
//!   push, a deletion, a dismissed review, a sent message), a call judged unsure, a call of another
//!   kind, and any call of another conversation or task: those raise the card as before.
//! - **Who makes one.** Only the owner's own press of the card's second button, in person (his DM, his terminal or
//!   the web UI; never an agent's or a job's process, never a channel, never a yes in words), on the card of a call
//!   whose own judgment named a kind a group holds and said it was not final. The daemon offers the pattern itself and
//!   takes an answer only when it echoes it.
//! - **How long.** [`TTL_HOURS`] hours, at most [`MAX_GROUPS`] standing in one conversation; `grants.end` (`theseus
//!   grants end ID`) ends one at once, and a restart ends every one.

pub mod gate;
pub mod hint;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_core;

use std::collections::HashMap;
use std::sync::Mutex;

use serde_json::Value;
use sha2::{Digest, Sha256};
use theseus_protocol::grants::GrantOffer;

pub use crate::judge::call_kind::Kind;

/// How long a group lasts, in hours.
pub const TTL_HOURS: u64 = 8;
/// The most groups one conversation holds at once: past it a card offers none.
pub const MAX_GROUPS: usize = theseus_judge::builders::CALL_KIND_GROUPS;
/// How long a card's offer is kept for its press, from the raise: a card older than this offers no group.
pub const OFFER_TTL_MS: u64 = 24 * 3_600_000;
/// The most offers kept at once, across conversations; the oldest go first.
const MAX_OFFERS: usize = 256;
/// A group's call as Jev and the owner read it, at most, in characters: the state's own bound for it, so a group's
/// call is never cut.
pub const CALL_CHARS: usize = theseus_judge::builders::GROUP_CALL_CHARS;

/// A covered call's notice `setting` begins so.
pub const SETTING: &str = "ran under a group you allowed: ";

/// One group the owner allowed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    /// `grp_...`: what `grants.end` takes.
    pub id: String,
    pub kind: Kind,
    /// The call he allowed, as the plan summarised it, clipped.
    pub call: String,
    /// The judgment that read that call.
    pub judgment: String,
    pub until_ms: u64,
}

impl Group {
    /// The group in words: its kind and the call it is like.
    pub fn words(&self) -> String {
        format!("{} like `{}`", self.kind.words(), clip(&self.call, 160))
    }
}

/// What a raised call's card may offer, kept for the owner's press.
#[derive(Debug, Clone)]
struct Offer {
    kind: Kind,
    call: String,
    judgment: String,
    at_ms: u64,
}

/// The groups, the cards' offers, and the steering lines waiting for their results: in memory only.
#[derive(Default)]
pub struct Board {
    groups: Mutex<HashMap<String, Vec<Group>>>,
    offers: Mutex<HashMap<(String, String), Offer>>,
    hints: Mutex<HashMap<String, String>>,
}

impl Board {
    /// The groups standing in `session` at `now_ms`, oldest first. An ended or lapsed one is gone.
    pub fn open(&self, session: &str, now_ms: u64) -> Vec<Group> {
        let mut all = self.groups.lock().unwrap();
        let Some(v) = all.get_mut(session) else {
            return Vec::new();
        };
        v.retain(|g| g.until_ms > now_ms);
        v.clone()
    }

    /// Every group standing at `now_ms`, with its session.
    pub fn all(&self, now_ms: u64) -> Vec<(String, Group)> {
        let mut all = self.groups.lock().unwrap();
        all.retain(|_, v| {
            v.retain(|g| g.until_ms > now_ms);
            !v.is_empty()
        });
        all.iter()
            .flat_map(|(s, v)| v.iter().map(move |g| (s.clone(), g.clone())))
            .collect()
    }

    /// A raised call's offer, for its card: `call` is the call's digest ([`digest`]), `summary` the words the call was
    /// judged in, which the group keeps whole. A call whose words are past [`CALL_CHARS`] offers nothing: a group's
    /// call is never shown to a later judgment cut (review r1).
    pub(crate) fn offer(
        &self,
        session: &str,
        call: &str,
        kind: Kind,
        summary: &str,
        judgment: &str,
    ) {
        if summary.chars().count() > CALL_CHARS {
            return;
        }
        let now = theseus_protocol::now_unix_ms();
        let mut all = self.offers.lock().unwrap();
        all.retain(|_, o| now.saturating_sub(o.at_ms) < OFFER_TTL_MS);
        if all.len() >= MAX_OFFERS {
            if let Some(oldest) = all
                .iter()
                .min_by_key(|(_, o)| o.at_ms)
                .map(|(k, _)| k.clone())
            {
                all.remove(&oldest);
            }
        }
        all.insert(
            (session.to_string(), call.to_string()),
            Offer {
                kind,
                call: summary.to_string(),
                judgment: judgment.to_string(),
                at_ms: now,
            },
        );
    }

    /// The kind a card of `session`'s call `call` (its digest) offers: none past [`OFFER_TTL_MS`], or when the
    /// session already holds [`MAX_GROUPS`].
    pub fn offered(&self, session: &str, call: &str, now_ms: u64) -> Option<Kind> {
        if self.open(session, now_ms).len() >= MAX_GROUPS {
            return None;
        }
        let all = self.offers.lock().unwrap();
        let o = all.get(&(session.to_string(), call.to_string()))?;
        (now_ms.saturating_sub(o.at_ms) < OFFER_TTL_MS).then_some(o.kind)
    }

    /// The owner's press made a group of the offer on `session`'s call `call`, if `kind` is the offer's. Only
    /// `rpc/call_groups.rs` and tests call this.
    pub(crate) fn grant(
        &self,
        session: &str,
        call: &str,
        kind: Kind,
        now_ms: u64,
    ) -> Option<Group> {
        // The cap is checked and the group put under one hold of the board, so two presses at once cannot pass it
        // together (review r1); the offer is taken only once the cap has room.
        let mut groups = self.groups.lock().unwrap();
        let standing = groups.entry(session.to_string()).or_default();
        standing.retain(|g| g.until_ms > now_ms);
        if standing.len() >= MAX_GROUPS {
            return None;
        }
        let o = {
            let mut all = self.offers.lock().unwrap();
            let key = (session.to_string(), call.to_string());
            let fresh = all
                .get(&key)
                .is_some_and(|o| o.kind == kind && now_ms.saturating_sub(o.at_ms) < OFFER_TTL_MS);
            if !fresh {
                return None;
            }
            all.remove(&key)?
        };
        let g = Group {
            id: format!("grp_{}", uuid::Uuid::now_v7().simple()),
            kind,
            call: o.call,
            judgment: o.judgment,
            until_ms: now_ms + TTL_HOURS * 3_600_000,
        };
        standing.push(g.clone());
        Some(g)
    }

    /// End the group `id`: its session and the group, or none when no such group stands.
    pub fn end(&self, id: &str) -> Option<(String, Group)> {
        let mut all = self.groups.lock().unwrap();
        for (s, v) in all.iter_mut() {
            if let Some(at) = v.iter().position(|g| g.id == id) {
                return Some((s.clone(), v.remove(at)));
            }
        }
        None
    }

    /// The steering line for the call `correlation_id`, kept until its result takes it ([`hint`]).
    pub(crate) fn put_hint(&self, correlation_id: &str, line: String) {
        let mut all = self.hints.lock().unwrap();
        // A line no result took (the call failed to start, the result was written before the line came) is not
        // kept forever: past a few hundred, the board starts over.
        if all.len() >= MAX_OFFERS {
            all.clear();
        }
        all.insert(correlation_id.to_string(), line);
    }

    /// The steering line waiting for the call's result, taken.
    pub(crate) fn take_hint(&self, correlation_id: &str) -> Option<String> {
        self.hints.lock().unwrap().remove(correlation_id)
    }
}

/// A call by its tool and input, as the gate and a card both read them: the first sixteen hex digits of the SHA-256
/// of the two. A card names a call by it, never by its words.
pub fn digest(tool: &str, input: &Value) -> String {
    let mut h = Sha256::new();
    h.update(tool.as_bytes());
    h.update(b"\n");
    h.update(input.to_string().as_bytes());
    let hex = format!("{:x}", h.finalize());
    hex[..16].to_string()
}

/// The offer a card for `session`'s call makes: only one undo raised (the board kept an offer for it), only when the
/// call waits for approval and the floor did not make it wait.
pub fn offer_for(
    board: &Board,
    session: &str,
    tool: &str,
    input: &Value,
    approve: bool,
    floor: bool,
) -> Option<GrantOffer> {
    if !approve || floor {
        return None;
    }
    let call = digest(tool, input);
    let kind = board.offered(session, &call, theseus_protocol::now_unix_ms())?;
    Some(GrantOffer::group(kind.id(), kind.words(), &call, TTL_HOURS))
}

/// The kind and call an offer's pattern names.
pub fn of_pattern(pattern: &str) -> Option<(Kind, String)> {
    let (kind, call) = pattern.split_once(" like ")?;
    Some((Kind::of_id(kind)?, call.to_string()))
}

/// `s` cut to `max` characters, with an ellipsis when cut.
fn clip(s: &str, max: usize) -> String {
    let s = s.trim();
    match s.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", &s[..at]),
        None => s.to_string(),
    }
}
