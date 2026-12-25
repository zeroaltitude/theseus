//! A project's items on the wire (issue 13): `project.item.add` and `project.item.close`, which are `project.act`'s Add
//! and Done (`rpc/plan.rs`) by their older names and answers, and `project.item.list`, a read.

use anyhow::Result;
use theseus_protocol::plan::{PlanAct, PlanActParams};
use theseus_protocol::projects::{
    ProjectItemAddParams, ProjectItemCloseParams, ProjectItemListParams, ProjectItemsResult,
};
use theseus_protocol::tasks::TaskRecord;
use theseus_protocol::{error_code, method};

use super::server::RpcFailure;
use super::Core;
use crate::approval::Answerer;
use crate::project::items;
use crate::task_graph as graph;

fn invalid(e: impl std::fmt::Display) -> RpcFailure {
    RpcFailure::new(error_code::INVALID_PARAMS, e.to_string())
}

/// The project `name` means: its id or an end of it, else the one open
/// project with that title (case aside).
pub(super) fn project_by<'a>(
    tasks: &'a [TaskRecord],
    name: &str,
) -> Result<&'a TaskRecord, RpcFailure> {
    match Core::project_named(tasks, name) {
        Ok(p) => Ok(p),
        Err(first) => {
            let want = name.trim().to_lowercase();
            let mut found = tasks.iter().filter(|t| {
                crate::project::is_project(t)
                    && !t.state.is_closed()
                    && t.title.trim().to_lowercase() == want
            });
            match (found.next(), found.next()) {
                (Some(p), None) => Ok(p),
                (Some(_), Some(_)) => Err(invalid(format!(
                    "more than one open project is titled {name:?}: name it by its id"
                ))),
                _ => Err(first),
            }
        }
    }
}

impl Core {
    /// `project.item.add`: a step on the project's list.
    pub fn project_item_add(
        &self,
        p: &ProjectItemAddParams,
        who: impl Into<Answerer>,
    ) -> Result<ProjectItemsResult, RpcFailure> {
        let who = who.into();
        let what = format!("an item of the project {}", p.project);
        let hand = self.plan_hand(&who, method::PROJECT_ITEM_ADD, &what)?;
        let to = project_by(&graph::all(&self.store)?, &p.project)?
            .id
            .clone();
        let act = PlanAct::Add {
            to: to.clone(),
            title: p.title.clone(),
            objective: None,
            acceptance: vec![],
            due: None,
            milestone: false,
            waits_for: vec![],
            owner: None,
            budget_usd: None,
            more: Default::default(),
        };
        let out = self.plan_act(&PlanActParams::of(act), (&hand, &who))?;
        self.items_result(&to, out.changed.into_iter().next().map(|(_, t, _)| t))
    }

    /// `project.item.close`: an item done.
    pub fn project_item_close(
        &self,
        p: &ProjectItemCloseParams,
        who: impl Into<Answerer>,
    ) -> Result<ProjectItemsResult, RpcFailure> {
        let who = who.into();
        let what = format!("closing the item {}", p.item);
        let hand = self.plan_hand(&who, method::PROJECT_ITEM_CLOSE, &what)?;
        let tasks = graph::all(&self.store)?;
        let found =
            items::named(&tasks, &p.item).map_err(|e| RpcFailure::new(error_code::NOT_FOUND, e))?;
        let project = crate::project::project_of(&tasks, found)
            .map(|t| t.id.clone())
            .unwrap_or_default();
        let act = PlanAct::Done {
            ids: vec![found.id.clone()],
            note: None,
        };
        let out = self.plan_act(&PlanActParams::of(act), (&hand, &who))?;
        self.items_result(&project, out.changed.into_iter().next().map(|(_, t, _)| t))
    }

    /// `project.item.list`: the project's open items, or all with `all`.
    pub fn project_item_list(
        &self,
        p: &ProjectItemListParams,
    ) -> Result<ProjectItemsResult, RpcFailure> {
        let tasks = graph::all(&self.store)?;
        let project = project_by(&tasks, &p.project)?;
        Ok(ProjectItemsResult {
            project: project.id.clone(),
            title: project.title.clone(),
            items: self.items_in_order(&tasks, &project.id, p.all)?,
            changed: None,
        })
    }

    /// The items of `project`: the open ones in the order they come, as everywhere, then with `all` the others, oldest first.
    fn items_in_order(
        &self,
        tasks: &[TaskRecord],
        project: &str,
        all: bool,
    ) -> Result<Vec<TaskRecord>, RpcFailure> {
        let beside = crate::project::more::Beside::read(&self.store)?;
        let order = crate::project::next::ordered(tasks, &beside, Some(project));
        let at = |t: &TaskRecord| {
            order
                .iter()
                .position(|id| *id == t.id)
                .unwrap_or(usize::MAX)
        };
        let mut rows = items::list(tasks, project, all);
        rows.sort_by_key(|t| (t.state.is_closed(), at(t)));
        Ok(rows.into_iter().cloned().collect())
    }

    /// The open list as it now stands, and the item that changed.
    fn items_result(
        &self,
        project: &str,
        changed: Option<TaskRecord>,
    ) -> Result<ProjectItemsResult, RpcFailure> {
        let tasks = graph::all(&self.store)?;
        let title = tasks
            .iter()
            .find(|t| t.id == project)
            .map(|t| t.title.clone())
            .unwrap_or_default();
        Ok(ProjectItemsResult {
            project: project.to_string(),
            title,
            items: self.items_in_order(&tasks, project, false)?,
            changed,
        })
    }
}
