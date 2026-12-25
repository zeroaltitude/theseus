//! The owner's own tasks in `look.work` (issue 157): what he has to do, in his projects and in his Inbox, each with where it
//! is and the id and version that an edit of it names, so that "that one's done" finds its task in one look. They come
//! before the runs in `tasks`; `words`, `since` and `ended` narrow them as they narrow the runs, and then what has ended is
//! there too.

use std::collections::HashSet;
use std::fmt::Write;

use theseus_protocol::next::{NextAsk, NextParams};
use theseus_protocol::plan::{DROP, INBOX};
use theseus_protocol::tasks::TaskState;

use super::horizon::{left_out, WRITTEN};
use super::reader::Reader;
use super::{Ask, PLANNED_MAX};
use crate::rpc::project_look::PlannedRow;

/// The lines, and the ids they are of; `inbox`: of what is in no project alone.
pub(super) fn planned(r: &Reader<'_>, ask: &Ask, inbox: bool) -> (String, HashSet<String>) {
    let whose = match inbox {
        true => "The owner's Inbox, his tasks in no project",
        false => "The owner's own tasks, in his projects and in his Inbox",
    };
    let now = theseus_protocol::now_unix_ms();
    let since = ask.since.as_deref();
    let narrowed = theseus_protocol::TaskListParams {
        query: ask.words.clone(),
        ended: ask.ended,
        since_ms: since.and_then(|t| crate::look::since_ms(t, now).ok()),
        ..Default::default()
    };
    let asked = ask.finds().then_some(&narrowed);
    let Ok((rows, more)) = r.core.planned_rows(PLANNED_MAX, inbox, asked) else {
        let unread = "The owner's own tasks: they could not be read just now.\n";
        return (unread.into(), HashSet::new());
    };
    if rows.is_empty() {
        let none = if ask.finds() {
            "none match"
        } else {
            "none are open"
        };
        return (format!("{whose}: {none}.\n"), HashSet::new());
    }
    let mut out = format!(
        "{whose} ({}), what comes next first. {WRITTEN}:\n",
        rows.len() + more
    );
    out.push_str(&lines(r, &rows));
    left_out(&mut out, more, "of them");
    (out, rows.into_iter().map(|row| row.task.id).collect())
}

/// What can be begun now, or what is late, of all his tasks, in the order they come: the daemon's own answer
/// (`Core::project_next`), in the words of the list above.
pub(super) fn answered(r: &Reader<'_>, ask: NextAsk) -> String {
    let p = NextParams {
        ask,
        project: None,
        limit: Some(PLANNED_MAX as u32),
    };
    let read = r.core.project_next(&p).and_then(|n| {
        let ids: Vec<String> = n.rows.iter().map(|x| x.id.clone()).collect();
        Ok((r.core.planned_of(&ids)?, n))
    });
    let Ok((rows, n)) = read else {
        return "The owner's own tasks: they could not be read just now.\n".into();
    };
    if rows.is_empty() {
        return format!("{}\n", n.head());
    }
    let mut out = format!("{} {WRITTEN}:\n{}", n.head(), lines(r, &rows));
    left_out(&mut out, n.more as usize, "of them");
    out
}

fn lines(r: &Reader<'_>, rows: &[PlannedRow]) -> String {
    let now = theseus_protocol::now_unix_ms();
    let mut out = String::new();
    for row in rows {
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
            Some(ms) if row.late => format!(" · LATE, due {}", crate::wake::local(ms).full()),
            Some(ms) => format!(" · due {}", crate::wake::local(ms).full()),
            None => String::new(),
        };
        let start = match row.more.start_at_ms {
            Some(ms) if ms > now => format!(" · not before {}", crate::wake::local(ms).full()),
            _ => String::new(),
        };
        let soon = match row.more.priority {
            Some(p) => format!(" · {}", p.word()),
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
            "- {} v{} · {kind}{title} · {at}{part}{soon}{start}{due}{state}",
            t.short(),
            t.version
        );
    }
    out
}
