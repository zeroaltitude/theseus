//! Another Theseus session's last edit (issue 150). The owner, 2026-12-21 22:07 MST, asked whether a fresh session may
//! fix a file that is exactly what another Theseus session's last edit left, when the bytes from before that edit are
//! kept: "I think that's fine -- any reason why not?" The one reason found is two sessions at work on one file at once.
//!
//! So [`left`] answers three ways for a file a call would change:
//!
//! - **by a session at rest**: the file is exactly what that session's last edit left (its pre-image's `after`), what
//!   was there before that edit is kept (or was nothing), and that session has no turn and no task running. A call over
//!   it loses only text Theseus wrote, and the call keeps that text as a pre-image of its own (`rewind::keeps`: the
//!   gate asks here only for such a tool);
//! - **by a session at work**: the same, but that session has a turn or a task running, or its state could not be
//!   read. The call is held as before, and the refusal names the session;
//! - **no**: anything else. A change by a person or another program since leaves other bytes; an edit whose earlier
//!   bytes are not kept gives nothing back; what `files.restore` put back is not an edit's text but what was there
//!   before one, a person's perhaps.
//!
//! **What it costs.** The pre-images are read newest first, a page at a time, and the read stops at the first one that
//! names the file. It also stops at one written before the file's own modification time, since the edit that left these
//! bytes was recorded after it wrote them, and after [`LOOK_BACK`] records: past that the answer is no, and the call is
//! held as it always was.

use std::path::Path;

use anyhow::Context as _;
use theseus_kernel::{Action, CancelState, ExecState, Execution, Kernel, Spool, Wake};
use theseus_store::pages::action_execution;
use theseus_store::{kinds, Page, Store as _};

use super::{exactly_left, keeps, PreImage, MAX_KEPT};
use crate::session::SessionRecord;
use crate::store::Store;

/// The pre-images read at a time.
const PAGE: usize = 256;
/// The most pre-images one question reads.
const LOOK_BACK: usize = 4096;
/// How far a file's modification time may run ahead of its edit's record: file systems that keep whole seconds, or two.
const MTIME_SLACK_MS: u64 = 2_000;

/// Who left a file as it is, when another session's edit did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Left {
    /// Not exactly what another session's last edit left, or the bytes from before that edit are not kept.
    No,
    /// Exactly what this session's last edit left, and it is at rest.
    AtRest,
    /// The same, and that session is at work.
    AtWork(AtWork),
}

/// A session at work on a file it last edited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AtWork {
    pub session: String,
    pub path: String,
    /// What it has: `a turn running`, `a task running`, `a job running`, or that its state could not be read.
    pub has: &'static str,
}

impl AtWork {
    /// What the refusal adds: which session, what it has running, and when the call may be made again.
    pub fn words(&self) -> String {
        format!(
            "Theseus session {} made the last edit of {}, and it has {}. Leave the file to it, or make this change once \
             it has finished.",
            self.session, self.path, self.has
        )
    }
}

/// Whether `path` is exactly what the last edit of a session other than `session_id` left, and whether that session is
/// at work. Blocking: pre-images read newest first, and the file.
pub(crate) fn left(
    (store, kernel, spool): (&Store, &Kernel, Option<&Spool>),
    session_id: &str,
    path: &Path,
) -> Left {
    let Some(last) = last_edit(store, path) else {
        return Left::No;
    };
    if last.session_id == session_id || !keeps(&last.tool) || !exactly_left(store, path, &last) {
        return Left::No;
    }
    match at_work((store, kernel, spool), &last.session_id) {
        None => Left::AtRest,
        Some(has) => Left::AtWork(AtWork {
            session: last.session_id,
            path: path.display().to_string(),
            has,
        }),
    }
}

/// The newest pre-image, of any session, that names `path`; `None` when there is none within reach, or when a record on
/// the way could not be read (it may be the one).
fn last_edit(store: &Store, path: &Path) -> Option<PreImage> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_KEPT {
        return None;
    }
    let written_ms = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    let names = super::names_of(path);
    let (mut before, mut seen) = (None, 0);
    while seen < LOOK_BACK {
        let page = store
            .inner()
            .page(&Page {
                kind: kinds::PRE_IMAGE,
                before,
                limit: PAGE,
                ..Page::default()
            })
            .ok()??;
        if page.omitted > 0 {
            return None;
        }
        for r in page.records.iter().rev() {
            let p = r.decode::<PreImage>().ok()?;
            if names.contains(&p.path) {
                return Some(p);
            }
            if p.at_ms.saturating_add(MTIME_SLACK_MS) < written_ms {
                return None;
            }
        }
        seen += page.records.len();
        if !page.more {
            return None;
        }
        before = page.first;
    }
    None
}

/// What `session` has running, if anything: a turn (held, queued, or waiting for a call's result, an approval, the budget
/// or a retry), a task of its own or below it that has not ended, or a job either left running. A session that is itself
/// a task is at work until it ends. A record that cannot be read counts as at work.
fn at_work(
    (store, kernel, spool): (&Store, &Kernel, Option<&Spool>),
    session: &str,
) -> Option<&'static str> {
    const TURN: &str = "a turn running";
    const TASK: &str = "a task running";
    const JOB: &str = "a job running";
    const UNREAD: &str = "a state that could not be read";
    let Ok(Some(rec)) = store.get_session::<SessionRecord>(session) else {
        return Some(UNREAD);
    };
    // No execution: no turn ever ran on the kernel, and none can be running.
    let id = rec.execution_id.as_deref()?;
    let Ok(Some(e)) = kernel.execution(id) else {
        return Some(UNREAD);
    };
    if e.parent.is_some() && !e.state.is_terminal() {
        return Some(TASK);
    }
    let parked = match &e.wake {
        Some(Wake::Input) | None => false,
        // A failed turn's retry waits on the clock. So does a paused pursuit, which runs nothing.
        Some(Wake::DueAt { .. }) => rec.failing.is_some(),
        Some(
            Wake::Actions { .. }
            | Wake::Execution { .. }
            | Wake::Confirm { .. }
            | Wake::Budget { .. },
        ) => true,
    };
    let turn = match e.state {
        ExecState::Queued | ExecState::Running => true,
        ExecState::Waiting => parked,
        ExecState::Blocked
        | ExecState::Cancelled
        | ExecState::Failed
        | ExecState::BudgetExhausted
        | ExecState::Complete => false,
    };
    if turn || kernel.is_held(id) {
        return Some(TURN);
    }
    let Ok(tasks) = kernel.task_tree(id) else {
        return Some(UNREAD);
    };
    if tasks.iter().any(|t| !t.state.is_terminal()) {
        return Some(TASK);
    }
    let family: Vec<&Execution> = std::iter::once(&e).chain(&tasks).collect();
    match left_running(store, kernel, spool, &family) {
        Ok(left) => left.then_some(JOB),
        Err(_) => Some(UNREAD),
    }
}

/// The newest actions of one execution read for a stop that was never verified.
const STOPS_LOOKED_AT: usize = 256;

/// Whether an execution of `family` left work running that its state does not show, for it waits on input, or has ended,
/// like one at rest:
///
/// - a call not settled: a stop may keep a session's background jobs (`keep_jobs`);
/// - a settled job whose wrapper process still lives: its command left something running, or the stop could not end it;
/// - a call whose stop could not be verified, with no word of its end since, unless the machine started after it.
fn left_running(
    store: &Store,
    kernel: &Kernel,
    spool: Option<&Spool>,
    family: &[&Execution],
) -> anyhow::Result<bool> {
    if family.iter().any(|x| !x.outstanding.is_empty()) {
        return Ok(true);
    }
    let of_family = |id: &str| family.iter().any(|x| x.id == id);
    if let Some(spool) = spool {
        let live = spool.running().into_iter().chain(spool.lingering());
        for (job, _) in live.filter(|(job, _)| spool.wrapper_lives(job)) {
            if kernel
                .action(&job)?
                .is_some_and(|a| of_family(&a.execution_id))
            {
                return Ok(true);
            }
        }
    }
    let booted = booted_ms();
    for x in family {
        let page = store.inner().page(&Page {
            kind: kinds::ACTION,
            tags: vec![action_execution(&x.id)],
            limit: STOPS_LOOKED_AT,
            ..Page::default()
        })?;
        let page = page.context("the index's shape is still built")?;
        for r in &page.records {
            let a: Action = r.decode()?;
            let unverified = matches!(
                a.cancel,
                Some(CancelState::Unsupported | CancelState::OutcomeUncertain)
            );
            let since_boot = booted.is_none_or(|b| a.settled_at_ms.is_none_or(|at| at >= b));
            let ours = a.tool != theseus_protocol::PROVIDER_TOOL && a.dispatched_at_ms.is_some();
            if unverified && ours && a.completions_seen == 0 && since_boot {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// When this machine started (unix ms), from the kernel: nothing it ran before then runs now. None when it does not say.
fn booted_ms() -> Option<u64> {
    let stat = std::fs::read_to_string("/proc/stat").ok()?;
    let secs = stat.lines().find_map(|l| l.strip_prefix("btime "))?;
    secs.trim().parse::<u64>().ok().map(|s| s * 1000)
}

#[cfg(test)]
mod tests {
    use super::super::Before;
    use super::*;

    /// The newest edit of a file is found behind more than a page of newer edits of other files, whichever session made
    /// them; and an edit recorded before the file was last written is not looked for past.
    #[test]
    fn the_last_edit_is_found_past_a_page_and_not_past_the_files_own_time() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().canonicalize().unwrap();
        let store = Store::open(&base.join("store")).unwrap();
        let file = base.join("notes.txt");
        std::fs::write(&file, "as the edit left it\n").unwrap();
        let now = theseus_protocol::now_unix_ms();
        let edit = |session: &str, path: &Path, call: usize, at_ms: u64| {
            PreImage {
                session_id: session.into(),
                call_id: format!("toolu_{call}"),
                tool: "fs.edit".into(),
                path: path.display().to_string(),
                before: Before::Absent,
                after: None,
                added: 1,
                removed: 0,
                at_ms,
            }
            .record(0)
            .unwrap()
        };
        store.append(&[edit("ses_a", &file, 0, now)]).unwrap();
        store.append(&[edit("ses_b", &file, 1, now)]).unwrap();
        let others: Vec<_> = (2..PAGE + 40)
            .map(|n| edit("ses_c", &base.join(format!("f{n}")), n, now))
            .collect();
        store.append(&others).unwrap();
        let last = last_edit(&store, &file).expect("found on the second page");
        assert_eq!(last.session_id, "ses_b", "the newest of the two");

        // An edit of another file from long before this file was written: nothing older left it as it is.
        store
            .append(&[edit("ses_c", &base.join("old"), 9_999, 1)])
            .unwrap();
        assert_eq!(last_edit(&store, &file), None);
    }
}
