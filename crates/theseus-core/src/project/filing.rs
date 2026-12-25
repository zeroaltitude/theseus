//! **A new task goes to the right project** (issue 157). What a turn of the owner's left in his Inbox is asked about once, after
//! the turn, off its path: which of his open projects is it part of (`filing.v1`)? Where the judge is sure, Theseus moves it
//! there, as any act of his, and says so in one line with an Undo of its own, which puts it back into the Inbox. Under the bar
//! it stays there, and nothing is said.
//!
//! - It moves only what is still as it was asked about, still in the Inbox, and into a project that is still open: what he did
//!   meanwhile stands.
//! - It is no word of his: a project that has Theseus take its next task by itself asks him about this one (`kept::has_yes`).

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use anyhow::Result;
use theseus_judge::builders::{FilingInput, FilingProject};
use theseus_protocol::plan::{PlanAct, INBOX};
use theseus_protocol::tasks::{TaskKind, TaskRecord};

use super::acts::{self, Asked, Hand};
use crate::rpc::Core;
use crate::task_graph as graph;

/// What the turns wrote down, in memory: a task is asked about once, for the turn that wrote it, as that turn left it. What a
/// stop cuts off stays in the Inbox.
#[derive(Debug, Default)]
pub struct Ended(std::sync::Mutex<Noted>);

#[derive(Debug, Default)]
struct Noted {
    /// By conversation: what its turn at work has put into the Inbox, each at the version that turn left it.
    at_work: HashMap<String, BTreeMap<String, u64>>,
    ended: Vec<(String, Vec<(String, u64)>)>,
}

impl Ended {
    fn all(&self) -> std::sync::MutexGuard<'_, Noted> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The turn at work in `session` wrote `t` down in the Inbox, or changed one that it had written.
    pub fn noted(&self, session: &str, t: &TaskRecord, new: bool) {
        let mut all = self.all();
        let its = all.at_work.entry(session.into()).or_default();
        match in_the_inbox(t) {
            true if new || its.contains_key(&t.id) => {
                its.insert(t.id.clone(), t.version);
            }
            true => {}
            false => {
                its.remove(&t.id);
            }
        }
    }

    /// These were written into the Inbox after a turn of `session` (`heard.rs`).
    pub fn left<'t>(&self, session: &str, tasks: impl Iterator<Item = &'t TaskRecord>) {
        let its: Vec<(String, u64)> = (tasks.filter(|t| in_the_inbox(t)))
            .map(|t| (t.id.clone(), t.version))
            .collect();
        if !its.is_empty() {
            self.all().ended.push((session.into(), its));
        }
    }

    /// The turn in `session` has ended.
    pub fn push(&self, session: &str) {
        let mut all = self.all();
        if let Some(its) = all.at_work.remove(session).filter(|its| !its.is_empty()) {
            all.ended.push((session.into(), its.into_iter().collect()));
        }
    }

    #[cfg(test)]
    pub(crate) fn taken(&self) -> Vec<(String, Vec<(String, u64)>)> {
        self.take()
    }

    fn take(&self) -> Vec<(String, Vec<(String, u64)>)> {
        // Most ticks find nothing.
        std::mem::take(&mut self.all().ended)
    }
}

impl Core {
    /// The driver's tick: what the turns that ended left in the Inbox, asked about off the tick.
    pub(crate) fn file_if_due(self: &Arc<Self>) {
        for (session, tasks) in self.tools.filing.take() {
            match self.left_in_the_inbox(&tasks) {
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

    /// Those of `tasks` that are as their turn left them, where there is a project to move one to.
    fn left_in_the_inbox(&self, tasks: &[(String, u64)]) -> Result<Vec<TaskRecord>> {
        let all = graph::all(&self.store)?;
        if !all.iter().any(is_open_project) {
            return Ok(vec![]);
        }
        let as_left = |t: &TaskRecord| tasks.iter().any(|(id, v)| *id == t.id && *v == t.version);
        Ok((all.into_iter())
            .filter(|t| in_the_inbox(t) && as_left(t))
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
