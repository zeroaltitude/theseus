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

impl Core {
    /// `project.show` for `look.work`: the project named by `id` (its id or the end of it), at most `items`
    /// records under it.
    pub fn project_detail(&self, id: &str, items: usize) -> Result<ProjectDetail, RpcFailure> {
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
        // The objective and acceptance are the owner's unless a model wrote them (`TaskRecord::is_owners`); the
        // record names the conversation that did.
        let objective = match (p.is_owners(), p.origin.session.is_empty()) {
            (true, _) => Hand::Owner,
            (false, false) => Hand::Model(p.origin.session.clone()),
            (false, true) => Hand::Unproven(None),
        };
        let (involved, tasks_more) =
            project::involved::bounded(self.project_involved(&tasks, p), PROJECT_TASKS_LISTED);
        Ok(ProjectDetail {
            info: self.project_info(&tasks, p),
            title,
            objective,
            objective_text: p.objective.clone(),
            acceptance: p.acceptance.clone(),
            items: rows,
            items_more,
            tasks: involved,
            tasks_more,
        })
    }
}
