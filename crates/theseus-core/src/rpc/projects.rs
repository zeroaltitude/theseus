//! The owner's verbs on projects (theseus-n5ui2): `project.create`,
//! `project.list` and `project.show`; `project.attach` is `project_attach`'s, and
//! how anything planned changes is `plan`'s. Each write is one frame. A
//! milestone's reminders are set in Home right after (`project::remind`).

use std::sync::Arc;

use anyhow::Result;
use serde_json::{json, Value};
use theseus_protocol::plan::{PlanAct, PlanActParams};
use theseus_protocol::projects::{
    ProjectAttachParams, ProjectCloseParams, ProjectCreateParams, ProjectCreateResult, ProjectInfo,
    ProjectItemAddParams, ProjectItemCloseParams, ProjectListParams, ProjectListResult,
    ProjectShowParams, ProjectShowResult, ProjectTask, PROJECT_TASKS_LISTED,
};
use theseus_protocol::tasks::TaskRecord;
use theseus_protocol::{error_code, method};

use super::server::{route, Conn, RpcFailure};
use super::Core;
use crate::approval::{Answerer, Refusal};
use crate::project::acts::Asked;
use crate::project::{self, remind};

/// The projects' methods, routed by `rpc_prefixed`.
pub(super) const OWN: [&str; 17] = [
    method::PROJECT_CREATE,
    method::PROJECT_LIST,
    method::PROJECT_SHOW,
    method::PROJECT_ATTACH,
    method::PROJECT_ATTACHMENTS,
    method::PROJECT_ITEM_ADD,
    method::PROJECT_ITEM_CLOSE,
    method::PROJECT_ITEM_LIST,
    method::PROJECT_CLOSE,
    method::PROJECT_ACT,
    method::PROJECT_CHANGES,
    method::PROJECT_TODAY,
    method::PROJECT_TAKERS,
    method::PROJECT_HABITS,
    method::PROJECT_NEXT,
    method::PROJECT_LINKS,
    method::PROJECT_WEEK,
];

fn invalid(e: impl std::fmt::Display) -> RpcFailure {
    RpcFailure::new(error_code::INVALID_PARAMS, e.to_string())
}

pub(super) fn failure(e: anyhow::Error) -> RpcFailure {
    match e.downcast::<Refusal>() {
        Ok(r) => RpcFailure {
            code: error_code::REFUSED,
            message: format!(
                "a project request from {} does not count: {}. Projects are the owner's, from a \
                 private place.",
                r.who, r.why
            ),
            data: json!({"who": r.who, "via": r.via, "why": r.why}),
        },
        Err(e) => RpcFailure::invalid(e),
    }
}

/// One project as `look.work` reads it: what `project.list` shows, and whose words its title and its next
/// milestone's title are.
pub struct ProjectRow {
    pub info: ProjectInfo,
    pub title: crate::content::Hand,
    pub next: Option<crate::content::Hand>,
}

/// What `Core::projects_upto` reads: the projects, and how many older open ones were left unread.
pub type ProjectsRead = (Vec<ProjectRow>, usize);

impl Core {
    /// The projects' methods, by name.
    pub(super) async fn rpc_projects(
        self: &Arc<Self>,
        name: &str,
        params: Value,
        conn: Conn<'_>,
    ) -> Result<Value, RpcFailure> {
        match name {
            method::PROJECT_CREATE => route(params, |p: ProjectCreateParams| {
                let who = conn.answerer(p.author.clone(), p.discord.clone());
                self.project_create(&p, who)
            }),
            method::PROJECT_LIST => route(params, |p| self.project_list(&p)),
            method::PROJECT_SHOW => route(params, |p| self.project_show(&p)),
            method::PROJECT_ITEM_ADD => route(params, |p: ProjectItemAddParams| {
                let who = conn.answerer(p.author.clone(), p.discord.clone());
                self.project_item_add(&p, who)
            }),
            method::PROJECT_ITEM_CLOSE => route(params, |p: ProjectItemCloseParams| {
                let who = conn.answerer(p.author.clone(), p.discord.clone());
                self.project_item_close(&p, who)
            }),
            method::PROJECT_ITEM_LIST => route(params, |p| self.project_item_list(&p)),
            method::PROJECT_ATTACHMENTS => route(params, |p| self.project_attachments(&p)),
            method::PROJECT_CHANGES => route(params, |p| self.project_changes(&p)),
            method::PROJECT_TODAY => {
                let p = super::server::parse(params)?;
                super::server::reply(self.project_today(p, conn).await?)
            }
            method::PROJECT_TAKERS => {
                route(params, |p: theseus_protocol::plan_more::TakersParams| {
                    self.project_takers(&conn.answerer(None, p.discord))
                })
            }
            method::PROJECT_HABITS => route(params, |_: theseus_protocol::plan::ChangesParams| {
                self.project_habits()
            }),
            method::PROJECT_NEXT => route(params, |p| self.project_next(&p)),
            method::PROJECT_WEEK => route(params, |p| self.project_week(&p)),
            method::PROJECT_LINKS => {
                let p = super::server::parse(params)?;
                super::server::reply(self.project_links(&p).await?)
            }
            method::PROJECT_ACT => {
                let p: PlanActParams = super::server::parse(params)?;
                let who = conn.answerer(p.author.clone(), p.discord.clone());
                super::server::reply(self.project_act(&p, who).await?)
            }
            method::PROJECT_CLOSE => {
                let p: ProjectCloseParams = super::server::parse(params)?;
                let who = conn.answerer(p.author.clone(), p.discord.clone());
                super::server::reply(self.project_close(&p, who).await?)
            }
            _ => route(params, |p: ProjectAttachParams| {
                let who = conn.answerer(p.author.clone(), p.discord.clone());
                self.project_attach(&p, who)
            }),
        }
    }

    pub(super) fn project_info(&self, tasks: &[TaskRecord], p: &TaskRecord) -> ProjectInfo {
        let env = crate::routine::Env {
            kernel: &self.kernel,
            store: &self.store,
            outbox: &self.outbox,
            target: None,
        };
        let book = &self.runner.tools.routines;
        let next = |id: &str| {
            let spec = book.find(&self.store, id).ok()?;
            crate::routine::info_of(&env, &spec).ok()?.next_ms
        };
        let mut info = project::info::info(tasks, p, self.kernel.now_ms(), &next);
        let involved = self.project_involved(tasks, p);
        info.tasks = involved.len() as u32;
        info.tasks_running = involved.iter().filter(|t| !t.ended).count() as u32;
        info.takes = project::takes::info_of(&self.store, tasks, &p.id).unwrap_or_default();
        info
    }

    /// `project.week`: what the last days of a project came to, from its records.
    pub fn project_week(
        &self,
        p: &theseus_protocol::next::WeekParams,
    ) -> Result<theseus_protocol::next::WeekResult, RpcFailure> {
        use project::week;
        let tasks = crate::task_graph::all_shown(&self.store, &self.kernel)?;
        let t = super::project_items::project_by(&tasks, &p.id)?;
        let next = self.project_next(&theseus_protocol::next::NextParams {
            project: Some(t.id.clone()),
            limit: Some(week::PROPOSED),
            ..Default::default()
        })?;
        let days = p.days.unwrap_or(week::DAYS).clamp(1, week::DAYS_MOST);
        let since = self
            .kernel
            .now_ms()
            .saturating_sub(u64::from(days) * week::DAY_MS);
        let spent = self.spent_by_session(since)?;
        // A run counts for the project it was started for, wherever its task is by now, and so in one week alone.
        let elsewhere = |r: &ProjectTask| {
            let run = (tasks.iter()).find(|x| x.session.as_deref() == Some(r.task_id.as_str()));
            let of = run.and_then(|x| x.origin.project.as_deref());
            of.is_some_and(|p| p != t.id)
        };
        let mut cost_known = spent.is_some();
        let runs: Vec<(ProjectTask, Option<u64>)> = (self.project_involved(&tasks, t).into_iter())
            .filter(|r| !elsewhere(r))
            .map(|r| {
                let its = spent.as_ref().and_then(|s| s.get(&r.task_id)).copied();
                cost_known &= its != Some(None);
                (r, its.flatten())
            })
            .collect();
        let stages = self.record_stages(&tasks);
        Ok(week::week(
            &tasks,
            t,
            &week::Read {
                now_ms: self.kernel.now_ms(),
                days,
                cost_known,
                stage: &|id| stages.get(id).cloned(),
                runs: &runs,
                next: &next,
            },
        ))
    }

    /// The tasks involved in `p` (`project::involved`): those still going first, then the newest first.
    pub(crate) fn project_involved(
        &self,
        tasks: &[TaskRecord],
        p: &TaskRecord,
    ) -> Vec<ProjectTask> {
        let mut tied = project::involved::tied(tasks, p, self.kernel.now_ms());
        // A review's runs are the tasks of its routine's execution; the routine's record outlives its delete.
        let routine = p.review.as_deref().and_then(|id| {
            self.store
                .get_meta::<theseus_protocol::routines::RoutineSpec>(&format!(
                    "{}{id}",
                    theseus_protocol::routines::KEY_PREFIX
                ))
                .ok()
                .flatten()
        });
        if let Some(spec) = routine {
            for e in self
                .kernel
                .tasks(Some(&spec.execution_id))
                .unwrap_or_default()
            {
                if !tied.iter().any(|(s, _)| *s == e.session_id) {
                    tied.push((e.session_id.clone(), project::involved::REVIEW));
                }
            }
        }
        let mut out: Vec<ProjectTask> = tied
            .into_iter()
            .filter_map(|(session, how)| self.project_task(tasks, &session, how))
            .collect();
        project::involved::order(&mut out);
        out
    }

    /// One involved task as it is listed: none for a session that is not a task or has no execution.
    fn project_task(&self, tasks: &[TaskRecord], session: &str, how: &str) -> Option<ProjectTask> {
        let tail = session.split_once('_').map_or(session, |(_, t)| t);
        let e = self
            .kernel
            .execution(&format!("exe_{tail}"))
            .ok()
            .flatten()?;
        let rec: Option<crate::session::SessionRecord> =
            self.store.get_session(session).ok().flatten();
        rec.as_ref()?.task.as_ref()?;
        let title = rec
            .as_ref()
            .and_then(|r| r.title.clone())
            .or_else(|| {
                tasks
                    .iter()
                    .find(|t| t.session.as_deref() == Some(session))
                    .map(|t| t.title.clone())
            })
            .unwrap_or_default();
        let ended = e.state.is_terminal();
        Some(ProjectTask {
            task_id: session.to_string(),
            short: crate::task::short(session),
            title,
            state: e.state.as_str().to_string(),
            ended,
            how: how.to_string(),
            started_at_ms: e.created_at_ms,
            ended_at_ms: ended.then_some(e.updated_at_ms),
        })
    }

    /// `project.create`: the project and its milestones, and its weekly review only where he asks for one, by its
    /// schedule: the wake that spends and the project it serves are one frame, so neither is there without the other.
    pub fn project_create(
        &self,
        p: &ProjectCreateParams,
        who: impl Into<Answerer>,
    ) -> Result<ProjectCreateResult, RpcFailure> {
        let who = who.into();
        let what = format!("the project {}", p.title.trim());
        let hand = self.plan_hand(&who, method::PROJECT_CREATE, &what)?;
        let cfg = &self.runner.tools.projects;
        let act = PlanAct::New {
            title: p.title.clone(),
            objective: p.objective.clone(),
            acceptance: p.acceptance.clone(),
            due: p.due.clone(),
            milestones: p.milestones.clone(),
        };
        let mut ready = self.plan_ready(&act, &Asked::default(), None, (&hand, &who))?;
        let review = (p.review.as_deref()).filter(|s| project::review::asked(s));
        match (review, hand.his) {
            (None, _) => {
                self.store.append(&ready.records)?;
            }
            (Some(_), false) => return Err(invalid(project::review::HIS_ALONE)),
            (Some(schedule), true) => {
                let frame = std::mem::take(&mut ready.records);
                if let Some((_, t, _)) = ready.out.changed.first_mut() {
                    let new = project::review::request(cfg, (&t.id, &t.title), schedule);
                    let at = (&*self.kernel, &self.store, &self.runner.tools.routines);
                    let spec = project::review::with_project(at, &new, &who.label, t, frame)
                        .map_err(invalid)?;
                    t.review = Some(spec.session_id);
                }
            }
        }
        let out = self.plan_written(ready, &who);
        let undo = out.undo.clone();
        let records: Vec<TaskRecord> = out.changed.into_iter().map(|(_, t, _)| t).collect();
        let made = records
            .first()
            .ok_or_else(|| invalid("the project was not made"))?;
        let tasks = crate::task_graph::all(&self.store)?;
        let project = self.project_info(&tasks, made);
        Ok(ProjectCreateResult {
            project,
            records,
            undo,
        })
    }

    /// Set, move or cancel the reminders of `changed`'s milestones, in Home, and say what that did: none when it could
    /// not run.
    pub(crate) fn sync_reminders_counted(
        &self,
        changed: &TaskRecord,
        by: &str,
    ) -> Option<remind::Synced> {
        let home = match self.home() {
            Ok(h) => h,
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "Home was not made for a milestone's reminder");
                return None;
            }
        };
        // From the records it reads to the wakes it writes, one at a time: an older reading never writes over a newer one's.
        let _one = self.store.lock_task(remind::LOCK);
        let place = remind::Place {
            execution_id: home.execution_id,
            target: home.target,
        };
        let grace = self.runner.tools.projects.overdue_after_ms();
        match remind::sync_after(&self.kernel, &self.store, changed, (&place, by), grace) {
            Ok(done) => Some(done),
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), task = %changed.id, "a milestone's reminder was not synced");
                None
            }
        }
    }

    /// `project.list`: the open projects, or all with `all`.
    pub fn project_list(&self, p: &ProjectListParams) -> Result<ProjectListResult, RpcFailure> {
        let tasks = crate::task_graph::all(&self.store)?;
        let projects = tasks
            .iter()
            .filter(|t| project::is_project(t) && (p.all || !t.state.is_closed()))
            .map(|t| {
                let mut i = self.project_info(&tasks, t);
                i.next_task = self.next_in(&tasks, &t.id);
                i
            })
            .collect();
        Ok(ProjectListResult { projects })
    }

    /// The newest `limit` open projects as `look.work` reads them, in `project.list`'s order, and how
    /// many older open ones were left unread. Each carries whose words its title is, and whose its next
    /// milestone's is (`task_graph::title_hands`: the owner's, or the session of the model that wrote or
    /// last retitled it). The records are decoded once, as `project.list` does; what is limited is the
    /// building of each project's progress, which walks the records again for every project.
    pub fn projects_upto(&self, limit: usize) -> Result<ProjectsRead, RpcFailure> {
        self.projects_upto_all(limit, false)
    }

    /// [`Core::projects_upto`] of the open projects, or with `all` of the closed ones too (`project list --all`).
    pub fn projects_upto_all(&self, limit: usize, all: bool) -> Result<ProjectsRead, RpcFailure> {
        // Whose a title is is kept beside the record: both are read as one act left them.
        let _plan = self.store.lock_task(project::acts::LOCK);
        let tasks = crate::task_graph::all(&self.store)?;
        let open: Vec<&TaskRecord> = tasks
            .iter()
            .filter(|t| project::is_project(t) && (all || !t.state.is_closed()))
            .collect();
        let older = open.len().saturating_sub(limit);
        let picked: Vec<(&TaskRecord, Option<&TaskRecord>)> = open
            .into_iter()
            .skip(older)
            .map(|t| {
                let next = project::progress::milestones(&tasks, &t.id)
                    .into_iter()
                    .find(|m| !m.state.is_closed());
                (t, next)
            })
            .collect();
        // One bounded read of the ledger for every title shown (`task_graph::retitle`).
        let recs: Vec<&TaskRecord> = picked
            .iter()
            .flat_map(|(t, m)| std::iter::once(*t).chain(*m))
            .collect();
        let mut hands = crate::task_graph::title_hands(&self.store, &recs)?.into_iter();
        let short = || RpcFailure::invalid(anyhow::anyhow!("a title was left without its hand"));
        let mut shown = Vec::new();
        for (t, m) in &picked {
            let title = hands.next().ok_or_else(short)?;
            let next = match m {
                Some(_) => Some(hands.next().ok_or_else(short)?),
                None => None,
            };
            shown.push(ProjectRow {
                info: self.project_info(&tasks, t),
                title,
                next,
            });
        }
        Ok((shown, older))
    }

    pub(super) fn project_named<'a>(
        tasks: &'a [TaskRecord],
        name: &str,
    ) -> Result<&'a TaskRecord, RpcFailure> {
        let t = crate::task_graph::resolve(tasks, name)
            .map_err(|e| RpcFailure::new(error_code::NOT_FOUND, e))?;
        if !project::is_project(t) {
            return Err(invalid(format!(
                "task {} is a {}, not a project",
                t.id,
                t.kind.as_str()
            )));
        }
        Ok(t)
    }

    /// `project.show`: the project and everything under it, depth first.
    pub fn project_show(&self, p: &ProjectShowParams) -> Result<ProjectShowResult, RpcFailure> {
        let tasks = crate::task_graph::all_shown(&self.store, &self.kernel)?;
        let t = Self::project_named(&tasks, &p.id)?;
        let records: Vec<TaskRecord> = (crate::task_graph::subtree(&tasks, &t.id).into_iter())
            .cloned()
            .collect();
        let mut stages = self.record_stages(&tasks);
        stages.retain(|id, _| records.iter().any(|r| r.id == *id));
        let (involved, more) =
            project::involved::bounded(self.project_involved(&tasks, t), PROJECT_TASKS_LISTED);
        let beside = self.beside(&tasks, &|id| records.iter().any(|r| r.id == id))?;
        let mut project = self.project_info(&tasks, t);
        project.next_task = self.next_in(&tasks, &t.id);
        Ok(ProjectShowResult {
            more: beside.more,
            next: beside.next,
            late: beside.late,
            project,
            records,
            stages,
            tasks: involved,
            tasks_more: more,
        })
    }
}
