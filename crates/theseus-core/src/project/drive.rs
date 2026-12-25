//! **The engine**: it carries every task that is Theseus's to an end (issue 167). A task that nothing holds gets its run at
//! once; a run that ended is worked into its task (done, tried again, failed, or a question for the owner), and nobody has
//! to remember it.
//!
//! - **One look** ([`Core::drive`]), under the `plan` lock, over the records as they are: one step, one frame, and it looks
//!   again until nothing is left to do. The run itself stands in the kernel's queue, as every run does; there is no second.
//! - **When:** after an act on the plan, after a turn or a run ended, at the start, and when the next date has come
//!   ([`Due`], in memory, so that a tick with nothing due reads nothing). While a run it opened is at work it looks once a
//!   minute whatever happens, so that an end nobody told it of is found.
//! - **Never twice:** the frame that opens a run writes it into what is kept of the task (`doing.rs`), and the frame that
//!   works its end in marks it. The other doors a run comes through refuse a task that is Theseus's
//!   (`planned::takes_a_run`).
//! - **In the order of what comes next** (`next.rs`), and after what is his already, the next task of each project that gives
//!   him its tasks by itself (`takes.rs`).
//! - **It never starts on a guess:** `Doing::asks_first` says when the owner is asked instead, and a name in the record
//!   with no word kept of it is nobody's word.

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use anyhow::Result;
use theseus_kernel::{usd, ExecState, Micros};
use theseus_protocol::plan::PlanMore;
use theseus_protocol::stage::{Left, ToDo, Why, THESEUS};
use theseus_protocol::tasks::{TaskKind, TaskRecord, TaskState};
use theseus_store::NewRecord;

use super::acts::{Settled, LOCK};
use super::doing::{self, Doing, Verdict, TRIES};
use super::more::Beside;
use super::planned::planned;
use super::stage::{day, Tree};
use super::takes::Turn;
use crate::rpc::Core;
use crate::task_graph as graph;

/// How often it looks while a run of its own is at work, told or not.
const LOOK_MS: u64 = 60_000;
/// The most steps of one look: a bound for a fault, far over what a plan asks for.
const STEPS: usize = 200;
const CENT: Micros = 10_000;
/// The most a run is given where nobody named a budget, in micros of a dollar.
pub const BUDGET: Micros = 5_000_000;

/// When the engine looks next: 0 is now.
#[derive(Debug, Default)]
pub struct Due(AtomicU64, Mutex<()>);

impl Due {
    /// Something happened that may move a task.
    pub fn poke(&self) {
        self.0.store(0, Ordering::Release);
    }

    pub(super) fn is(&self, now_ms: u64) -> bool {
        self.0.load(Ordering::Acquire) <= now_ms
    }

    pub(super) fn at(&self, ms: u64) {
        // What came while it looked is looked at next.
        let _ = self
            .0
            .compare_exchange(LOOKING, ms, Ordering::AcqRel, Ordering::Acquire);
    }

    pub(super) fn looks(&self) {
        self.0.store(LOOKING, Ordering::Release);
    }
}

/// It is at it: no time that a clock reaches.
const LOOKING: u64 = u64::MAX;

/// What one look came to.
enum Step {
    Took,
    /// Nothing to do until then.
    Rests(u64),
}

/// What one task needed.
enum One {
    /// Its run is opened, in the frame that says so.
    Opened,
    /// Its run, which is over and is to be worked in.
    Ended(String),
    /// Nothing, until then where a time is known.
    Rests(u64),
}

/// No time that a clock reaches.
pub(super) const NEVER: u64 = LOOKING - 1;

impl Core {
    /// The driver's tick.
    pub(crate) fn drive_if_due(self: &std::sync::Arc<Self>) {
        // What he mentioned in a turn that has ended is written down.
        self.hear_if_due();
        if self.tools.drive.is(self.kernel.now_ms()) {
            self.drive();
        }
    }

    /// Take every task of Theseus's as far as it goes now.
    pub(crate) fn drive(&self) {
        // Set up by halves (`Config::lacks`), it would run none: a task taken now would only use up its tries and its budget.
        if self.cfg.lacks.is_some() {
            return;
        }
        // One look at a time: two would each say when the next one is.
        let one = &self.tools.drive.1;
        let _one = one
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.tools.drive.looks();
        // One that cannot be read or written stops no other: it is looked at again in a minute.
        let mut bad = HashSet::new();
        for _ in 0..STEPS {
            match self.drive_once(&mut bad) {
                Ok(Step::Took) => {}
                Ok(Step::Rests(until)) => return self.tools.drive.at(until),
                Err(e) => {
                    tracing::warn!(error = %format!("{e:#}"), "the tasks were not looked at: again in a minute");
                    return self.tools.drive.at(self.kernel.now_ms() + LOOK_MS);
                }
            }
        }
        tracing::warn!("the tasks took {STEPS} steps in one look: again in a minute");
        self.tools.drive.at(self.kernel.now_ms() + LOOK_MS);
    }

    fn drive_once(&self, bad: &mut HashSet<String>) -> Result<Step> {
        // Nothing more is read where nothing is Theseus's, and no project gives him its next task.
        let beside = Beside::read(&self.store)?;
        let (takes, given) = (beside.takes_any(), super::given::any(&self.store, &beside)?);
        let looks = super::look::all(&self.store)?;
        let none = !graph::all(&self.store)?.iter().any(is_theseus);
        if !takes && !given && looks.is_empty() && none {
            return Ok(Step::Rests(NEVER));
        }
        // Read before the lock: it may open a session.
        let home = self.home()?;
        let plan = self.store.lock_task(LOCK);
        let all = graph::all(&self.store)?;
        let tree = Tree::of(&all);
        // What he has Theseus look into comes first: it is short, and he waits for it (`look.rs`).
        let looks_on = match self.look_step(&all, &home)? {
            super::look::Step::Took => return Ok(Step::Took),
            super::look::Step::Rests(at_work) => at_work,
        };
        // What he gave to a run or a panel: that hears of it, and what has ended gives it back (`given.rs`).
        let with_others = match self.given_step(&all, &Beside::read(&self.store)?, bad)? {
            super::given::Step::Took => return Ok(Step::Took),
            super::given::Step::Rests(somebody) => somebody,
        };
        let mut next = match bad.is_empty() && !looks_on && !with_others {
            true => NEVER,
            false => self.kernel.now_ms() + LOOK_MS,
        };
        // What comes first is opened first, and stands before the others in the kernel's queue.
        let beside = Beside::read(&self.store)?;
        let order = super::next::ordered(&all, &beside, None);
        let at = |t: &TaskRecord| order.iter().position(|id| *id == t.id);
        let mut its: Vec<&TaskRecord> = (all.iter())
            .filter(|t| is_theseus(t) && planned(&all, t) && !bad.contains(&t.id))
            .collect();
        // Runs that ended are worked in first: that may free a place, or end what another waits for. Then the order, over what is
        // his and what a project gives him alike.
        let kept = doing::all(&self.store)?;
        let bound = |t: &TaskRecord| kept.get(&t.id).is_some_and(|d| d.at_work().is_some());
        its.sort_by_key(|t| (!bound(t), at(t).unwrap_or(usize::MAX)));
        let mut turn = match self.next_taken(&all, &tree, (&beside, &order))? {
            // One that could not be taken a moment ago is looked at again in a minute.
            Turn::Next { task, .. } if bad.contains(&task) => {
                next = next.min(self.kernel.now_ms() + LOOK_MS);
                None
            }
            Turn::None(at) => {
                next = next.min(at.unwrap_or(NEVER));
                None
            }
            turn => Some(turn),
        };
        for t in its {
            let before = |turn: &Turn| match turn {
                Turn::Next { at: first, .. } => !bound(t) && at(t).is_none_or(|i| *first < i),
                Turn::None(_) => false,
            };
            if let Some(turn) = turn.take_if(|x| before(x)) {
                self.takes_it(turn, (&all, &home), bad);
                return Ok(Step::Took);
            }
            let took = match self.drive_one(t, (&all, &tree), &home) {
                Ok(One::Rests(until)) => {
                    next = next.min(until);
                    continue;
                }
                Ok(One::Opened) => Ok(()),
                Ok(One::Ended(run)) => {
                    drop(plan);
                    self.plan_settle(&t.id, &run)
                }
                Err(e) => Err(e),
            };
            if let Err(e) = took {
                tracing::warn!(error = %format!("{e:#}"), task = %t.id, "a task was not taken further: again in a minute");
                bad.insert(t.id.clone());
            }
            return Ok(Step::Took);
        }
        if let Some(turn) = turn {
            self.takes_it(turn, (&all, &home), bad);
            return Ok(Step::Took);
        }
        Ok(Step::Rests(next))
    }

    /// A project's next task, taken; one that cannot be is put aside for a minute.
    fn takes_it(
        &self,
        turn: Turn,
        (all, home): (&[TaskRecord], &crate::wake_home::Home),
        bad: &mut HashSet<String>,
    ) {
        let Turn::Next {
            task,
            of,
            budget_micros,
            ..
        } = turn
        else {
            return;
        };
        if let Err(e) = self.open_taken(&task, (&of, budget_micros), all, home) {
            tracing::warn!(error = %format!("{e:#}"), task = %task, "a project's next task was not taken: again in a minute");
            bad.insert(task);
        }
    }

    /// Where `t` stands, and its run opened where nothing holds it. The caller holds the plan's lock.
    fn drive_one(
        &self,
        t: &TaskRecord,
        (all, tree): (&[TaskRecord], &Tree<'_>),
        home: &crate::wake_home::Home,
    ) -> Result<One> {
        let now = self.kernel.now_ms();
        let Some(d) = doing::get(&self.store, &t.id)? else {
            return Ok(One::Rests(NEVER));
        };
        if let Some(run) = d.at_work() {
            if self.left_by(run, t, &d)?.is_none() {
                self.hold_agrees(run, t);
                return Ok(One::Rests(now + LOOK_MS));
            }
            // What he holds stands as it is, its run's end too, until he lets it go on.
            return Ok(match t.state {
                TaskState::Suspended => One::Rests(NEVER),
                _ => One::Ended(run.to_string()),
            });
        }
        if t.state.is_closed() {
            return Ok(One::Rests(NEVER));
        }
        match self.with_reads(|r| r.why(tree, t, Some(&d))) {
            // Another try waits for a place in its project, as the first did.
            Why::Starting if !super::takes::place_free(&self.store, &d, &t.id)? => {
                Ok(One::Rests(now + LOOK_MS))
            }
            Why::Starting => {
                self.open_for(t, d, (all, home), &[])?;
                Ok(One::Opened)
            }
            // What a project gave, and waits for his word again or for another task, keeps nothing of its budget, which that
            // other may need: written down, so that nothing later gives the task back what another has had since.
            why @ (Why::AsksFirst(_) | Why::WaitsFor(_) | Why::DeadWait(..))
                if d.taken.is_some() && d.first.is_none() =>
            {
                let first = match why {
                    Why::AsksFirst(asks) => asks,
                    _ => doing::WAITED.into(),
                };
                let d = Doing {
                    first: Some(first),
                    ..d
                };
                self.store.append(&[doing::record(&t.id, &d)?])?;
                Ok(One::Opened)
            }
            Why::Dated(_) => {
                let start = super::more::get(&self.store, &t.id)?.start_at_ms;
                Ok(One::Rests(start.or(t.due_at_ms).unwrap_or(NEVER)))
            }
            _ => Ok(One::Rests(NEVER)),
        }
    }

    /// What the run in `session` left of `t`, and what it spent; none while it is at work.
    pub(crate) fn left_by(
        &self,
        session: &str,
        t: &TaskRecord,
        d: &Doing,
    ) -> Result<Option<(Settled, Micros)>> {
        let run = crate::task_graph::get(&self.store, &graph::of_session(session))?;
        let exec = run.as_ref().and_then(graph::execution_of);
        let e = exec.map(|id| self.kernel.execution(&id)).transpose()?;
        let Some(e) = e.flatten() else {
            // Gone, and what it did is not known: that is for him to say. Nor is what it spent: of a project's budget, all of it.
            let spent = d.taken.as_ref().and(d.budget_micros).unwrap_or(0);
            let spent = spent.saturating_sub(d.spent_micros);
            return Ok(Some((Settled::Left(Left::Stopped), spent)));
        };
        if !e.state.is_terminal() {
            return Ok(None);
        }
        // What a call of its own was still holding may have been spent.
        let spent = (e.budget.spent_micros).saturating_add(e.budget.reserved_micros);
        if t.state.is_closed() || ToDo::of(&t.owner) != ToDo::Theseus {
            return Ok(Some((Settled::Over, spent)));
        }
        let budget = d.budget_micros.unwrap_or(0);
        let left = budget.saturating_sub(d.spent_micros.saturating_add(spent));
        let how = match (&d.said, e.state) {
            // What it showed holds, however its own turn ended after that.
            (Some(Verdict::Done(shown)), _) => Settled::Done(shown.clone()),
            (_, ExecState::Cancelled) => Settled::Left(Left::Stopped),
            (Some(Verdict::Needs(what)), _) => Settled::Left(Left::Needs(what.clone())),
            (None, ExecState::Complete) if left > 0 => Settled::Left(Left::Unsaid),
            (said, _) => {
                let why = match said {
                    Some(Verdict::Failed(why)) => why.clone(),
                    _ => (e.ended_reason).unwrap_or_else(|| "its run ended without it".into()),
                };
                match () {
                    // Not a cent is left of it for another.
                    () if left < CENT => {
                        let spent = usd(budget);
                        Settled::Failed(format!("{why} (its budget of {spent} is spent)"))
                    }
                    () if d.tries >= TRIES => Settled::Failed(why),
                    () => Settled::Again(why),
                }
            }
        };
        Ok(Some((how, spent)))
    }

    /// That the run of a task is held where he paused the task, and goes on where he did not, whatever came between the
    /// two: a hold on the run itself is a pause of its task (`rpc/task_pause.rs`), so the record says which.
    fn hold_agrees(&self, run: &str, t: &TaskRecord) {
        let on = t.state == TaskState::Suspended;
        if self.runner.task_paused(run) == on {
            return;
        }
        if let Err(e) = self.run_held(run, on, "the owner") {
            tracing::warn!(error = %format!("{e:#}"), task = %t.id, on, "a task and its run are not held alike yet");
        }
    }

    /// A project's next task, taken and its run opened in one frame: there is no moment in which it is taken and nothing works on
    /// it, so what is counted as at work is all there is.
    fn open_taken(
        &self,
        task: &str,
        (of, budget_micros): (&doing::Taken, Micros),
        all: &[TaskRecord],
        home: &crate::wake_home::Home,
    ) -> Result<()> {
        let taken = self.plan_taken(task, (of, budget_micros))?;
        let d = Doing {
            at_ms: self.kernel.now_ms(),
            budget_micros: Some(budget_micros),
            settled: true,
            taken: Some(of.clone()),
            ..Doing::default()
        };
        self.open_for(&taken.task, d, (all, home), &taken.records)?;
        self.plan_announced(&taken.changes);
        Ok(())
    }

    /// Open `t`'s run, in the frame that writes it into what is kept of `t`; or keep why it cannot start, for him.
    fn open_for(
        &self,
        t: &TaskRecord,
        mut d: Doing,
        (all, home): (&[TaskRecord], &crate::wake_home::Home),
        first: &[NewRecord],
    ) -> Result<()> {
        let whole = d.budget_micros.unwrap_or_else(|| budget(&self.kernel));
        d.budget_micros = Some(whole);
        let left = whole.saturating_sub(d.spent_micros);
        d.tries += 1;
        (d.said, d.left, d.settled) = (None, None, false);
        let more = super::more::get(&self.store, &t.id)?;
        let brief = brief(t, &more, &d, self.kernel.now_ms());
        // The marks of every conversation its words came from go with them.
        let from = super::kept::words_from(&self.store, t)?;
        let opened = self.open_under(
            (&t.title, &brief, left),
            home,
            (&t.id, graph::root_of(all, t)),
            &from,
            &|session| {
                let mut d = d.clone();
                d.run = Some(session.to_string());
                let mut all = first.to_vec();
                all.push(doing::record(&t.id, &d)?);
                Ok(all)
            },
        );
        let Err(why) = opened else {
            return Ok(());
        };
        // It is his turn all the same, and he is asked.
        if !first.is_empty() {
            self.store.append(first)?;
        }
        // He is asked, and it is not tried again by itself.
        let why = why
            .trim_start_matches("Not started: ")
            .trim_end_matches('.');
        self.plan_not_opened(&t.id, why)
    }
}

/// What a task of Theseus's gets for all its tries where nobody names a budget: a quarter of a conversation's limit, as a run
/// gets that names none, and at most [`BUDGET`].
pub fn budget(kernel: &theseus_kernel::Kernel) -> Micros {
    BUDGET.min(kernel.config().spend_limit_micros / 4)
}

fn is_theseus(t: &TaskRecord) -> bool {
    t.owner == THESEUS && t.session.is_none() && t.kind == TaskKind::Item
}

/// Whether the run in `session` has spent what its task has for it, or what a look has: no call is made past it
/// (`turn/pursuit_step.rs`).
pub fn spent(store: &crate::store::Store, session: &str, spent: Micros) -> bool {
    if super::look::over(store, session, spent.saturating_add(1)) {
        return true;
    }
    let run = graph::get(store, &graph::of_session(session));
    let task = run.ok().flatten().and_then(|r| r.parent);
    let kept = task.and_then(|t| doing::get(store, &t).ok().flatten());
    kept.is_some_and(|d| {
        d.at_work() == Some(session)
            && d.spent_micros.saturating_add(spent) >= d.budget_micros.unwrap_or(0)
    })
}

/// The task whose run `session` is, with what is kept of it.
pub fn task_of(all: &[TaskRecord], store: &crate::store::Store, session: &str) -> Option<String> {
    let run = graph::of_session(session);
    let parent = (all.iter().find(|t| t.id == run)).and_then(|r| r.parent.clone())?;
    let d = doing::get(store, &parent).ok().flatten()?;
    (d.at_work() == Some(session)).then_some(parent)
}

/// The task whose run `session` is, where that has not said how it stands.
pub fn owes_word(all: &[TaskRecord], store: &crate::store::Store, session: &str) -> Option<String> {
    let task = task_of(all, store, session)?;
    let open = all.iter().any(|t| t.id == task && !t.state.is_closed());
    let d = doing::get(store, &task).ok().flatten()?;
    (open && d.said.is_none()).then_some(task)
}

/// What the run of `t` is told: the task's words, whose they are, and how it ends.
pub fn brief(t: &TaskRecord, more: &PlanMore, d: &Doing, now_ms: u64) -> String {
    let id = &t.id;
    let mut out = format!(
        "Carry this task of the owner's to its end. In the task graph it is {id}.\n\n# {}\n",
        t.title
    );
    if !t.objective.trim().is_empty() && t.objective.trim() != t.title.trim() {
        out.push_str(&format!("\nWhat it is for: {}\n", t.objective.trim()));
    }
    match t.acceptance.is_empty() {
        false => {
            out.push_str("\nWhat done means:\n");
            for a in &t.acceptance {
                out.push_str(&format!("- {a}\n"));
            }
        }
        true => out.push_str(&format!(
            "\nIt does not say what done means: before you begin, write one line that does (`task_update` on {id}, \
             `acceptance`).\n"
        )),
    }
    if let Some(notes) = &more.notes {
        out.push_str(&format!("\nThe notes on it:\n{notes}\n"));
    }
    if !more.links.is_empty() {
        out.push_str("\nIts links:\n");
        for l in &more.links {
            let title = l.title.as_ref().map_or(String::new(), |t| format!("{t}: "));
            out.push_str(&format!("- {title}{}\n", l.url));
        }
    }
    if let Some(say) = &d.say {
        out.push_str(&format!("\nThe owner says with it: {say}\n"));
    }
    if let Some(wrong) = &d.wrong {
        out.push_str(&format!(
            "\nAn earlier try ended without it: {wrong}. Look at what it left before you do anything again.\n"
        ));
    }
    let by = match t.origin.by_model {
        true => "by a conversation of yours, not by the owner",
        false => "by the owner",
    };
    out.push_str(&format!(
        "\nIt was written down on {}, {by}. Look first at how things stand now: what was agreed then may not hold any more, \
         and is no approval today. What spends, sends, publishes or deletes needs the owner's yes in the way it always does; \
         where it is not given, leave that part.\n\n\
         Before you report, say with one call how the task stands:\n\
         - what done means holds: `task_close` {id} as `done`, with what shows each line;\n\
         - it does not, and you cannot make it so: `task_close` {id} as `failed`, with why;\n\
         - only the owner can give what is missing: `task_update` {id} with `needs`, what that is, in a few words.\n\
         Then report: what came of it, and what is left for the owner.",
        day(t.created_at_ms, now_ms),
    ));
    out
}
