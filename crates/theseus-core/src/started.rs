//! Who started a session or a task (issue 156): the owner, a conversation, Theseus itself, or an agent at the command
//! line. The connection that opens one knows who is behind it (`peer_proc`), so the record is written as it opens
//! (META `session.started.<session>`), in the opening's own frame. What was opened before this, or by a surface with no
//! process to read, is told by what its records do say, and else not at all: an unknown is never called an agent's, so
//! no filter hides it.

use theseus_kernel::{Execution, Kernel, SessionKind};
use theseus_protocol::tasks::TaskRecord;
use theseus_protocol::work::card::{Started, StartedBy};
use theseus_store::{kinds, NewRecord};

use crate::approval::{Answerer, Surface};
use crate::session::SessionRecord;
use crate::store::Store;

fn key(session: &str) -> String {
    format!("session.started.{session}")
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
    match (&who.agent, who.surface) {
        (Some(name), _) => Some(Started::new(StartedBy::Agent, Some(name.clone()))),
        (None, Surface::Cli | Surface::Web) => Some(Started::new(StartedBy::Owner, None)),
        _ => None,
    }
}

/// The record that says it, for the frame that opens `session`.
pub(crate) fn record(session: &str, started: &Started) -> anyhow::Result<NewRecord> {
    NewRecord::json(kinds::META, Some(&key(session)), started)
}

/// Who started `e`'s session, and whether it is the owner's own work: a task's is its conversation's too, so one under an
/// agent's conversation is not.
pub(crate) fn of(store: &Store, kernel: &Kernel, e: &Execution) -> Option<Started> {
    let mut mine = own(store, e);
    let mut up = e.parent.clone();
    for _ in 0..16 {
        let Some(p) = up.and_then(|id| kernel.execution(&id).ok().flatten()) else {
            break;
        };
        if own(store, &p).is_some_and(|s| s.others) {
            mine = mine.map(|m| Started { others: true, ..m });
            break;
        }
        up = p.parent;
    }
    mine
}

fn own(store: &Store, e: &Execution) -> Option<Started> {
    if let Ok(Some(s)) = store.get_meta::<Started>(&key(&e.session_id)) {
        return Some(s);
    }
    let said = |by| Some(Started::new(by, None));
    match e.authority.principal.as_str() {
        crate::rsi::backlog::PRINCIPAL => return said(StartedBy::Theseus),
        crate::turn::OPERATOR => {}
        other => return Some(Started::new(StartedBy::Agent, Some(other.to_string()))),
    }
    if e.kind == SessionKind::Task {
        let id = crate::task_graph::of_session(&e.session_id);
        let rec: Option<TaskRecord> = crate::task_graph::get(store, &id).ok().flatten();
        return match rec {
            Some(r) if r.origin.principal == crate::rsi::backlog::PRINCIPAL => {
                said(StartedBy::Theseus)
            }
            // A task whose brief its parent's session relayed was opened by that session's model; the owner's or an
            // agent's `task.start` from before this record says neither.
            _ => match crate::task::brief(store, &e.session_id) {
                Ok(Some(_)) => said(StartedBy::Conversation),
                _ => None,
            },
        };
    }
    let rec: Option<SessionRecord> = store.get_session(&e.session_id).ok().flatten();
    rec.and_then(|r| r.label)
        .filter(|l| l.starts_with("Routine: ") || l.starts_with("self"))
        .and_then(|_| said(StartedBy::Theseus))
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
