//! The pursuit's driver at its turn's end (issue 73, Phase 2; `pursuit.rs`).
//!
//! A pursuit's turn that would end and report (nothing left to wait on: no
//! wake, no result, no question, no hold) is driven on instead, in this order:
//!
//! 1. **It closed itself** (`task_close` on its own record, done or failed):
//!    it ends, and its turn reports, once.
//! 2. **Its day is spent** ([`MAX_DRIVEN_A_DAY`] driven turns): it waits on one
//!    question to the owner.
//! 3. **No progress** ([`MAX_IDLE`] idle turns in a row, or delay.v1's adviser
//!    says stop on the second): it waits on one named question to the owner.
//! 4. **Otherwise** the harness sets a one-shot wake on its execution
//!    ([`NEXT_MS`] after a turn that moved, [`IDLE_NEXT_MS`] after one that did
//!    not), and the task parks on it (37b) instead of reporting. The wake's
//!    turn reads [`pursuit::wake_note`]: the yes, the plan done, the budget,
//!    the adviser's course, and "do not ask whether to start or continue".
//!
//! **Progress** is something the turn left: a plan item of the pursuit
//! closed, a file written (`rewind::written`), or a command run (`proc.run`,
//! `term.send`). Waiting on the owner is a hold (`task.paused.<session>`), so
//! his ▶️ (`task.resume`) goes on and his 🛑 (`cancel`) stops it, the same
//! words for every task. A turn the driver did not decide (it parked on its own
//! wake, waited on a card, or was held) changes no counter.
//!
//! The adviser is asked before `finish`, where the turn may await
//! ([`TurnRunner::finish_pursued`]); the decision is taken in `finish`, just
//! before `task_end`, with the turn's guard held, as the promise rule's wake is.

use super::delay_step::{Course, Delay, DelayKind, Signal};
use super::*;
use crate::pursuit::{
    self, Line, Pursuit, State, ASK_AT_IDLE, IDLE_NEXT_MS, MAX_DRIVEN_A_DAY, MAX_IDLE, NEXT_MS,
};

/// What the read before `finish` found of the turn's pursuit.
pub(super) struct Read {
    p: Pursuit,
    /// The task closed its own record: `done`, `failed` or `abandoned`.
    closed: Option<&'static str>,
    progress: bool,
    items_done: u32,
    items: u32,
    /// delay.v1's course, asked on the second idle turn.
    course: Option<Course>,
}

/// Tools whose call is a command run, which counts as progress.
const COMMANDS: [&str; 2] = ["proc.run", "term.send"];

impl TurnRunner {
    /// The turn's end, a pursuit's read first: the one step there that may
    /// await (the adviser).
    pub(super) async fn finish_pursued(
        &self,
        mut t: Turn<'_>,
        session: &mut SessionRecord,
    ) -> Result<Inner> {
        if t.tc.task.is_some() {
            t.pursuit = self.pursuit_read(&t).await;
        }
        self.finish(t, session)
    }

    /// The pursuit this task turn belongs to, and what the turn did for it.
    async fn pursuit_read(&self, t: &Turn<'_>) -> Option<Read> {
        let p = pursuit::read(t.tc.store, t.tc.session_id)
            .ok()
            .flatten()
            .filter(Pursuit::is_open)?;
        let all = crate::task_graph::all(t.tc.store).ok()?;
        // `task_close` says done or abandoned: a pursuit that gave its work up failed it.
        let closed = all
            .iter()
            .find(|r| r.id == p.record)
            .filter(|r| r.state.is_closed())
            .map(|r| match r.state {
                crate::task_graph::TaskState::Done => "done",
                _ => "failed",
            });
        let kids: Vec<_> = (all.iter())
            .filter(|r| r.parent.as_deref() == Some(p.record.as_str()))
            .collect();
        let items = kids.len() as u32;
        let items_done = kids.iter().filter(|r| r.state.is_closed()).count() as u32;
        let wrote = !crate::rewind::written(t.tc.execution_id).is_empty();
        let progress = items_done > p.items_done || wrote || Self::ran_commands(t);
        let idle = if progress { 0 } else { p.idle + 1 };
        let course = match closed.is_none() && idle == ASK_AT_IDLE {
            true => Some(self.reconsider(Self::stall(&p, t)).await.course),
            false => None,
        };
        Some(Read {
            p,
            closed,
            progress,
            items_done,
            items,
            course,
        })
    }

    /// Whether the turn ran a command: a call of [`COMMANDS`] in its nodes.
    fn ran_commands(t: &Turn<'_>) -> bool {
        let Ok(nodes) = t.tc.store.transcript(t.tc.session_id) else {
            return false;
        };
        nodes.iter().rev().any(|(_, n)| {
            n.turn_id.as_deref() == Some(t.tc.turn_id)
                && n.kind == crate::stub::Kind::ToolCall
                && matches!(&n.body, crate::node::Body::ToolCall { tool, .. }
                    if COMMANDS.contains(&tool.as_str()))
        })
    }

    /// The stall as delay.v1 reads it: two driven turns in a row that moved
    /// nothing.
    fn stall(p: &Pursuit, t: &Turn<'_>) -> Delay {
        Delay {
            kind: DelayKind::Pursuit,
            what: format!("the pursuit \"{}\"", p.title),
            execution: t.tc.execution_id.into(),
            session: t.tc.session_id.into(),
            elapsed: std::time::Duration::from_millis(
                t.tc.kernel.now_ms().saturating_sub(p.opened_ms),
            ),
            signals: vec![
                Signal {
                    name: "plan items closed",
                    moved: false,
                },
                Signal {
                    name: "files written or commands run",
                    moved: false,
                },
            ],
            last_step: None,
            reason: Some(format!("the owner said yes: \"{}\"", p.yes.quote)),
            deterministic: None,
        }
    }

    /// In `finish`, before `task_end`: a pursuit's turn that would end and
    /// report is driven on instead. `end`, the results its end took (`late`)
    /// and its result are what `task_end` reads. Decided under the task's lock
    /// against the record as it stands now, and written at once: a Stop that
    /// landed since the read (its cancel closes the pursuit under the same
    /// lock) wins, and nothing here touches a pursuit that ended or a task that
    /// is no longer live.
    pub(super) fn pursue(
        &self,
        t: &mut Turn<'_>,
        end: &TurnEnd,
        late: u32,
        result: &TurnSubmitResult,
    ) {
        let Some(r) = t.pursuit.take() else {
            return;
        };
        let stop = result.stop_reason.as_str();
        let again = late > 0 && stop != "stopped";
        let store = t.tc.store;
        let _lock = store.lock_task(&r.p.record);
        let current = pursuit::read(store, t.tc.session_id).ok().flatten();
        let Some(mut p) = current.filter(Pursuit::is_open) else {
            return;
        };
        // A cancel ends the execution in its own frame; a `/stop` halts the turn alone, and the pursuit goes on.
        let live = (t.tc.kernel.execution(t.tc.execution_id).ok().flatten())
            .is_some_and(|e| !e.state.is_terminal());
        if !live {
            return;
        }
        if let Some(how) = r.closed {
            // It closed itself: it reports, once.
            Self::pursuit_ended(t, p, how);
            return;
        }
        let reports = matches!(end, TurnEnd::Wait { wake: Wake::Input })
            && !again
            && stop != "max_loops"
            && stop != "paused"
            && !self.task_paused(t.tc.session_id)
            && !crate::task::parks_on_wake(t.tc.kernel, t.tc.execution_id)
            && !self.owner_waits(t.tc.session_id);
        if !reports {
            return;
        }
        let now = t.tc.kernel.now_ms();
        // Resumed by other than the owner's ▶️ (which reopens it at once, `pursuit::resumed`): a fresh count.
        let resumed = p.state == State::WaitingHuman;
        if resumed {
            (p.state, p.question, p.asked_for, p.idle) = (State::InProgress, None, None, 0);
        }
        p.retries = 0;
        let day = pursuit::day_of(now);
        if p.day != day {
            (p.day, p.today) = (day, 0);
        }
        let idle = if r.progress || resumed { 0 } else { p.idle + 1 };
        let moved_items = r.items_done > p.items_done;
        (p.turns, p.today, p.idle) = (p.turns + 1, p.today + 1, idle);
        (p.items_done, p.items) = (r.items_done, r.items);
        p.advice = r.course.and_then(advice_of);
        let spent = (t.tc.kernel.execution(t.tc.execution_id).ok().flatten())
            .map_or(0, |e| e.budget.spent_micros);
        let over = spent >= p.budget_micros || stop == pursuit::BUDGET_STOP;
        let stops = matches!(r.course, Some(Course::Stop(_)));
        let ask = question_of(&p, over, idle, stops);
        if let Some((question, why)) = ask {
            self.pursuit_waits(t, p, &question, why);
            return;
        }
        let due = now.saturating_add(if r.progress { NEXT_MS } else { IDLE_NEXT_MS });
        let set = crate::wake::set_for_pursuit(&t.tc, due, &pursuit::wake_note(&p, spent));
        let Ok(set) = set else {
            // No wake could be set (its execution's wakes are full): it waits on the owner.
            let question = format!(
                "\"{}\" could not set its next turn. Keep going, or stop?",
                p.title
            );
            self.pursuit_waits(t, p, &question, "failed");
            return;
        };
        p.next_at_ms = Some(set.wake.due_at_ms);
        t.record(&crate::fact::pursuit::PursuitDriven {
            session: &p.session,
            progress: r.progress,
            idle,
            items_done: p.items_done,
            items: p.items,
            next_at_ms: set.wake.due_at_ms,
            advice: p.advice.as_deref(),
        });
        let line = match (resumed, moved_items && p.items > 0) {
            (true, _) => Some(Line::Resumed),
            (false, true) => Some(Line::Item),
            (false, false) => None,
        };
        let say = line.filter(|l| crate::pursuit_lines::may_say(&p, l, now));
        if say.is_some() {
            p.line_ms = now;
        }
        Self::keep(t, &p, vec![]);
        if let Some(l) = say {
            crate::pursuit_lines::stage(t.tc.outbox, t.tc.store, &p, &l);
        }
    }

    /// It waits on one named question to the owner: held (so ▶️ goes on and
    /// 🛑 stops it), with its line. The hold and the record in one frame.
    fn pursuit_waits(&self, t: &mut Turn<'_>, mut p: Pursuit, question: &str, why: &str) {
        p.state = State::WaitingHuman;
        p.question = Some(question.into());
        p.asked_for = Some(why.into());
        p.next_at_ms = None;
        p.line_ms = t.tc.kernel.now_ms();
        t.record(&crate::fact::pursuit::PursuitAsked {
            session: &p.session,
            question,
            why,
        });
        let hold = Self::hold_record(t.tc.session_id);
        Self::keep(t, &p, hold.into_iter().collect());
        self.tools
            .job_waits
            .steers
            .pauses
            .set(t.tc.session_id, true);
        crate::pursuit_lines::stage(t.tc.outbox, t.tc.store, &p, &Line::Waits(question));
    }

    /// It ended: its record says so, and its line. `how` is `done`, `failed`
    /// or `abandoned`.
    fn pursuit_ended(t: &mut Turn<'_>, mut p: Pursuit, how: &'static str) {
        p.state = State::Ended;
        p.ended = Some(how.into());
        p.next_at_ms = None;
        t.record(&crate::fact::pursuit::PursuitEnded {
            session: &p.session,
            how,
            turns: p.turns,
        });
        Self::keep(t, &p, vec![]);
        let words = pursuit::ended_words(how);
        crate::pursuit_lines::stage(t.tc.outbox, t.tc.store, &p, &Line::Ended(words));
    }

    /// The hold `task.pause` writes (`rpc/task_pause.rs`): the turn's end parks
    /// on it, and the owner's ▶️ or `task.resume` lets it go.
    fn hold_record(session: &str) -> Option<theseus_store::NewRecord> {
        let key = format!("{}{}", crate::rpc::task_pause::KEY, session);
        let r = theseus_store::NewRecord::json(theseus_store::kinds::META, Some(&key), &true);
        r.map_err(|e| tracing::warn!(error = %format!("{e:#}"), "the pursuit's hold was not built"))
            .ok()
    }

    /// A pursuit's turn failed (issue 73, Phase 2): a transient failure (a
    /// provider's, a slot's) is tried again 1, 5 and 15 minutes out on a wake
    /// set before the turn's end. A stop, the day's line or a budget's hard
    /// stop end the task, which reports as before, and the pursuit with it
    /// (`failed`). Past the tries, or for any other failure, the pursuit waits
    /// on the owner, naming the failure. Under the task's lock, against the
    /// record as it stands: a Stop that landed wins. None leaves the task to
    /// fail and report, as any task's. `session` is the task's.
    pub(super) fn pursuit_failed(&self, session: &str, e: &anyhow::Error) -> Option<TurnEnd> {
        let record = crate::task_graph::of_session(session);
        let _lock = self.store.lock_task(&record);
        let mut p = pursuit::read(&self.store, session)
            .ok()
            .flatten()
            .filter(Pursuit::is_open)?;
        let exec = self.kernel.execution(&p.execution).ok().flatten()?;
        if exec.state.is_terminal() {
            return None;
        }
        let (class, transient) = match e.downcast_ref::<TurnError>() {
            Some(t) => (t.class.clone(), t.transient),
            None => (FAULT_CLASS.to_string(), false),
        };
        let now = self.kernel.now_ms();
        let ends = ["stopped", "hard_stop", "over_limit"].contains(&class.as_str())
            || class.starts_with("daily_");
        if ends {
            (p.state, p.ended, p.next_at_ms) = (State::Ended, Some("failed".into()), None);
            let row = crate::fact::row(
                &crate::fact::pursuit::PursuitEnded {
                    session,
                    how: "failed",
                    turns: p.turns,
                },
                Some(session),
                None,
            );
            if self.keep_now(&p, row.ok().into_iter().collect()) {
                let words = pursuit::ended_words("failed");
                crate::pursuit_lines::stage(&self.outbox, &self.store, &p, &Line::Ended(words));
            }
            return None;
        }
        let again = pursuit::RETRY_MS
            .get(p.retries as usize)
            .filter(|_| transient);
        if let Some(after) = again {
            let new = theseus_kernel::NewWake {
                due_at_ms: now.saturating_add(*after),
                note: pursuit::wake_note(&p, exec.budget.spent_micros),
                ..Default::default()
            };
            let by = theseus_kernel::new_id(crate::wake::PURSUIT_BY);
            if let Ok(set) = self.kernel.create_wake(&p.execution, None, new, &by) {
                p.retries += 1;
                p.next_at_ms = Some(set.wake.due_at_ms);
                self.keep_now(&p, vec![]);
                return Some(TurnEnd::Wait { wake: Wake::Input });
            }
        }
        let question = format!(
            "\"{}\" failed ({class}){}. Keep going, or stop?",
            p.title,
            if p.retries > 0 {
                format!(" after {} tries", p.retries + 1)
            } else {
                String::new()
            }
        );
        (p.state, p.question, p.asked_for) = (
            State::WaitingHuman,
            Some(question.clone()),
            Some("failed".into()),
        );
        (p.next_at_ms, p.line_ms) = (None, now);
        let asked = crate::fact::row(
            &crate::fact::pursuit::PursuitAsked {
                session,
                question: &question,
                why: "failed",
            },
            Some(session),
            None,
        );
        let mut more: Vec<theseus_store::NewRecord> = asked.ok().into_iter().collect();
        more.extend(Self::hold_record(session));
        if !self.keep_now(&p, more) {
            return None;
        }
        self.tools.job_waits.steers.pauses.set(session, true);
        crate::pursuit_lines::stage(&self.outbox, &self.store, &p, &Line::Waits(&question));
        Some(TurnEnd::Wait {
            wake: Wake::DueAt {
                at_ms: theseus_protocol::task_pause::PAUSED_AT_MS,
            },
        })
    }

    /// The pursuit's record and `more`, in a frame of their own; whether they
    /// were written.
    fn keep_now(&self, p: &Pursuit, mut more: Vec<theseus_store::NewRecord>) -> bool {
        let written = p.record().and_then(|r| {
            more.insert(0, r);
            self.store.append(&more).map(|_| ())
        });
        match written {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), session = %p.session, "the pursuit's record was not kept");
                false
            }
        }
    }

    /// The pursuit's record and `more`, written now on the turn's handle (its
    /// waiting rows ride the same frame), while the caller holds the task's lock.
    fn keep(t: &mut Turn<'_>, p: &Pursuit, mut more: Vec<theseus_store::NewRecord>) {
        let written = p.record().and_then(|r| {
            more.insert(0, r);
            t.tc.store.append(&more).map(|_| ())
        });
        if let Err(e) = written {
            tracing::warn!(error = %format!("{e:#}"), session = %p.session, "the pursuit's record was not kept");
        }
    }

    /// Whether a pursuit's next call, reserving `reserve` (its worst case),
    /// could take its spend past its budget: then the call is not made, and the
    /// turn's end asks the owner first (the design: "it stops and asks before
    /// going past it"; review R1). A task's turn alone reads the record.
    pub(super) fn pursuit_would_pass(t: &Turn<'_>, reserve: u64) -> bool {
        if t.tc.task.is_none() {
            return false;
        }
        let e = t.tc.kernel.execution(t.tc.execution_id).ok().flatten();
        let held = e.map_or(0, |e| {
            e.budget
                .spent_micros
                .saturating_add(e.budget.reserved_micros)
        });
        let most = held.saturating_add(reserve);
        let read = pursuit::read(t.tc.store, t.tc.session_id).ok().flatten();
        match read.filter(Pursuit::is_open) {
            Some(p) => most > p.budget_micros,
            // Looking into a task has a small budget of its own, and it is no pursuit that asks for more (issue 167).
            None => crate::project::look::over(t.tc.store, t.tc.session_id, most),
        }
    }

    /// A pursuit's turn stops at a loop boundary once its budget is spent, so
    /// no call starts past it (review R1); the turn's end then asks the owner
    /// (`pursue`). A task's turn alone reads the pursuit's record.
    pub(super) fn pursuit_spent(t: &mut Turn<'_>) -> bool {
        if t.tc.task.is_none() {
            return false;
        }
        let spent = (t.tc.kernel.execution(t.tc.execution_id).ok().flatten())
            .map_or(0, |e| e.budget.spent_micros);
        let read = pursuit::read(t.tc.store, t.tc.session_id).ok().flatten();
        let over = match read.filter(Pursuit::is_open) {
            Some(p) => spent >= p.budget_micros,
            // The run of a task that is Theseus's has that task's budget, and what an earlier try left of it.
            None => crate::project::drive::spent(t.tc.store, t.tc.session_id, spent),
        };
        if over {
            t.stop_reason = pursuit::BUDGET_STOP.into();
        }
        over
    }
}

/// The one named question a driven turn's end asks the owner, and what it is
/// about, if any: its budget spent (`over`), its day's turns spent, or no
/// progress (`idle` turns in a row, or the adviser's stop, `stops`).
fn question_of(p: &Pursuit, over: bool, idle: u32, stops: bool) -> Option<(String, &'static str)> {
    if over {
        let q = format!(
            "\"{}\" has spent its budget of {}. ▶️ adds $10 and goes on; 🛑 stops it.",
            p.title,
            p.budget()
        );
        return Some((q, "budget"));
    }
    if p.today >= MAX_DRIVEN_A_DAY {
        let q = format!(
            "\"{}\" has run {MAX_DRIVEN_A_DAY} turns today. Keep going, or stop?",
            p.title
        );
        return Some((q, "day"));
    }
    if idle >= MAX_IDLE || stops {
        let why = match stops {
            true => "the adviser judged it stuck",
            false => "no progress in 3 turns",
        };
        let q = format!(
            "\"{}\" has made no progress ({why}). Keep going, or stop?",
            p.title
        );
        return Some((q, "stall"));
    }
    None
}

/// The adviser's course as the next driven turn's note says it.
fn advice_of(c: Course) -> Option<String> {
    match c {
        Course::ChangeApproach => Some("change your approach".into()),
        Course::NarrowScope => Some("narrow the scope to what can be finished".into()),
        Course::SwitchModel => Some("this has stalled; try a simpler way through".into()),
        Course::KeepGoing | Course::Stop(_) => None,
    }
}
