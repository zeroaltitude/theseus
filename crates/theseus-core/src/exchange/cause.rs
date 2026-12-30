//! Whose doing a turn is, followed back to the message that caused it.
//!
//! `others_in` judges a turn no person wrote in (a wake's, a task's report's, a job's) by the last
//! person's message in the conversation. That is not who caused it: a guest's turn sets a wake, the
//! owner writes about something else, and the wake then fires. [`owners`] follows the turn itself
//! back: the wake or the task to the call that made it, a result to the call it answers, the call to
//! its turn, and that turn to what opened it. It is the owner's only when every end of that walk is
//! shown to be his message or his prompt, a turn that was left unfinished included in the one after it. Anything else is not: a guest's, an agent's or a job's
//! message, a wake or a report whose origin was not kept (an older build's), a call that is not in the
//! conversation, a history that cannot be read.
//!
//! What it reads besides the transcript is one small record beside the node of each wake and report a
//! turn takes in (`cause.<node>`), written in the node's own frame, and one for a wake the harness set
//! for a turn without a call of its own (`cause.<wake>`, a promise's). `proc.sudo` reads it
//! (`sudo::unowned`).

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use theseus_store::{kinds, NewRecord};

use super::{mark, prompt_owned, Peer, OWNER};
use crate::node::{Body, Origin};
use crate::session::SessionRecord;
use crate::store::{Store, Transcript};
use crate::stub::{Kind, Stub};

/// The key of a cause: `cause.<node id>`, or `cause.<wake id>`.
const PREFIX: &str = "cause.";

/// What made a wake or a task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cause {
    /// The call that made it, by its correlation id (a helper's or a panel's task: that call's id with
    /// its own place after it).
    Call(String),
    /// The turn the harness set it in.
    Turn(String),
}

/// The record that `cause` made `id`, a wake or a report's or wake's node.
pub fn record(id: &str, cause: &Cause) -> anyhow::Result<NewRecord> {
    NewRecord::json(kinds::META, Some(&format!("{PREFIX}{id}")), cause)
}

fn kept(store: &Store, id: &str) -> Option<Cause> {
    store
        .get_meta(&format!("{PREFIX}{id}"))
        .inspect_err(|e| tracing::warn!(error = %e, id, "a cause does not read"))
        .ok()
        .flatten()
}

/// The record for `node`, a fired wake's: the turn the harness set it in, else the call that set it. A
/// wake says who set it in words (`by`), and those are a call's only where the wake's own id was made
/// from them, which no one who asks for a wake chooses: the daemon makes any other wake's id itself. None
/// for a wake neither shows, which leaves its cause unknown.
pub fn of_wake(
    store: &Store,
    node: &str,
    w: &theseus_kernel::PendingWake,
) -> anyhow::Result<Option<NewRecord>> {
    let call = || (theseus_kernel::wake_id(&w.by) == w.id).then(|| Cause::Call(w.by.clone()));
    kept(store, &w.id)
        .or_else(call)
        .map(|cause| record(node, &cause))
        .transpose()
}

/// The record for `node`, a report (or a note) of the task `session`: the call that opened it. None
/// for a session that does not say, which leaves its cause unknown.
pub fn of_task(store: &Store, node: &str, session: &str) -> anyhow::Result<Option<NewRecord>> {
    let rec: Option<SessionRecord> = store.get_session(session)?;
    rec.and_then(|r| r.task)
        .map(|t| record(node, &Cause::Call(t.by)))
        .transpose()
}

/// Where a node says its turn came from.
enum From {
    Owner,
    Turn(String),
    /// Another's, or not shown to be anyone's.
    Unshown,
}

/// Whether turn `turn` of `session` is the owner's own doing, however many wakes, reports, jobs and tasks
/// lie between it and his message. A task's first turn is the doing of the turn whose call opened the
/// task (`TaskOf::by`), in its parent's conversation, and so on up.
pub fn owners(store: &Store, session: &str, turn: &str) -> bool {
    walk(store, session, turn).is_some()
}

/// The walk of [`owners`]: `Some` once every end of it is his, `None` at the first that is not shown to be.
fn walk(store: &Store, session: &str, turn: &str) -> Option<()> {
    let mut read: HashMap<String, Transcript> = HashMap::new();
    let mut seen = HashSet::new();
    let mut todo = vec![(session.to_string(), turn.to_string())];
    while let Some(at) = todo.pop() {
        if !seen.insert(at.clone()) {
            continue;
        }
        let (session, turn) = at;
        if !read.contains_key(&session) {
            read.insert(session.clone(), store.transcript(&session).ok()?);
        }
        let nodes = &read[&session];
        let of_turn = |n: &Stub| n.turn_id.as_deref() == Some(turn.as_str());
        let mut came = false;
        for (at, (_, n)) in nodes.iter().enumerate().filter(|(_, (_, n))| of_turn(n)) {
            match from(store, nodes, at, n) {
                None => {}
                Some(From::Owner) => came = true,
                Some(From::Turn(o)) if o == turn => {}
                Some(From::Turn(o)) => {
                    came = true;
                    todo.push((session.clone(), o));
                }
                Some(From::Unshown) => return None,
            }
        }
        // The turn before it: what it goes on with when nothing opened it (a retry, an answer about the
        // budget), and besides what opened it when that turn was left unfinished, since the model then
        // has that turn's work before it too.
        let first = nodes.iter().position(|(_, n)| of_turn(n));
        let earlier = &nodes[..first.unwrap_or(nodes.len())];
        let before = earlier
            .iter()
            .rev()
            .find_map(|(_, n)| n.turn_id.clone().filter(|o| *o != turn));
        if came && before.as_deref().is_none_or(|o| finished(earlier, o)) {
            continue;
        }
        // The first turn of a task goes on with the call that opened the task.
        todo.push(match before {
            Some(o) => (session, o),
            None => {
                let rec: Option<SessionRecord> = store.get_session(&session).ok()?;
                let task = rec?.task?;
                let parents = store.transcript(&task.parent_session).ok()?;
                match made_in(&parents, &task.by) {
                    From::Turn(o) => (task.parent_session, o),
                    _ => return None,
                }
            }
        });
    }
    Some(())
}

/// Whether turn `turn` ended with the model's own last words: no call of its left to answer, nothing it
/// read left without a reply.
fn finished(nodes: &[(u64, Stub)], turn: &str) -> bool {
    let last = nodes
        .iter()
        .rev()
        .map(|(_, n)| n)
        .find(|n| n.turn_id.as_deref() == Some(turn) && !n.kind.is_note());
    last.is_some_and(|n| match &n.body {
        Body::AssistantMessage { blocks, .. } => crate::provider::tool_uses_in(blocks).is_empty(),
        _ => false,
    })
}

/// Where node `n`, at `at`, says its turn came from: none for a node that says nothing of it (a
/// model's words, a call, a note of the harness's own).
fn from(store: &Store, nodes: &Transcript, at: usize, n: &Stub) -> Option<From> {
    match (n.kind, n.origin) {
        (Kind::UserMessage, Origin::Operator) => Some(match mark(store, &n.id) {
            Ok(Some(m)) if m.person().as_deref() == Some(OWNER) || m.peer == Peer::Person => {
                From::Owner
            }
            _ => From::Unshown,
        }),
        (Kind::UserMessage, Origin::Mcp) => {
            let his = n.turn_id.as_deref().is_some_and(|t| prompt_owned(store, t));
            Some(if his { From::Owner } else { From::Unshown })
        }
        (Kind::UserMessage, Origin::Harness) => {
            let told = |a: &str| a.starts_with("wake:") || a.starts_with("task:");
            n.author.as_deref().filter(|a| told(a))?;
            Some(match kept(store, &n.id) {
                Some(Cause::Turn(t)) => From::Turn(t),
                Some(Cause::Call(c)) => made_in(nodes, &c),
                None => From::Unshown,
            })
        }
        (Kind::UserMessage, _) => Some(From::Unshown),
        (Kind::ToolResult, _) => match &n.body {
            Body::ToolResult {
                correlation_id: Some(c),
                ..
            } => Some(made_in(&nodes[..at], c)),
            _ => None,
        },
        _ => None,
    }
}

/// The turn that made the call `by`, or the call whose helper or panel task `by` names
/// (`<call>h<n>`, `<call>r<n>...`; a call's own id ends in hex).
fn made_in(nodes: &[(u64, Stub)], by: &str) -> From {
    let is = |c: &str| {
        by.strip_prefix(c)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(['h', 'r']))
    };
    nodes
        .iter()
        .rev()
        .filter(|(_, n)| n.kind == Kind::ToolCall)
        .find(|(_, n)| {
            matches!(&n.body, Body::ToolCall { correlation_id: Some(c), .. } if !c.is_empty() && is(c))
        })
        .and_then(|(_, n)| n.turn_id.clone())
        .map_or(From::Unshown, From::Turn)
}
