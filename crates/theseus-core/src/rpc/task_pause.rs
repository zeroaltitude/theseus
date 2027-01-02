//! `task.pause` and `task.resume`: the owner holds a running task at its next
//! loop and lets it go on.
//!
//! - A hold is of the task and of all below it. Everything at once is `hold.rs`, which lies over these.
//! - **The hold** is the META key `task.paused.<session>` (`true`, or `false`
//!   once released) and a set in memory (`Pauses`), read back from the keys at
//!   the first ask after a start. Each change is one frame with its
//!   `task.paused`/`task.resumed` row, which the work board reads to mark the
//!   task `paused`.
//! - **A held task parks** at its next loop boundary (`TurnRunner::paused_at`,
//!   beside `steer_in`): its turn ends waiting on input and `task_end` keeps
//!   that wait, so it never reports. A model call in flight is never cut.
//! - **Resume** releases the hold and, when the task is parked, writes one
//!   owner node, `(resumed by the owner)`, and wakes its execution; the
//!   driver's next turn reads it and goes on. A task still mid-turn needs no
//!   wake: the hold was all that stopped it.
//! - Both are the owner's, judged as `session.retire` is (`Act::Session`).

use std::sync::Arc;

use serde_json::Value;
use theseus_kernel::{Execution, SessionKind};
use theseus_protocol::task_pause::{TaskPauseParams, TaskPauseResult};
use theseus_protocol::{error_code, method};
use theseus_store::{kinds, NewRecord, Store as _};

use super::confirms::Act;
use super::server::{route, Conn, RpcFailure};
use super::Core;
use crate::approval::Answerer;
use crate::fact;
use crate::node::{Node, Origin};
use crate::session::SessionRecord;
use crate::turn::TurnRunner;

pub(crate) const KEY: &str = "task.paused.";

/// What the owner's wake says to the task.
pub const RESUMED: &str = "(resumed by the owner)";

impl TurnRunner {
    /// Whether the task session `session` is held: by itself, with a task above it, or with everything.
    pub(crate) fn task_paused(&self, session: &str) -> bool {
        if self.held_itself(session) {
            return true;
        }
        let pauses = &self.tools.job_waits.steers.pauses;
        let asks = || !pauses.asks.lock().unwrap().is_empty();
        let day_spent = pauses.day_spent.load(std::sync::atomic::Ordering::SeqCst);
        if !pauses.any() && self.kernel.held_since().is_none() && !asks() && !day_spent {
            return false;
        }
        let rec = self.store.get_session::<SessionRecord>(session);
        let id = rec.ok().flatten().and_then(|r| r.execution_id);
        let Some(e) = id.and_then(|id| self.kernel.execution(&id).ok().flatten()) else {
            return false;
        };
        let above = || crate::named_sum::chain(&self.kernel, &e);
        e.kind == SessionKind::Task
            && (self.kernel.held_since().is_some()
                || (day_spent
                    && crate::improve::is_its(&self.store, &self.kernel, &e).is_ok_and(|is| is))
                || above().iter().any(|x| {
                    self.asks_twice(&x.id) || (pauses.is(&x.session_id) && self.holds_below(x))
                }))
    }

    /// Whether the hold of `e` is one of all below it: not once it has ended, nor where a pursuit waits on a question that is
    /// not about what all of it may spend.
    fn holds_below(&self, e: &Execution) -> bool {
        let p = crate::pursuit::read(&self.store, &e.session_id);
        let waits = (p.ok().flatten()).filter(|p| p.state == crate::pursuit::State::WaitingHuman);
        let of_all = |p: crate::pursuit::Pursuit| {
            p.his_pause || (!p.is_his() && p.asked_for.as_deref() == Some("budget"))
        };
        !e.state.is_terminal() && waits.is_none_or(of_all)
    }

    /// Whether the task `id` is held, with all below it, for the open question about twice its budget. The question is the
    /// hold: answered, withdrawn by a raise on the budget page, or ended, it holds nothing.
    pub(crate) fn asks_twice(&self, id: &str) -> bool {
        let asks = &self.tools.job_waits.steers.pauses.asks;
        let q = asks.lock().unwrap().get(id).cloned();
        q.and_then(|q| self.kernel.action(&q).ok().flatten())
            .is_some_and(|a| a.awaits_confirm())
    }

    /// Whether the task session `session` is held by itself. One atomic load while no
    /// task is; the first ask after a start reads the stored holds.
    pub(crate) fn held_itself(&self, session: &str) -> bool {
        let pauses = &self.tools.job_waits.steers.pauses;
        if !pauses.warmed() {
            self.read_pauses();
        }
        pauses.is(session)
    }

    fn read_pauses(&self) {
        let read =
            theseus_store::blocking(|| self.store.inner().latest_with_prefix(kinds::META, KEY));
        let asked = self.kernel.pending_confirms().unwrap_or_default();
        let asked = asked.iter().filter_map(|q| {
            let r = crate::named_sum::Raise::of_question(q).filter(|r| r.twice)?;
            Some((r.of, q.correlation_id.clone()))
        });
        let pauses = &self.tools.job_waits.steers.pauses;
        pauses.asks.lock().unwrap().extend(asked);
        match read {
            Ok(records) => {
                let held = records.into_iter().filter_map(|r| {
                    let session = r.key.as_deref()?.strip_prefix(KEY)?.to_string();
                    r.decode::<bool>().ok().filter(|on| *on).map(|_| session)
                });
                self.tools.job_waits.steers.pauses.warm(held);
            }
            Err(e) => tracing::warn!(error = %format!("{e:#}"), "the paused tasks were not read"),
        }
    }
}

impl Core {
    pub(super) fn rpc_task_pause(
        self: &Arc<Self>,
        m: &str,
        params: Value,
        conn: Conn<'_>,
    ) -> Result<Value, RpcFailure> {
        route(params, |p: TaskPauseParams| {
            let who = conn.answerer(p.author.clone(), p.discord.clone());
            let on = m == method::TASK_PAUSE;
            if p.task == super::hold::ALL {
                return self.pause_all(on, &who).map_err(RpcFailure::invalid);
            }
            self.pause_task(&p.task, on, &who).map_err(|e| {
                match e.downcast::<crate::task::NoSuchTask>() {
                    Ok(n) => RpcFailure::new(error_code::NOT_FOUND, n.0),
                    Err(e) => RpcFailure::invalid(e),
                }
            })
        })
    }

    fn pause_all(&self, on: bool, who: &Answerer) -> anyhow::Result<TaskPauseResult> {
        let said = self.steer_all(on, who, None)?;
        Ok(TaskPauseResult {
            task_id: super::hold::ALL.into(),
            paused: on,
            changed: said.is_some(),
            said,
        })
    }

    /// Hold (`on`) or release the task `name` for `who`, the owner, with the task of Theseus's that it is a run of.
    pub(super) fn pause_task(
        &self,
        name: &str,
        on: bool,
        who: &Answerer,
    ) -> anyhow::Result<TaskPauseResult> {
        self.plan_held(name, on, who)
            .map_err(|e| anyhow::anyhow!(e.message))?;
        self.task_hold(name, on, who)
    }

    /// Hold (`on`) or release the task `name` for `who`, the owner.
    pub fn task_hold(
        &self,
        name: &str,
        on: bool,
        who: &Answerer,
    ) -> anyhow::Result<TaskPauseResult> {
        let (verb, m) = match on {
            true => ("Pausing", method::TASK_PAUSE),
            false => ("Resuming", method::TASK_RESUME),
        };
        let what = format!("{verb} the task {name}");
        self.judge_act(
            who,
            Act::Session {
                method: m,
                what: &what,
            },
        )?;
        let tasks = self.kernel.tasks(None)?;
        let found = crate::task::resolve(&tasks, name).map_err(crate::task::NoSuchTask)?;
        self.hold_set(&found.id, &found.session_id, on, &who.label)
    }

    /// The same once it is known to be his word: [`Self::task_hold`], and the line he let it go on into (`pursuits_in_line`).
    pub(crate) fn hold_set(
        &self,
        id: &str,
        session: &str,
        on: bool,
        by: &str,
    ) -> anyhow::Result<TaskPauseResult> {
        let (id, session_id) = (id.to_string(), session.to_string());
        // The park is read under the execution's lock, the one its turn's end
        // commits the park under, and the hold is let go under it: a resume
        // that read the task before it parked, cleared the hold, and woke
        // nothing was this race. A resume landing first is seen by the turn's
        // end (`end_and_wake`), which reads the hold in the same lock.
        // A pursuit's record is written under its task's lock, before the execution's, as a cancel's is.
        let _lock = self.pursuit_lock(&id)?;
        if self.resumes_in_line(&session_id, on)? {
            return Ok(TaskPauseResult {
                task_id: session_id,
                paused: true,
                changed: true,
                said: Some(crate::pursuit::GOES_ON_LATER.into()),
            });
        }
        if let Some(e) = self.kernel.execution(&id)?.filter(|_| !on) {
            self.pursuit_raised(&session_id, &e, by);
        }
        let over = on && self.pause_over_question(&session_id, true)?;
        let changed = self
            .kernel
            .frame(&[&id], |k| self.hold_in_frame(k, &id, on, by))?
            || over;
        self.holds_changed();
        if !on {
            // What ended below it meanwhile woke nobody.
            self.unread_wakes(&id);
        }
        if changed {
            let rec = self.rec_for(&session_id);
            match on {
                true => rec.announce(&fact::task_pause::TaskPaused {
                    task: &id,
                    session_id: &session_id,
                    by,
                }),
                false => rec.announce(&fact::task_pause::TaskResumed {
                    task: &id,
                    session_id: &session_id,
                    by,
                }),
            }
        }
        Ok(TaskPauseResult {
            task_id: session_id,
            paused: on,
            changed,
            said: None,
        })
    }

    /// His own pause (`on`) of a pursuit that waits on a question, which holds what it started too, or the end of it. Under
    /// the pursuit's lock. Whether that changed anything.
    pub(super) fn pause_over_question(&self, session: &str, on: bool) -> anyhow::Result<bool> {
        let p = crate::pursuit::read(&self.store, session)?;
        let waits = crate::pursuit::State::WaitingHuman;
        let Some(mut p) = p.filter(|p| p.state == waits && p.his_pause != on) else {
            return Ok(false);
        };
        p.his_pause = on;
        self.store.append(&[p.record()?])?;
        Ok(true)
    }

    /// The budget that his Go on would give the pursuit of `session`, whose execution is `e`, where it waits because of money.
    fn pursuit_raise(&self, session: &str, e: &Execution) -> Option<u64> {
        let p = crate::pursuit::read(&self.store, session).ok().flatten()?;
        crate::pursuit::raise(&p, &self.kernel, e)
    }

    /// His Go on gives a pursuit that waits because of money more of it ([`crate::pursuit::raise`]): the task's own
    /// limit first, in a frame of its own (it takes the locks of every execution above), so the kernel's hard multiple
    /// is never under the pursuit's. Where the raise finds no room (a limit that asks), the kernel asks for itself.
    fn pursuit_raised(&self, session: &str, e: &Execution, by: &str) {
        let to = (self.pursuit_raise(session, e)).filter(|to| *to > e.budget.limit_micros);
        let Some(to) = to else { return };
        let by = format!("task.resume by {by}");
        if let Err(e) = self.kernel.change_task_limit(&e.id, to, &by) {
            tracing::warn!(error = %format!("{e:#}"), session, "a pursuit's task kept its limit as it goes on");
        }
    }

    /// A hold on the run of a task that is Theseus's is a pause of that task, and so is its end: his own act, made first.
    fn plan_held(&self, name: &str, on: bool, who: &Answerer) -> Result<(), RpcFailure> {
        use theseus_protocol::plan::{PlanAct, PlanActParams};
        let all = crate::task_graph::all(&self.store)?;
        let runs = self.kernel.tasks(None)?;
        let Ok(run) = crate::task::resolve(&runs, name) else {
            return Ok(());
        };
        let of = crate::project::drive::task_of(&all, &self.store, &run.session_id);
        let Some(t) = of.and_then(|id| all.iter().find(|t| t.id == id)) else {
            return Ok(());
        };
        if (t.state == theseus_protocol::tasks::TaskState::Suspended) == on {
            return Ok(());
        }
        let ids = vec![t.id.clone()];
        let act = match on {
            true => PlanAct::Pause { ids },
            false => PlanAct::Resume { ids },
        };
        let hand = self.plan_hand(who, method::TASK_PAUSE, "a pause of a task")?;
        self.plan_act(&PlanActParams::of(act), (&hand, who))
            .map(|_| ())
    }

    /// Hold (`on`) or let go the run in `session`, with the task it is of (`project/drive.rs`).
    pub(crate) fn run_held(&self, session: &str, on: bool, by: &str) -> anyhow::Result<()> {
        let run = crate::task_graph::get(&self.store, &crate::task_graph::of_session(session))?;
        let Some(id) = run.as_ref().and_then(crate::task_graph::execution_of) else {
            anyhow::bail!("the run {session} has no execution");
        };
        self.kernel
            .frame(&[&id], |k| self.hold_in_frame(k, &id, on, by))?;
        self.holds_changed();
        Ok(())
    }

    /// `task_hold`'s read and writes, inside the execution's frame: whether it
    /// changed anything.
    pub(super) fn hold_in_frame(
        &self,
        k: &theseus_kernel::Kernel,
        id: &str,
        on: bool,
        by: &str,
    ) -> anyhow::Result<bool> {
        let e = k
            .execution(id)?
            .ok_or_else(|| theseus_kernel::KernelError::UnknownExecution(id.to_string()))?;
        if e.state.is_terminal() {
            anyhow::bail!("Task {} has ended ({}).", e.session_id, e.state.as_str());
        }
        // Parked on the hold: a resume wakes it even when the hold is already
        // gone (a resume that raced the park found it running).
        let parked = crate::task::parked_on_hold(&e);
        if self.runner.held_itself(&e.session_id) == on && (on || !parked) {
            return Ok(false);
        }
        let key = format!("{KEY}{}", e.session_id);
        let meta = NewRecord::json(kinds::META, Some(&key), &on)?;
        let row = match on {
            true => fact::row(
                &fact::task_pause::TaskPaused {
                    task: &e.id,
                    session_id: &e.session_id,
                    by,
                },
                Some(&e.session_id),
                None,
            )?,
            false => fact::row(
                &fact::task_pause::TaskResumed {
                    task: &e.id,
                    session_id: &e.session_id,
                    by,
                },
                Some(&e.session_id),
                None,
            )?,
        };
        let mut records = vec![meta, row];
        // A pursuit waiting on the owner goes on from his ▶️, in this frame (issue 73, Phase 2).
        let pursued = match on {
            false => {
                let p = crate::pursuit::read(&self.store, &e.session_id)?;
                let to = p.and_then(|p| crate::pursuit::raise(&p, k, &e));
                crate::pursuit::resumed(&self.store, &e.session_id, (to, e.budget.spent_micros))?
            }
            true => None,
        };
        let pursued = pursued.map(|(p, r)| {
            records.push(r);
            p
        });
        let wake = !on && parked;
        if wake {
            records
                .push(Node::relayed(&e.session_id, None, Origin::Operator, by, RESUMED).record()?);
        }
        self.store.append(&records)?;
        self.runner
            .tools
            .job_waits
            .steers
            .pauses
            .set(&e.session_id, on);
        if wake {
            k.wake(&e.id, "resumed")?;
        }
        if let Some(p) = &pursued {
            crate::pursuit_lines::stage(
                &self.outbox,
                &self.store,
                p,
                &crate::pursuit::Line::Resumed,
            );
        }
        Ok(true)
    }

    /// The backstop for a task parked on a hold that is gone (a resume that
    /// raced the park and woke nothing): wake it, as a resume would. The
    /// driver's tick calls it for each such task it reads; `None` when the
    /// task is not one (it parked after the read, or is held).
    pub(crate) fn wake_stranded(&self, id: &str) -> anyhow::Result<Option<Execution>> {
        self.kernel.frame(&[id], |k| {
            let Some(e) = k.execution(id)? else {
                return Ok(None);
            };
            if !crate::task::parked_on_hold(&e) || self.runner.task_paused(&e.session_id) {
                return Ok(None);
            }
            let node = Node::relayed(&e.session_id, None, Origin::Operator, "the owner", RESUMED);
            self.store.append(&[node.record()?])?;
            tracing::info!(execution_id = %e.id, "a task parked on a hold that was let go goes on");
            Ok(Some(k.wake(id, "resumed")?))
        })
    }
}

#[cfg(test)]
#[path = "tests_task_pause.rs"]
pub(super) mod tests;
