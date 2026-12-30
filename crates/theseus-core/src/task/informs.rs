//! Whether a finished task's report only informs the owner, so that it may stand beside his conversation and not in it
//! (`docs/design/notify-channel.md`). A run that ended well may still have left him something: the task it worked on can
//! name what only he can give, and its report says `complete` all the same. So the records are asked, in the frame that
//! ends the run, and **what cannot be told is a no**: a record that is missing, or a read that failed.

use anyhow::Result;
use theseus_kernel::{ExecState, Execution, Kernel};
use theseus_protocol::plan::INBOX;
use theseus_protocol::stage::ToDo;
use theseus_protocol::tasks::{TaskKind, TaskRecord, TaskState};

use crate::project::doing::{self, Verdict};
use crate::store::Store;
use crate::task_graph as graph;

/// Whether `e`, a task that has just ended with `said` as its last words, succeeded and leaves the owner nothing to do.
pub fn only(store: &Store, kernel: &Kernel, e: &Execution, said: Option<&str>) -> bool {
    e.state == ExecState::Complete
        && !said.is_some_and(asks)
        && leaves_nothing(store, kernel, &e.session_id).unwrap_or_else(|err| {
            tracing::warn!(error = %format!("{err:#}"), task = %e.session_id, "what a task leaves was not read: its report stays in its place");
            false
        })
}

/// The words that speak to him, or of what is still to be done or decided. No list of them is whole: this one is wide,
/// since a report that stays for a word of it is only where every report was.
const ASKING: &[&str] = &[
    "you",
    "your",
    "yours",
    "please",
    "approve",
    "approval",
    "permission",
    "decide",
    "decision",
    "recommend",
    "owner",
    "awaiting",
    "waiting",
    "blocked",
    "needs",
    "sign-off",
];

/// The same, of two words.
const ASKING_PAIRS: &[(&str, &str)] = &[
    ("need", "to"),
    ("has", "to"),
    ("have", "to"),
    ("should", "i"),
    ("should", "we"),
    ("shall", "i"),
    ("sign", "off"),
    ("action", "needed"),
    ("action", "required"),
    ("next", "step"),
    ("next", "steps"),
    ("let", "me"),
    ("before", "merging"),
    ("ready", "to"),
    ("ready", "for"),
];

/// Whether `text` may ask him something: a question anywhere in it, or a word that speaks to him or of what is left.
fn asks(text: &str) -> bool {
    let words: Vec<String> = (text.split_whitespace())
        .filter(|w| !w.contains("://"))
        .map(|w| w.to_lowercase().replace('\u{2019}', "'"))
        .collect();
    let bare = |w: &str| {
        let w = w.trim_matches(|c: char| !c.is_alphanumeric());
        w.split('\'').next().unwrap_or(w).to_string()
    };
    let bared: Vec<String> = words.iter().map(|w| bare(w)).collect();
    words.iter().any(|w| w.contains('?'))
        || bared.iter().any(|w| ASKING.contains(&w.as_str()))
        || bared
            .windows(2)
            .any(|w| ASKING_PAIRS.contains(&(w[0].as_str(), w[1].as_str())))
}

fn leaves_nothing(store: &Store, kernel: &Kernel, session: &str) -> Result<bool> {
    // A routine speaks where he asked it to.
    if crate::routine::watch::read_run(store, session)? {
        return Ok(false);
    }
    let all = graph::all(store)?;
    let by_id = |id: &str| all.iter().find(|t| t.id == id);
    let Some(run) = by_id(&graph::of_session(session)) else {
        return Ok(false);
    };
    // Its own close may say that it failed, though its last turn ended well.
    let failed = run.state.is_closed() && run.state != TaskState::Done;
    if failed || waits(store, run)? {
        return Ok(false);
    }
    // What it worked on: the task it was opened for is done by its own word, and nothing above that waits for him.
    let mut up = run.parent.as_deref();
    let mut seen = 0;
    while let Some(id) = up.filter(|id| *id != INBOX) {
        let Some(t) = by_id(id).filter(|_| seen < all.len()) else {
            return Ok(false);
        };
        let opened_for = seen == 0 && t.kind == TaskKind::Item && t.session.is_none();
        let settled = !opened_for || t.state == TaskState::Done || says_done(store, t, session)?;
        if !settled || waits(store, t)? {
            return Ok(false);
        }
        (up, seen) = (t.parent.as_deref(), seen + 1);
    }
    // What it wrote down or started: a task that is his to do, or one that asks him something.
    let under = graph::subtree(&all, &run.id);
    let mut asking = vec![session];
    for t in &all {
        let its = t.origin.session == session || under.iter().any(|u| u.id == t.id);
        if !its || t.id == run.id {
            continue;
        }
        asking.extend(t.session.as_deref());
        let his = t.session.is_none() && ToDo::of(&t.owner) == ToDo::His;
        if (his && !t.state.is_closed()) || waits(store, t)? {
            return Ok(false);
        }
    }
    let open = kernel.pending_confirms()?;
    Ok(!open.iter().any(|q| asking.contains(&q.session_id.as_str())))
}

/// Whether the run in `session` said that `t` is done, which the engine works in once the run has ended (`project/drive.rs`).
fn says_done(store: &Store, t: &TaskRecord, session: &str) -> Result<bool> {
    let kept = doing::get(store, &t.id)?;
    Ok(kept.is_some_and(|d| {
        d.run.as_deref() == Some(session) && matches!(d.said, Some(Verdict::Done(_)))
    }))
}

/// Whether the record of `t` says that it waits for the owner.
fn waits(store: &Store, t: &TaskRecord) -> Result<bool> {
    if t.state.is_closed() {
        return Ok(false);
    }
    let stands = matches!(
        t.state,
        TaskState::Proposed | TaskState::WaitingHuman | TaskState::Blocked | TaskState::Suspended
    );
    let kept = doing::get(store, &t.id)?;
    let asked = kept.is_some_and(|d| {
        d.left.is_some() || d.first.is_some() || matches!(d.said, Some(Verdict::Needs(_)))
    });
    Ok(stands || t.proposal.is_some() || asked)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_question_is_found_on_any_line_and_an_address_is_none() {
        for t in [
            "Done.\n\nShall I push it?",
            "**Which buoy?**\nThe rest is done.",
            "Ready (push?).",
            "Can you approve the release? Everything else is ready.",
            "Everything else is ready. Please sign the commit.",
            "The gate is green. It needs to be merged by hand.",
            "Your call: merge it, or leave it for the train.",
            "The owner has to press Approve first.",
            "I am waiting for the key.",
            "I recommend the second plan.",
        ] {
            assert!(super::asks(t), "{t}");
        }
        for t in ["Done.", "See https://reef.example/?q=1 for it.", ""] {
            assert!(!super::asks(t), "{t}");
        }
    }
}
