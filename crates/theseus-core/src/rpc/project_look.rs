//! One project as `look.work` reads it (`id`): what `project.show` reads, with whose words each title and the
//! objective are, so the look can say which are another conversation's (`task_graph::title_hands`).
//!
//! Read-only, bounded to `items` records under the project and [`PROJECT_TASKS_LISTED`] involved tasks, and the
//! same views `theseus project show` prints: nothing is given that command would not print.

use std::collections::HashSet;

use theseus_protocol::plan::in_a_project;
use theseus_protocol::projects::{ProjectInfo, ProjectTask, PROJECT_TASKS_LISTED};
use theseus_protocol::tasks::TaskRecord;
use theseus_protocol::work::shelf::Shelf;

use super::server::RpcFailure;
use super::Core;
use crate::content::Hand;
use crate::project;

/// One project, as `look.work` shows it.
pub struct ProjectDetail {
    pub info: ProjectInfo,
    /// Whose the project's title is, and whose its objective and acceptance are.
    pub title: Hand,
    pub objective: Hand,
    /// Whose words what done means is.
    pub acceptance_by: Hand,
    pub objective_text: String,
    pub acceptance: Vec<String>,
    /// The milestones and steps under it, depth first, each with whose its title is; the first `items` of them.
    pub items: Vec<(TaskRecord, Hand)>,
    /// How many more there were under it than `items` holds.
    pub items_more: usize,
    /// The tasks involved in it, those still going first, and how many more there were.
    pub tasks: Vec<ProjectTask>,
    pub tasks_more: u32,
}

/// A task or milestone of the owner's plan, as `look.work` lists it.
pub struct PlannedRow {
    pub task: TaskRecord,
    /// Whose words its title is.
    pub title: Hand,
    /// The project it is in at some depth; none for the Inbox.
    pub project: Option<String>,
    /// What it has beside its record, and whether its day is over.
    pub more: theseus_protocol::plan::PlanMore,
    pub late: bool,
}

impl Core {
    /// The owner's tasks that `ask` finds, or, when it narrows nothing, those shown now: what is open first and the newest
    /// first, at most `limit`, and how many more there are; with `inbox`, of what is in no project alone. It is what Work,
    /// the terminal and Discord show him (`shelves.rs`): no run and no step of one, nothing an agent wrote down for itself,
    /// and nothing of the self loop's own list.
    pub fn planned_rows(
        &self,
        limit: usize,
        inbox: bool,
        ask: Option<&theseus_protocol::TaskListParams>,
    ) -> Result<(Vec<PlannedRow>, usize), RpcFailure> {
        let _plan = self.store.lock_task(project::acts::LOCK);
        let records = crate::task_graph::all_shown(&self.store, &self.kernel)?;
        let (shelves, _) = self.record_shelves(&records, &[]);
        let scrubber = &self.tools.scrubber;
        let found: Option<HashSet<String>> = ask.map(|p| {
            let mask = |s: &str| scrubber.scrub(s).0;
            let found = super::task_history::planned_in(&records, p, &mask);
            found.into_iter().map(|t| t.id).collect()
        });
        let shown = |t: &TaskRecord| {
            shelves.get(&t.id).is_some_and(|s| match &found {
                Some(found) => *s != Shelf::Agents && found.contains(&t.id),
                None => s.is_now(),
            })
        };
        let apart = crate::rsi::backlog::container(&self.store);
        let apart: Vec<String> = apart.into_iter().collect();
        let mut rows = theseus_protocol::plan::tasks_of(&records, &apart);
        rows.retain(|t| shown(t) && !(inbox && in_a_project(&records, t)));
        let beside = project::more::Beside::read(&self.store)?;
        let order = project::next::ordered(&records, &beside, None);
        let at = |t: &TaskRecord| order.iter().position(|id| *id == t.id);
        rows.sort_by_key(|t| {
            let at = at(t).unwrap_or(usize::MAX);
            (t.state.is_closed(), at, std::cmp::Reverse(t.created_at_ms))
        });
        let more = rows.len().saturating_sub(limit);
        rows.truncate(limit);
        Ok((self.planned_rows_of(&records, &beside, rows)?, more))
    }

    /// The tasks `ids`, in that order, as `planned_rows` gives them.
    pub fn planned_of(&self, ids: &[String]) -> Result<Vec<PlannedRow>, RpcFailure> {
        let _plan = self.store.lock_task(project::acts::LOCK);
        let records = crate::task_graph::all_shown(&self.store, &self.kernel)?;
        let beside = project::more::Beside::read(&self.store)?;
        let of = |id: &String| records.iter().find(|t| t.id == *id);
        let rows = ids.iter().filter_map(of).collect();
        self.planned_rows_of(&records, &beside, rows)
    }

    /// `rows` of `records`, each with whose words its title is, where it is and what it has beside its record.
    fn planned_rows_of(
        &self,
        records: &[TaskRecord],
        beside: &project::more::Beside,
        rows: Vec<&TaskRecord>,
    ) -> Result<Vec<PlannedRow>, RpcFailure> {
        let hands = crate::task_graph::title_hands(&self.store, &rows)?;
        let rows = rows.into_iter().zip(hands).map(|(t, title)| PlannedRow {
            late: project::next::late(t, self.kernel.now_ms()),
            more: beside.of(&t.id).cloned().unwrap_or_default(),
            task: t.clone(),
            title,
            project: project::project_of(records, t).map(|p| p.id.clone()),
        });
        Ok(rows.collect())
    }

    /// `project.show` for `look.work`: the project named by `id` (its id or the end of it), at most `items`
    /// records under it.
    pub fn project_detail(&self, id: &str, items: usize) -> Result<ProjectDetail, RpcFailure> {
        // Whose the words are is kept beside the record: both are read as one act left them.
        let _plan = self.store.lock_task(project::acts::LOCK);
        let tasks = crate::task_graph::all_shown(&self.store, &self.kernel)?;
        let p = Self::project_named(&tasks, id)?;
        let below: Vec<&TaskRecord> = crate::task_graph::subtree(&tasks, &p.id)
            .into_iter()
            .filter(|t| t.id != p.id)
            .collect();
        let items_more = below.len().saturating_sub(items);
        let shown: Vec<&TaskRecord> = below.into_iter().take(items).collect();
        let recs: Vec<&TaskRecord> = std::iter::once(p).chain(shown.iter().copied()).collect();
        let mut hands = crate::task_graph::title_hands(&self.store, &recs)?.into_iter();
        let short = || RpcFailure::invalid(anyhow::anyhow!("a title was left without its hand"));
        let title = hands.next().ok_or_else(short)?;
        let mut rows = Vec::new();
        for t in shown {
            rows.push((t.clone(), hands.next().ok_or_else(short)?));
        }
        // Each is the owner's unless a model wrote it (`project::kept::goal_hands`).
        let (objective, acceptance_by) = project::kept::goal_hands(&self.store, p)?;
        let (involved, tasks_more) =
            project::involved::bounded(self.project_involved(&tasks, p), PROJECT_TASKS_LISTED);
        Ok(ProjectDetail {
            info: self.project_info(&tasks, p),
            title,
            objective,
            acceptance_by,
            objective_text: p.objective.clone(),
            acceptance: p.acceptance.clone(),
            items: rows,
            items_more,
            tasks: involved,
            tasks_more,
        })
    }
}
