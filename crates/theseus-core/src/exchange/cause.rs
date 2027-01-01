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
//! What it reads besides the transcript is one small record (`cause.<id>`) of each wake a turn sets,
//! written in the frame that sets it and added to by whoever gives it another time, and one beside the node
//! of each wake and report a turn takes in, in that node's frame. `proc.sudo` reads it (`sudo::unowned`).

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use theseus_kernel::{NewWake, PendingWake, WakeSet};
use theseus_store::{kinds, NewRecord};

use super::{mark, prompt_owned, Peer, OWNER};
use crate::node::{Body, Origin};
use crate::session::SessionRecord;
use crate::store::{Store, Transcript};
use crate::stub::{Kind, Stub};
use crate::toolrun::TurnCtx;

/// The key of a cause: `cause.<node id>`, or `cause.<wake id>`.
const PREFIX: &str = "cause.";

/// What made a wake or a task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cause {
    /// The call that made it, by its correlation id (a helper's or a panel's task: that call's id with
    /// its own place after it).
    Call(String),
    /// The turn the harness set it in, or one that gave it another time.
    Turn(String),
    /// A turn of another session: who sent a task a message.
    Sent(String, String),
    /// His own hand.
    His,
    /// A project he gave, or his standing wish that Theseus improves himself: enough to land what came of it ([`given`]), and his
    /// own request for nothing else.
    Given,
    /// Nothing of its own: what the turn came from stands elsewhere (a task's first turn, in the call that opened it).
    Opened,
    /// Someone not shown to be the owner had a hand in it.
    Unshown,
}

/// Set a wake by which the harness goes on with `session`'s work (build 325): its last turn made it.
pub fn go_on(
    (k, store): (&theseus_kernel::Kernel, &Store),
    (session, execution): (&str, &str),
    new: NewWake,
    by: &str,
) -> anyhow::Result<WakeSet> {
    let nodes = store.transcript(session)?;
    let last = nodes.iter().rev().find_map(|(_, n)| n.turn_id.clone());
    let id = theseus_kernel::wake_id(by);
    let made = record(&id, &[last.map_or(Cause::Opened, Cause::Turn)])?;
    k.create_wake_with(execution, Some(id), new, by, vec![made])
}

/// What made the message `m`, which is read as `node` (build 325): the turn that wrote its words, his own hand
/// for a task he gave, or nobody for a notice of the harness's. One whose writer cannot be found shows nothing.
pub fn of_message(
    store: &Store,
    node: &str,
    m: &crate::task_message::Sent,
) -> anyhow::Result<NewRecord> {
    use crate::task_message::{GIVEN, GIVEN_BACK, GIVEN_NEW};
    let wrote = (m.source.as_deref()).and_then(|s| store.get_node(s).ok().flatten());
    let cause = match (m.kind.as_str(), wrote) {
        (GIVEN | GIVEN_NEW | GIVEN_BACK, _) => Cause::His,
        ("unread", _) => Cause::Opened,
        (_, Some((_, n))) => (n.turn_id).map_or(Cause::Unshown, |t| Cause::Sent(n.session_id, t)),
        _ => Cause::Unshown,
    };
    record(node, &[cause])
}

/// The record of what made `id`, a wake or a report's or wake's node: every one of `causes`.
pub fn record(id: &str, causes: &[Cause]) -> anyhow::Result<NewRecord> {
    NewRecord::json(kinds::META, Some(&format!("{PREFIX}{id}")), &causes)
}

/// What is kept of `id`: nothing for one that kept none.
fn read(store: &Store, id: &str) -> anyhow::Result<Vec<Cause>> {
    let kept = store.get_meta(&format!("{PREFIX}{id}"))?;
    Ok(kept.unwrap_or_default())
}

/// [`read`], where a record that does not read shows nothing.
fn kept(store: &Store, id: &str) -> Vec<Cause> {
    read(store, id)
        .inspect_err(|e| tracing::warn!(error = %e, id, "a cause does not read"))
        .unwrap_or_default()
}

/// Set `new` for the turn `tc`, as `Kernel::set_wake_as`, with what made it in the same frame.
pub fn set_wake(tc: &TurnCtx<'_>, by: &str, new: NewWake, cause: Cause) -> anyhow::Result<WakeSet> {
    let made = record(&theseus_kernel::wake_id(by), &[cause])?;
    tc.kernel.set_wake_with(tc.guard, by, new, vec![made])
}

/// What made the wake `w`, and whoever had a hand in it since. One that kept nothing (an older build's,
/// which may have been moved by anyone, or one asked for over the protocol) is shown to be no one's: the
/// words it has for who set it (`by`) are not read.
fn of_pending(store: &Store, w: &PendingWake) -> Vec<Cause> {
    let kept = kept(store, &w.id);
    match kept.is_empty() {
        true => vec![Cause::Unshown],
        false => kept,
    }
}

/// Keep that `who` had a hand in when `w` runs, beside what made it: whoever moves a wake or lets a held
/// one go on causes its turn too. Written before the change it is of, which is not made on an error: what is
/// kept is never guessed at, or a reader that later finds the record would find no one else in it.
pub fn also(store: &Store, w: &PendingWake, who: Cause) -> anyhow::Result<()> {
    /// Two changes of one wake keep both.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut all = read(store, &w.id)?;
    if all.is_empty() {
        all.push(Cause::Unshown);
    }
    if !all.contains(&who) {
        all.push(who);
        store.append(&[record(&w.id, &all)?])?;
    }
    Ok(())
}

/// The record for `node`, the fired wake `w`'s.
pub fn of_wake(store: &Store, node: &str, w: &PendingWake) -> anyhow::Result<NewRecord> {
    record(node, &of_pending(store, w))
}

/// The record for `node`, a report (or a note) of the task `session`: the call that opened it. None
/// for a session that does not say, which leaves its cause unknown.
pub fn of_task(store: &Store, node: &str, session: &str) -> anyhow::Result<Option<NewRecord>> {
    let rec: Option<SessionRecord> = store.get_session(session)?;
    rec.and_then(|r| r.task)
        .map(|t| record(node, &[Cause::Call(t.by)]))
        .transpose()
}

/// Where a node says its turn came from.
enum From {
    Owner,
    Given,
    Turn(String),
    Sent(String, String),
    /// Another's, or not shown to be anyone's.
    Unshown,
}

/// Whether turn `turn` of `session` is the owner's own doing, however many wakes, reports, jobs and tasks
/// lie between it and his message. A task's first turn is the doing of the turn whose call opened the
/// task (`TaskOf::by`), in its parent's conversation, and so on up.
pub fn owners(store: &Store, session: &str, turn: &str) -> bool {
    walk(store, session, turn, false).is_some()
}

/// [`owners`], where a project he gave and his standing wish count as he does (issue 334).
pub fn given(store: &Store, session: &str, turn: &str) -> bool {
    walk(store, session, turn, true).is_some()
}

/// Whether the call `call` was made in a turn of `session` that is the owner's own doing.
pub fn owners_call(store: &Store, session: &str, call: &str) -> bool {
    store.transcript(session).is_ok_and(
        |nodes| matches!(made_in(&nodes, call), From::Turn(t) if owners(store, session, &t)),
    )
}

/// The walk of [`owners`] and [`given`]: `Some` once every end of it is his, `None` at the first that is not shown to be.
fn walk(store: &Store, session: &str, turn: &str, given: bool) -> Option<()> {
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
            for f in from(store, nodes, at, n) {
                match f {
                    From::Owner => came = true,
                    From::Given if given => came = true,
                    From::Turn(o) if o == turn => {}
                    From::Turn(o) => {
                        came = true;
                        todo.push((session.clone(), o));
                    }
                    From::Sent(session, turn) => {
                        came = true;
                        todo.push((session, turn));
                    }
                    From::Given | From::Unshown => return None,
                }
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
                match opener(store, &parents, task.by) {
                    From::Owner => continue,
                    From::Given if given => continue,
                    From::Turn(o) => (task.parent_session, o),
                    From::Sent(session, o) => (session, o),
                    From::Given | From::Unshown => return None,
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

/// Where node `n`, at `at`, says its turn came from: nothing for a node that says nothing of it (a
/// model's words, a call, a note of the harness's own).
fn from(store: &Store, nodes: &Transcript, at: usize, n: &Stub) -> Vec<From> {
    let shown = |his: bool| vec![if his { From::Owner } else { From::Unshown }];
    match (n.kind, n.origin) {
        (Kind::UserMessage, Origin::Operator) => shown(
            mark(store, &n.id)
                .ok()
                .flatten()
                .is_some_and(|m| m.person().as_deref() == Some(OWNER) || m.peer == Peer::Person),
        ),
        (Kind::UserMessage, Origin::Mcp) => {
            shown((n.turn_id.as_deref()).is_some_and(|t| prompt_owned(store, t)))
        }
        (Kind::UserMessage, Origin::Harness | Origin::Agent) => {
            let told = |a: &str| {
                let sent = a.starts_with(crate::task_message::AUTHOR);
                sent || a.starts_with("wake:") || a.starts_with("task:")
            };
            if n.origin == Origin::Agent && !n.author.as_deref().is_some_and(told) {
                return shown(false);
            }
            if !n.author.as_deref().is_some_and(told) {
                return vec![];
            }
            let causes = kept(store, &n.id);
            if causes.is_empty() {
                return shown(false);
            }
            let from = |c| match c {
                // Of this turn itself, which says nothing of where it came from.
                Cause::Opened => From::Turn(n.turn_id.clone().unwrap_or_default()),
                Cause::Turn(t) => From::Turn(t),
                Cause::Call(c) => opener(store, nodes, c),
                Cause::Sent(session, turn) => From::Sent(session, turn),
                Cause::His => From::Owner,
                Cause::Given => From::Given,
                Cause::Unshown => From::Unshown,
            };
            causes.into_iter().map(from).collect()
        }
        (Kind::UserMessage, _) => shown(false),
        (Kind::ToolResult, _) => match &n.body {
            Body::ToolResult {
                correlation_id: Some(c),
                ..
            } => vec![made_in(&nodes[..at], c)],
            _ => vec![],
        },
        _ => vec![],
    }
}

/// The call that opened a task: of a retry, whose own call is in no transcript, the first try's (`rpc/retry.rs`).
fn first_call(store: &Store, mut by: String) -> String {
    while let [Cause::Call(first)] = kept(store, &by).as_slice() {
        by.clone_from(first);
    }
    by
}

/// What opened the task that `by` stands for: what was kept of it where no call did (his own yes, or the turn of his that asked for
/// it), else the turn that made that call in its parent's conversation.
fn opener(store: &Store, nodes: &Transcript, by: String) -> From {
    let by = first_call(store, by);
    match kept(store, &by).as_slice() {
        [Cause::His] => From::Owner,
        [Cause::Given] => From::Given,
        [Cause::Sent(session, turn)] => From::Sent(session.clone(), turn.clone()),
        _ => made_in(nodes, &by),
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
