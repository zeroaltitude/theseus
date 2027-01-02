//! The weekly review (theseus-n5ui2): a routine made with the project where he asks for one, whose fire writes the week from
//! the project's records (`week.rs`) and posts it. It runs nothing and asks no model, so it costs nothing (issue 157). The
//! project's `review` field names its routine.

use theseus_protocol::routines::RoutineSpec;

use crate::config::ProjectsConfig;
use crate::routine::{self, Book, NewRoutine};

/// Whether a weekly review is asked for: by its schedule, said. Nothing said is no review, and so is `none`.
pub fn asked(schedule: &str) -> bool {
    !matches!(schedule.trim(), "" | "none")
}

/// What another agent that asks for one is told.
pub const HIS_ALONE: &str =
    "a weekly review is posted to the owner every week, so only the owner adds one";

/// The routine's title.
pub fn title(project_title: &str) -> String {
    let (t, _) = crate::scrub::safe::head(project_title, 60);
    format!("Review: {t}")
}

/// What its routine says of itself: a list of routines shows it.
pub fn brief(project: &str, project_title: &str) -> String {
    format!(
        "The week of the project {project} (\"{project_title}\"), written from its records: what moved, what did not, what it \
         cost and what comes next."
    )
}

const CENT: f64 = 0.01;

/// The request for `project`'s review: its routine's words.
pub fn request(
    cfg: &ProjectsConfig,
    (project, project_title): (&str, &str),
    schedule: &str,
) -> NewRoutine {
    NewRoutine {
        title: title(project_title),
        schedule: match schedule.trim() {
            "weekly" | "yes" => cfg.review_schedule.clone(),
            s => s.to_string(),
        },
        brief: brief(project, project_title),
        // A routine has a budget. This one opens no run, so the least there is.
        budget_usd: Some(CENT),
        month_usd: Some(CENT),
        deliver_to: None,
        catch_up: None,
        speak: None,
        start: None,
        stop: None,
        carry: None,
        grant: vec![],
    }
}

/// Make the review routine and the project it serves, `frame`, in one: the project's own record is written with the
/// review's name in it.
pub fn with_project(
    (kernel, store, book): (&theseus_kernel::Kernel, &crate::store::Store, &Book),
    new: &NewRoutine,
    by: &str,
    project: &theseus_protocol::tasks::TaskRecord,
    frame: Vec<theseus_store::NewRecord>,
) -> Result<RoutineSpec, String> {
    let prepared = routine::prepare(kernel, &book.cfg, new, by, None)?;
    routine::create_with(kernel, store, book, prepared, by, |s| {
        let mut named = project.clone();
        named.review = Some(s.session_id.clone());
        let mut out = vec![crate::task_graph::written(store, &named)?];
        out.extend(frame.into_iter().filter(|r| {
            r.kind != theseus_store::kinds::TASK || r.key.as_deref() != Some(&project.id)
        }));
        Ok(out)
    })
    .map_err(|e| format!("{e:#}"))
}

/// Whether `routine` is a project's weekly review.
pub fn of_a_project(store: &crate::store::Store, routine: &str) -> anyhow::Result<bool> {
    Ok(crate::task_graph::all(store)?
        .iter()
        .any(|t| t.review.as_deref() == Some(routine)))
}

/// Whether `routine` is the weekly review of a project that has ended: then it runs no more, though a close that was cut
/// off has not deleted it yet.
pub fn over(store: &crate::store::Store, routine: &str) -> anyhow::Result<bool> {
    Ok(crate::task_graph::all(store)?
        .iter()
        .any(|t| t.review.as_deref() == Some(routine) && t.state.is_closed()))
}

/// The project whose weekly review `routine` is.
pub fn project_of(store: &crate::store::Store, routine: &str) -> anyhow::Result<Option<String>> {
    let all = crate::task_graph::all(store)?;
    let of = all
        .into_iter()
        .find(|t| t.review.as_deref() == Some(routine));
    Ok(of.map(|t| t.id))
}
