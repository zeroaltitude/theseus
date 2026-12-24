//! The owner's own tasks in `look.work` (issue 157): what he has to do, in his projects and in his Inbox, each with where it
//! is and the id and version that an edit of it names, so that "that one's done" finds its task in one look. They come
//! before the runs in `tasks`; `words`, `since` and `ended` narrow them as they narrow the runs, and then what has ended is
//! there too.

use std::fmt::Write;

use theseus_protocol::plan::{DROP, INBOX};
use theseus_protocol::tasks::{TaskRecord, TaskState};

use super::horizon::{left_out, WRITTEN};
use super::reader::Reader;
use super::{Ask, PLANNED_MAX};

/// The lines; `inbox`: of what is in no project alone.
pub(super) fn planned(r: &Reader<'_>, ask: &Ask, inbox: bool) -> String {
    let whose = match inbox {
        true => "The owner's Inbox, his tasks in no project",
        false => "The owner's own tasks, in his projects and in his Inbox",
    };
    let now = theseus_protocol::now_unix_ms();
    let since = ask.since.as_deref();
    let since = since.and_then(|t| crate::look::since_ms(t, now).ok());
    let words: Vec<String> = (ask.words.iter())
        .flat_map(|w| w.split_whitespace())
        .map(str::to_lowercase)
        .collect();
    // A known value in a title is not found by a part of it, as in the runs' search.
    let has = |t: &TaskRecord| {
        let said = r
            .core
            .tools
            .scrubber
            .scrub(&format!("{}\n{}", t.title, t.objective));
        let said = said.0.to_lowercase();
        words.iter().all(|w| said.contains(w))
    };
    let keep = |t: &TaskRecord| {
        let ended = match ask.ended {
            Some(ended) => t.state.is_closed() == ended,
            None => ask.finds() || !t.state.is_closed(),
        };
        ended && since.is_none_or(|ms| t.updated_at_ms >= ms) && (words.is_empty() || has(t))
    };
    let Ok((rows, more)) = r.core.planned_rows(PLANNED_MAX, inbox, &keep) else {
        return "The owner's own tasks: they could not be read just now.\n".into();
    };
    if rows.is_empty() {
        let none = if ask.finds() {
            "none match"
        } else {
            "none are open"
        };
        return format!("{whose}: {none}.\n");
    }
    let mut out = format!("{whose} ({}). {WRITTEN}:\n", rows.len() + more);
    for row in &rows {
        let t = &row.task;
        let at = match &row.project {
            Some(p) => format!("project {}", crate::task::short(p)),
            None => "Inbox".to_string(),
        };
        let part = match t.parent.as_deref() {
            Some(p) if p != INBOX && row.project.as_deref() != Some(p) => {
                format!(", under {}", crate::task::short(p))
            }
            _ => String::new(),
        };
        let due = match t.due_at_ms {
            Some(ms) => format!(" · due {}", crate::wake::local(ms).full()),
            None => String::new(),
        };
        let state = match t.state {
            TaskState::Accepted => String::new(),
            TaskState::Abandoned => format!(" · {}", DROP.state),
            s => format!(" · {}", s.as_str()),
        };
        let kind = if t.kind.is_item() {
            ""
        } else {
            "milestone · "
        };
        let title = r.hand(&row.title, &t.title, 100);
        let _ = writeln!(
            out,
            "- {} v{} · {kind}{title} · {at}{part}{due}{state}",
            t.short(),
            t.version
        );
    }
    left_out(&mut out, more, "of them");
    out
}
