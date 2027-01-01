//! How a task stands, read from what the daemon holds: its record, the runs under it, what it waits for, whose it is, its
//! date, the clock. The rule and the words are the protocol's (`theseus_protocol::stage::Why::of`); this gathers the facts,
//! in the one place that every list, every act and the engine ask.

use std::collections::{HashMap, HashSet};

use theseus_kernel::{ExecState, Execution, Wake};
use theseus_protocol::help::Help;
use theseus_protocol::needs_reason::{NeedsAct, YOU_STOPPED};
use theseus_protocol::stage::{
    Pill, RunAt, Stage, StageFacts, StageOffer, TaskStage, ToDo, Waits, Why,
};
use theseus_protocol::tasks::{TaskKind, TaskRecord, TaskState};

use super::doing::Doing;
use super::planned::planned_of;
use crate::task_graph as graph;

/// After how long untouched a conversation has left a step of its own list.
const LEFT_MS: u64 = 86_400_000;

/// What Theseus does about a task beside doing it.
#[derive(Debug, Clone, Default)]
pub struct Helping {
    pub more: Option<Help>,
    pub found: bool,
    /// He asked for a look that has not ended; its run, once there is one.
    pub looks: Option<Option<String>>,
    /// When its own reminder would come, where he has paused that.
    pub paused: Option<u64>,
}

impl Helping {
    /// Whether the run in `session` is a look: it is no run of the task's own, and holds nothing of it.
    fn is_look(&self, session: Option<&str>) -> bool {
        (self.looks.as_ref()).is_some_and(|l| l.is_some() && l.as_deref() == session)
    }

    /// The line beside how it stands: `Theseus reminds you Sat 26 Dec, 09:00 · Theseus looks into it`.
    fn line(&self, t: &TaskRecord, now_ms: u64) -> Option<String> {
        let mut out: Vec<String> = Vec::new();
        let open = !t.state.is_closed();
        let held = t.state == TaskState::Suspended;
        let apart = self.more.as_ref().and_then(|h| h.apart.as_ref());
        let paused = [apart.filter(|a| a.held).map(|a| a.at_ms), self.paused];
        for ms in paused.into_iter().flatten().filter(|_| open && !held) {
            out.push(format!("Its reminder on {} is paused", at(ms, now_ms)));
        }
        if let Some(h) = self.more.as_ref().filter(|_| open && !held) {
            let own = super::remind::of(Some(h), t);
            // One that a conversation set is a reminder of it all the same.
            let runs = own.filter(|_| self.paused.is_none());
            let both = [apart.filter(|a| !a.held).map(|a| a.at_ms), runs];
            let mut ahead: Vec<u64> = (both.into_iter().flatten())
                .filter(|ms| *ms > now_ms)
                .collect();
            ahead.sort_unstable();
            ahead.dedup();
            let ahead: Vec<String> = ahead.into_iter().map(|ms| at(ms, now_ms)).collect();
            match own {
                _ if !ahead.is_empty() => {
                    out.push(format!("Theseus reminds you {}", ahead.join(" and ")))
                }
                Some(_) => {}
                None if apart.is_none()
                    && h.keeps()
                    && ToDo::of(&t.owner) != ToDo::Theseus
                    && self.looks.is_none()
                    && !self.found =>
                {
                    out.push("Kept: nothing is said of it".into());
                }
                None => {}
            }
        }
        match (&self.looks, self.found) {
            (Some(_), _) if open => out.push("Theseus looks into it".into()),
            (None, true) => out.push("Theseus looked into it".into()),
            _ => {}
        }
        (!out.is_empty()).then(|| out.join(" · "))
    }
}

/// What is read beside the records.
pub struct Reads<'a> {
    pub now_ms: u64,
    /// `[tasks] start = "auto"`.
    pub auto: bool,
    pub exec: &'a dyn Fn(&str) -> Option<Execution>,
    /// Whether the owner holds the run in this session (`task.pause`).
    pub held: &'a dyn Fn(&str) -> bool,
    /// What a conversation is called; empty where it has no name.
    pub name: &'a dyn Fn(&str) -> String,
    pub doing: &'a dyn Fn(&str) -> Option<Doing>,
    /// When a task may begin, where that was said (`more.rs`).
    pub start: &'a dyn Fn(&str) -> Option<u64>,
    /// Whether a project that has Theseus take its next task by itself has still money for one; none for one that does not
    /// (`takes.rs`).
    pub pot: &'a dyn Fn(&str) -> Option<bool>,
    /// Whether he has said yes to a task as it is now, in the place it is (`kept::has_yes`).
    pub has_yes: &'a dyn Fn(&TaskRecord, &str) -> bool,
    /// What Theseus does about a task, and whether it looks into it now (`look.rs`).
    pub help: &'a dyn Fn(&str) -> Helping,
    /// The running task or panel that has a task, in words, while that goes on (`given.rs`).
    pub given: &'a dyn Fn(&str) -> Option<String>,
}

/// The records by id, and the runs right under each.
pub struct Tree<'a> {
    by: HashMap<&'a str, &'a TaskRecord>,
    runs: HashMap<&'a str, Vec<&'a TaskRecord>>,
    parts: HashMap<&'a str, Vec<&'a TaskRecord>>,
}

impl<'a> Tree<'a> {
    pub fn of(all: impl IntoIterator<Item = &'a TaskRecord>) -> Self {
        let mut t = Tree {
            by: HashMap::new(),
            runs: HashMap::new(),
            parts: HashMap::new(),
        };
        for r in all {
            t.by.insert(&r.id, r);
            if let Some(p) = r.parent.as_deref() {
                let at = if r.session.is_some() {
                    &mut t.runs
                } else {
                    &mut t.parts
                };
                at.entry(p).or_default().push(r);
            }
        }
        t
    }

    /// What `id` needs before it can be done: what it waits for, and its open parts.
    fn needs(&self, id: &str) -> Vec<&'a str> {
        let deps = self.by.get(id).map(|t| t.deps.as_slice()).unwrap_or(&[]);
        let open = |t: &&&TaskRecord| !t.state.is_closed();
        let parts = self.parts.get(id).into_iter().flatten().filter(open);
        deps.iter()
            .map(String::as_str)
            .chain(parts.map(|t| t.id.as_str()))
            .collect()
    }

    /// Whether `id` comes round to itself by what it needs.
    fn circle(&self, id: &str) -> bool {
        let (mut seen, mut next) = (HashSet::new(), self.needs(id));
        while let Some(at) = next.pop() {
            if at == id {
                return true;
            }
            if seen.insert(at) {
                next.extend(self.needs(at));
            }
        }
        false
    }
}

/// `Fri 25 Dec`; with the year where it is another.
pub fn day(ms: u64, now_ms: u64) -> String {
    let (l, now) = (crate::wake::local(ms), crate::wake::local(now_ms));
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let month = MONTHS[(l.month.clamp(1, 12) - 1) as usize];
    let year = match l.year == now.year {
        true => String::new(),
        false => format!(" {}", l.year),
    };
    format!("{} {} {month}{year}", l.weekday(), l.day)
}

/// `Fri 25 Dec, 09:00`.
pub fn at(ms: u64, now_ms: u64) -> String {
    format!("{}, {}", day(ms, now_ms), crate::wake::local(ms).hm())
}

impl Reads<'_> {
    /// How a run that has not ended stands; none for one that has.
    pub fn run_at(&self, e: &Execution) -> Option<RunAt> {
        if e.state.is_terminal() {
            return None;
        }
        if (self.held)(&e.session_id) {
            return Some(RunAt::Paused(String::new()));
        }
        let sleeps = |ms: u64| RunAt::Asleep(at(ms, self.now_ms));
        Some(match (e.state, &e.wake) {
            _ if crate::task_start::waits_its_turn(e) => RunAt::Queued,
            (ExecState::Queued | ExecState::Running, _) => RunAt::Works,
            // Nothing says why it waits, or it says that it cannot go on.
            (ExecState::Blocked, _) | (_, None) => RunAt::Asks,
            (_, Some(Wake::Confirm { .. } | Wake::Budget { .. })) => RunAt::Asks,
            (_, Some(Wake::DueAt { at_ms })) => sleeps(*at_ms),
            (_, Some(Wake::Input)) => match e.wakes.iter().map(|w| w.due_at_ms).min() {
                Some(ms) => sleeps(ms),
                None if e.resume_pending || !e.report_wakes.is_empty() => RunAt::Works,
                None => RunAt::Asks,
            },
            (_, Some(Wake::Actions { .. } | Wake::Execution { .. })) => RunAt::Works,
        })
    }

    fn exec_of(&self, r: &TaskRecord) -> Option<Execution> {
        graph::execution_of(r).and_then(|id| (self.exec)(&id))
    }

    /// How what `t` waits for stands, the first that is not done.
    fn waits(&self, tree: &Tree<'_>, t: &TaskRecord, whose: ToDo) -> Option<(Waits, String)> {
        let dead = |id: &str, title: &str, how: &str| {
            let w = Waits {
                title: title.into(),
                dead: Some(how.into()),
            };
            Some((w, id.to_string()))
        };
        let needs = match whose == ToDo::Theseus {
            true => tree.needs(&t.id),
            // What is his he may do with parts of it open.
            false => t.deps.iter().map(String::as_str).collect(),
        };
        let mut open = None;
        for id in &needs {
            let Some(d) = tree.by.get(id) else {
                if whose == ToDo::His {
                    continue;
                }
                return dead(id, "a task it waited for", "is gone");
            };
            // A run that was cancelled keeps an open record: its execution says so.
            let ended = Stage::ended(d.state).or_else(|| {
                let e = d.session.is_some().then(|| self.exec_of(d)).flatten()?;
                match e.state {
                    ExecState::Complete => Some(Stage::Done),
                    ExecState::Failed | ExecState::BudgetExhausted => Some(Stage::Failed),
                    ExecState::Cancelled => Some(Stage::WontDo),
                    _ => None,
                }
            });
            match ended {
                Some(Stage::Done) => {}
                // What is his to do waits in vain for nothing.
                Some(_) if whose == ToDo::His => {}
                Some(Stage::Failed) => return dead(id, &d.title, "failed"),
                Some(_) => return dead(id, &d.title, theseus_protocol::plan::DROP.past),
                None => open = open.or(Some((id.to_string(), d.title.clone()))),
            }
        }
        let (id, title) = open?;
        if tree.circle(&t.id) {
            if whose == ToDo::His {
                return None;
            }
            return dead(&id, &title, "waits for this one too");
        }
        Some((Waits { title, dead: None }, id))
    }

    /// When `t` begins, where a time holds it: its start; without one, its date.
    fn date(&self, t: &TaskRecord) -> Option<u64> {
        (self.start)(&t.id).or(t.due_at_ms)
    }

    /// What holds `t` by the clock, in words, and whether that has passed: its start, until it has come; then, and without one,
    /// its date. Once a start has come a date to come holds nothing: it is when it should be done.
    fn when(&self, t: &TaskRecord) -> Option<(String, bool)> {
        let start = (self.start)(&t.id);
        let to_come = |ms: &u64| *ms > self.now_ms;
        let ms = match start.filter(to_come) {
            Some(s) => Some(s),
            None => t.due_at_ms.filter(|d| start.is_none() || !to_come(d)),
        };
        ms.map(|ms| (at(ms, self.now_ms), !to_come(&ms)))
    }

    /// The project whose next task `t` may be, by its title, and whether that has money for it: one that has Theseus take its
    /// tasks by itself, where nobody said whose this one is, and he has said yes to it as it is now.
    fn turn(&self, tree: &Tree<'_>, t: &TaskRecord) -> Option<(String, bool)> {
        let plain = t.kind == TaskKind::Item && t.session.is_none();
        if !plain || ToDo::of(&t.owner) != ToDo::Unsaid {
            return None;
        }
        let get = |id: &str| tree.by.get(id).copied();
        let place = super::next::place_of(t, &get);
        let left = (self.pot)(&place)?;
        let p = get(&place).filter(|p| !p.state.is_closed())?;
        (self.has_yes)(t, &place).then(|| (p.title.clone(), left))
    }

    /// Whether Theseus begins `t` by itself when its time comes: it is a project's next task, and there is money for it.
    pub fn is_taken(&self, tree: &Tree<'_>, t: &TaskRecord) -> bool {
        self.turn(tree, t).is_some_and(|(_, left)| left)
    }

    /// Why `t` stands as it does; `doing` is what is kept of it, or what an act would keep.
    pub fn why(&self, tree: &Tree<'_>, t: &TaskRecord, doing: Option<&Doing>) -> Why {
        let get = |id: &str| tree.by.get(id).copied();
        let whose = ToDo::of(&t.owner);
        let turn = self.turn(tree, t);
        let help = (self.help)(&t.id);
        let runs = tree.runs.get(t.id.as_str()).into_iter().flatten();
        let runs = runs.filter(|r| !help.is_look(r.session.as_deref()));
        let mut run: Vec<RunAt> = (runs.filter_map(|r| self.exec_of(r)))
            .filter_map(|e| self.run_at(&e))
            .collect();
        run.sort_by_key(|r| match r {
            RunAt::Asks => 0,
            RunAt::Paused(_) => 1,
            RunAt::Works => 2,
            RunAt::Queued => 3,
            RunAt::Asleep(_) => 4,
        });
        let last = |identity: &str| t.evidence.iter().rev().find(|e| e.identity == identity);
        let why = match t.state {
            TaskState::Suspended => last(super::acts::PAUSED).map(|e| day(e.at_ms, self.now_ms)),
            TaskState::Failed => (t.evidence.iter().rev())
                .find_map(|e| e.note.clone())
                .map(|n| crate::scrub::safe::head(n.trim(), 160).0.replace('\n', " ")),
            _ => None,
        };
        // Its run has ended a moment ago, and is worked in with the next look.
        let bound = doing.is_some_and(|d| d.at_work().is_some());
        let theseus = whose == ToDo::Theseus;
        let run = match run.into_iter().next() {
            None if bound && theseus => Some(RunAt::Works),
            run => run,
        };
        let first = doing.filter(|_| theseus && !bound).and_then(|d| {
            d.asks_first(self.now_ms, self.date(t), self.auto, &|ms| {
                day(ms, self.now_ms)
            })
        });
        let own = !planned_of(t, &get) && t.kind == TaskKind::Item;
        Why::of(&StageFacts {
            state: t.state,
            why: why.unwrap_or_default(),
            change_waits: t.proposal.is_some(),
            run,
            held: (t.claim_at(self.now_ms)).map(|c| (self.name)(&c.session)),
            given: (self.given)(&t.id),
            // What Theseus takes in its turn waits as what is Theseus's does: for its open parts too.
            waits: (self.waits(tree, t, turn.as_ref().map_or(whose, |_| ToDo::Theseus)))
                .map(|(w, _)| w),
            left: doing.and_then(|d| d.left.clone()),
            whose,
            first: match (theseus, doing) {
                // A name in the record is nobody's word.
                (true, None) => Some(super::doing::SHALL_IT.into()),
                _ => first,
            },
            own: own.then(|| {
                let left = self.now_ms.saturating_sub(t.updated_at_ms) > LEFT_MS;
                ((self.name)(&t.origin.session), left)
            }),
            noted: t.origin.by_model,
            due: self.when(t),
            turn,
        })
    }

    /// Whether it is on record that the owner cancelled the run in `session`, at a surface that is his alone. A run whose
    /// record is gone, and one that Theseus or a surface of others ended, was only stopped.
    fn he_stopped(&self, session: Option<&str>, tree: &Tree<'_>) -> bool {
        let run = session.and_then(|s| tree.by.get(graph::of_session(s).as_str()).copied());
        let by = run.and_then(|r| self.exec_of(r)).and_then(|e| {
            let cancelled = e.state == ExecState::Cancelled;
            e.ended_reason.filter(|_| cancelled)
        });
        matches!(
            by.as_deref().and_then(|r| r.strip_prefix("cancelled by ")),
            Some("the CLI" | "the web UI")
        )
    }

    /// As a surface shows it: with the run it is about.
    pub fn view(&self, tree: &Tree<'_>, t: &TaskRecord) -> TaskStage {
        let doing = (self.doing)(&t.id);
        let why = self.why(tree, t, doing.as_ref());
        let mut v = why.view();
        // What somebody had begun and nobody is on is stuck, whoever would take it next.
        if let (Pill::NotStarted, Why::Unsaid | Why::Noted, Some((_, at))) =
            (v.pill, &why, t.left())
        {
            v.pill = Pill::Stuck;
            if why == Why::Noted {
                v.beside = format!("nobody is on it since {}", day(at, self.now_ms));
            }
        }
        let help = (self.help)(&t.id);
        v.helps = help.line(t, self.now_ms);
        // One look at a time.
        v.offers
            .retain(|o| *o != StageOffer::Look || help.looks.is_none());
        let runs = tree.runs.get(t.id.as_str()).into_iter().flatten();
        let runs = runs.filter(|r| !help.is_look(r.session.as_deref()));
        let live = |r: &&&TaskRecord| self.exec_of(r).is_some_and(|e| !e.state.is_terminal());
        v.run = (runs.clone().find(live).and_then(|r| r.session.clone()))
            .or_else(|| doing.and_then(|d| d.run))
            .or_else(|| runs.clone().next_back().and_then(|r| r.session.clone()));
        let bound = (self.doing)(&t.id).and_then(|d| d.at_work().map(str::to_string));
        let at_work = runs.clone().find(live).and_then(|r| r.session.clone());
        match at_work {
            // A run that is not Theseus's own for this task is acted on where it is shown.
            Some(run) if Some(&run) != bound.as_ref() => v.offers.clear(),
            // What is held with its run is let go with it, and ended when that has.
            Some(_) => v
                .offers
                .retain(|o| matches!(o, StageOffer::Resume | StageOffer::Pause)),
            None => {}
        }
        // An earlier run of Theseus's is not what it is about now.
        if matches!(why, Why::With(_)) {
            v.run = None;
        }
        // The one it was asked about, and only where that is what is asked.
        if matches!(why, Why::DeadWait(..)) {
            let whose = (self.turn(tree, t)).map_or(ToDo::of(&t.owner), |_| ToDo::Theseus);
            v.without = self.waits(tree, t, whose).map(|(_, id)| id);
        }
        let cuts = crate::scrub::Cuts::live();
        v.reason = (why.reason(&t.title, &|w| cuts.mask(w).text().to_string())).map(|r| {
            // Only a button that is there is suggested, and one look at a time.
            match r.press.as_ref().map(|p| p.act) {
                Some(NeedsAct::Look) if help.looks.is_some() => r.suggesting(
                    "Theseus is looking into it now. Wait for what it finds, then say whose it is.",
                    None,
                ),
                Some(NeedsAct::Look) if help.found => r.suggesting(
                    "Read what Theseus found. If the work is wanted, have Theseus do it.",
                    v.offers
                        .contains(&StageOffer::Start)
                        .then_some(NeedsAct::Start),
                ),
                Some(_) if v.offers.is_empty() => r.suggesting(
                    "Another run works on it now. Answer or stop that run where it is shown.",
                    None,
                ),
                _ => r,
            }
        });
        if why == Why::Stopped && self.he_stopped(v.run.as_deref(), tree) {
            v.reason = v.reason.map(|r| r.because(YOU_STOPPED));
        }
        // What he can answer nowhere here is asked where it can be: on the run that works on it.
        v.asks &= !v.offers.is_empty();
        v
    }
}
