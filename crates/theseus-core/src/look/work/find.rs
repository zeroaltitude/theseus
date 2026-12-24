//! `look.work`'s `tasks` with `words`, `since` or `ended`: a search of every task, as `theseus tasks WORDS --since
//! --ended` is, read from `task.list` (`Core::task_list`, the command's own filter) and not from the plain part's
//! bounded read of the newest open ones.
//!
//! Newest first, any task, ended or not unless `ended` says; at most [`FOUND_MAX`] listed, the rest counted. A task
//! that has ended gives the first line of its report when the search asked for ended ones or for words (the same
//! line the command prints). Another conversation's titles and reports are marked, held and flagged as the plain
//! part's are (`Reader::words`): a report is the words of the task's own session.

use std::collections::HashSet;
use std::fmt::Write;
use std::sync::Arc;

use theseus_protocol::{TaskListParams, TaskListResult};

use super::reader::Reader;
use super::tasks::{task_line_in, OTHERS};
use super::{Ask, FOUND_MAX};
use crate::Core;

/// What the search was, in words: `words "reef"`, `ended`, `since …`.
fn asked(ask: &Ask, r: &Reader<'_>, since_ms: Option<u64>) -> String {
    let mut parts = Vec::new();
    if let Some(w) = &ask.words {
        parts.push(format!("words \"{}\"", super::clip(w, 60, r.cuts)));
    }
    match ask.ended {
        Some(true) => parts.push("ended".to_string()),
        Some(false) => parts.push("not ended".to_string()),
        None => {}
    }
    if let Some(ms) = since_ms {
        parts.push(format!("since {}", crate::wake::local(ms).full()));
    }
    parts.join(", ")
}

/// The tasks that match what was asked, newest first; `told`: those the owner's own list gave already (`planned.rs`). The read runs on the blocking pool: it reads every task
/// record and, for the ended, a report each.
pub(super) async fn found(
    core: &Arc<Core>,
    r: &Reader<'_>,
    ask: &Ask,
    told: &HashSet<String>,
) -> String {
    let now = theseus_protocol::now_unix_ms();
    let since_ms = ask
        .since
        .as_deref()
        .and_then(|t| crate::look::since_ms(t, now).ok());
    let params = TaskListParams {
        session_id: ask.here.then(|| r.here.to_string()),
        query: ask.words.clone(),
        ended: ask.ended,
        since_ms,
        // One more than is listed, to know there are more.
        limit: Some((FOUND_MAX + 1) as u32),
        ..Default::default()
    };
    let c = Arc::clone(core);
    // The search reads masked text, as the journal's does: a registered secret in a task's brief or title
    // cannot be found by asking whether a prefix of it still matches.
    let got = tokio::task::spawn_blocking(move || {
        let scrubber = &c.tools.scrubber;
        c.task_list_masked(params, &|s| scrubber.scrub(s).0)
    })
    .await;
    let Ok(Ok(got)) = got else {
        return "Tasks: they could not be read just now.\n".into();
    };
    words(r, ask, since_ms, &got) + &planned(r, ask, &got, told)
}

/// The steps of runs and the agents' tasks that match the words, which have no run of their own (issue 164), but for `told`: each with its whole id, by
/// which `task.update` and `task.close` take it.
fn planned(r: &Reader<'_>, ask: &Ask, got: &TaskListResult, told: &HashSet<String>) -> String {
    if ask.words.is_none() {
        return String::new();
    }
    let found: Vec<_> = (got.records.iter())
        .filter(|t| t.session.is_none() && !told.contains(&t.id))
        .collect();
    if found.is_empty() {
        return String::new();
    }
    let n = found.len();
    let mut out = format!(
        "Steps of runs, and other planned tasks with no run of their own: {n} found, newest first. {OTHERS}:\n"
    );
    for t in found.iter().take(FOUND_MAX) {
        let under = t.parent.as_deref().map(|p| format!(" · under {p}"));
        let title = r.words(&t.origin.session, &t.title, 160);
        let _ = writeln!(
            out,
            "- {} · {} · v{}{} · {title}",
            t.id,
            t.state.as_str(),
            t.version,
            under.unwrap_or_default()
        );
    }
    if n > FOUND_MAX {
        let _ = writeln!(
            out,
            "… and {} more match: narrow with `words`",
            n - FOUND_MAX
        );
    }
    out
}

/// The answer's words, from what `task.list` gave.
fn words(r: &Reader<'_>, ask: &Ask, since_ms: Option<u64>, got: &TaskListResult) -> String {
    let what = asked(ask, r, since_ms);
    if got.tasks.is_empty() {
        return format!("Tasks ({what}): none match.\n");
    }
    let more = got.tasks.len() > FOUND_MAX;
    let shown = got.tasks.iter().take(FOUND_MAX);
    let n = got.tasks.len().min(FOUND_MAX);
    let mut out = format!(
        "Tasks ({what}): {}{n} found, newest first. {OTHERS}:\n",
        if more { "the newest " } else { "" }
    );
    for t in shown {
        out.push_str(&task_line_in(t, r));
        let report = got
            .details
            .iter()
            .find(|d| d.task_id == t.task_id)
            .and_then(|d| d.report_line.as_deref());
        if let Some(line) = report {
            // The report is the words of the task's own session.
            let _ = writeln!(out, "  report: {}", r.words(&t.task_id, line, 200));
        }
    }
    if more {
        out.push_str("… more match, not listed here: narrow with `words`, `since` or `ended`\n");
    }
    out
}
