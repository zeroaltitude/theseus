//! Which project a conversation files its work under (issue 157): seen with `project.attachments`, changed with
//! `project.attach`. The model and the matcher change nothing here; the owner does, and it stays where he put it.
//!
//! - **A project that ends** lets go of the conversations under it (`conversations_let_go`): it collects nothing more.
//! - **Who.** The owner in person (`places::owner_in_person_of`): his DM, his own terminal, the web UI. No agent's
//!   process counts, on any surface, and neither does a channel. His 📌 on a task's own thread is not this call: the
//!   binding has seen whose press it is and on which task, and `project_pin`, which is on no wire, files that task,
//!   while it is in no project, and does nothing else.
//! - **Over what.** The write names the project it replaces (`was`). It is compared under the session's lock, in the
//!   frame that changes it, so of two changes from one look the second is refused in words, and so is a page's that
//!   was drawn before.
//! - **Onto what.** An open project, read again under its own lock (a session's lock, then a task's), so a close and an
//!   attach cannot both win; and a conversation no one else can read. Detaching takes neither.
//! - Each change is one frame: the session's record and its `session.project` row, which hold ids and no title.

use anyhow::Result;
use theseus_protocol::projects::{
    attach_said, AttachedProject, Filed, ProjectAttachParams, ProjectAttachResult,
    ProjectAttachmentsParams, ProjectAttachmentsResult, NO_PROJECT,
};
use theseus_protocol::tasks::TaskRecord;
use theseus_protocol::{error_code, method, SessionKind};
use theseus_store::{kinds, NewRecord};

use super::confirms::Act;
use super::projects::failure;
use super::server::RpcFailure;
use super::Core;
use crate::approval::{Answerer, Refusal, Surface};
use crate::fact;
use crate::places::PlaceClass;
use crate::session::SessionRecord;
use crate::task_graph as graph;

/// The META mark of a task that has been in a project: its requests carried it, so its report does not go to where
/// others read (`task_rehome`), also after it is taken out.
pub(super) const CARRIED: &str = "project.carried:";

/// The most conversations a list shows.
const LISTED: usize = 40;

const WHY: &str = "where a conversation files its work is the owner's own to change";
const GIVEN: &str = "a conversation's project is changed";

fn invalid(e: impl std::fmt::Display) -> RpcFailure {
    RpcFailure::new(error_code::INVALID_PARAMS, e.to_string())
}

fn refused(e: impl std::fmt::Display) -> RpcFailure {
    RpcFailure::new(error_code::REFUSED, format!("{e} Nothing changed."))
}

/// The project `id` as an attachment shows it: one whose record is gone reads as closed, with no title.
pub(super) fn attached(tasks: &[TaskRecord], id: &str) -> AttachedProject {
    let t = tasks.iter().find(|t| t.id == id);
    AttachedProject {
        id: id.to_string(),
        title: t.map(|t| t.title.clone()).unwrap_or_default(),
        closed: t.is_none_or(|t| t.state.is_closed()),
    }
}

/// The project `name` means: an open one, by its id, the end of it, or its title. One that has ended is told so by its
/// title too, and not as unknown.
fn chosen(tasks: &[TaskRecord], name: &str) -> Result<String, RpcFailure> {
    match super::project_items::project_by(tasks, name) {
        Ok(p) => return Ok(p.id.clone()),
        // Two open projects of one title, or a task that is none: said as it is.
        Err(e) if e.code != error_code::NOT_FOUND => return Err(e),
        Err(_) => (),
    };
    let want = name.trim().to_lowercase();
    let ended = (tasks.iter())
        .filter(|t| crate::project::is_project(t) && t.state.is_closed())
        .find(|t| t.title.trim().to_lowercase() == want);
    Err(match ended {
        Some(t) => closed(&attached(tasks, &t.id)),
        None => RpcFailure::new(
            error_code::NOT_FOUND,
            format!("no open project is named `{}`", name.trim()),
        ),
    })
}

fn closed(p: &AttachedProject) -> RpcFailure {
    refused(format!(
        "The project {} takes no more work: choose an open one.",
        p.said()
    ))
}

/// What a conversation is called: its label, its title, or the end of its id.
fn called(r: &SessionRecord) -> String {
    let named = |s: &Option<String>| s.clone().filter(|s| !s.trim().is_empty());
    // The Discord binding labels a place's session `discord DM @ana`.
    let label = (r.label.as_deref()).map(|l| l.strip_prefix("discord ").unwrap_or(l).to_string());
    named(&label)
        .or_else(|| named(&r.title))
        .unwrap_or_else(|| format!("…{}", crate::task::short(&r.session_id)))
}

/// The one of `list` that `name` names: its id, the end of it (at least four characters), or its title, case aside.
fn named<'a>(
    list: &'a [SessionRecord],
    name: &str,
    private: &dyn Fn(&SessionRecord) -> bool,
) -> Result<&'a SessionRecord, RpcFailure> {
    let n = name.trim().trim_start_matches('…');
    if let Some(r) = list.iter().find(|r| r.session_id == n) {
        return Ok(r);
    }
    let one = |found: Vec<&'a SessionRecord>| match found.as_slice() {
        [] => None,
        [one] => Some(Ok(*one)),
        many => Some(Err(invalid(format!(
            "`{name}` names {} conversations: give the end of its id ({}).",
            many.len(),
            many.iter()
                .take(5)
                .map(|r| crate::task::short(&r.session_id))
                .collect::<Vec<_>>()
                .join(", ")
        )))),
    };
    // A task's ids and an execution's share the session's tail.
    let tail = ["exe_", "tsk_", "act_"]
        .iter()
        .find_map(|p| n.strip_prefix(p))
        .unwrap_or(n);
    let ends = match tail.len() {
        0..4 => Vec::new(),
        _ => list
            .iter()
            .filter(|r| r.session_id.ends_with(tail))
            .collect(),
    };
    let want = n.to_lowercase();
    let titled = || {
        list.iter()
            .filter(|r| r.kind == SessionKind::Conversation && r.retired.is_none())
            .filter(|r| called(r).trim().to_lowercase() == want && private(r))
            .collect()
    };
    one(ends).or_else(|| one(titled())).unwrap_or_else(|| {
        Err(RpcFailure::new(
            error_code::NOT_FOUND,
            format!("no conversation is named `{name}`"),
        ))
    })
}

impl Core {
    /// Whether `who` may change what `session` files its work under; a no is one `approval.refused` row and the error.
    fn judge_attach(&self, who: &Answerer, session: &SessionRecord) -> Result<(), RpcFailure> {
        let what = format!("the project of {}", session.session_id);
        let act = Act::Session {
            method: method::PROJECT_ATTACH,
            what: &what,
        };
        self.judge_act(who, act).map_err(failure)?;
        let rule = &self.runner.place_rule;
        let Err(why) = crate::places::owner_in_person_of(who, rule, &self.cfg, WHY, GIVEN) else {
            return Ok(());
        };
        let r = Refusal {
            who: who.who(),
            via: who.via(),
            why,
        };
        self.refused(act, who, &r)?;
        Err(failure(r.into()))
    }

    fn attachment(&self, tasks: &[TaskRecord], r: &SessionRecord) -> Filed {
        let place = match self.runner.target_of(&r.session_id) {
            None => "the terminal or the web".to_string(),
            Some(t) => {
                let places = crate::places::Places {
                    rule: &self.runner.place_rule,
                    cfg: &self.cfg,
                };
                match places.name_of(Some(&t)) {
                    n if n.starts_with("discord:dm:") => "Discord, direct messages".to_string(),
                    n => n,
                }
            }
        };
        Filed {
            session: r.session_id.clone(),
            title: called(r),
            place,
            shared: self.runner.class_of(&r.session_id) == PlaceClass::Shared,
            project: r.project.as_deref().map(|p| attached(tasks, p)),
            last_active_ms: r.last_active_ms.max(r.created_at_unix_ms),
        }
    }

    /// The conversation `name` names, by its id, the end of it, or a private one's title.
    fn conversation_by(&self, name: &str) -> Result<SessionRecord, RpcFailure> {
        if let Some(r) = self.store.get_session::<SessionRecord>(name.trim())? {
            return Ok(r);
        }
        let list = self.store.live_sessions::<SessionRecord>()?;
        let private =
            |r: &SessionRecord| self.runner.class_of(&r.session_id) == PlaceClass::Private;
        named(&list, name, &private).cloned()
    }

    /// `project.attachments`: one conversation's project, or the private conversations with theirs, the one used last
    /// first. A shared one is listed only while it is attached, so that it can be detached, and so is one no person takes
    /// part in (issue 165): it is found by its name.
    pub fn project_attachments(
        &self,
        p: &ProjectAttachmentsParams,
    ) -> Result<ProjectAttachmentsResult, RpcFailure> {
        let tasks = graph::all(&self.store)?;
        if let Some(name) = p.session.as_deref() {
            let r = self.conversation_by(name)?;
            return Ok(ProjectAttachmentsResult {
                conversations: vec![self.attachment(&tasks, &r)],
                more: 0,
            });
        }
        let mut list = self.store.live_sessions::<SessionRecord>()?;
        list.retain(|r| {
            r.kind == SessionKind::Conversation
                && (r.project.is_some() || (r.retired.is_none() && r.turns > 0))
        });
        list.sort_by_key(|r| std::cmp::Reverse(r.last_active_ms.max(r.created_at_unix_ms)));
        let (mut conversations, mut more) = (Vec::new(), 0);
        let agents = |r: &SessionRecord| {
            let e = r.execution_id.as_deref();
            let e = e.and_then(|id| self.kernel.execution(id).ok().flatten());
            e.and_then(|e| crate::started::of(self, &e))
                .is_some_and(|s| s.others)
        };
        for r in &list {
            if r.project.is_none() && agents(r) {
                continue;
            }
            if conversations.len() >= LISTED && r.project.is_none() {
                more += 1;
                continue;
            }
            let a = self.attachment(&tasks, r);
            if !a.shared || a.project.is_some() {
                conversations.push(a);
            }
        }
        Ok(ProjectAttachmentsResult {
            conversations,
            more,
        })
    }

    /// `project.attach`: the module's rules. Without a project, or with `none`, it detaches.
    pub fn project_attach(
        &self,
        p: &ProjectAttachParams,
        who: impl Into<Answerer>,
    ) -> Result<ProjectAttachResult, RpcFailure> {
        let who = who.into();
        let rec = self.session(&p.session)?;
        self.judge_attach(&who, &rec)?;
        self.attach_judged(&rec, p, &who)
    }

    /// The owner's 📌 on a task's own message, which the binding has matched to him and to `task`: the task's session is
    /// filed under `project`, over none and nothing else. From a private place, as the project it makes is.
    pub fn project_pin(
        &self,
        task: &str,
        project: &str,
        who: &Answerer,
    ) -> Result<ProjectAttachResult, RpcFailure> {
        let rec = self.session(task)?;
        let act = Act::Session {
            method: method::PROJECT_ATTACH,
            what: &format!("the project of {}", rec.session_id),
        };
        self.judge_act(who, act).map_err(failure)?;
        if who.surface != Surface::Discord || who.agent.is_some() || rec.task.is_none() {
            return Err(refused(
                "A pin files a task, by the owner's own press on it.",
            ));
        }
        let p = ProjectAttachParams {
            session: rec.session_id.clone(),
            project: Some(project.to_string()),
            was: Some(NO_PROJECT.into()),
            ..Default::default()
        };
        self.attach_judged(&rec, &p, who)
    }

    /// The conversations that file their work under `project`, which has ended, file it under none from now on: how many. Each
    /// is looked at again under its own lock, so one that went to another project meanwhile stays there. The caller holds no
    /// lock.
    pub(crate) fn conversations_let_go(&self, project: &str, by: &str) -> usize {
        let who = Answerer {
            label: by.to_string(),
            surface: Surface::Unnamed,
            discord: None,
            agent: None,
        };
        let list = (self.store.live_sessions::<SessionRecord>()).unwrap_or_else(|e| {
            tracing::warn!(error = %format!("{e:#}"), "the conversations of a closed project were not read");
            vec![]
        });
        let its = list
            .iter()
            .filter(|r| r.task.is_none() && r.project.as_deref() == Some(project));
        let mut gone = 0;
        for r in its {
            let was = Some(project.to_string());
            let done = self.store.with_session(&r.session_id, |mut r| {
                self.attach_held(&mut r, (was, None), &who)
            });
            match done {
                Ok(Some(Ok(_))) => gone += 1,
                // It is somewhere else by now, or nowhere.
                Ok(_) => {}
                Err(e) => {
                    tracing::warn!(error = %format!("{e:#}"), session = %r.session_id, "a conversation of a closed project was not let go");
                }
            }
        }
        gone
    }

    fn attach_judged(
        &self,
        rec: &SessionRecord,
        p: &ProjectAttachParams,
        who: &Answerer,
    ) -> Result<ProjectAttachResult, RpcFailure> {
        let some = |s: &Option<String>| {
            (s.as_deref().map(str::trim))
                .filter(|s| !s.is_empty() && *s != NO_PROJECT)
                .map(str::to_string)
        };
        if p.was.is_none() {
            return Err(refused(
                "A change names the project it replaces, or `none` (`was`): look first \
                 (`project.attachments`), then change it.",
            ));
        }
        let was = some(&p.was);
        let to = match some(&p.project) {
            None => None,
            Some(name) => {
                let tasks = graph::all(&self.store)?;
                Some(chosen(&tasks, &name)?)
            }
        };
        let id = rec.session_id.as_str();
        if !p.turns.is_empty() {
            return self.talk_filed(rec, &p.turns, (was, to), who);
        }
        let done = self
            .store
            .with_session(id, |mut r| self.attach_held(&mut r, (was, to), who))?
            .ok_or_else(|| RpcFailure::new(error_code::NOT_FOUND, "no such conversation"))??;
        Ok(done)
    }

    /// One talk of `rec` filed by hand (367): a row, which every sum is read from, and both projects' sums at once. The
    /// conversation itself stays where it is.
    fn talk_filed(
        &self,
        rec: &SessionRecord,
        turns: &[String],
        (was, to): (Option<String>, Option<String>),
        who: &Answerer,
    ) -> Result<ProjectAttachResult, RpcFailure> {
        static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let id = rec.session_id.as_str();
        if !crate::beside::talks(&self.store, id) {
            return Err(refused(
                "That is a task's own work, and goes with the task.",
            ));
        }
        for t in turns {
            let x = crate::exchange::exchange(&self.store, t)?;
            if x.is_none_or(|x| x.session_id != id) {
                return Err(refused("That talk is not one of this conversation's."));
            }
        }
        let read = || self.beside.read_on(self);
        if read()? != Some(true) {
            return Err(refused(
                "What everything cost is being read: try again in a minute.",
            ));
        }
        let now = self.beside.said_of(&turns[0]).and_then(|s| s.project);
        let _open = to.as_deref().map(|p| self.store.lock_task(p));
        let tasks = graph::all(&self.store)?;
        if now != was {
            let now = now.map_or("no project".into(), |p| attached(&tasks, &p).said());
            return Err(refused(format!(
                "It changed since you looked: this talk belongs to {now} now. Choose again."
            )));
        }
        let after = to.as_deref().map(|p| attached(&tasks, p));
        if let Some(p) = after.as_ref().filter(|p| p.closed) {
            return Err(closed(p));
        }
        if to.is_some() && self.runner.class_of(id) == PlaceClass::Shared {
            return Err(refused(
                "Others can read that conversation, and your projects are private: it is not filed under one.",
            ));
        }
        let changed = fact::project::SessionProject {
            session_id: id,
            was: was.as_deref(),
            project: to.as_deref(),
            turns,
            by: &who.label,
            via: &who.via(),
        };
        let row = fact::row(&changed, Some(id), turns.first().map(String::as_str))?;
        self.store.append(&[row])?;
        drop(_open);
        read()?;
        self.keep_task_costs()?;
        self.session_rec(id).announce(&changed);
        let belongs = after.map_or("no project".into(), |p| p.said());
        Ok(ProjectAttachResult {
            session: id.into(),
            project: to,
            said: format!("This talk belongs to {belongs} now, with all it cost."),
        })
    }

    /// The change itself, under the session's lock.
    fn attach_held(
        &self,
        r: &mut SessionRecord,
        (was, to): (Option<String>, Option<String>),
        who: &Answerer,
    ) -> Result<Result<ProjectAttachResult, RpcFailure>> {
        // The project's own lock, so that a close cannot land between its read here and the write.
        let _open = to.as_deref().map(|p| self.store.lock_task(p));
        let tasks = graph::all(&self.store)?;
        let before = r.project.as_deref().map(|p| attached(&tasks, p));
        if r.project != was {
            let now =
                before.map_or_else(|| "in no project".into(), |p| format!("under {}", p.said()));
            return Ok(Err(refused(format!(
                "It changed since you looked: “{}” is {now} now. Look again, then choose.",
                called(r)
            ))));
        }
        let after = to.as_deref().map(|p| attached(&tasks, p));
        let same = r.project == to;
        if let Some(p) = after.as_ref().filter(|p| p.closed && !same) {
            return Ok(Err(closed(p)));
        }
        let mut now = self.attachment(&tasks, r);
        // Read here, under the lock its report's place changes under (`task_rehome`).
        if now.shared && to.is_some() && !same {
            return Ok(Err(refused(
                "Others can read that conversation, and your projects are private: it is not attached to one.",
            )));
        }
        now.project = after;
        let done = ProjectAttachResult {
            session: r.session_id.clone(),
            project: to.clone(),
            said: attach_said(&now, before.as_ref()),
        };
        if same {
            return Ok(Ok(done));
        }
        let changed = fact::project::SessionProject {
            session_id: &r.session_id.clone(),
            was: was.as_deref(),
            project: to.as_deref(),
            turns: &[],
            by: &who.label,
            via: &who.via(),
        };
        r.project.clone_from(&to);
        let mut frame = vec![
            NewRecord::json(kinds::SESSION, Some(&r.session_id), r)?,
            fact::row(&changed, Some(&r.session_id), None)?,
        ];
        // Of the one it leaves too: an attachment of before the mark has none.
        if r.task.is_some() {
            let key = format!("{CARRIED}{}", r.session_id);
            frame.push(NewRecord::json(kinds::META, Some(&key), &true)?);
        }
        self.store.append(&frame)?;
        self.session_rec(&r.session_id).announce(&changed);
        Ok(Ok(done))
    }
}

#[cfg(test)]
#[path = "tests_project_attach.rs"]
mod tests;
