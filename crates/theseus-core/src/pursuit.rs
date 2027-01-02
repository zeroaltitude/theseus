//! The pursuit (issue 73, Phase 2; `docs/design/tasking.md`): the owner's yes
//! to work that outlasts a turn becomes one task, and the harness drives it
//! turn after turn until it reaches a terminal state.
//!
//! - **Opening.** `task_create` with `pursue: true` and `approval`, an exact
//!   quote of the owner's yes in this conversation. The quote must match one
//!   message, and that message must be the owner's (`exchange::mark`): the yes
//!   on the record is provable, not the model's say-so ([`yes_of`]). The task
//!   carries its brief, the plan (`plan`, recorded as plan items under its own
//!   record), the lane (`lane`), and its budget: a sum his yes names ("Please
//!   do, $40"), else `budget_usd`, else the task default (a quarter of what
//!   the conversation has left). Its first line names the budget and the lane.
//! - **The budget tells; a limit he set asks** (build 304). A budget he did not
//!   name follows the house's own rule for limits (`[kernel] spend_limit_mode`,
//!   `spend_limit_hard_multiple`): one notice in his notify place as it is
//!   spent and one at each further multiple, the work going on, and it stops
//!   and asks at the hard multiple. A sum he named is a limit he set: it stops
//!   and asks there ([`Pursuit::bound`]).
//! - **The record.** META `pursuit.<task session>` ([`Pursuit`]): the yes and
//!   the reply it answered, the scope, the lane, the budget, and the driver's
//!   counters. META means no store-format step.
//! - **Driving** (`turn/pursuit_step.rs`). A pursuit's turn that would end and
//!   report instead parks on a wake the harness sets on its execution: 60 s
//!   out after a turn that made progress (a plan item closed, a file changed, a
//!   command run), 5 minutes after one that made none. The wake's turn opens
//!   with [`wake_note`]: the yes, what is done, the budget, and "do not ask
//!   whether to start or continue". On the second idle turn delay.v1's adviser
//!   is asked (`DelayKind::Pursuit`); on the third, or on its stop, the
//!   pursuit waits on one named question to the owner.
//! - **Ending.** The task closes itself (`task_close` with its evidence, done
//!   or failed): its turn reports, once. The owner's Stop (`/cancel`,
//!   `theseus cancel`, 🛑) closes the record `abandoned`; `task_close` on a
//!   pursuit from its conversation stops its session too.
//!   What it asks of a `done` is in `pursuit_end.rs`.
//! - **Bounds** ([`MAX_OPEN_HERE`], [`MAX_OPEN`], [`MAX_DRIVEN_A_DAY`],
//!   [`MAX_IDLE`]): at most 6 at work in a conversation and 8 in all, and the
//!   rest wait in line ([`State::Queued`]); at least 60
//!   s between driven turns and at most 40 a day; 3 idle turns. A pursuit
//!   cannot open a pursuit, and the same yes opens one pursuit (a second call
//!   naming it is told the first).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use theseus_store::{kinds, NewRecord, Store as _};

use crate::store::Store;

/// The META family: `pursuit.<task session>`.
pub const KEY_PREFIX: &str = "pursuit.";

/// The most pursuits at work in one conversation, and in the daemon: past it they wait in line. One that waits on the owner
/// does not count.
pub const MAX_OPEN_HERE: usize = 6;
pub const MAX_OPEN: usize = 8;
/// The fewest ms between two driven turns: after a turn that made progress.
pub const NEXT_MS: u64 = 60_000;
/// After a turn that made none.
pub const IDLE_NEXT_MS: u64 = 5 * 60_000;
/// While a task it started works, whose report wakes it: when the driver looks in all the same.
pub const LOOK_MS: u64 = 4 * 3_600_000;
/// The most driven turns of one pursuit in a local day.
pub const MAX_DRIVEN_A_DAY: u32 = 40;
/// The idle turns after which the pursuit asks the owner.
pub const MAX_IDLE: u32 = 3;
/// The idle turn on which delay.v1's adviser is asked.
pub const ASK_AT_IDLE: u32 = 2;
/// The quietest the conversation hears of one pursuit: one line per 5
/// minutes, except a line that waits on the owner or ends it.
pub const LINE_PACE_MS: u64 = 5 * 60_000;
/// The stop reason of a pursuit's turn that reached its budget at a loop
/// boundary (`turn/pursuit_step.rs`): no call is made past it.
pub const BUDGET_STOP: &str = "pursuit_budget";

/// What the owner's Go on adds to the budget of a pursuit that stopped at the most it may spend.
pub const MORE_MICROS: u64 = 10_000_000;
/// When a failed turn is tried again: 1, 5 and 15 minutes out.
pub const RETRY_MS: [u64; 3] = [60_000, 300_000, 900_000];

/// What the opening call's result says first: the work is the task's now.
pub const STARTED: &str = "Pursuing it: the harness drives this task turn after turn until it \
    closes itself done or failed, the owner stops it, or it asks him one question. Do not build it \
    here, and do not ask him again whether to start; say in a line that it is under way.";

/// The same, for one that waits in line.
pub const IN_LINE: &str = "In line: as many pursuits are at work as there may be. This one starts by itself when another ends \
    or waits on the owner. Do not build it here, and do not ask him again whether to start; say in a line that it waits.";

/// What he reads as he lets one go on past as many as may be at work.
pub const GOES_ON_LATER: &str = "As many orchestrators are at work as there may be: it goes on by itself when another ends or waits on you.";

/// What `task_create` says with `[tasks] pursue = false`.
pub const OFF: &str = "Not started: pursuits are off here (`[tasks] pursue = false`). Start the \
    task without `pursue`; it reports once, and its conversation picks the work up from there.";

/// A pursuit's task view's `purpose` on the board and in the agenda.
pub const PURPOSE: &str = "pursuit";

/// The most steps a pursuit's `plan` takes.
pub const MAX_PLAN: usize = 20;

/// The META key of the pursuit of task session `session`.
pub fn key(session: &str) -> String {
    format!("{KEY_PREFIX}{session}")
}

/// `task_create`'s pursuit fields, before anything is read: `pursue` needs a
/// `brief` and the owner's yes quoted; the rest belong to a pursuit.
pub fn check_input(
    pursue: bool,
    approval: Option<&str>,
    plan: usize,
    lane_or_scope: bool,
    brief: bool,
) -> Result<(), String> {
    if !pursue {
        if approval.is_some() || plan > 0 || lane_or_scope {
            return Err("`approval`, `plan`, `lane` and `scope` belong to `pursue: true`".into());
        }
        return Ok(());
    }
    if !brief {
        return Err("a pursuit is a task session: give it a `brief`".into());
    }
    if approval.is_none_or(|a| a.trim().is_empty()) {
        return Err(
            "`pursue` needs `approval`: the owner's yes in this conversation, quoted exactly"
                .into(),
        );
    }
    if plan > MAX_PLAN {
        return Err(format!("a plan takes at most {MAX_PLAN} steps, not {plan}"));
    }
    Ok(())
}

/// What an opening found before it opens anything.
pub enum Prepared {
    /// The owner's yes, proved: open the pursuit, in line when as many are at work as may be.
    New { yes: Yes, in_line: bool },
    /// The same yes already opened this pursuit: the call is told of it.
    Same(String),
}

/// Everything an opening checks before it writes (the design's §3.2,
/// runaways): a private place, a caller that is not a pursuit, the yes
/// proved ([`yes_of`]), the same yes told the pursuit it opened, the limits.
pub fn prepare(
    tc: &crate::toolrun::TurnCtx<'_>,
    approval: &str,
    nodes: &crate::store::Transcript,
    holder: Option<&str>,
) -> Result<Prepared, String> {
    if tc.class == crate::places::PlaceClass::Shared {
        return Err(
            "Not started: a pursuit starts on the owner's yes in a private place, and this one \
             is shared. Start the task without `pursue`."
                .into(),
        );
    }
    let caller = read(tc.store, tc.session_id)
        .map_err(|e| format!("Not started: {e:#}"))?
        .is_some();
    let yes = yes_of(tc.store, nodes, holder, approval, &tc.scrubber.cuts())?;
    let every = all(tc.store).map_err(|e| format!("Not started: {e:#}"))?;
    // The yes is the key, for good: one yes opens one pursuit, and one that ended is not opened again on it.
    if let Some(first) = of_yes(&every, &yes.node) {
        if !first.is_open() {
            return Err(format!(
                "Not started: that yes was pursued already: task {} (\"{}\") ended {}. Another \
                 pursuit needs a new yes from the owner.",
                first.short(),
                first.title,
                first.ended.as_deref().unwrap_or("before")
            ));
        }
        return Ok(Prepared::Same(format!(
            "That yes is already pursued: task {} (\"{}\"), {}. Nothing new was started; it \
             goes on, and its lines come here.",
            first.short(),
            first.title,
            first.state.as_str()
        )));
    }
    if caller {
        return Err(NOT_ITS_OWN.into());
    }
    // Who came first goes first.
    let waits = every.iter().any(|p| p.state == State::Queued);
    let in_line = waits || !has_room(&every, tc.session_id, &|_| false);
    Ok(Prepared::New { yes, in_line })
}

/// A pursuit's plan, as plan items under its record, each with its
/// `created` row: written in the frame that opens it.
pub fn plan_records(
    tc: &crate::toolrun::TurnCtx<'_>,
    p: &Pursuit,
    plan: &[String],
    call_id: &str,
) -> anyhow::Result<Vec<NewRecord>> {
    use crate::task_graph as g;
    let now = theseus_protocol::now_unix_ms();
    let mut out = Vec::new();
    for (k, step) in plan.iter().enumerate() {
        let title = step.trim();
        if title.is_empty() {
            continue;
        }
        let item = g::NewTask {
            id: g::id_from(&format!("{call_id}p{k}")),
            title,
            objective: title.to_string(),
            acceptance: vec![],
            parent: Some(p.record.clone()),
            deps: vec![],
            session: None,
            origin: g::TaskOrigin {
                session: p.session.clone(),
                principal: g::principal_of(tc.kernel, tc.execution_id),
                by_model: true,
                ..Default::default()
            },
            state: g::TaskState::Accepted,
        }
        .build(now);
        let created = g::tools::change(tc, &item, None, serde_json::json!({"pursuit": p.session}));
        out.push(g::written(tc.store, &item)?);
        out.push(crate::fact::task_graph::row_of(
            &tc.rec(),
            "created",
            &created,
        )?);
    }
    Ok(out)
}

/// After the open: its row, and its first line to the conversation.
pub fn opened(tc: &crate::toolrun::TurnCtx<'_>, p: &Pursuit) {
    tc.record(&crate::fact::pursuit::PursuitOpened { pursuit: p });
    let line = match p.state {
        State::Queued => Line::InLine,
        _ => Line::Opened {
            asks: asks_at_budget(tc.kernel, p),
        },
    };
    crate::pursuit_lines::stage(tc.outbox, tc.store, p, &line);
}

/// Whether `p` stops and asks at its budget, instead of telling him and going on.
fn asks_at_budget(kernel: &theseus_kernel::Kernel, p: &Pursuit) -> bool {
    let e = kernel.execution(&p.execution).ok().flatten();
    let bound = e.and_then(|e| p.bound(kernel, &e));
    bound.is_some_and(|b| b.at <= p.budget_micros)
}

/// The owner's yes, as the pursuit holds it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Yes {
    /// The owner's message, by node, and the quote that found it.
    pub node: String,
    pub quote: String,
    pub at_ms: u64,
    /// The reply it answered: the agent's message before it, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposal: Option<String>,
    /// The sum his message set for the work, when it names one ([`his_sum`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sum_micros: Option<u64>,
}

/// Where a pursuit is. Its task's state reads from its execution as any
/// task's does; this says what the driver last decided.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Running, or parked on its driver's wake.
    #[default]
    InProgress,
    /// In line: it takes no turn until there is room ([`next_in_line`]).
    Queued,
    /// One named question to the owner is open ([`Pursuit::question`]).
    WaitingHuman,
    /// Ended: `done`, `failed` or `abandoned` ([`Pursuit::ended`]).
    Ended,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::InProgress => "in_progress",
            State::Queued => "queued",
            State::WaitingHuman => "waiting_human",
            State::Ended => "ended",
        }
    }
}

/// A pursuit: META `pursuit.<task session>`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pursuit {
    /// The task's session and execution, and its record in the task graph.
    pub session: String,
    pub execution: String,
    pub record: String,
    /// The conversation that opened it.
    pub conversation: String,
    pub title: String,
    pub yes: Yes,
    /// What the yes did not cover, as the model quoted it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    /// Where it works: a path, and a branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lane: Option<String>,
    pub budget_micros: u64,
    /// Whether the budget is a sum he set, where the work stops and asks. A record from before build 304 says
    /// nothing, and stops there as it did, until the start has read whose sum it is ([`catch_up`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub his: Option<bool>,
    /// The highest multiple of the budget he was told of.
    #[serde(default)]
    pub told: u64,
    pub opened_ms: u64,
    #[serde(default)]
    pub state: State,
    /// For `waiting_human`: the question.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<String>,
    /// For `ended`: `done`, `failed` or `abandoned`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<String>,
    /// Driven turns, the idle ones in a row, and the plan items done of all.
    #[serde(default)]
    pub turns: u32,
    #[serde(default)]
    pub idle: u32,
    #[serde(default)]
    pub items_done: u32,
    #[serde(default)]
    pub items: u32,
    /// Its tasks that had begun and that had ended as its last turn ended.
    #[serde(default)]
    pub tasks: u32,
    /// The local day (`YYYY-MM-DD`) and its driven turns.
    #[serde(default)]
    pub day: String,
    #[serde(default)]
    pub today: u32,
    /// Failed turns tried again in a row (1, 5 and 15 minutes out).
    #[serde(default)]
    pub retries: u32,
    /// What the open question asks about: `budget`, `stall`, `day` or `failed`; `set` once he set the budget himself
    /// while it asked about it ([`Pursuit::set`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked_for: Option<String>,
    /// He paused it himself while it waited on a question: what it started is held too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub his_pause: bool,
    /// He let it go on while as many were at work as may be: it stays held, and goes on by itself when there is room.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resumes: bool,
    /// The adviser's last course, for the next turn's note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub advice: Option<String>,
    /// The driver's next turn, when one is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_at_ms: Option<u64>,
    /// When the conversation last heard of it.
    #[serde(default)]
    pub line_ms: u64,
}

/// The most a pursuit may spend before it stops and asks him.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bound {
    pub at: u64,
    pub of: BoundOf,
}

/// What a [`Bound`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoundOf {
    /// The sum he named.
    His,
    /// The budget itself, where limits ask (`spend_limit_mode = "ask"`).
    Budget,
    /// This many times the budget, where limits notify.
    Times(u64),
}

impl Pursuit {
    pub fn is_open(&self) -> bool {
        self.state != State::Ended
    }

    /// Whether its budget is a sum the owner set.
    pub fn is_his(&self) -> bool {
        self.his.unwrap_or(true)
    }

    /// He set the budget to `to`, typed on a page or accepted on a card: a limit he set, which the multiples told of
    /// the last one say nothing of, and which no Go on raises by itself.
    pub fn set(&mut self, to: u64) {
        (self.budget_micros, self.his, self.told) = (to, Some(true), 0);
        if self.asked_for.as_deref() == Some("budget") {
            self.asked_for = Some("set".into());
        }
    }

    /// Where it stops and asks: at a sum he named, at its budget where its execution `e`'s limit asks, else as every task at
    /// [`crate::named_sum::ASKS_AT`] times its budget, or its task's own limit where that is lower.
    pub fn bound(
        &self,
        k: &theseus_kernel::Kernel,
        e: &theseus_kernel::Execution,
    ) -> Option<Bound> {
        let budget = self.budget_micros;
        if self.is_his() {
            return Some(Bound {
                at: budget,
                of: BoundOf::His,
            });
        }
        if !k.overdraws(e) {
            return Some(Bound {
                at: budget,
                of: BoundOf::Budget,
            });
        }
        let n = crate::named_sum::ASKS_AT;
        Some(Bound {
            at: budget.min(e.budget.limit_micros).saturating_mul(n),
            of: BoundOf::Times(n),
        })
    }

    /// The budget his Go on gives it when it stopped at `b` with `spent` spent: [`MORE_MICROS`] more, and always
    /// enough to go on.
    pub fn more(&self, b: &Bound, spent: u64) -> u64 {
        match b.of {
            BoundOf::His | BoundOf::Budget => {
                self.budget_micros.max(spent).saturating_add(MORE_MICROS)
            }
            BoundOf::Times(n) => (self.budget_micros.saturating_add(MORE_MICROS))
                .max(spent.saturating_add(MORE_MICROS).div_ceil(n.max(1))),
        }
    }

    /// Its META record.
    pub fn record(&self) -> anyhow::Result<NewRecord> {
        NewRecord::json(kinds::META, Some(&key(&self.session)), self)
    }

    /// The short id people name it by: its task's.
    pub fn short(&self) -> String {
        crate::task::short(&self.session)
    }

    /// The budget, as a line says it: `$25.00`.
    pub fn budget(&self) -> String {
        format!("${:.2}", theseus_kernel::micros_to_usd(self.budget_micros))
    }
}

/// The pursuit of task session `session`, if it is one.
pub fn read(store: &Store, session: &str) -> anyhow::Result<Option<Pursuit>> {
    store.get_meta(&key(session))
}

/// Every pursuit on record, open or ended.
pub fn all(store: &Store) -> anyhow::Result<Vec<Pursuit>> {
    let records =
        theseus_store::blocking(|| store.inner().latest_with_prefix(kinds::META, KEY_PREFIX))?;
    Ok(records
        .into_iter()
        .filter_map(|r| r.decode::<Pursuit>().ok())
        .collect())
}

/// What the held task `e` waits for its owner to answer, when it is a pursuit that asked; none for a task he paused himself.
pub fn asks(store: &Store, e: &theseus_kernel::Execution) -> Option<String> {
    if e.kind != theseus_kernel::SessionKind::Task || !crate::task::parked_on_hold(e) {
        return None;
    }
    let p = read(store, &e.session_id).ok().flatten()?;
    p.question.filter(|_| p.state == State::WaitingHuman)
}

/// The open ones.
pub fn open(store: &Store) -> anyhow::Result<Vec<Pursuit>> {
    Ok(all(store)?.into_iter().filter(Pursuit::is_open).collect())
}

/// What keeps the work of `session` going, when a pursuit does: `session` is
/// an open pursuit's task, or the conversation that opened one (a promise of
/// either is backed; `turn/promise_step.rs`).
pub fn driving(store: &Store, session: &str) -> anyhow::Result<Option<String>> {
    if let Some(p) = read(store, session)?.filter(Pursuit::is_open) {
        return Ok(Some(format!("the pursuit {} goes on", p.short())));
    }
    Ok(open(store)?
        .into_iter()
        .find(|p| p.conversation == session)
        .map(|p| format!("the pursuit {} goes on", p.short())))
}

/// The pursuits whose yes covers the work of `session` while they go on
/// (issue 73, Phase 3), newest first: `session`'s own when it is one's task,
/// else those of the conversation that opened them. One whose record waits on
/// the owner is not among them: its own question to him is the open one, and a
/// reply that relays it asks nothing again (the re-ask check, which reads them,
/// also asks each task's live wait: `turn/reask_step.rs`).
pub fn going_here(store: &Store, session: &str) -> anyhow::Result<Vec<Pursuit>> {
    let going = |p: &Pursuit| matches!(p.state, State::InProgress | State::Queued);
    if let Some(p) = read(store, session)? {
        return Ok(going(&p).then_some(p).into_iter().collect());
    }
    let mut here: Vec<Pursuit> = open(store)?
        .into_iter()
        .filter(|p| p.conversation == session && going(p))
        .collect();
    here.sort_by_key(|p| std::cmp::Reverse(p.opened_ms));
    Ok(here)
}

/// A sum the owner's yes names, in dollars: "Please do, $40" is 40, "40 dollars" too.
pub fn named_sum(quote: &str) -> Option<f64> {
    crate::task_graph::budget::figures(quote).first().copied()
}

/// The sum the owner set for the work: a bound his whole `message` states ("$40 at most"), else a sum in the words
/// quoted, else the one sum his message names. A limit he set is never lost to how the model quoted him; a sum he only
/// spoke of, taken for one, makes the work ask him sooner, and never spend more.
pub fn his_sum(quote: &str, message: &str) -> Option<f64> {
    use crate::task_graph::budget::{bounded, figures};
    let only = || match figures(message)[..] {
        [one] => Some(one),
        _ => None,
    };
    bounded(message).or_else(|| named_sum(quote)).or_else(only)
}

/// Why a pursuit opens no pursuit.
const NOT_ITS_OWN: &str = "Not started: a pursuit cannot open a pursuit. Start its pieces as tasks without `pursue`; they spend \
    from its budget.";

/// Whether one more of `every` may be at work in the conversation `here`. One that he `held` is not at work.
fn has_room(every: &[Pursuit], here: &str, held: &dyn Fn(&str) -> bool) -> bool {
    let works = |p: &&Pursuit| p.state == State::InProgress && !held(&p.session);
    let mine = |p: &&Pursuit| works(p) && p.conversation == here;
    every.iter().filter(works).count() < MAX_OPEN
        && every.iter().filter(mine).count() < MAX_OPEN_HERE
}

/// Each pursuit in line that there is room for takes its first turn, oldest first; one whose conversation is full holds up no
/// other, and one that he holds stays. At the start and on the heartbeat. Those that started.
pub fn next_in_line(
    store: &Store,
    kernel: &theseus_kernel::Kernel,
    held: &dyn Fn(&str) -> bool,
) -> anyhow::Result<Vec<Pursuit>> {
    let mut every = open(store)?;
    every.sort_by_key(|p| p.opened_ms);
    let mut started = vec![];
    for i in 0..every.len() {
        let p = &every[i];
        if p.state != State::Queued || held(&p.session) || !has_room(&every, &p.conversation, held)
        {
            continue;
        }
        // A Stop, or a close from its conversation, closes it under the same lock.
        let _lock = store.lock_task(&p.record);
        let closed = crate::task_graph::get(store, &p.record)?.is_some_and(|r| r.state.is_closed());
        let now = read(store, &p.session)?.filter(|p| p.state == State::Queued && !closed);
        let Some(now) = now else { continue };
        // The wake first: stopped between the two, its first turn's end writes that it is at work.
        kernel.wake(&now.execution, "queue")?;
        every[i].state = State::InProgress;
        store.append(&[every[i].record()?])?;
        started.push(every[i].clone());
    }
    Ok(started)
}

/// The pursuit the yes `node` already opened, open or ended, if any.
pub fn of_yes<'a>(pursuits: &'a [Pursuit], node: &str) -> Option<&'a Pursuit> {
    pursuits.iter().find(|p| p.yes.node == node)
}

/// The yes the call quotes, proved: one message of this conversation holds
/// the quote, and it is the owner's (its mark, written as it arrived).
pub fn yes_of(
    store: &Store,
    nodes: &crate::store::Transcript,
    holder: Option<&str>,
    approval: &str,
    cuts: &crate::scrub::Cuts,
) -> Result<Yes, String> {
    use crate::arrangement::{resolve_shown, Input, PieceRef, Role};
    // A yes too short to quote alone ("yes", "1") is named by its node, as a failed quote's reason gives it.
    let by_node = approval.trim().starts_with("msg_");
    let input = Input {
        pieces: vec![PieceRef {
            quote: (!by_node).then(|| approval.into()),
            node: by_node.then(|| approval.trim().into()),
            role: Role::Context,
        }],
        trust: vec![],
        supersedes: vec![],
    };
    let piece = resolve_shown(store, &input, nodes, holder, cuts)
        .map_err(|r| format!("Not started: the approval {}", r.message))?
        .into_iter()
        .next()
        .ok_or("Not started: the approval matched no message")?;
    let owners = crate::exchange::mark(store, &piece.node)
        .map_err(|e| format!("Not started: {e:#}"))?
        .and_then(|m| m.person())
        .is_some_and(|p| p == crate::exchange::OWNER);
    if !owners {
        return Err(format!(
            "Not started: `approval` must quote the owner's own yes in this conversation; \
             \"{}\" is not his message. Without his yes, ask him, or start the task without \
             `pursue`.",
            crate::scrub::safe::head(approval, 80).0
        ));
    }
    let at = nodes.iter().position(|(_, n)| n.id == piece.node);
    let proposal = at.and_then(|i| {
        nodes[..i]
            .iter()
            .rev()
            .find(|(_, n)| n.kind == crate::stub::Kind::AssistantMessage)
            .map(|(_, n)| n.id.clone())
    });
    // A yes named by its node keeps the owner's own words, not the id.
    let quote = match by_node {
        true => piece.first_line.trim().to_string(),
        false => approval.trim().to_string(),
    };
    let message = match store.get_node(&piece.node) {
        Ok(Some((_, n))) => match n.body {
            crate::node::Body::UserMessage { text, .. } => text,
            _ => String::new(),
        },
        _ => String::new(),
    };
    Ok(Yes {
        node: piece.node,
        sum_micros: his_sum(&quote, &message).map(theseus_kernel::usd_to_micros),
        quote,
        at_ms: piece.at_ms,
        proposal,
    })
}

/// A pursuit's first node without its [`header`]; any other text, whole.
pub fn past_header(text: &str) -> &str {
    match text.split_once("]\n\n") {
        Some((note, rest)) if note.starts_with("[The harness: this task pursues") => rest,
        _ => text,
    }
}

/// The first lines a pursuit's brief opens with, and every driven turn's
/// note repeats: the yes, what it does not cover, the budget, the lane, and
/// that the work is not to be asked about again (the design's §3.4).
pub fn header(p: &Pursuit) -> String {
    let when = crate::wake::local(p.yes.at_ms);
    let lane = p
        .lane
        .as_deref()
        .map_or(String::new(), |l| format!(" Lane: {l}."));
    let scope = p
        .scope
        .as_deref()
        .map_or(String::new(), |s| format!(" It does not cover: \"{s}\"."));
    let money = match p.is_his() {
        true => ", or spending past the budget; ask",
        false => ". Passing the budget stops nothing: he is told, so don't ask about it. Ask",
    };
    // The words come from a macro, so the lane and the scope are passed, not
    // captured: `format!` cannot capture names in a string a macro made.
    format!(
        concat!(
            "[The harness: this task pursues work the owner said yes to ({} {}, \"{}\"). Budget: {}.{}{} \
             Don't ask whether to start or continue: his yes covers the work to its end, merging, installing and \
             restarting too (work on Theseus himself lands with `work.land`, as soon as it is right, never kept for other \
             work). Review what is large or risky, once, and its mends once; a small change that can be undone needs none. \
             A task you start wakes you with its report: end your turn and wait for it. A review that sends the work back is \
             not the end: have it mended, and go on until it is right. \
             Ask only about what the yes did not cover, a choice that changes what is \
             built{} with `owner_ask`, as one named question. When \
             the work is done, close your own task with `task_close` and its evidence: code is done when main holds it, or \
             when he has answered your card about it, and the close is refused before; if it cannot \
             be done, close it `abandoned` and say why. ",
            crate::content::not_for_the_person!(),
            "]"
        ),
        when.weekday(),
        when.hm(),
        crate::scrub::safe::head(&p.yes.quote, 120).0,
        p.budget(),
        lane,
        scope,
        money,
    )
}

/// The note a driven turn's wake carries, which its turn reads as its input.
pub fn wake_note(p: &Pursuit, spent_micros: u64) -> String {
    let items = match p.items {
        0 => String::new(),
        n => format!(" Plan items done: {} of {n}.", p.items_done),
    };
    let advice = p
        .advice
        .as_deref()
        .map_or(String::new(), |a| format!(" The adviser says: {a}."));
    format!(
        "Continue the pursuit \"{}\".{items} Spent {} of {}.{advice} {}",
        p.title,
        format_args!("${:.2}", theseus_kernel::micros_to_usd(spent_micros)),
        p.budget(),
        header(p)
    )
}

/// What a line to the conversation says, by what happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line<'a> {
    /// It began; `asks` when it stops and asks at its budget, instead of telling him and going on.
    Opened {
        asks: bool,
    },
    /// It waits in line, to begin or to go on.
    InLine,
    Item,
    Waits(&'a str),
    Resumed,
    Ended(&'a str),
}

impl Line<'_> {
    /// Whether the line may wait for the pace: an item done.
    pub fn paced(&self) -> bool {
        matches!(self, Line::Item)
    }

    /// Whether the line goes without a ping: all but one that waits on the
    /// owner or ends the pursuit (the design's pacing: only those two ping).
    pub fn quiet(&self) -> bool {
        matches!(
            self,
            Line::Opened { .. } | Line::InLine | Line::Item | Line::Resumed
        )
    }

    /// The controls under the line, by name (the Discord binding's buttons). The words of a line name a control only
    /// to say what it does.
    pub fn controls(&self) -> &'static [&'static str] {
        match self {
            Line::Opened { .. } => &["pause", "stop"],
            Line::InLine => &["stop"],
            Line::Waits(_) => &["answer", "stop"],
            _ => &[],
        }
    }
}

/// A line to the conversation about pursuit `p`.
pub fn line(p: &Pursuit, what: &Line<'_>) -> String {
    let who = format!("{} \"{}\"", p.short(), p.title);
    let name = format!("▶ {who}");
    match what {
        Line::Opened { asks } => {
            let lane = p
                .lane
                .as_deref()
                .map_or(String::new(), |l| format!(", in {l}"));
            let money = match asks {
                true => format!("It stops and asks you at {}.", p.budget()),
                false => format!(
                    "Its budget is {}: past that you are told, and it goes on.",
                    p.budget()
                ),
            };
            format!(
                "{name}: pursuing it on your yes (\"{}\"){lane}. {money}",
                crate::scrub::safe::head(&p.yes.quote, 60).0,
            )
        }
        Line::InLine => {
            format!(
                "{name}: in line on your yes. Its turn comes when another ends or waits on you."
            )
        }
        Line::Item => format!("{name}: {} of {} plan items done.", p.items_done, p.items),
        Line::Waits(q) => format!("✋ {who} waits on you: {q}"),
        Line::Resumed => format!("{name}: going on."),
        Line::Ended(how) => format!("{name} {how}."),
    }
}

/// How the line says a pursuit ended: `done`, `failed` or `abandoned`.
pub fn ended_words(how: &str) -> &'static str {
    match how {
        "done" => "is done; its report follows",
        "failed" => "failed; its report says why",
        _ => "was stopped",
    }
}

/// The owner stopped a pursuit's task (`/cancel`, `theseus cancel`, 🛑): in
/// the cancel's frame, its record `abandoned` (a cancel alone leaves a task
/// reading `suspended`), its graph record closed `abandoned` with who stopped
/// it, and its `pursuit.ended` row. Nothing for a task that is no open
/// pursuit. The pursuit is returned for its line.
pub fn abandoned(
    store: &Store,
    e: &theseus_kernel::Execution,
    by: &str,
) -> anyhow::Result<(Vec<NewRecord>, Option<Pursuit>)> {
    let Some(mut p) = read(store, &e.session_id)?.filter(Pursuit::is_open) else {
        return Ok((vec![], None));
    };
    // Closed `done` from its conversation (`task_close`), it ended done; else it was stopped.
    let record = crate::task_graph::get(store, &p.record)?;
    let done = record
        .as_ref()
        .is_some_and(|r| r.state == theseus_protocol::tasks::TaskState::Done);
    let how = if done { "done" } else { "abandoned" };
    (p.state, p.ended) = (State::Ended, Some(how.into()));
    (p.question, p.next_at_ms) = (None, None);
    let mut out = vec![p.record()?];
    if let Some(mut rec) = record.filter(|r| !r.state.is_closed()) {
        let now = theseus_protocol::now_unix_ms();
        rec.version += 1;
        rec.state = theseus_protocol::tasks::TaskState::Abandoned;
        rec.claim = None;
        rec.updated_at_ms = now;
        rec.evidence.push(theseus_protocol::tasks::TaskEvidence {
            node: None,
            identity: format!("cancel:{}", e.session_id),
            note: Some(format!("stopped by {by}")),
            by: by.into(),
            at_ms: now,
        });
        out.push(crate::task_graph::written(store, &rec)?);
    }
    let ended = crate::fact::pursuit::PursuitEnded {
        session: &p.session,
        how,
        turns: p.turns,
    };
    out.push(crate::fact::row(&ended, Some(&e.session_id), None)?);
    Ok((out, Some(p)))
}

/// Once after serving (off the start path, the FAST rule): an open pursuit in
/// progress whose task is parked on input with nothing to wake it (no wake, no
/// result, no hold) gets its next driven turn now, as its driver would have
/// set it. The count it woke.
pub fn catch_up(
    store: &Store,
    kernel: &theseus_kernel::Kernel,
    held: &dyn Fn(&str) -> bool,
) -> anyhow::Result<u32> {
    use theseus_kernel::{ExecState, NewWake, Wake};
    let mut woke = 0;
    for mut p in open(store)? {
        let Some(e) = kernel.execution(&p.execution)? else {
            continue;
        };
        // Its task ended while its record said open (a path that missed it, or a crash between the two):
        // the record follows the task, so it backs no promise and holds no slot (review R3).
        if e.state.is_terminal() {
            let how = match e.state {
                ExecState::Complete => "done",
                ExecState::Cancelled => "abandoned",
                _ => "failed",
            };
            (p.state, p.ended, p.next_at_ms) = (State::Ended, Some(how.into()), None);
            store.append(&[p.record()?])?;
            continue;
        }
        if p.his.is_none() {
            let his = whose_sum(store, &p)?;
            // Under the task's lock, against the record as it stands, as each of its writers.
            let _lock = store.lock_task(&p.record);
            let Some(now) = read(store, &p.session)?.filter(Pursuit::is_open) else {
                continue;
            };
            p = now;
            if p.his.is_none() && his.is_some() {
                p.his = his;
                store.append(&[p.record()?])?;
            }
        }
        if p.state != State::InProgress {
            continue;
        }
        let stranded = e.state == ExecState::Waiting
            && e.wake == Some(Wake::Input)
            && e.wakes.is_empty()
            && e.queued_results.is_empty()
            && e.outstanding.is_empty()
            && !held(&p.session);
        if !stranded {
            continue;
        }
        let new = NewWake {
            due_at_ms: kernel.now_ms().saturating_add(NEXT_MS),
            note: wake_note(&p, e.budget.spent_micros),
            ..Default::default()
        };
        let by = theseus_kernel::new_id(crate::wake::PURSUIT_BY);
        crate::exchange::cause::go_on((kernel, store), (&p.session, &p.execution), new, &by)?;
        woke += 1;
    }
    Ok(woke)
}

/// Whether the budget of a pursuit from before build 304 is a sum he set: his yes names one, or its task's limit was
/// changed since it began, which only he may do. None while the ledger's index cannot say.
fn whose_sum(store: &Store, p: &Pursuit) -> anyhow::Result<Option<bool>> {
    if named_sum(&p.yes.quote).is_some() {
        return Ok(Some(true));
    }
    let mut before = None;
    loop {
        let page = theseus_store::Page {
            kind: kinds::LEDGER,
            tags: vec![theseus_store::pages::ledger_kind("budget.limit_changed")],
            after: None,
            before,
            since_ms: Some(p.opened_ms),
            until_ms: None,
            limit: 256,
        };
        let Some(got) = store.ledger_page(&page)? else {
            return Ok(None);
        };
        let rows = got
            .records
            .iter()
            .filter_map(|r| r.decode::<crate::ledger::LedgerRow>().ok());
        for r in rows {
            if r.session_id.as_deref() == Some(p.session.as_str()) {
                return Ok(Some(true));
            }
        }
        match (got.more, got.first) {
            (true, Some(first)) => before = Some(first),
            _ => return Ok(Some(false)),
        }
    }
}

impl crate::rpc::Core {
    /// The task's lock a cancel of execution `id` takes before its frame when
    /// the task is an open pursuit, whose record that frame closes; none for
    /// any other execution.
    pub(crate) fn pursuit_lock(
        &self,
        id: &str,
    ) -> anyhow::Result<Option<crate::store::SessionLock<'_>>> {
        let pursued = (self.kernel.execution(id)?)
            .and_then(|e| read(&self.store, &e.session_id).ok().flatten())
            .is_some_and(|p| p.is_open());
        Ok(pursued.then(|| self.store.lock_task(&crate::task_graph::id_from(id))))
    }

    /// Tasks that wait on a budget question of before build 306 which nobody needs to answer now go on.
    fn small_budgets_left(&self) {
        match self.kernel.questions_let_go(true) {
            Ok(tasks) if tasks.is_empty() => {}
            Ok(tasks) => {
                tracing::info!(
                    tasks = tasks.len(),
                    "tasks that waited on their own small budget go on"
                );
                self.admission.notify_waiters();
            }
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "the tasks waiting on their budget were not read")
            }
        }
    }

    /// Whether the pursuit of `session`, which he paused and lets go on (`!on`), waits in line for room instead: written to its
    /// record, which a new pause takes back. Under its lock.
    pub(crate) fn resumes_in_line(&self, session: &str, on: bool) -> anyhow::Result<bool> {
        let p = read(&self.store, session)?.filter(|p| p.state == State::InProgress);
        let Some(mut p) = p else { return Ok(false) };
        let mut others = open(&self.store)?;
        others.retain(|o| o.session != session);
        let held = |s: &str| self.runner.task_paused(s);
        let waits =
            !on && self.runner.held_itself(session) && !has_room(&others, &p.conversation, &held);
        if p.resumes != waits {
            p.resumes = waits;
            self.store.append(&[p.record()?])?;
            if waits {
                crate::pursuit_lines::stage(&self.outbox, &self.store, &p, &Line::InLine);
            }
        }
        Ok(waits)
    }

    /// The task `id` was cancelled, which wakes no parent: a pursuit that sleeps until its report is woken ([`Self::unread_wakes`]).
    pub(crate) fn pursuit_lost_a_task(&self, id: &str) {
        let parent = self
            .kernel
            .execution(id)
            .ok()
            .flatten()
            .and_then(|e| e.parent);
        if let Some(p) = parent {
            self.unread_wakes(&p);
        }
    }

    /// The pursuit of execution `id` takes its turn now where it sleeps beside what became of a task of its that it has not read.
    /// Not one that asks, is held, or is in a turn, whose end sees it.
    pub(crate) fn unread_wakes(&self, id: &str) {
        let wake = || -> anyhow::Result<()> {
            let e = self.kernel.execution(id)?;
            let sleeps = |e: &theseus_kernel::Execution| {
                theseus_kernel::wakes::free(e) && !e.reports.is_empty()
            };
            let Some(e) = e.filter(sleeps) else {
                return Ok(());
            };
            let works =
                read(&self.store, &e.session_id)?.is_some_and(|p| p.state == State::InProgress);
            if works && !self.runner.task_paused(&e.session_id) {
                self.kernel.wake(&e.id, "report")?;
                self.admission.notify_waiters();
            }
            Ok(())
        };
        if let Err(e) = wake() {
            tracing::warn!(error = %format!("{e:#}"), execution_id = %id, "a pursuit with an unread end of a task was not woken");
        }
    }

    /// [`next_in_line`], and what ended unread while he held it ([`Self::unread_wakes`]), unless he holds everything.
    pub(crate) fn pursuits_in_line(&self) {
        if self.kernel.held_since().is_some() {
            return;
        }
        // Those he had paused first: they were at work before the ones in line.
        let mut all = open(&self.store).unwrap_or_default();
        all.sort_by_key(|p| p.opened_ms);
        for p in all.iter().filter(|p| p.resumes) {
            match self.hold_set(&p.execution, &p.session, false, "the line of pursuits") {
                Ok(r) if r.paused => {}
                Ok(_) => crate::pursuit_lines::stage(&self.outbox, &self.store, p, &Line::Resumed),
                Err(e) => {
                    tracing::warn!(error = %format!("{e:#}"), session = %p.session, "a pursuit in line did not go on")
                }
            }
        }
        match next_in_line(&self.store, &self.kernel, &|s| self.runner.task_paused(s)) {
            Ok(started) => {
                for p in &started {
                    let asks = asks_at_budget(&self.kernel, p);
                    crate::pursuit_lines::stage(
                        &self.outbox,
                        &self.store,
                        p,
                        &Line::Opened { asks },
                    );
                    self.admission.notify_waiters();
                }
            }
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "the pursuits in line were not read")
            }
        }
        for p in open(&self.store).unwrap_or_default() {
            self.unread_wakes(&p.execution);
        }
    }

    /// [`catch_up`], once after serving, said in the log.
    pub(crate) fn pursuits_left(&self) {
        self.small_budgets_left();
        self.pursuits_in_line();
        let held = |s: &str| self.runner.task_paused(s);
        match catch_up(&self.store, &self.kernel, &held) {
            Ok(0) => {}
            Ok(n) => tracing::info!(
                pursuits = n,
                "pursuits with nothing to wake them were given their next turn"
            ),
            Err(e) => tracing::warn!(error = %format!("{e:#}"), "the pursuits left were not read"),
        }
    }
}

/// `task_close` on a task's record from another session (its conversation):
/// the record is closed, and its run, when it has not ended, is cancelled too,
/// off the tool's frame (a cancel takes the task's lock and its own frame). So
/// a closed task asks nothing: the cancel settles the cards its run had open,
/// a budget question's among them. It finds the record closed and leaves it as
/// it is. So for every task, a pursuit or not. A task that closes itself is not
/// cancelled: its turn reports. A run that has ended, or ends before the cancel
/// comes to it, is left as it ended, and what it left running with it.
pub fn closed_elsewhere(
    core: Option<std::sync::Arc<crate::rpc::Core>>,
    tc: &crate::toolrun::TurnCtx<'_>,
    changes: &[(&'static str, crate::fact::task_graph::Change)],
) {
    for (_, c) in changes.iter().filter(|(verb, _)| *verb == "closed") {
        if c.task.session.as_deref() == Some(tc.session_id) {
            continue;
        }
        let (Some(core), Some(exec)) = (core.clone(), crate::task_graph::execution_of(&c.task))
        else {
            continue;
        };
        let by = format!("task_close by {}", tc.session_id);
        tokio::spawn(async move {
            if let Err(e) = core.cancel_if_open(&exec, &by).await {
                tracing::warn!(error = %format!("{e:#}"), execution_id = %exec,
                    "a closed task's run was not stopped");
            }
        });
    }
}

/// The budget his Go on gives the pursuit `p` of execution `e`, when it waits because of money: none when it waits for
/// something else, or when he set the budget himself since it asked.
pub fn raise(
    p: &Pursuit,
    k: &theseus_kernel::Kernel,
    e: &theseus_kernel::Execution,
) -> Option<u64> {
    if p.state != State::WaitingHuman || p.asked_for.as_deref() != Some("budget") {
        return None;
    }
    Some(p.more(&p.bound(k, e)?, e.budget.spent_micros))
}

/// The owner let a waiting pursuit go on (Go on, ▶️, `task.resume`): in the
/// resume's frame, its record `in_progress` again with a fresh count, and, when
/// it waited because of money, the budget `to` ([`raise`]) from that moment
/// (review R1), with `spent` spent: the multiples of it that are behind are told
/// no more. None for a task that is no waiting pursuit.
pub fn resumed(
    store: &Store,
    session: &str,
    (to, spent): (Option<u64>, u64),
) -> anyhow::Result<Option<(Pursuit, NewRecord)>> {
    let Some(mut p) = read(store, session)?.filter(|p| p.state == State::WaitingHuman) else {
        return Ok(None);
    };
    if let Some(to) = to {
        p.budget_micros = to;
        p.told = spent / to.max(1);
    }
    // The day's question: Go on grants the day's turns afresh, else the next turn's end (the record is `InProgress`
    // now, so the driven turn's own resume branch no longer fires) asks the same question again (review B1).
    if p.asked_for.as_deref() == Some("day") {
        p.today = 0;
    }
    (p.state, p.question, p.asked_for) = (State::InProgress, None, None);
    p.his_pause = false;
    (p.idle, p.retries) = (0, 0);
    let r = p.record()?;
    Ok(Some((p, r)))
}

/// The local day of `ms`, as the counters keep it.
pub fn day_of(ms: u64) -> String {
    let l = crate::wake::local(ms);
    format!("{:04}-{:02}-{:02}", l.year, l.month, l.day)
}

/// The data a pursuit's opening row and its META share with the task's
/// facts.
pub fn opened_row(p: &Pursuit) -> Value {
    serde_json::json!({
        "session": p.session, "record": p.record, "title": p.title,
        "yes": {"node": p.yes.node, "at_ms": p.yes.at_ms},
        "budget_micros": p.budget_micros, "lane": p.lane, "items": p.items,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(conversation: &str, n: usize) -> Pursuit {
        Pursuit {
            session: format!("ses_task{n}"),
            conversation: conversation.into(),
            title: format!("Tide card {n}"),
            ..Default::default()
        }
    }

    #[test]
    fn a_sum_the_yes_names_is_its_budget() {
        assert_eq!(named_sum("Please do, $40"), Some(40.0));
        assert_eq!(named_sum("go for it ($12.50 at most)."), Some(12.5));
        assert_eq!(named_sum("Please do"), None);
        assert_eq!(named_sum("$ is fine"), None);
        assert_eq!(named_sum("$0"), None);
        assert_eq!(named_sum("yes, 40 dollars"), Some(40.0));
    }

    /// The limit he set is read from his whole message, however the model quoted it; a figure he only talks about is
    /// none, unless it stands in the words quoted as his yes.
    #[test]
    fn a_limit_he_set_is_found_whatever_was_quoted() {
        for his in [
            "Please do. $40 at most.",
            "Please do, up to $40",
            "Please do, but don't spend more than $40",
            "Please do. Budget is 40 dollars.",
            "Please do, no more than $40; last time it was $12",
        ] {
            assert_eq!(his_sum("Please do", his), Some(40.0), "{his}");
        }
        assert_eq!(his_sum("Please do, $40", "Please do, $40"), Some(40.0));
        // Quoted without its sum, or with no word that makes it a bound: still his.
        assert_eq!(his_sum("Please do", "Please do, $40"), Some(40.0));
        assert_eq!(
            his_sum("Please do", "Please do. It was $12 here and $15 there."),
            None,
            "two sums, and none of them a bound"
        );
        assert_eq!(his_sum("Please do", "Please do"), None);
    }

    /// A record from before build 304 says nothing of whose sum its budget is: it stops there as it did, until the
    /// start has read it. His yes names it, or he changed it since; else it is none of his.
    #[test]
    fn an_older_records_sum_is_read_once_after_the_start() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::store::Store::open(&dir.path().join("store")).unwrap();
        let mut plain = p("ses_dm", 1);
        plain.yes.quote = "Please do".into();
        assert!(plain.is_his(), "unread, it stops where it did");
        let mut changed = p("ses_dm", 2);
        changed.yes.quote = "Please do".into();
        let row = crate::ledger::LedgerRow::new(
            theseus_protocol::LedgerKind::BudgetLimitChanged,
            Some(&changed.session),
            None,
            serde_json::json!({"limit_usd": 8.0}),
        );
        store.append_ledger(&row).unwrap();
        let mut named = p("ses_dm", 3);
        named.yes.quote = "Please do, $40".into();
        let read = |q: &Pursuit| whose_sum(&store, q).unwrap();
        assert_eq!(read(&plain), Some(false));
        assert_eq!(read(&changed), Some(true));
        assert_eq!(read(&named), Some(true));
    }

    /// A budget he sets himself while the work asks about it is what he set: Go on raises it no more.
    #[test]
    fn a_budget_he_sets_is_a_limit_that_go_on_does_not_raise() {
        let mut q = p("ses_dm", 1);
        (q.state, q.told, q.his) = (State::WaitingHuman, 9, Some(false));
        q.asked_for = Some("budget".into());
        q.set(39_000_000);
        assert_eq!((q.budget_micros, q.told, q.is_his()), (39_000_000, 0, true));
        assert_eq!(q.asked_for.as_deref(), Some("set"));
        q.asked_for = Some("day".into());
        q.set(50_000_000);
        assert_eq!(
            q.asked_for.as_deref(),
            Some("day"),
            "another question stays"
        );
    }

    /// What Go on gives is always more than was spent, by $10 of room at least.
    #[test]
    fn go_on_always_gives_room_to_go_on() {
        let mut q = p("ses_dm", 1);
        q.budget_micros = 10_000_000;
        let his = Bound {
            at: 10_000_000,
            of: BoundOf::His,
        };
        assert_eq!(q.more(&his, 9_100_000), 20_000_000);
        assert_eq!(q.more(&his, 31_000_000), 41_000_000);
        let ten = Bound {
            at: 100_000_000,
            of: BoundOf::Times(10),
        };
        assert_eq!(q.more(&ten, 98_000_000), 20_000_000);
        assert_eq!(q.more(&ten, 300_000_000) * 10, 310_000_000);
    }

    #[test]
    fn there_is_room_for_six_here_and_eight_in_all_and_one_that_waits_on_him_takes_none() {
        let mut here: Vec<Pursuit> = (0..MAX_OPEN_HERE).map(|n| p("ses_dm", n)).collect();
        let has_room = |all: &[Pursuit], here: &str| super::has_room(all, here, &|_| false);
        assert!(!has_room(&here, "ses_dm") && has_room(&here, "ses_other"));
        assert!(
            super::has_room(&here, "ses_dm", &|s| s == "ses_task3"),
            "he holds one"
        );
        here[0].state = State::WaitingHuman;
        assert!(has_room(&here, "ses_dm"));
        let each = |n| p(&format!("ses_{n}"), n);
        let all: Vec<Pursuit> = (0..MAX_OPEN).map(each).collect();
        assert!(!has_room(&all, "ses_new") && has_room(&all[1..], "ses_new"));
    }

    #[test]
    fn the_lines_say_what_happened() {
        let mut q = p("ses_dm", 1);
        q.yes.quote = "Please do".into();
        q.budget_micros = 25_000_000;
        q.lane = Some("~/lanes/tide on feat/tide".into());
        let opened = line(&q, &Line::Opened { asks: false });
        assert!(
            opened.contains("\"Please do\"") && opened.contains("$25.00"),
            "{opened}"
        );
        assert!(opened.contains("~/lanes/tide on feat/tide") && opened.contains("it goes on"));
        assert_eq!(Line::Opened { asks: false }.controls(), ["pause", "stop"]);
        let asks = line(&q, &Line::Opened { asks: true });
        assert!(asks.ends_with("It stops and asks you at $25.00."), "{asks}");
        (q.items_done, q.items) = (2, 4);
        assert!(line(&q, &Line::Item).ends_with("2 of 4 plan items done."));
        let waits = line(&q, &Line::Waits("Go on, or stop?"));
        assert_eq!(
            waits,
            format!(
                "✋ {} \"Tide card 1\" waits on you: Go on, or stop?",
                q.short()
            )
        );
        assert_eq!(Line::Waits("").controls(), ["answer", "stop"]);
        assert!(Line::Item.controls().is_empty() && Line::Ended("is done").controls().is_empty());
        assert!(Line::Item.paced() && !Line::Waits("").paced() && !Line::Ended("is done").paced());
        // Only a line that waits on the owner, or ends it, pings.
        assert!(Line::Opened { asks: true }.quiet() && Line::Item.quiet() && Line::Resumed.quiet());
        assert!(!Line::Waits("").quiet() && !Line::Ended("is done").quiet());
    }

    #[test]
    fn the_header_says_do_not_ask_again() {
        let mut q = p("ses_dm", 1);
        q.yes.quote = "Please do".into();
        q.his = Some(false);
        q.budget_micros = 25_000_000;
        let h = header(&q);
        assert!(h.contains("Don't ask whether to start or continue"), "{h}");
        assert!(h.contains("\"Please do\"") && h.contains("$25.00"), "{h}");
        // A budget he did not name is no question for him; a limit he set is.
        assert!(h.contains("Passing the budget stops nothing"), "{h}");
        q.his = Some(true);
        let his = header(&q);
        assert!(
            his.contains("or spending past the budget; ask with `owner_ask`")
                && !his.contains("stops nothing"),
            "{his}"
        );
        q.his = Some(false);
        // A note the model acts on says whose it is, in the shared words.
        assert!(
            h.ends_with(&format!("{}]", crate::content::NOT_FOR_THE_PERSON)),
            "{h}"
        );
        q.lane = Some("docs".into());
        q.scope = Some("the release".into());
        let h = header(&q);
        assert!(
            h.contains("Budget: $25.00. Lane: docs. It does not cover: \"the release\". Don't"),
            "{h}"
        );
        let w = wake_note(&q, 3_100_000);
        assert!(
            w.starts_with("Continue the pursuit \"Tide card 1\"."),
            "{w}"
        );
        assert!(w.contains("Spent $3.10 of $25.00"), "{w}");
    }

    /// Review B1: the owner's ▶️ on the day's question grants the day's turns afresh; on another question it
    /// leaves the day's count alone.
    #[test]
    fn the_resume_of_the_days_question_resets_the_days_count() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::store::Store::open(&dir.path().join("store")).unwrap();
        let waiting = |n: usize, asked: &str| {
            let q = Pursuit {
                state: State::WaitingHuman,
                asked_for: Some(asked.into()),
                question: Some("Keep going, or stop?".into()),
                day: "2026-12-06".into(),
                today: MAX_DRIVEN_A_DAY,
                ..p("ses_dm", n)
            };
            store.put_meta(&key(&q.session), &q).unwrap();
            q.session
        };
        let day = waiting(1, "day");
        let (on, _) = resumed(&store, &day, (None, 0))
            .unwrap()
            .expect("a waiting pursuit");
        assert_eq!((on.state, on.today), (State::InProgress, 0), "{on:?}");
        assert!(on.asked_for.is_none() && on.question.is_none(), "{on:?}");
        let idle = waiting(2, "idle");
        let (on, _) = resumed(&store, &idle, (None, 0))
            .unwrap()
            .expect("a waiting pursuit");
        assert_eq!(on.today, MAX_DRIVEN_A_DAY, "{on:?}");
    }
}
