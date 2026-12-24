//! One project as `look.work` reads it (`id`): what `project.show` reads, with whose words each title and the
//! objective are, so the look can say which are another conversation's (`task_graph::title_hands`).
//!
//! Read-only, bounded to `items` records under the project and [`PROJECT_TASKS_LISTED`] involved tasks, and the
//! same views `theseus project show` prints: nothing is given that command would not print.

use theseus_protocol::projects::{ProjectInfo, ProjectTask, PROJECT_TASKS_LISTED};
use theseus_protocol::tasks::TaskRecord;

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
}

impl Core {
    /// What `keep` takes of the owner's plan, what is open first and the newest first, at most `limit`, and how many more
    /// there are; with `inbox`, of what is in no project alone. No run and no step of one is in it, and nothing of the self
    /// loop's own list.
    pub fn planned_rows(
        &self,
        limit: usize,
        inbox: bool,
        keep: &dyn Fn(&TaskRecord) -> bool,
    ) -> Result<(Vec<PlannedRow>, usize), RpcFailure> {
        let _plan = self.store.lock_task(project::acts::LOCK);
        let records = crate::task_graph::all(&self.store)?;
        let apart = crate::rsi::backlog::container(&self.store);
        let apart: Vec<String> = apart.into_iter().collect();
        let mut rows = theseus_protocol::plan::tasks_of(&records, &apart);
        rows.retain(|t| project::planned::planned(&records, t) && keep(t));
        rows.retain(|t| !inbox || !theseus_protocol::plan::in_a_project(&records, t));
        rows.sort_by_key(|t| (t.state.is_closed(), std::cmp::Reverse(t.created_at_ms)));
        let more = rows.len().saturating_sub(limit);
        rows.truncate(limit);
        let hands = crate::task_graph::title_hands(&self.store, &rows)?;
        let rows = rows.into_iter().zip(hands).map(|(t, title)| PlannedRow {
            task: t.clone(),
            title,
            project: project::project_of(&records, t).map(|p| p.id.clone()),
        });
        Ok((rows.collect(), more))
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
