//! The facts of `theseus_protocol::work::shelf` (issue 166), read from what the daemon holds: an execution's (a
//! conversation, a task), a planned record's, and the work board's other views. The rule itself is in the protocol; every
//! read that lists work asks here, so `session.list`, `task.list`, the work board and what they are drawn from agree.

use std::collections::{BTreeMap, HashMap};

use theseus_protocol::tasks::{TaskKind, TaskRecord, TaskState};
use theseus_protocol::work::shelf::{shelf, End, Facts, Shelf};
use theseus_protocol::work::{WorkKind, WorkState, WorkView};
use theseus_protocol::{ExecutionView, Level, SessionKind, WaitingOn};

/// What an execution's own view does not say of it.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Beside {
    /// No person takes part (`started::of`).
    pub agents: bool,
    /// The owner holds it.
    pub paused: bool,
    /// It has a wake that will fire, or something under it runs.
    pub waits_ahead: bool,
    /// A conversation he put away, or one that was replaced.
    pub retired: bool,
    /// When something last happened in it.
    pub last_ms: u64,
}

/// The clock and the two settings a conversation's place depends on.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Window {
    pub now_ms: u64,
    /// `[sessions] quiet_after_days`.
    pub quiet_ms: u64,
    /// `[sessions] empty_grace_minutes`: one never used is not shown for longer than this.
    pub empty_ms: u64,
}

impl Window {
    pub(crate) fn of(cfg: &crate::config::SessionsConfig, now_ms: u64) -> Self {
        Self {
            now_ms,
            quiet_ms: cfg.quiet_after_ms(),
            empty_ms: cfg.rule().empty_grace_ms,
        }
    }
}

/// Where the execution `x` is listed.
pub(crate) fn of_execution(x: &ExecutionView, b: Beside, w: Window) -> Option<Shelf> {
    let since = w.now_ms.saturating_sub(b.last_ms);
    let standing = x.kind == SessionKind::Conversation;
    let later = matches!(x.waiting_on, Some(WaitingOn::DueAt { .. }));
    let ended = match x.state.as_str() {
        "complete" => Some(End::Done),
        "failed" | "budget_exhausted" => Some(End::Failed),
        // A task that ended blocked is a failure too (`theseus_protocol::is_failure`), and over once he dismissed it.
        "blocked" if x.dismissed => Some(End::Failed),
        "cancelled" => Some(End::Dropped),
        _ => None,
    };
    let idle = matches!(x.waiting_on, Some(WaitingOn::Input));
    shelf(&Facts {
        asks: x.attention.level == Level::NeedsYou,
        held: b.paused || x.state == "blocked",
        agents: b.agents,
        // A conversation whose last turn failed has not ended: he can write in it again.
        ended: ended.filter(|_| !standing),
        dismissed: x.dismissed,
        working: ended.is_none() && !later && !idle,
        scheduled: (later && !standing) || b.waits_ahead,
        standing,
        retired: b.retired || (x.turns == 0 && since >= w.empty_ms),
        lately: since < w.quiet_ms,
        ..Facts::default()
    })
}

/// The planned records by id, for the walks up from one of them.
pub(crate) fn by_id(all: &[TaskRecord]) -> HashMap<&str, &TaskRecord> {
    all.iter().map(|t| (t.id.as_str(), t)).collect()
}

/// Where the planned record `t` is listed: none for one a run works on (its execution is listed) and for a step a run
/// wrote for itself, which its card tells (issue 164). `agents` says so of the execution whose session made it.
pub(crate) fn of_record(
    t: &TaskRecord,
    all: &HashMap<&str, &TaskRecord>,
    agents: &dyn Fn(&str) -> bool,
) -> Option<Shelf> {
    if t.session.is_some() {
        return None;
    }
    if t.kind == TaskKind::Project {
        let under = all.values().filter(|c| in_project(c, &t.id, all));
        return Some(theseus_protocol::work::shelf::of_project(
            ended(t.state),
            under.filter_map(|c| of_record(c, all, agents)),
        ));
    }
    shelf(&Facts {
        asks: t.proposal.is_some() || t.state == TaskState::WaitingHuman,
        part: crate::task_graph::steps::run_of(t, all).is_some(),
        held: matches!(t.state, TaskState::Blocked | TaskState::Suspended),
        agents: t.origin.by_model && agents(&t.origin.session),
        ended: ended(t.state),
        // One that was begun and that no run works on is planned still: nothing runs.
        scheduled: t.due_at_ms.is_some(),
        planned: true,
        ..Facts::default()
    })
}

fn in_project(t: &TaskRecord, project: &str, all: &HashMap<&str, &TaskRecord>) -> bool {
    let mut at = t.parent.as_deref();
    for _ in 0..32 {
        match at {
            Some(p) if p == project => return t.kind != TaskKind::Project,
            Some(p) => at = all.get(p).and_then(|x| x.parent.as_deref()),
            None => return false,
        }
    }
    false
}

fn ended(s: TaskState) -> Option<End> {
    match s {
        TaskState::Done => Some(End::Done),
        TaskState::Failed => Some(End::Failed),
        TaskState::Abandoned => Some(End::Dropped),
        _ => None,
    }
}

/// Where a view of the board that is no execution and no record is listed: a wake, a routine, a watch, a job, a question
/// or the daemon's own work. `under_working` says that what it hangs under works, so it is told there.
pub(crate) fn of_view(v: &WorkView, under_working: bool) -> Option<Shelf> {
    let ends = match v.state {
        WorkState::Done => Some(End::Done),
        WorkState::Failed => Some(End::Failed),
        WorkState::Cancelled | WorkState::Expired => Some(End::Dropped),
        _ => None,
    };
    let timed = matches!(v.kind, WorkKind::Wake | WorkKind::Routine | WorkKind::Watch);
    shelf(&Facts {
        asks: v.attention.level == Level::NeedsYou && !v.dismissed,
        // An answered question, a job that ended or whose turn still runs, a wake that fired: its own work tells it.
        part: v.kind == WorkKind::System
            || ends.is_some()
            || (v.kind == WorkKind::Job && under_working),
        held: v.paused,
        ended: ends,
        working: v.state.working() && !timed,
        scheduled: timed,
        ..Facts::default()
    })
}

/// How many are in each: what a row of drawers draws.
pub(crate) fn count(of: impl IntoIterator<Item = Option<Shelf>>) -> BTreeMap<Shelf, u32> {
    let mut n = BTreeMap::new();
    for s in of.into_iter().flatten() {
        *n.entry(s).or_default() += 1;
    }
    n
}
