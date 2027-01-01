//! Who started a session or a task (issue 156): the owner, a conversation, Theseus itself, or an agent at the command
//! line. The connection that opens one knows who is behind it (`peer_proc`), so the record is written as it opens
//! (META `session.started.<session>`), in the opening's own frame. What was opened before this, or by a surface with no
//! process to read, is told by what its records do say, and else not at all: an unknown is never called an agent's, so
//! no filter hides it.
//!
//! **Humans or Agents (issue 165).** [`of`] also decides which of the two lists a conversation is in, for every surface:
//! `Started::others` is Agents. It is with Agents when an agent or Theseus started it, or it hangs under one that is, and
//! no person has written in it (META `session.person.<session>`, written with the first message of one, so it stays with
//! Humans from then on) and no person's terminal or page has it open now (`SessionBus::opened`). Everything else is with
//! Humans, and so is Theseus's work on himself (`is_ordinary`). Sessions from before the mark are sorted once, after a start, by who wrote their first message ([`sort_old`]).

use theseus_kernel::{Execution, Kernel, SessionKind};
use theseus_protocol::work::card::{Started, StartedBy};
use theseus_store::{kinds, NewRecord};

use crate::approval::{Answerer, Surface};
use crate::bus::SessionBus;
use crate::exchange::OwnerMark;
use crate::session::SessionRecord;
use crate::store::Store;
use crate::Core;

fn key(session: &str) -> String {
    format!("session.started.{session}")
}

fn person_key(session: &str) -> String {
    format!("session.person.{session}")
}

/// Who `who` is, as the starter of what it opens; `job` when a session's job sent it (`opened_from`). None for a
/// surface that says nothing of who is behind it.
pub(crate) fn by(who: &Answerer, job: bool) -> Option<Started> {
    if job {
        return Some(Started::new(
            StartedBy::Agent,
            Some(crate::peer_proc::JOB.into()),
        ));
    }
    let watch = (who.label == MAIL_WATCH).then(|| MAIL_WATCH.to_string());
    match (&who.agent, who.surface) {
        (Some(name), _) => Some(Started::new(StartedBy::Agent, Some(name.clone()))),
        (None, Surface::Cli | Surface::Web) => Some(Started::new(StartedBy::Owner, watch)),
        _ => None,
    }
}

/// Who made a fork: who asked for it, or the MCP client whose own conversation it forks (it may fork no other).
pub(crate) fn of_fork(who: &Answerer, source: &theseus_kernel::Authority) -> Option<Started> {
    let client = || {
        let name = Some(source.principal.clone());
        (who.surface == Surface::Mcp).then(|| Started::new(StartedBy::Agent, name))
    };
    by(who, false).or_else(client)
}

/// The record that says it, for the frame that opens `session`.
pub(crate) fn record(session: &str, started: &Started) -> anyhow::Result<NewRecord> {
    NewRecord::json(kinds::META, Some(&key(session)), started)
}

/// What whose a conversation is is read from: a turn has these, and so has the core.
#[derive(Clone, Copy)]
pub(crate) struct Known<'a> {
    pub store: &'a Store,
    pub kernel: &'a Kernel,
    /// Who has what open.
    pub bus: &'a SessionBus,
}

impl<'a> From<&'a Core> for Known<'a> {
    fn from(core: &'a Core) -> Self {
        Self {
            store: &core.store,
            kernel: &core.kernel,
            bus: &core.bus,
        }
    }
}

/// Whether `session` is with Agents.
pub(crate) fn with_agents(k: Known<'_>, session: &str) -> bool {
    let rec = k.store.get_session::<SessionRecord>(session);
    let exec = rec.ok().flatten().and_then(|r| r.execution_id);
    let e = exec.and_then(|id| k.kernel.execution(&id).ok().flatten());
    e.and_then(|e| of(k, &e)).is_some_and(|s| s.others)
}

/// Whether `session`, or what it hangs under, was started by another program, and no person has it since. What Theseus opens
/// by itself is none of these.
pub(crate) fn of_a_program(k: Known<'_>, session: &str) -> bool {
    let rec = k.store.get_session::<SessionRecord>(session);
    let exec = rec.ok().flatten().and_then(|r| r.execution_id);
    let mut at = exec.and_then(|id| k.kernel.execution(&id).ok().flatten());
    for _ in 0..16 {
        let Some(x) = at else { return false };
        // That he looks at it makes it no less the program's: only his word in it does.
        if has_written(k.store, &x.session_id) {
            return false;
        }
        match own(k.store, k.kernel, &x) {
            Some(s) if s.by == StartedBy::Agent => return true,
            Some(s) if s.by == StartedBy::Owner => return false,
            _ => {}
        }
        at = (x.parent.as_deref()).and_then(|id| k.kernel.execution(id).ok().flatten());
    }
    // Nobody can say whose it is.
    true
}

/// Who started `e`'s session, and whether it is with Agents (`others`): the one rule, which every surface reads.
pub(crate) fn of<'a>(known: impl Into<Known<'a>>, e: &Execution) -> Option<Started> {
    let k = known.into();
    let mine = own(k.store, k.kernel, e)?;
    let mut others = mine.others;
    let mut at = Some(e.clone());
    for _ in 0..16 {
        let Some(x) = at else { break };
        // A person's from here up, whoever opened it.
        if k.bus.opened(&x.session_id) || has_written(k.store, &x.session_id) {
            others = false;
            break;
        }
        match own(k.store, k.kernel, &x) {
            // What he started himself is his, whatever it hangs under.
            Some(s) if s.by == StartedBy::Owner => {
                others = false;
                break;
            }
            Some(s) if s.others => {
                others = true;
                break;
            }
            _ => {}
        }
        at = (x.parent.as_deref()).and_then(|id| k.kernel.execution(id).ok().flatten());
    }
    Some(Started { others, ..mine })
}

/// Who a mail watch's task is started as, and the name its record keeps. The task is the owner's to see, by the watch; its
/// brief is what the call that set the watch said, which a model may have worded.
pub(crate) const MAIL_WATCH: &str = "mail watch";

/// The record of `session`'s opening says the owner started it himself: never a conversation's model, nor an agent, nor a
/// mail watch ([`MAIL_WATCH`]).
pub(crate) fn by_owner(store: &Store, session: &str) -> bool {
    matches!(store.get_meta::<Started>(&key(session)),
        Ok(Some(s)) if s.by == StartedBy::Owner && s.name.is_none())
}

fn has_written(store: &Store, session: &str) -> bool {
    matches!(store.get_meta::<bool>(&person_key(session)), Ok(Some(true)))
}

/// The record that a person wrote in the session `e` works for, for the frame of his message (`mark` is its mark): once, and
/// only where that is not known already: who started it says so, or nothing puts it with Agents. A task of an agent's
/// conversation is with Agents by its parent alone, so his word in it is kept too.
pub(crate) fn person_wrote(
    core: (&Store, &Kernel),
    execution: &str,
    mark: Option<&OwnerMark>,
) -> Option<NewRecord> {
    mark?.person()?;
    let (store, kernel) = core;
    let e = kernel.execution(execution).ok().flatten()?;
    let new = own(store, kernel, &e).is_some_and(|s| s.by != StartedBy::Owner)
        && !has_written(store, &e.session_id);
    new.then(|| NewRecord::json(kinds::META, Some(&person_key(&e.session_id)), &true).ok())
        .flatten()
}

/// `records`, with the session's own record written again under its lock: the boards read who has a session where they take
/// its record, so what they show of it moves with this frame.
pub(crate) fn placed_again(
    store: &Store,
    session: &str,
    records: Vec<NewRecord>,
) -> anyhow::Result<()> {
    store.with_session(session, |rec| {
        let mut all = records;
        all.push(NewRecord::json(kinds::SESSION, Some(session), &rec)?);
        store.append(&all)?;
        Ok(())
    })?;
    Ok(())
}

/// Whether an execution's principal is the label of a connection (`web#1`, `sock#3`), which the first builds wrote there.
/// It says which connection opened the session and nothing of who was behind it, so it is no agent's name.
pub(crate) fn is_connection(principal: &str) -> bool {
    principal.split_once('#').is_some_and(|(surface, n)| {
        matches!(surface, "web" | "sock") && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())
    })
}

/// Whether the session is a fork: its execution's principal is its source's, and says nothing of who made it.
pub(crate) fn is_fork(store: &Store, session: &str) -> bool {
    let rec = store.get_session::<SessionRecord>(session);
    matches!(rec, Ok(Some(r)) if r.forked_from.is_some())
}

/// Whether what `e` hangs under has the principal `theirs` too.
fn inherits(kernel: &Kernel, e: &Execution, theirs: &str) -> bool {
    let up = e.parent.as_deref().map(|id| kernel.execution(id));
    matches!(up, Some(Ok(Some(up))) if up.authority.principal == theirs)
}

/// Whether the task `e`, which Theseus started, is listed as any other: his work on himself (`improve`) is, and so is the
/// run of a planned task until it ends: then the task tells what came of it. What the self loop opened until build 326 stays where it
/// was.
fn is_ordinary(store: &Store, e: &Execution) -> bool {
    let record = || crate::task_graph::get(store, &crate::task_graph::of_session(&e.session_id));
    e.kind == SessionKind::Task
        && e.authority.principal != "self"
        && matches!(record(), Ok(Some(t)) if t.parent.is_none() || !e.state.is_terminal())
}

pub(crate) fn own(store: &Store, kernel: &Kernel, e: &Execution) -> Option<Started> {
    if let Ok(Some(mut s)) = store.get_meta::<Started>(&key(&e.session_id)) {
        s.others &= !(s.by == StartedBy::Theseus && is_ordinary(store, e));
        return Some(s);
    }
    let said = |by| Some(Started::new(by, None));
    match e.authority.principal.as_str() {
        crate::turn::OPERATOR => {}
        label if is_connection(label) => return None,
        _ if is_fork(store, &e.session_id) => return None,
        // A task carries the authority of what it hangs under, which is asked in its turn ([`of`]).
        theirs if e.kind == SessionKind::Task && inherits(kernel, e, theirs) => {}
        // What the self loop opened, until build 326.
        "self" => return said(StartedBy::Theseus),
        other => return Some(Started::new(StartedBy::Agent, Some(other.to_string()))),
    }
    if e.kind == SessionKind::Task {
        // A task whose brief its parent's session relayed was opened by that session's model; the owner's or an
        // agent's `task.start` from before this record says neither.
        return match crate::task::brief(store, &e.session_id) {
            Ok(Some(_)) => said(StartedBy::Conversation),
            _ => None,
        };
    }
    // A routine's conversation, by the routine's own record; never by a word of its label.
    let routine = crate::routine::spec_of(store, &e.session_id);
    routine.and_then(|_| said(StartedBy::Theseus))
}

/// [`sort_old`] over every session, once for a store (`once.rs`): how many it read, and how many it could tell more of.
pub(crate) fn sort_all(take: &crate::once::Take) -> anyhow::Result<serde_json::Value> {
    let all: Vec<SessionRecord> = take.core()?.store.live_sessions()?;
    let mut told = 0;
    for rec in &all {
        told += usize::from(sort_old(&*take.core()?, rec)?);
    }
    Ok(serde_json::json!({"outcome": "sorted", "read": all.len(), "told": told}))
}

/// The session `rec`, from before the mark: who its record shows started it, and whether a person has written in it since,
/// from the marks of its messages (`OwnerMark`) and never from their words. What is written is what they prove; a session
/// whose first message has no mark (before 2026-11-21) stays unknown, so it is with Humans.
pub(crate) fn sort_old(core: &Core, rec: &SessionRecord) -> anyhow::Result<bool> {
    let store = &core.store;
    let exec = rec.execution_id.as_deref();
    let Some(e) = exec
        .map(|id| core.kernel.execution(id))
        .transpose()?
        .flatten()
    else {
        return Ok(false);
    };
    let known = own(store, &core.kernel, &e);
    if rec.kind != SessionKind::Conversation || known.as_ref().is_some_and(|s| !s.others) {
        return Ok(false);
    }
    let mut marks = Vec::new();
    for (_, n) in store.session_nodes_once(&rec.session_id)? {
        if n.origin == crate::node::Origin::Operator
            && matches!(n.body, crate::node::Body::UserMessage { .. })
        {
            marks.push(crate::exchange::mark(store, &n.id)?);
        }
    }
    let mut records = Vec::new();
    let found = known
        .is_none()
        .then(|| by_mark(marks.first()?.as_ref()?))
        .flatten();
    if let Some(s) = &found {
        records.push(record(&rec.session_id, s)?);
    }
    if known.or(found).is_some_and(|s| s.others)
        && marks.iter().flatten().any(|m| m.person().is_some())
    {
        let key = person_key(&rec.session_id);
        records.push(NewRecord::json(kinds::META, Some(&key), &true)?);
    }
    if records.is_empty() {
        return Ok(false);
    }
    placed_again(store, &rec.session_id, records)?;
    Ok(true)
}

/// Who opened a session, by its first message's mark: an agent it names, or the owner in person.
fn by_mark(m: &OwnerMark) -> Option<Started> {
    match &m.agent {
        Some(name) => Some(Started::new(StartedBy::Agent, Some(name.clone()))),
        None if m.in_person => Some(Started::new(StartedBy::Owner, None)),
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn who(surface: Surface, agent: Option<&str>) -> Answerer {
        Answerer {
            label: "x".into(),
            surface,
            discord: None,
            agent: agent.map(str::to_string),
        }
    }

    /// The owner's own terminal and page are his; an agent behind either is named; a job's is an agent's whatever terminal
    /// it holds; and a surface that says nothing of who is behind it is not guessed at.
    #[test]
    fn a_start_is_told_by_the_process_behind_it_and_an_unknown_is_never_an_agents() {
        let is = |w: &Answerer, job| by(w, job).map(|s| (s.by, s.name, s.others));
        assert_eq!(
            is(&who(Surface::Cli, None), false),
            Some((StartedBy::Owner, None, false))
        );
        assert_eq!(
            is(&who(Surface::Web, None), false),
            Some((StartedBy::Owner, None, false))
        );
        assert_eq!(
            is(&who(Surface::Cli, Some("claude")), false),
            Some((StartedBy::Agent, Some("claude".into()), true))
        );
        assert_eq!(
            is(&who(Surface::Cli, None), true),
            Some((StartedBy::Agent, Some("a job".into()), true))
        );
        assert_eq!(is(&who(Surface::Discord, None), false), None);
    }
}
