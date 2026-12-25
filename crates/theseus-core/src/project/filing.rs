//! **A new task goes to the right project** (issue 157). What a turn of the owner's left in his Inbox is asked about once, after
//! the turn, off its path: which of his open projects is it part of (`filing.v1`)? Where the judge is sure, Theseus moves it
//! there, as any act of his, and says so in one line with an Undo of its own, which puts it back into the Inbox. Under the bar
//! it stays there, and nothing is said.
//!
//! - It moves only what is still as it was asked about, still in the Inbox, and into a project that is still open: what he did
//!   meanwhile stands.
//! - It is no word of his: a project that has Theseus take its next task by itself asks him about this one (`kept::has_yes`).

use std::collections::HashSet;
use std::sync::Arc;

use anyhow::Result;
use theseus_judge::builders::{FilingInput, FilingProject};
use theseus_protocol::plan::{PlanAct, INBOX};
use theseus_protocol::tasks::{TaskKind, TaskRecord};

use super::acts::{self, Asked, Hand};
use crate::rpc::Core;
use crate::task_graph as graph;

/// The most tasks of one turn that are asked about.
const MOST: usize = 5;

/// After how long a task that a turn wrote down is not asked about any more: it stands where he left it.
const FRESH_MS: u64 = 3_600_000;

/// The conversations whose turns ended and have not been looked at, and the tasks that were asked about, in memory: what a stop
/// cuts off stays in the Inbox.
#[derive(Debug, Default)]
pub struct Ended(std::sync::Mutex<(Vec<String>, HashSet<String>)>);

impl Ended {
    /// A turn in `session` has ended.
    pub fn push(&self, session: &str) {
        let mut all = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if !all.0.iter().any(|s| s == session) {
            all.0.push(session.into());
        }
    }

    fn take(&self) -> Vec<String> {
        // Most ticks find nothing.
        std::mem::take(&mut self.0.lock().unwrap_or_else(|e| e.into_inner()).0)
    }

    /// Whether `task` is asked about for the first time.
    fn first(&self, task: &str) -> bool {
        let mut all = self.0.lock().unwrap_or_else(|e| e.into_inner());
        all.1.insert(task.into())
    }
}

impl Core {
    /// The driver's tick: what the turns that ended left in the Inbox, asked about off the tick.
    pub(crate) fn file_if_due(self: &Arc<Self>) {
        for session in self.tools.filing.take() {
            match self.left_in_the_inbox(&session) {
                Ok(tasks) if !tasks.is_empty() => {
                    let core = self.clone();
                    tokio::spawn(async move { core.file(&session, tasks).await });
                }
                Ok(_) => {}
                Err(e) => {
                    tracing::warn!(error = %format!("{e:#}"), "what a turn wrote down was not looked at for a project");
                }
            }
        }
    }

    /// The tasks that `session` wrote down a moment ago and that stand in the Inbox, where there is a project to move one to.
    fn left_in_the_inbox(&self, session: &str) -> Result<Vec<TaskRecord>> {
        let all = graph::all(&self.store)?;
        if !all.iter().any(is_open_project) {
            return Ok(vec![]);
        }
        let now = self.kernel.now_ms();
        Ok((all.into_iter())
            .filter(|t| t.origin.session == session && in_the_inbox(t))
            .filter(|t| t.created_at_ms + FRESH_MS >= now && self.tools.filing.first(&t.id))
            .take(MOST)
            .collect())
    }

    /// Each of `tasks`, asked about and moved where the judge is sure.
    pub(crate) async fn file(self: &Arc<Self>, session: &str, tasks: Vec<TaskRecord>) {
        for t in tasks {
            let all = match graph::all(&self.store) {
                Ok(all) => all,
                Err(e) => {
                    tracing::warn!(error = %format!("{e:#}"), "the projects were not read");
                    return;
                }
            };
            let mut open: Vec<&TaskRecord> = all.iter().filter(|p| is_open_project(p)).collect();
            open.sort_by_key(|p| std::cmp::Reverse(p.updated_at_ms));
            let input = FilingInput {
                task: t.title.clone(),
                objective: t.objective.clone(),
                projects: (open.iter().enumerate())
                    .map(|(i, p)| FilingProject {
                        key: format!("p{}", i + 1),
                        name: p.title.clone(),
                        goal: p.objective.clone(),
                    })
                    .collect(),
            };
            let Some(key) = self.runner.judge.judge_filing(session, &t.id, input).await else {
                continue;
            };
            let at = key.strip_prefix('p').and_then(|n| n.parse::<usize>().ok());
            let Some(p) = at.and_then(|n| open.get(n.wrapping_sub(1))) else {
                continue;
            };
            if let Err(e) = self.filed(session, &t, &p.id) {
                tracing::info!(error = %format!("{e:#}"), task = %t.id, "a task was not moved to the project it fits");
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn filed_for_test(
        &self,
        session: &str,
        t: &TaskRecord,
        project: &str,
    ) -> Result<()> {
        self.filed(session, t, project)
    }

    /// `t`, as it was asked about, into `project`: one frame, and he is told in it.
    fn filed(&self, session: &str, t: &TaskRecord, project: &str) -> Result<()> {
        // An act of its own, apart from the turn's: its Undo puts the task back into the Inbox, and takes nothing else back.
        let hand = Hand {
            by: "Theseus".into(),
            turn: Some((session.into(), format!("turn_{}_filed", t.id))),
            ..Hand::default()
        };
        let asked = Asked {
            versions: std::iter::once((t.id.clone(), t.version)).collect(),
            ..Asked::default()
        };
        let act = PlanAct::Move {
            ids: vec![t.id.clone()],
            to: project.to_string(),
        };
        let home = self.home()?.session_id;
        let _plan = self.store.lock_task(acts::LOCK);
        let _own = self.store.lock_task(&t.id);
        let all = graph::all(&self.store)?;
        let still = (all.iter()).any(|x| x.id == t.id && in_the_inbox(x));
        let open = (all.iter()).any(|p| p.id == project && is_open_project(p));
        anyhow::ensure!(still && open, "it has gone on since it was asked about");
        self.plan_told_act(&home, session, (&[act], &asked, &hand), all)
    }
}

fn is_open_project(t: &TaskRecord) -> bool {
    super::is_project(t) && !t.state.is_closed()
}

fn in_the_inbox(t: &TaskRecord) -> bool {
    t.kind == TaskKind::Item
        && t.session.is_none()
        && !t.state.is_closed()
        && t.parent.as_deref() == Some(INBOX)
}
