//! The weekly review (theseus-n5ui2): a routine made with the project where he asks for one (issue 157: off unless he
//! does; it spends), whose
//! runs are fresh tasks. Its run log (`routine.runs`) is the project's
//! history, and the project's `review` field names its routine.

use theseus_protocol::routines::RoutineSpec;

use crate::config::ProjectsConfig;
use crate::routine::{self, Book, NewRoutine};

/// Whether a weekly review is asked for: by its schedule, said. Nothing said is no review, and so is `none`.
pub fn asked(schedule: &str) -> bool {
    !matches!(schedule.trim(), "" | "none")
}

/// What another agent that asks for one is told; Theseus asks him on a card (`ASKS_REVIEW`).
pub const HIS_ALONE: &str =
    "a weekly review spends money on a schedule, so only the owner adds one";

/// The routine's title.
pub fn title(project_title: &str) -> String {
    let (t, _) = crate::scrub::safe::head(project_title, 60);
    format!("Review: {t}")
}

/// What each weekly run does. It names the project by id, because a run is a
/// fresh task that sees nothing of the conversation that made the project.
pub fn brief(project: &str, project_title: &str) -> String {
    format!(
        "You are the weekly review of the project {project} (\"{project_title}\"). Do these in \
         order, then report.\n\
         1. Read the project: run `theseus project show {project}`. {IS} Its milestones and their dates are the plan.\n\
         2. Read the week: what closed (`theseus tasks`, the project's steps and milestones that \
         changed state since the last run), the reports that came in, and your last run's report.\n\
         3. Say what slipped: each overdue or moved milestone, what it cost (the dollars a step \
         spent), and why, as far as the record shows.\n\
         4. Propose next week's steps: record each as a plan item with `task_create` (a `title`, \
         and `parent` {project}), so they appear in the project's slice. Propose only what the \
         record supports; do not start tasks.\n\
         5. Where a decision is the owner's (a date to move, a milestone to drop, a trade-off), \
         do not decide it: put it under a `Decisions for you` heading in your report with the \
         options and your recommendation. If work cannot proceed without the decision, \
         ask with `owner_ask`.\n\
         Keep the report short: progress as `done/total`, what slipped, next week's steps, then \
         decisions. If nothing changed since the last run, say so in one line."
    )
}

/// What a stored brief said before what Theseus changes of a project was his to change: whose the goal is, which may not be
/// so any more.
const OPENS: &str = "You are the weekly review of the project ";
const WAS: &str = "Its goal and acceptance are the owner's: never change them.";
const IS: &str = "Its goal and acceptance are what the project is for: never change them.";

/// A stored brief as a run of it reads it.
pub fn as_it_is(brief: &str) -> String {
    match brief.starts_with(OPENS) {
        true => brief.replace(WAS, IS),
        false => brief.to_string(),
    }
}

/// The request for `project`'s review: its routine's words.
pub fn request(
    cfg: &ProjectsConfig,
    (project, project_title): (&str, &str),
    schedule: &str,
    usd: Option<f64>,
) -> NewRoutine {
    NewRoutine {
        title: title(project_title),
        schedule: match schedule.trim() {
            "weekly" | "yes" => cfg.review_schedule.clone(),
            s => s.to_string(),
        },
        brief: brief(project, project_title),
        budget_usd: Some(usd.unwrap_or(cfg.review_run_usd)),
        month_usd: Some(cfg.review_month_usd.max(usd.unwrap_or(0.0))),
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
        let mut out = vec![crate::task_graph::record(&named)?];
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

#[test]
fn weekly_reviews_use_the_available_owner_question_tool() {
    let text = brief("project:demo", "Demo");
    assert!(text.contains("ask with `owner_ask`"));
    assert!(!text.contains("has no owner_ask"));
}
