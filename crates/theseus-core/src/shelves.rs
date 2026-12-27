//! The facts of `theseus_protocol::work::shelf` (issue 166), read from what the daemon holds: an execution's (a
//! conversation, a task), a planned record's, and the work board's other views. The rule itself is in the protocol; every
//! read that lists work asks here, so `session.list`, `task.list`, the work board and what they are drawn from agree.

use std::collections::{BTreeMap, HashMap};

use theseus_protocol::stage::{Family, Stage, TaskStage};
use theseus_protocol::tasks::{TaskKind, TaskRecord, TaskState};
use theseus_protocol::work::shelf::{shelf, End, Facts, Shelf};
use theseus_protocol::work::{WorkKind, WorkState, WorkView};
use theseus_protocol::{ExecutionView, Level, SessionKind, WaitingOn};

use crate::project::planned::{self, Whose};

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
    /// It is a role of a panel that has not ended: one that reported stays with its panel, which is in flight.
    pub panel_lives: bool,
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
        ended: ended.filter(|_| !standing && !b.panel_lives),
        dismissed: x.dismissed,
        working: (ended.is_none() && !later && !idle) || b.panel_lives,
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

/// What a planned record's place depends on beside itself: the records by id, and what is known of the sessions.
pub(crate) struct Records<'a> {
    pub all: &'a HashMap<&'a str, &'a TaskRecord>,
    /// Whether the session that made one is with Agents.
    pub agents: &'a dyn Fn(&str) -> bool,
    /// How each stands (`project::stage`), by id: none for what is no task of his, and for a milestone.
    pub stages: &'a BTreeMap<String, TaskStage>,
    /// Where the run in this session is listed.
    pub run: &'a dyn Fn(&str) -> Option<Shelf>,
}

impl Records<'_> {
    /// Where the planned record `t`, which is no project, is listed: none for one a run works on (its execution is listed) and
    /// for a step a run wrote for itself, which its card tells (issue 164).
    pub(crate) fn of(&self, t: &TaskRecord) -> Option<Shelf> {
        if t.session.is_some() {
            return None;
        }
        // The same question decides which way a change of it goes (issue 169).
        let whose = planned::whose(t, &|id| self.all.get(id).copied(), self.agents);
        let part = whose == Whose::Runs;
        // How a task of his stands says where it is listed: the page and the line can say no other thing (issue 167).
        if let Some(s) = self.stages.get(&t.id).filter(|_| whose == Whose::His) {
            return shelf(&Facts {
                asks: s.asks,
                held: s.stage == Stage::Paused || (s.stage == Stage::Blocked && !s.asks),
                ended: ended(t.state),
                working: s.stage.family() == Family::Working,
                scheduled: s.stage == Stage::Scheduled,
                planned: true,
                ..Facts::default()
            });
        }
        shelf(&Facts {
            asks: planned::waits(t, self.agents) && !(part && t.state == TaskState::Failed),
            part,
            held: matches!(t.state, TaskState::Blocked | TaskState::Suspended),
            agents: whose == Whose::Agents,
            ended: ended(t.state),
            // Somebody holds it and has begun: it is at work, as its holder is. One that was begun and that nobody holds is
            // planned still. A claim past its lease is no claim (`task_graph::shown`).
            working: t.state == TaskState::InProgress && t.claim.is_some(),
            scheduled: t.due_at_ms.is_some(),
            planned: true,
            ..Facts::default()
        })
    }

    /// Where every record is listed, each project by the most urgent thing under it, its runs among them.
    pub(crate) fn every(&self) -> BTreeMap<String, Shelf> {
        let is_project = |t: &&&TaskRecord| t.kind == TaskKind::Project;
        let mut under: HashMap<&str, Vec<Shelf>> = HashMap::new();
        let mut out = BTreeMap::new();
        for t in self.all.values().filter(|t| t.kind != TaskKind::Project) {
            let own = self.of(t);
            if let Some(s) = own {
                out.insert(t.id.clone(), s);
            }
            let run = || t.session.as_deref().and_then(|s| (self.run)(s));
            if let Some((p, s)) = self.project_of(t).zip(own.or_else(run)) {
                under.entry(p).or_default().push(s);
            }
        }
        for t in self.all.values().filter(is_project) {
            let asks = planned::waits(t, self.agents);
            let mut of = under.remove(t.id.as_str()).unwrap_or_default();
            of.extend(asks.then_some(Shelf::NeedsYou));
            let end = ended(t.state).filter(|_| !asks);
            out.insert(
                t.id.clone(),
                theseus_protocol::work::shelf::of_project(end, of),
            );
        }
        out
    }

    /// The project `t` is part of, at any depth.
    fn project_of(&self, t: &TaskRecord) -> Option<&str> {
        let mut at = t.parent.as_deref();
        for _ in 0..32 {
            let up = self.all.get(at?)?;
            if up.kind == TaskKind::Project {
                return Some(up.id.as_str());
            }
            at = up.parent.as_deref();
        }
        None
    }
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
        held: v.at_rest(),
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
