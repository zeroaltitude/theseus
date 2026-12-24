//! `look.work`'s `projects` with `all` or `id`: the project list with the closed ones too (`theseus project list
//! --all`), or one project (`theseus project show ID`): its objective and acceptance, the milestones and steps
//! under it, and the tasks involved in it. Plain `projects` is `horizon::projects`, as before;
//! `id: inbox` is the owner's tasks that are in no project (`planned.rs`).
//!
//! Whose words each is: a project's title and a record's are the owner's or the conversation of the model that
//! wrote them (`Reader::hand`), an objective and its acceptance the owner's unless a model wrote them
//! (`TaskRecord::is_owners`), and an involved task's title is the words of the task's own session.

use std::fmt::Write;
use std::sync::Arc;

use super::horizon::{left_out, project_line, projects as open_projects, WRITTEN};
use super::reader::{field, Reader};
use super::{clip, planned, Ask, PROJECTS_MAX, PROJECT_ITEMS_MAX, PROJECT_TASKS_MAX};
use crate::Core;
use theseus_protocol::plan::INBOX_NAME;

/// The projects part: the plain list, the list with `all`, or the one `id` names.
pub(super) async fn projects(core: &Arc<Core>, r: &Reader<'_>, ask: &Ask) -> String {
    match &ask.project {
        Some(id) if id.trim().eq_ignore_ascii_case(INBOX_NAME) => {
            return planned::planned(r, ask, true).0
        }
        Some(id) => return one(core, r, id).await,
        None => {}
    }
    match ask.all {
        true => all(r),
        false => open_projects(r),
    }
}

/// Every project, closed ones too: the newest [`PROJECTS_MAX`], the older counted.
fn all(r: &Reader<'_>) -> String {
    let (list, older) = match r.core.projects_upto_all(PROJECTS_MAX, true) {
        Ok(l) => l,
        Err(_) => return "Projects: they could not be read just now.\n".into(),
    };
    if list.is_empty() {
        return "Projects: there are none.\n".into();
    }
    let mut out = format!(
        "Projects ({}, open and closed). {WRITTEN}:\n",
        list.len() + older
    );
    for row in &list {
        let title = r.hand(&row.title, &row.info.title, 100);
        let next = match (&row.info.next_title, &row.next) {
            (Some(t), Some(hand)) => Some(r.hand(hand, t, 80)),
            (Some(t), None) => Some(clip(t, 80, r.cuts)),
            _ => None,
        };
        out.push_str(&project_line(&row.info, &title, next, r.cuts));
    }
    left_out(&mut out, older, "older projects");
    out
}

/// One project by `id` (its id, or the end of it, at least four characters).
async fn one(core: &Arc<Core>, r: &Reader<'_>, id: &str) -> String {
    let (c, name) = (Arc::clone(core), id.to_string());
    let got = tokio::task::spawn_blocking(move || c.project_detail(&name, PROJECT_ITEMS_MAX)).await;
    let d = match got {
        Ok(Ok(d)) => d,
        Ok(Err(e)) => return format!("Project: {}\n", clip(&e.message, 200, r.cuts)),
        Err(_) => return "Project: it could not be read just now.\n".into(),
    };
    let title = r.hand(&d.title, &d.info.title, 100);
    let mut out = format!("Project. {WRITTEN}:\n");
    out.push_str(&project_line(&d.info, &title, None, r.cuts));
    if !d.objective_text.trim().is_empty() {
        let _ = writeln!(
            out,
            "Objective: {}",
            r.hand(&d.objective, &d.objective_text, 400)
        );
    }
    for line in d.acceptance.iter().take(5) {
        let _ = writeln!(out, "Done when: {}", r.hand(&d.acceptance_by, line, 160));
    }
    left_out(
        &mut out,
        d.acceptance.len().saturating_sub(5),
        "acceptance lines",
    );
    if !d.items.is_empty() || d.items_more > 0 {
        let _ = writeln!(out, "Under it ({}):", d.items.len() + d.items_more);
        for (t, hand) in &d.items {
            let due = match t.due_at_ms {
                Some(ms) => format!(" · due {}", crate::wake::local(ms).full()),
                None => String::new(),
            };
            let _ = writeln!(
                out,
                "- {} v{} · {} · {} · {}{due}",
                t.short(),
                t.version,
                t.kind.as_str(),
                t.state.as_str(),
                r.hand(hand, &t.title, 100)
            );
        }
        left_out(&mut out, d.items_more, "records under it");
    }
    if !d.tasks.is_empty() {
        let _ = writeln!(
            out,
            "Tasks involved ({}):",
            d.tasks.len() + d.tasks_more as usize
        );
        for t in d.tasks.iter().take(PROJECT_TASKS_MAX) {
            let _ = writeln!(
                out,
                "- {} · {} · {} · {}",
                field(&t.short, r.cuts),
                field(&t.how, r.cuts),
                field(&t.state, r.cuts),
                // A task's title is the words of the session that started it: its own.
                r.words(&t.task_id, &t.title, 100)
            );
        }
        left_out(
            &mut out,
            (d.tasks.len().saturating_sub(PROJECT_TASKS_MAX)) + d.tasks_more as usize,
            "involved tasks",
        );
    }
    out
}
