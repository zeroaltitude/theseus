//! `project.act` (issue 157, step 2): the owner's surfaces' way to change what he plans. Who asks is judged once
//! ([`Core::plan_hand`]: he, in person, or anyone else who may ask at all), and `project::acts::write` does the rest:
//! what was not done by his own hand is in the list of what changed, which he reads (`project.changes`). `project.create`, `.item.add`, `.item.close` and `.close` are this
//! call with the act written out.
//!
//! One frame for each act, under the `plan` lock, then the locks of the tasks it changes (a claim is written under its
//! task's own). What follows a frame: the claims noted, the change announced, the milestones' reminders in Home. A
//! close stops the weekly review last: a review starts only while its project is open (`project::review::over`), and a
//! close that was cut off between is finished by the same call.

use serde_json::json;
use theseus_protocol::plan::{ChangesParams, ChangesResult, PlanAct, PlanActParams, PlanActResult};
use theseus_protocol::routines::RoutineNameParams;
use theseus_protocol::tasks::{TaskOrigin, TaskRecord, TaskState};
use theseus_protocol::{error_code, method};

use super::confirms::Act;
use super::projects::failure;
use super::server::RpcFailure;
use super::Core;
use crate::approval::Answerer;
use crate::project::acts::{self, Asked, Hand, No, World, Written};
use crate::project::doing::{self, Doing};
use crate::project::stage::{Reads, Tree};
use crate::store::SessionLock;
use crate::task_graph as graph;

const WHY: &str = "what the owner plans is his own to change";
const GIVEN: &str = "it is changed";

impl From<No> for RpcFailure {
    fn from(n: No) -> Self {
        let code = match &n {
            No::Words(_) => error_code::INVALID_PARAMS,
            No::Stale(_) | No::NotHis(_) => error_code::REFUSED,
        };
        RpcFailure::new(code, n.words())
    }
}

/// What the plan does not allow the engine, in words.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
struct Refused(String);

/// A task a project gives Theseus, as it is once that is written, and the frame's part that says so.
pub(crate) struct TakenFrame {
    pub task: TaskRecord,
    pub records: Vec<theseus_store::NewRecord>,
    pub changes: Vec<(&'static str, crate::fact::task_graph::Change)>,
}

/// An act's frame, about to be written: the locks it is written under, and what it says.
pub(super) struct Ready<'a> {
    pub out: Written,
    pub records: Vec<theseus_store::NewRecord>,
    changes: Vec<(&'static str, crate::fact::task_graph::Change)>,
    /// The message that told him of what an undo took back, written over.
    post: Option<theseus_kernel::Action>,
    home: String,
    _locks: Vec<SessionLock<'a>>,
}

impl Core {
    /// Whose hand an act is, for one who may ask at all; a no is one `approval.refused` row and the error.
    pub(super) fn plan_hand(
        &self,
        who: &Answerer,
        method: &'static str,
        what: &str,
    ) -> Result<Hand, RpcFailure> {
        self.judge_act(who, Act::Session { method, what })
            .map_err(failure)?;
        let rule = &self.runner.place_rule;
        let his = crate::places::owner_in_person_of(who, rule, &self.cfg, WHY, GIVEN).is_ok();
        Ok(Hand {
            by: match (&who.agent, his) {
                (Some(a), false) => format!("an agent ({a})"),
                _ => who.label.clone(),
            },
            his,
            dm: his && who.surface == crate::approval::Surface::Discord,
            ..Hand::default()
        })
    }

    /// `act` worked out and ready to be written, its locks held; or why it will not do. The caller holds none.
    pub(super) fn plan_ready(
        &self,
        act: &PlanAct,
        asked: &Asked,
        key: Option<&str>,
        (hand, who): (&Hand, &Answerer),
    ) -> Result<Ready<'_>, RpcFailure> {
        let home = self.home().map_err(RpcFailure::from)?.session_id;
        let key = match key {
            // A press asked twice makes one task: its id is the asker's own, and of what he asked, so that another line
            // sent with it is another task.
            Some(k) => {
                use sha2::{Digest, Sha256};
                let what = serde_json::to_string(act).unwrap_or_default();
                let whole = Sha256::digest(format!("{k}\n{what}").as_bytes());
                format!("act_{}", hex::encode(&whole[..16]))
            }
            None => theseus_kernel::new_id("act"),
        };
        let plan = self.store.lock_task(acts::LOCK);
        let mut held: Vec<(String, SessionLock<'_>)> = Vec::new();
        // Which tasks it changes is known once it is worked out; it is worked out again under their locks.
        loop {
            let tasks = graph::all(&self.store)?;
            // What goes on in it stops a close before anything is said of what is in it.
            if let PlanAct::Close { id, .. } = act {
                if let Ok(p) = super::project_items::project_by(&tasks, id) {
                    self.may_close(p, &graph::all_shown(&self.store, &self.kernel)?)?;
                }
            }
            let out = self.with_world(&home, key.clone(), hand.his, |w| {
                acts::write(w, tasks, std::slice::from_ref(act), hand, asked)
            })?;
            // An undo that ends a project it had made is a close too.
            let ends = |t: &&TaskRecord| crate::project::is_project(t) && t.state.is_closed();
            for p in out.changed.iter().map(|(_, t, _)| t).filter(ends) {
                self.may_close(p, &graph::all_shown(&self.store, &self.kernel)?)?;
            }
            let mut ids: Vec<String> = (out.changed.iter())
                .filter(|(_, _, from)| from.is_some())
                .map(|(_, t, _)| t.id.clone())
                .collect();
            ids.sort();
            ids.dedup();
            if ids.iter().any(|id| !held.iter().any(|(h, _)| h == id)) {
                held.clear();
                held = (ids.into_iter())
                    .map(|id| (id.clone(), self.store.lock_task(&id)))
                    .collect();
                continue;
            }
            let rec = self.session_rec(&home);
            let said = json!({"by": who.who(), "via": who.via()});
            let mut out = out;
            let mut told = Vec::new();
            let mut post = None;
            // The message that asked says what he answered, wherever he answered it.
            if let Some(c) = &out.retold.clone().filter(|c| c.post.is_some()) {
                let body = crate::project::asked::undo_body(c);
                let (a, more) = crate::project::asked::retell(&self.outbox, c, body)?;
                out.retold_by(&a.correlation_id);
                told.extend(more);
                post = Some(a);
            }
            if let Some(c) = &out.taken_back {
                let body = crate::project::asked::told_body(c, &out.said);
                let (a, more) = crate::project::asked::retell(&self.outbox, c, body)?;
                told.extend(more);
                post = Some(a);
            }
            let (mut records, changes) = out.frame(&rec, &home, &said)?;
            records.extend(told);
            return Ok(Ready {
                out,
                records,
                post,
                changes,
                home,
                _locks: std::iter::once(plan)
                    .chain(held.into_iter().map(|(_, l)| l))
                    .collect(),
            });
        }
    }

    /// What an act reads beside the records, for `f`.
    fn with_world<R>(
        &self,
        home: &str,
        key: String,
        his: bool,
        f: impl FnOnce(&World<'_>) -> R,
    ) -> R {
        self.with_world_of(home, key, his, f)
    }

    /// The same for a task whose words came from the conversation `from`.
    pub(crate) fn with_world_of<R>(
        &self,
        from: &str,
        key: String,
        his: bool,
        f: impl FnOnce(&World<'_>) -> R,
    ) -> R {
        let kc = &self.kernel;
        let when = |s: &str| crate::project::create::due_of(kc, s, "its date");
        let alive = |e: &str| {
            let e = kc.execution(e).ok().flatten();
            e.is_some_and(|e| !e.state.is_terminal())
        };
        let reached = |post: &str| crate::project::asked::reached(kc, post);
        let stage = |all: &[TaskRecord], t: &TaskRecord, d: Option<&Doing>| {
            Some(self.with_reads(|r| r.why(&Tree::of(all), t, d).stage()))
        };
        let pending = |id: &str| crate::project::remind::pending(kc, id);
        let taker = |name: &str| self.given_look(|l| l.taker(name));
        f(&World {
            taker: &taker,
            store: &self.store,
            pending: &pending,
            reached: &reached,
            stage: &stage,
            now_ms: kc.now_ms(),
            when: &when,
            alive: &alive,
            budget_micros: crate::project::drive::budget(kc),
            look_micros: crate::project::look::budget(kc),
            auto: self.cfg.tasks.auto(),
            max_milestones: self.runner.tools.projects.max_milestones,
            apart: crate::rsi::backlog::container(&self.store),
            key,
            origin: TaskOrigin {
                session: from.to_string(),
                principal: "operator".into(),
                by_model: !his,
                ..Default::default()
            },
        })
    }

    /// What says how a task stands, for `f` (`project::stage`): the one reading every list, act and the engine ask.
    pub(crate) fn with_reads<R>(&self, f: impl FnOnce(&Reads<'_>) -> R) -> R {
        let exec = |id: &str| self.kernel.execution(id).ok().flatten();
        let held = |session: &str| self.runner.task_paused(session);
        let name = |session: &str| {
            let rec = self
                .store
                .get_session::<crate::session::SessionRecord>(session);
            rec.ok().flatten().and_then(|r| r.title).unwrap_or_default()
        };
        let doing = |task: &str| doing::get(&self.store, task).ok().flatten();
        let start = |task: &str| crate::project::more::start_of(&self.store, task);
        // Asked of the same project for each of its tasks: read once.
        let pots =
            std::cell::RefCell::new(std::collections::HashMap::<String, Option<bool>>::new());
        let pot = |project: &str| {
            *(pots.borrow_mut().entry(project.to_string()))
                .or_insert_with(|| crate::project::takes::pot(&self.store, project))
        };
        let has_yes = |t: &TaskRecord, place: &str| {
            crate::project::kept::has_yes(&self.store, t, place).unwrap_or(false)
        };
        let looks = crate::project::look::all(&self.store).unwrap_or_default();
        // Asked of every task that is listed: read once.
        let set = std::cell::OnceCell::<std::collections::HashMap<String, (u64, bool)>>::new();
        let pending = |id: &str| {
            let all = set.get_or_init(|| {
                let all = self.kernel.pending_wakes().unwrap_or_default();
                let how = |w: theseus_kernel::PendingWake| (w.due_at_ms, w.paused_at_ms.is_some());
                all.into_iter()
                    .map(|(_, w)| (w.id.clone(), how(w)))
                    .collect()
            });
            all.get(id).copied()
        };
        let help = |task: &str| crate::project::look::helping(&self.store, &looks, &pending, task);
        f(&Reads {
            now_ms: self.kernel.now_ms(),
            auto: self.cfg.tasks.auto(),
            exec: &exec,
            held: &held,
            name: &name,
            doing: &doing,
            start: &start,
            pot: &pot,
            has_yes: &has_yes,
            help: &help,
            given: &|task| crate::project::given::with(&self.cfg, &self.store, &self.kernel, task),
        })
    }

    /// What the run in `run` left of `task`, worked in by the engine; he is told of an end. Read again under the locks it is
    /// written under: one that he paused or that was worked in meanwhile is left as it is. An end the plan does not allow (a
    /// part of the task is open still) is his to settle.
    pub(crate) fn plan_settle(&self, task: &str, run: &str) -> anyhow::Result<()> {
        let home = self.home()?.session_id;
        let plan = self.store.lock_task(acts::LOCK);
        let own = self.store.lock_task(task);
        let (Some(t), Some(d)) = (
            graph::get(&self.store, task)?,
            doing::get(&self.store, task)?,
        ) else {
            return Ok(());
        };
        if d.at_work() != Some(run) || t.state == TaskState::Suspended {
            return Ok(());
        }
        let Some((how, spent)) = self.left_by(run, &t, &d)? else {
            return Ok(());
        };
        // Its own key, so that what it came to is one line for him however often this is asked.
        let key = format!("act_{}", crate::task::short(run));
        let changes = match self.engine_writes(&home, key.clone(), (task, &how, spent)) {
            Err(e) if e.downcast_ref::<Refused>().is_some() => {
                tracing::info!(error = %format!("{e:#}"), task, "a run's word on its task was not taken: he is asked");
                let asks = acts::Settled::Left(theseus_protocol::stage::Left::Unsaid);
                self.engine_writes(&home, key, (task, &asks, spent))?
            }
            other => other?,
        };
        drop(own);
        drop(plan);
        self.engine_wrote(&home, &changes);
        Ok(())
    }

    /// What a look into `task` came to, put on it. The caller holds the plan's lock.
    pub(crate) fn plan_looked(
        &self,
        task: &str,
        how: &crate::project::look::Ended,
    ) -> anyhow::Result<()> {
        let home = self.home()?.session_id;
        let hand = Hand {
            by: "Theseus".into(),
            engine: true,
            ..Hand::default()
        };
        let tasks = graph::all(&self.store)?;
        let key = theseus_kernel::new_id("act");
        let out = self
            .with_world(&home, key, false, |w| {
                acts::help::looked(w, tasks, (task, how), &hand)
            })
            .map_err(|n| Refused(n.words().to_string()))?;
        let (records, changes) =
            out.frame(&self.session_rec(&home), &home, &json!({"by": "Theseus"}))?;
        self.store.append(&records)?;
        self.engine_wrote(&home, &changes);
        Ok(())
    }

    /// The run or panel that he gave `t` to has ended without closing it: it is his again, and one line in his direct messages
    /// says so, in the same frame. The caller holds the plan's lock.
    pub(crate) fn plan_came_back(
        &self,
        t: &TaskRecord,
        g: &theseus_protocol::plan_more::Given,
    ) -> anyhow::Result<()> {
        let home = self.home()?.session_id;
        let hand = Hand {
            by: "Theseus".into(),
            engine: true,
            ..Hand::default()
        };
        let _own = self.store.lock_task(&t.id);
        let tasks = graph::all(&self.store)?;
        let key = theseus_kernel::new_id("act");
        let out = self
            .with_world(&home, key, false, |w| {
                acts::came_back(w, tasks, &t.id, &hand)
            })
            .map_err(|n| Refused(n.words().to_string()))?;
        let (mut records, changes) =
            out.frame(&self.session_rec(&home), &home, &json!({"by": "Theseus"}))?;
        let text = crate::project::given::back_words(t, g);
        let body = json!({"kind": "notice", "text": text});
        let (post, staged) = self.outbox.stage_to_operator(None, body)?;
        records.extend(staged);
        self.store.append(&records)?;
        self.outbox.posted(&post);
        self.engine_wrote(&home, &changes);
        Ok(())
    }

    /// `project.takers`: the running tasks and panels that a task of his can be given to; for the owner in person alone, since
    /// it names what runs in his own conversations.
    pub(super) fn project_takers(
        &self,
        who: &Answerer,
    ) -> Result<theseus_protocol::plan_more::TakersResult, RpcFailure> {
        let rule = &self.runner.place_rule;
        let why = "what runs in his conversations is named";
        crate::places::owner_in_person_of(who, rule, &self.cfg, why, "it is listed").map_err(
            |why| {
                let said = format!("project.takers is the owner's alone: {why}");
                RpcFailure::new(error_code::REFUSED, said)
            },
        )?;
        let mut takers = self.given_look(|l| l.takers())?;
        for t in &mut takers {
            t.name = self.exits.text(&t.name).0.into_owned();
        }
        Ok(theseus_protocol::plan_more::TakersResult { takers })
    }

    /// The wake `id` was moved to `to`, or cancelled, by him: where it is a task's reminder, the task goes by it, so that
    /// what it says is so, and nothing sets the wake back.
    pub(crate) fn reminder_moved(&self, id: &str, to: Option<u64>, by: &str) {
        let moved = || -> anyhow::Result<()> {
            let Some(t) = crate::project::remind::task_of(&self.store, id)? else {
                return Ok(());
            };
            let home = self.home()?.session_id;
            let plan = self.store.lock_task(acts::LOCK);
            if crate::project::remind::reminds_at(&self.store, &t)? == to {
                return Ok(());
            }
            let hand = Hand {
                by: by.to_string(),
                his: true,
                ..Hand::default()
            };
            let tasks = graph::all(&self.store)?;
            let key = theseus_kernel::new_id("act");
            let out = self
                .with_world(&home, key, true, |w| {
                    acts::help::reminder_moved(w, tasks, (&t.id, to), &hand)
                })
                .map_err(|n| Refused(n.words().to_string()))?;
            let (records, changes) =
                out.frame(&self.session_rec(&home), &home, &json!({ "by": by }))?;
            self.store.append(&records)?;
            drop(plan);
            self.engine_wrote(&home, &changes);
            for (_, t, _) in &out.changed {
                self.reminders_follow(t, by);
            }
            Ok(())
        };
        if let Err(e) = moved() {
            tracing::warn!(error = %format!("{e:#}"), wake = id, "a task was not told that its reminder was moved");
        }
    }

    /// `project.habits`: what is assumed, and what he answered for each kind of thing, the latest first.
    pub fn project_habits(&self) -> Result<theseus_protocol::help::HabitsResult, RpcFailure> {
        let mut habits = crate::project::habits::all(&self.store)?;
        habits.sort_by_key(|h| (h.assumed.is_none(), std::cmp::Reverse(h.at_ms)));
        Ok(theseus_protocol::help::HabitsResult { habits })
    }

    /// Why `task`'s run was not opened, for him. The caller holds the plan's lock.
    pub(crate) fn plan_not_opened(&self, task: &str, why: &str) -> anyhow::Result<()> {
        let home = self.home()?.session_id;
        let how = acts::Settled::NotOpened(why.to_string());
        let changes = self.engine_writes(&home, theseus_kernel::new_id("act"), (task, &how, 0))?;
        self.engine_wrote(&home, &changes);
        Ok(())
    }

    /// `task` taken for its project, whose next one it is, with this budget out of the project's: the frame's records, to be
    /// written with its run's, and what to announce then. The caller holds the plan's lock.
    pub(crate) fn plan_taken(
        &self,
        task: &str,
        (of, budget_micros): (&crate::project::doing::Taken, u64),
    ) -> anyhow::Result<TakenFrame> {
        let home = self.home()?.session_id;
        let hand = Hand {
            by: "Theseus".into(),
            engine: true,
            ..Hand::default()
        };
        let tasks = graph::all(&self.store)?;
        let key = theseus_kernel::new_id("act");
        let out = self
            .with_world(&home, key, false, |w| {
                acts::take_next(w, tasks, (task, of, budget_micros), &hand)
            })
            .map_err(|n| Refused(n.words().to_string()))?;
        let by = json!({"by": "Theseus"});
        let (records, changes) = out.frame(&self.session_rec(&home), &home, &by)?;
        let task = (out.changed.into_iter().next())
            .map(|(_, t, _)| t)
            .ok_or_else(|| anyhow::anyhow!("nothing was taken"))?;
        Ok(TakenFrame {
            task,
            records,
            changes,
        })
    }

    /// What a frame of the engine's changed, announced.
    pub(crate) fn plan_announced(
        &self,
        changes: &[(&'static str, crate::fact::task_graph::Change)],
    ) {
        if let Ok(home) = self.home() {
            self.engine_wrote(&home.session_id, changes);
        }
    }

    /// One frame of the engine's, under the plan's lock.    /// Acts of Theseus's own hand outside a turn, one frame, and he is told in it: in his direct messages where `from` speaks
    /// there, else in the list of what changed. The caller holds the plan's lock and the tasks'.
    pub(crate) fn plan_told_act(
        &self,
        home: &str,
        from: &str,
        (acts, asked, hand): (&[PlanAct], &Asked, &Hand),
        tasks: Vec<TaskRecord>,
    ) -> anyhow::Result<()> {
        let key = theseus_kernel::new_id("act");
        let out = self
            .with_world(home, key, false, |w| {
                acts::write(w, tasks, acts, hand, asked)
            })
            .map_err(|n| Refused(n.words().to_string()))?;
        let dm = self.outbox.target(from);
        let dm = dm.is_some_and(|t| t.starts_with("discord:dm:"));
        let changes = self.written_and_told(home, from, out, dm)?;
        self.engine_wrote(home, &changes);
        Ok(())
    }

    /// An act by another hand than his, as a test has it.
    #[cfg(test)]
    pub(crate) fn act_by(&self, act: &PlanAct, hand: &Hand) -> anyhow::Result<()> {
        let home = self.home()?.session_id;
        let _plan = self.store.lock_task(acts::LOCK);
        let tasks = graph::all(&self.store)?;
        let acts = std::slice::from_ref(act);
        self.plan_told_act(&home, &home, (acts, &Asked::default(), hand), tasks)
    }

    /// One frame of the engine's, under the plan's lock.
    fn engine_writes(
        &self,
        home: &str,
        key: String,
        what: (&str, &acts::Settled, u64),
    ) -> anyhow::Result<Vec<(&'static str, crate::fact::task_graph::Change)>> {
        let hand = Hand {
            by: "Theseus".into(),
            engine: true,
            ..Hand::default()
        };
        let tasks = graph::all(&self.store)?;
        let from = tasks.iter().find(|t| t.id == what.0);
        let kept = doing::get(&self.store, what.0)?.unwrap_or_default();
        let pressed = kept.dm;
        let from = (kept.asked_in)
            .or_else(|| from.map(|t| t.origin.session.clone()))
            .unwrap_or_default();
        let out = self
            .with_world(home, key, false, |w| acts::settle(w, tasks, what, &hand))
            .map_err(|n| Refused(n.words().to_string()))?;
        // Asked for in his direct messages, its end is told there, with Undo, beside the run's own report.
        let dm = self.outbox.target(&from);
        let dm = pressed || dm.is_some_and(|t| t.starts_with("discord:dm:"));
        self.written_and_told(home, &from, out, dm)
    }

    /// The frame of an act of Theseus's own, with the message that tells him of it where `dm` says so.
    fn written_and_told(
        &self,
        home: &str,
        from: &str,
        mut out: Written,
        dm: bool,
    ) -> anyhow::Result<Vec<(&'static str, crate::fact::task_graph::Change)>> {
        let told = out.told().filter(|c| dm && !c.lines.is_empty());
        let post = match told.map(crate::project::asked::undo_body) {
            Some(body) => {
                let from = crate::project::asked::own_place(&self.outbox, Some(from));
                Some(self.outbox.stage_to_operator(from, body)?)
            }
            None => None,
        };
        let (post, staged) = post.unzip();
        if let Some(post) = &post {
            out.told_by(&post.correlation_id);
        }
        let (mut records, changes) =
            out.frame(&self.session_rec(home), home, &json!({"by": "Theseus"}))?;
        records.extend(staged.into_iter().flatten());
        self.store.append(&records)?;
        if let Some(post) = &post {
            self.outbox.posted(post);
        }
        Ok(changes)
    }

    pub(crate) fn engine_wrote(
        &self,
        home: &str,
        changes: &[(&'static str, crate::fact::task_graph::Change)],
    ) {
        for (verb, c) in changes {
            crate::fact::task_graph::announce(&self.session_rec(home), verb, c);
        }
    }

    /// What follows the frame of `r`, once it is written.
    pub(super) fn plan_written(&self, r: Ready<'_>, who: &Answerer) -> Written {
        let Ready {
            mut out,
            changes,
            post,
            home,
            _locks,
            ..
        } = r;
        drop(_locks);
        // What this made Theseus's to do, or what waited for it, begins with the next tick.
        self.tools.drive.poke();
        if let Some(a) = &post {
            self.outbox.posted(a);
        }
        for (_, t, _) in &out.changed {
            self.tools.leases.note(t);
        }
        let rec = self.session_rec(&home);
        for (verb, c) in &changes {
            crate::fact::task_graph::announce(&rec, verb, c);
        }
        // A project's change syncs every milestone under it; a milestone's and a task's its own.
        for (_, t, _) in &out.changed {
            out.reminders += self.reminders_follow(t, &who.label);
        }
        out
    }

    /// The reminders of `t`, a project or a milestone, as its act left it; how many were cancelled. Then they are owed no more.
    pub(crate) fn reminders_follow(&self, t: &TaskRecord, by: &str) -> u32 {
        // Most plain tasks have no date and never had one.
        let owes = |all: std::collections::BTreeMap<String, u64>| all.contains_key(&t.id);
        if t.kind.is_item() && !crate::project::kept::owed(&self.store).is_ok_and(owes) {
            return 0;
        }
        let Some(done) = self.sync_reminders_counted(t, by) else {
            return 0;
        };
        let _plan = self.store.lock_task(acts::LOCK);
        let settled = crate::project::kept::owed(&self.store).and_then(|mut all| {
            // An act since then owes its own.
            if all.get(&t.id).is_some_and(|v| *v <= t.version) {
                all.remove(&t.id);
                self.store
                    .append(&[crate::project::kept::owed_record(&all)?])?;
            }
            Ok(())
        });
        if let Err(e) = settled {
            tracing::warn!(error = %format!("{e:#}"), task = %t.id, "its reminders are looked at again at the next start");
        }
        done.cancelled
    }

    /// What follows a tool's changes, as `plan_written` does after his: the milestones' reminders, and the end of a closed
    /// project's review.
    pub(crate) fn plan_followed(
        self: &std::sync::Arc<Self>,
        changes: &[(&'static str, crate::fact::task_graph::Change)],
    ) {
        // What this turn made Theseus's to do begins with the next tick.
        self.tools.drive.poke();
        for (verb, c) in changes {
            (self.tools.filing).noted(&c.session_id, &c.task, *verb == "created");
            self.reminders_follow(&c.task, "Theseus");
            if crate::project::is_project(&c.task) && c.task.state.is_closed() {
                let (core, id) = (self.clone(), c.task.id.clone());
                // Off the turn: its own conversation may be one of them, and is at work.
                tokio::task::spawn_blocking(move || core.conversations_let_go(&id, "Theseus"));
            }
            let Some(id) = (c.task.review.clone())
                .filter(|_| crate::project::is_project(&c.task) && c.task.state.is_closed())
            else {
                continue;
            };
            let core = self.clone();
            // Its wake is the project's too: until this has run, a fire finds the project closed and starts nothing.
            tokio::spawn(async move {
                let Ok(spec) = core.runner.tools.routines.find(&core.store, &id) else {
                    return;
                };
                if let Err(e) = core.routine_ended(&spec, "Theseus").await {
                    tracing::warn!(error = %e.message, "a closed project's review was not stopped");
                }
            });
        }
    }

    /// What follows an act's frame, done at a start for whatever a stop cut off between: the reminders that are owed, and the
    /// end of a closed project's review. Where nothing was left, it changes nothing.
    pub(crate) async fn plans_settled(&self) {
        let owed = crate::project::kept::owed(&self.store);
        let (Ok(tasks), Ok(owed)) = (graph::all(&self.store), owed) else {
            tracing::warn!("what is planned could not be read: its reminders were not checked");
            return;
        };
        for t in tasks.iter().filter(|t| owed.contains_key(&t.id)) {
            self.reminders_follow(t, "Theseus");
        }
        for p in tasks.iter().filter(|t| crate::project::is_project(t)) {
            if p.state.is_closed() {
                self.conversations_let_go(&p.id, "Theseus");
            }
            let review = p.review.as_deref().filter(|_| p.state.is_closed());
            let Some(Ok(spec)) = review.map(|id| self.runner.tools.routines.find(&self.store, id))
            else {
                continue;
            };
            if let Err(e) = self.routine_ended(&spec, "Theseus").await {
                tracing::warn!(error = %e.message, "a closed project's review was not stopped");
            }
        }
        // What the engine had not done yet: it looks at the first tick.
        self.tools.drive.poke();
    }

    /// `may_close`, for a tool's close of `p`; nothing to say of what is no project.
    pub(crate) fn may_close_by(&self, p: &TaskRecord) -> Result<(), String> {
        if !crate::project::is_project(p) {
            return Ok(());
        }
        let tasks = graph::all_shown(&self.store, &self.kernel).map_err(|e| format!("{e:#}"))?;
        self.may_close(p, &tasks).map_err(|e| e.message)
    }

    /// An act, judged, written and followed; a close's review still runs (`project_act` stops it).
    pub(crate) fn plan_act(
        &self,
        p: &PlanActParams,
        (hand, who): (&Hand, &Answerer),
    ) -> Result<Written, RpcFailure> {
        let asked = Asked {
            versions: p.versions.clone(),
            ..Asked::default()
        };
        let r = self.plan_ready(&p.act, &asked, p.key.as_deref(), (hand, who))?;
        if !r.records.is_empty() {
            self.store.append(&r.records)?;
        }
        Ok(self.plan_written(r, who))
    }

    /// `project.act`.
    pub async fn project_act(
        &self,
        p: &PlanActParams,
        who: impl Into<Answerer>,
    ) -> Result<PlanActResult, RpcFailure> {
        let who = who.into();
        match (&p.act, p.look) {
            (PlanAct::Close { id, .. }, true) => return self.close_looked(id),
            (PlanAct::Start { ids, say, .. }, true) => {
                return self.start_looked(ids, say.as_deref())
            }
            _ => {}
        }
        let hand = self.plan_hand(&who, method::PROJECT_ACT, "a change of what is planned")?;
        if let PlanAct::OwnSettle { .. } = &p.act {
            return self.own_settled(p, (&hand, &who));
        }
        if matches!(p.act, PlanAct::Seen { .. }) && !hand.his {
            return Err(No::NotHis("Only the owner says what he has seen.".into()).into());
        }
        if let PlanAct::Close { id, .. } = &p.act {
            if let Some(said) = self.review_left(id, &who).await? {
                return Ok(PlanActResult {
                    said,
                    ..Default::default()
                });
            }
        }
        // A close that is taken back opens its project without its review: whatever of that still runs stops first.
        if let PlanAct::Undo { id, .. } = &p.act {
            for review in crate::project::kept::reviews_of(&self.store, id)? {
                self.review_ended(&review, &who).await?;
            }
        }
        let out = self.plan_act(p, (&hand, &who))?;
        let mut said = out.said;
        self.runs_agree(&p.act, &out.changed, &who);
        // What this made Theseus's to do begins now, and is in the answer.
        self.drive();
        // Of a project that ended by it, closed or taken back.
        for (_, t, _) in (out.changed.iter()).filter(|(_, t, _)| crate::project::is_project(t)) {
            if !t.state.is_closed() {
                continue;
            }
            match self.conversations_let_go(&t.id, &who.label) {
                0 => {}
                1 => said
                    .push_str(" One conversation filed its work there, and is in no project now."),
                n => said.push_str(&format!(
                    " {n} conversations filed their work there, and are in no project now."
                )),
            }
            // The act is written: what follows it can fail, and he still has the act and its Undo.
            match self.review_stopped(t, &who).await {
                Ok(Some(_)) => said.push_str(" Its weekly review has stopped."),
                Ok(None) => {}
                Err(e) => {
                    tracing::warn!(error = %e.message, "a closed project's review was not stopped");
                    said.push(' ');
                    said.push_str(theseus_protocol::projects::REVIEW_LEFT);
                }
            }
        }
        Ok(PlanActResult {
            said,
            changed: (out.changed.into_iter().map(|(_, t, _)| t))
                .chain(out.there)
                .collect(),
            undo: out.undo,
            ends: out.ends,
            told: out.retold,
            brief: None,
        })
    }

    /// `OwnSettle`: his Done or Won't do on an item of the self loop's own list (`self_settle`). No other act of the plan
    /// touches that list. It has no Undo, so it is taken only from a page that said so, at the version that page showed, and
    /// only for an item whose row offers that very act now. It is the owner's alone, as `self.drop` is.
    fn own_settled(
        &self,
        p: &PlanActParams,
        (hand, who): (&Hand, &Answerer),
    ) -> Result<PlanActResult, RpcFailure> {
        use theseus_protocol::needs_reason::NeedsAct;
        use theseus_protocol::plan::OwnEnd;
        let no = |why: &str| -> RpcFailure { No::Words(format!("{why} Nothing changed.")).into() };
        let PlanAct::OwnSettle {
            id,
            how,
            version,
            no_undo_shown,
        } = &p.act
        else {
            return Err(no("This names no item of Theseus's own list."));
        };
        if !hand.his {
            let whose = "Only the owner closes what is on Theseus's own list.";
            return Err(No::NotHis(whose.into()).into());
        }
        let act = Act::SelfBacklog {
            method: method::SELF_DROP,
            what: id,
            from_job: None,
        };
        self.judge_act(who, act).map_err(failure)?;
        if p.look || !no_undo_shown {
            return Err(no(
                "This has no Undo, and the page did not say that it told you so. Load the page again.",
            ));
        }
        let Some(version) = *version else {
            return Err(no(
                "The page did not say which version of this you saw. Load the page again.",
            ));
        };
        let tasks = self.tasks(None, None)?;
        let records = self.task_records(None)?;
        if !(records.iter()).any(|t| t.id == *id && t.version == version) {
            let changed = "It changed since you looked. Nothing changed: look again.";
            return Err(No::Stale(changed.into()).into());
        }
        let (shelves, stages) = self.record_shelves(&records, &tasks);
        let act = match how {
            OwnEnd::Done => NeedsAct::Done,
            OwnEnd::Drop => NeedsAct::Drop,
        };
        let told = (self
            .needs_rows(&records, &tasks, &shelves, &stages)?
            .into_iter())
        .find(|r| r.id == *id && r.reason.own)
        .and_then(|r| r.reason.press_of(act).cloned());
        let Some(told) = told else {
            return Err(no(
                "This is not an item of Theseus's own list that waits for you now.",
            ));
        };
        let t = (self.self_settle(id, version, &who.who(), *how)).map_err(|e| {
            match e.downcast_ref::<crate::rsi::backlog::BadItem>() {
                Some(b) => RpcFailure::from(No::Stale(b.0.clone())),
                None => RpcFailure::from(e),
            }
        })?;
        Ok(PlanActResult {
            said: format!("{}. {}", told.word, told.does),
            changed: vec![t],
            ..Default::default()
        })
    }

    /// The runs of the tasks he paused are held, and go on with them.
    fn runs_agree(
        &self,
        act: &PlanAct,
        changed: &[(&'static str, TaskRecord, Option<u64>)],
        who: &Answerer,
    ) {
        let on = match act {
            PlanAct::Pause { .. } => true,
            PlanAct::Resume { .. } => false,
            _ => return,
        };
        for (_, t, _) in changed {
            let kept = doing::get(&self.store, &t.id).ok().flatten();
            let Some(run) = kept.as_ref().and_then(Doing::at_work) else {
                continue;
            };
            // One that ended meanwhile has nothing to hold; the engine sees to one that could not be reached.
            if let Err(e) = self.run_held(run, on, &who.label) {
                tracing::info!(error = %format!("{e:#}"), run, "the run of a task he paused or resumed was not reached");
            }
        }
    }

    /// What "Have Theseus do it" would tell the run of the first of `ids`: a read.
    fn start_looked(&self, ids: &[String], say: Option<&str>) -> Result<PlanActResult, RpcFailure> {
        let tasks = graph::all(&self.store)?;
        // All of them, as they are now: what is started is these, at these versions, or nothing.
        let named = (ids.iter()).map(|id| graph::resolve(&tasks, id).map_err(No::Words));
        let named: Vec<TaskRecord> = named.map(|t| t.cloned()).collect::<Result<_, No>>()?;
        let Some(t) = named.first() else {
            return Err(No::Words("say which task".into()).into());
        };
        let mut d = doing::get(&self.store, &t.id)?.unwrap_or_default();
        d.say = say.map(str::to_string).filter(|s| !s.trim().is_empty());
        Ok(PlanActResult {
            brief: Some(crate::project::drive::brief(
                t,
                &crate::project::more::get(&self.store, &t.id)?,
                &d,
                self.kernel.now_ms(),
            )),
            changed: named,
            ..Default::default()
        })
    }

    /// What a close of `name` would end: a read.
    fn close_looked(&self, name: &str) -> Result<PlanActResult, RpcFailure> {
        let tasks = graph::all(&self.store)?;
        let p = super::project_items::project_by(&tasks, name)?;
        let mut ends = acts::ends(&tasks, p);
        // What is there to stop, and not what there once was.
        use crate::project::remind::{due_id, overdue_id};
        let of = |w: &str| {
            (ends.milestones.iter()).any(|m| due_id(&m.id) == w || overdue_id(&m.id) == w)
        };
        ends.reminders = (self.kernel.pending_wakes()?.iter())
            .filter(|(_, w)| of(&w.id))
            .count() as u32;
        let live = |id: &str| self.runner.tools.routines.find(&self.store, id).is_ok();
        ends.review = p.review.as_deref().is_some_and(live);
        Ok(PlanActResult {
            ends: Some(ends),
            // Whose it is, by its whole id: no record changed.
            changed: vec![p.clone()],
            ..Default::default()
        })
    }

    /// A project that is closed already, whose review was not stopped because the close was cut off: stopped now.
    async fn review_left(&self, name: &str, who: &Answerer) -> Result<Option<String>, RpcFailure> {
        let tasks = graph::all(&self.store)?;
        let Ok(p) = Self::project_named(&tasks, name) else {
            return Ok(None);
        };
        if !p.state.is_closed() {
            return Ok(None);
        }
        let p = p.clone();
        Ok((self.review_stopped(&p, who).await?)
            .map(|_| "The project was closed already; its weekly review has stopped now.".into()))
    }

    /// Whether `project` may end: nothing that goes on carries it, and no run of its weekly review is under way.
    fn may_close(&self, project: &TaskRecord, tasks: &[TaskRecord]) -> Result<(), RpcFailure> {
        use super::project_close::{carried_by, invalid};
        if let Some(why) = carried_by(tasks, project, &|t| self.runs(t), &|c| self.holds(c)) {
            return Err(invalid(why));
        }
        let running = (self.project_involved(tasks, project).into_iter())
            .find(|t| !t.ended && t.how == crate::project::involved::REVIEW);
        match running {
            Some(t) => Err(invalid(format!(
                "its weekly review runs right now (…{}): let it finish, or cancel it (`theseus cancel {}`)",
                t.short, t.short
            ))),
            None => Ok(()),
        }
    }

    /// `project.changes`: what was changed by another hand than his: what he has still to be told, or all of it.
    pub fn project_changes(&self, p: &ChangesParams) -> Result<ChangesResult, RpcFailure> {
        let reached = |post: &str| crate::project::asked::reached(&self.kernel, post);
        let mut changes = crate::project::kept::changes(&self.store, &reached)?;
        changes.reverse();
        changes.retain(|c| (p.all || c.news()) && (p.session.is_none() || p.session == c.session));
        let tasks = graph::all(&self.store)?;
        let by: std::collections::HashMap<&str, &TaskRecord> =
            tasks.iter().map(|t| (t.id.as_str(), t)).collect();
        let get = |id: &str| by.get(id).copied();
        // Asked only where something has ended.
        let shelves = std::cell::OnceCell::new();
        let shelf = |t: &TaskRecord| match t.state.is_closed() {
            true => (shelves
                .get_or_init(|| self.record_shelves(&tasks, &[]).0)
                .get(&t.id))
            .copied(),
            false => None,
        };
        for c in &mut changes {
            let ids = c.lines.iter().flat_map(|l| &l.ids);
            // A project is where it is.
            for t in ids
                .filter_map(|id| get(id))
                .filter(|t| !crate::project::is_project(t))
            {
                let place = theseus_protocol::plan::PlanPlace::of(&get, t, shelf(t));
                if !c.places.contains(&place) {
                    c.places.push(place);
                }
            }
        }
        Ok(ChangesResult { changes })
    }
}

impl Core {
    /// End the project's live weekly review by the routine's own delete; its id, or none when it has no live one.
    pub(super) async fn review_stopped(
        &self,
        project: &TaskRecord,
        who: &Answerer,
    ) -> Result<Option<String>, RpcFailure> {
        match project.review.as_deref() {
            Some(id) => self.review_ended(id, who).await,
            None => Ok(None),
        }
    }

    async fn review_ended(&self, id: &str, who: &Answerer) -> Result<Option<String>, RpcFailure> {
        let Ok(spec) = self.runner.tools.routines.find(&self.store, id) else {
            return Ok(None);
        };
        let id = spec.session_id.clone();
        let p = RoutineNameParams {
            id: id.clone(),
            author: None,
            discord: None,
        };
        self.routine_delete(&p, who.clone()).await?;
        Ok(Some(id))
    }
}
