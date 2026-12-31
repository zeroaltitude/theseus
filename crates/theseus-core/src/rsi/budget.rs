//! The self budget (theseus-pw1q.3): one spend account for all
//! self-improvement, the owner's hard keel. Two lines, read at the start
//! (`[self.budget]`): `branch_usd` ($10) for one self branch, all its loops
//! together, and `day_usd` ($30) for the local day, across every branch and
//! every loop (the backlog's reading, a branch's model calls, the reviewer,
//! self-bench, self-exams). Raising either is the owner's.
//!
//! **Reserve before spending.** A self loop calls [`Budget::reserve`] with its
//! worst case before it spends, and [`Budget::settle`] with what it spent
//! after, so a loop never overruns a line by the cost of its last call. A
//! reservation that passes a line is granted, and the owner is told at the
//! line and at each further multiple of it (`self.budget.over`), in one notice
//! when one step passes several; so is a settlement that passes one. The post
//! and the mark that it was told are in the account's own frame.
//! One that would take it past `[kernel] spend_limit_hard_multiple` times the
//! line (10 by default, 0 never) is refused before any spend ([`Reserved::Stopped`]: which line, where it stands, what is
//! left) and writes a `self.budget.stopped` row, once for each branch and
//! line; the owner is told once for the branch's stop, and once for the day's
//! however many branches run into it. The branch is kept as it is. A turn of a `"self"`-principal session
//! reserves its every model call this way (`turn/self_budget_step.rs`); the
//! per-loop caps (the pack writer's, consolidation's, the replay's) are
//! unchanged and their spend is not counted here twice: a loop that has its
//! own cap reserves here only what it spends outside a turn.
//!
//! **The account is the record.** One META record (`self.budget`) holds the
//! local day's settled spend, each branch's, and every open reservation. Each
//! reserve and each settle is one frame with its row, so a restart reads the
//! day back from the store. A reservation left open by a process that ended
//! is settled at its worst case, by the first use after the start (a frame
//! that writes a `self.budget.settled` row for each), never released: money
//! that may have been spent counts as spent. A settlement whose frame was not
//! written stays open at its worst case and is written by the next use, so it
//! takes room from no later day.
//!
//! **Off writes nothing.** With `[self] mode = "off"` every call returns
//! [`Reserved::Stopped`] with [`Line::Off`] and reads and writes nothing.
//! The kill switch and the mode stay [`super::gate`]'s: the budget is the
//! money, not the permission.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, PoisonError};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use theseus_kernel::{micros_to_usd, usd_to_micros, Micros};
use theseus_protocol::rsi::{SelfBranchSpend, SelfBudgetView, SelfMode};
use theseus_store::{kinds, NewRecord};

use crate::config::self_improve::SelfBudgetConfig;
use crate::fact::rsi_budget::{BudgetOver, BudgetReserved, BudgetSettled, BudgetStopped};
use crate::store::Store;

/// The account's META record.
pub const BUDGET_KEY: &str = "self.budget";

/// The line a refused reservation ran into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Line {
    /// The one branch's line.
    Branch,
    /// The local day's line.
    Day,
    /// `[self] mode = "off"`: nothing self-directed spends.
    Off,
}

impl Line {
    pub fn name(self) -> &'static str {
        match self {
            Line::Branch => "branch",
            Line::Day => "day",
            Line::Off => "off",
        }
    }
}

/// What a refused reservation says: the line, where it stands, and what is
/// left under it.
#[derive(Debug, Clone, PartialEq)]
pub struct Stopped {
    pub line: Line,
    /// Where it stopped, in dollars: `times` the line.
    pub line_usd: f64,
    /// `[kernel] spend_limit_hard_multiple`.
    pub times: u64,
    /// What the line's account holds, settled and reserved together.
    pub spent_usd: f64,
    /// What is left under the line (never negative).
    pub left_usd: f64,
    /// What the refused reservation asked for.
    pub asked_usd: f64,
}

impl std::fmt::Display for Stopped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.line {
            Line::Off => f.write_str(
                "self-improvement is off ([self] mode = \"off\"), so nothing self-directed spends",
            ),
            l => {
                // Past one time the line, the figure is the stop, not the line.
                match self.times {
                    1 => write!(
                        f,
                        "the self budget's {} line, ${:.2}, stops this",
                        l.name(),
                        self.line_usd
                    )?,
                    n => write!(
                        f,
                        "the self budget stops this at ${:.2}, {n} times its {} line",
                        self.line_usd,
                        l.name()
                    )?,
                }
                write!(
                    f,
                    ": ${:.2} is spent or reserved, ${:.2} is left, and the call asked for ${:.2}. \
                     The work is kept as it is; raising the line is the owner's.",
                    self.spent_usd, self.left_usd, self.asked_usd
                )
            }
        }
    }
}

/// A worst case held on the account until [`Budget::settle`].
#[derive(Debug)]
#[must_use = "a reservation is settled with Budget::settle"]
pub struct Reservation {
    id: String,
    branch: Option<String>,
    micros: Micros,
}

impl Reservation {
    /// What it holds, in dollars.
    pub fn usd(&self) -> f64 {
        micros_to_usd(self.micros)
    }
}

/// What [`Budget::reserve`] answers.
#[derive(Debug)]
pub enum Reserved {
    Granted(Reservation),
    Stopped(Stopped),
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Open {
    branch: Option<String>,
    kind: String,
    micros: Micros,
    at_ms: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct BranchAcct {
    /// Settled spend.
    spent: Micros,
    last_ms: u64,
    /// The highest multiple of the line the owner was told of.
    #[serde(default)]
    told: u64,
    /// The line this branch last stopped at (the row is written once for it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stopped: Option<String>,
}

/// The stored account.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct State {
    /// The local day `day_spent` is for.
    pub(super) day: String,
    /// The day's settled spend, every branch and every loop together.
    day_spent: Micros,
    /// The highest multiple of the day's line told today.
    #[serde(default)]
    day_told: u64,
    branches: BTreeMap<String, BranchAcct>,
    open: BTreeMap<String, Open>,
    /// The line a reservation with no branch last stopped at, and the day whose
    /// stop the owner was told of, whichever branch ran into it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stopped: Option<String>,
}

impl State {
    fn roll(&mut self, day: &str) {
        if self.day != day {
            self.day = day.to_string();
            self.day_spent = 0;
            self.day_told = 0;
        }
    }

    fn open_total(&self) -> Micros {
        self.open.values().map(|o| o.micros).sum()
    }

    fn branch_open(&self, branch: &str) -> Micros {
        self.open
            .values()
            .filter(|o| o.branch.as_deref() == Some(branch))
            .map(|o| o.micros)
            .sum()
    }

    fn branch_total(&self, branch: &str) -> Micros {
        self.branches.get(branch).map_or(0, |b| b.spent) + self.branch_open(branch)
    }

    /// The line `branch`, or a reservation with none, last stopped at.
    fn stopped_at(&mut self, branch: Option<&str>) -> &mut Option<String> {
        match branch {
            Some(b) => &mut self.branches.entry(b.to_string()).or_default().stopped,
            None => &mut self.stopped,
        }
    }

    fn record(&self) -> Result<NewRecord> {
        NewRecord::json(kinds::META, Some(BUDGET_KEY), self)
    }

    /// Settle every open reservation at its worst case (a restart's): the
    /// rows to write. A reservation of an earlier day counts to its branch
    /// and not to today.
    fn settle_all_open(&mut self, now_ms: u64) -> Vec<(Open, String)> {
        let open = std::mem::take(&mut self.open);
        let mut out = Vec::new();
        for (id, o) in open {
            if let Some(b) = &o.branch {
                let acct = self.branches.entry(b.clone()).or_default();
                acct.spent += o.micros;
                acct.last_ms = now_ms;
            }
            if day_of(o.at_ms) == self.day {
                self.day_spent += o.micros;
            }
            out.push((o, id));
        }
        out
    }
}

/// A line newly passed, and what was marked before it.
struct Passed {
    line: Line,
    limit: Micros,
    held: Micros,
    multiple: u64,
    was: u64,
}

/// What a change of the account says of its lines, for its frame: each line
/// passed, the owner's posts of them, and the records of both.
#[derive(Default)]
struct Told {
    over: Vec<Passed>,
    posts: Vec<theseus_kernel::Action>,
    rows: Vec<NewRecord>,
}

impl Told {
    /// The account's frame: the change's own row, what is told, the account.
    fn frame(&mut self, first: Result<NewRecord>, st: &State) -> Result<Vec<NewRecord>> {
        let mut rows = vec![first?];
        rows.append(&mut self.rows);
        rows.push(st.record()?);
        Ok(rows)
    }
}

/// The frame was not written: nothing was told.
fn unmark_over(st: &mut State, branch: Option<&str>, over: &[Passed]) {
    for p in over {
        match (p.line, branch.and_then(|b| st.branches.get_mut(b))) {
            (Line::Branch, Some(acct)) => acct.told = p.was,
            _ => st.day_told = p.was,
        }
    }
}

fn day_of(ms: u64) -> String {
    crate::judge::spend::local_day(ms)
}

/// The root of a task's tree, as [`Budget`] and the gate's own-tree rule
/// (`own_tree`) read it: a bounded walk up, through the ancestors that have
/// a session.
pub(super) fn root_in(store: &Store, mut rec: crate::task_graph::TaskRecord) -> String {
    use crate::task_graph as g;
    for _ in 0..16 {
        let Some(parent) = rec.parent.clone() else {
            break;
        };
        match g::get(store, &parent).ok().flatten() {
            Some(p) if p.session.is_some() => rec = p,
            _ => break,
        }
    }
    rec.id
}

/// A step that is over and whose settlement is to be written.
#[derive(Debug)]
struct Ended {
    id: String,
    branch: Option<String>,
    spent: Micros,
    /// The local day it ended on, which its spend is counted on.
    day: String,
}

#[derive(Default)]
struct Inner {
    loaded: bool,
    st: State,
    /// Settlements whose frame was not written: the next use writes them.
    unwritten: Vec<Ended>,
}

/// The self budget: its lines, and the account.
pub struct Budget {
    mode: SelfMode,
    branch_line: Micros,
    day_line: Micros,
    /// A line stops at this many times itself (`[kernel]
    /// spend_limit_hard_multiple`; 0 never); before that it only tells.
    times: u64,
    store: Store,
    inner: Mutex<Inner>,
    /// Each session's branch (`None`: not a self session), found once.
    sessions: Mutex<HashMap<String, Option<String>>>,
    /// The same for sessions with no task of their own, by their principal.
    principals: Mutex<HashMap<String, Option<String>>>,
    /// Where the owner is told of a stop (theseus-3i6d1); none in a test
    /// that builds the account alone.
    outbox: Option<std::sync::Arc<crate::outbox::Outbox>>,
}

impl Budget {
    /// The account tells the owner through `outbox` when a line first stops
    /// a branch or the day (rules D2 and D3).
    pub fn told_to(mut self, outbox: std::sync::Arc<crate::outbox::Outbox>) -> Self {
        self.outbox = Some(outbox);
        self
    }

    pub fn new(mode: SelfMode, cfg: &SelfBudgetConfig, store: Store) -> Self {
        Self {
            mode,
            branch_line: usd_to_micros(cfg.branch_usd),
            day_line: usd_to_micros(cfg.day_usd),
            times: theseus_kernel::default_hard_multiple(),
            store,
            inner: Mutex::new(Inner::default()),
            sessions: Mutex::new(HashMap::new()),
            principals: Mutex::new(HashMap::new()),
            outbox: None,
        }
    }

    /// Where a line stops: `times` it.
    pub fn stops_at(mut self, times: u64) -> Self {
        self.times = times;
        self
    }

    /// The day's stop, in dollars.
    pub fn day_stop_usd(&self) -> f64 {
        micros_to_usd(crate::rule_notice::stops_at(self.day_line, self.times))
    }

    /// The lines `st` has newly passed a multiple of, marked as told, with the
    /// row and the owner's post of each. One whose post cannot be made is not
    /// marked: the next step tells it.
    fn tell_over(&self, st: &mut State, branch: Option<&str>) -> Told {
        let mut told = Told::default();
        for p in self.mark_over(st, branch) {
            match self.stage_over(&p, branch, &st.day) {
                Ok((post, rows)) => {
                    told.posts.extend(post);
                    told.rows.extend(rows);
                    told.over.push(p);
                }
                Err(e) => {
                    tracing::warn!(line = p.line.name(), error = %format!("{e:#}"), "self budget: a line's notice was not made");
                    unmark_over(st, branch, &[p]);
                }
            }
        }
        told
    }

    /// The frame is written: the owner's posts go out.
    fn posted(&self, posts: &[theseus_kernel::Action]) {
        if let Some(o) = &self.outbox {
            posts.iter().for_each(|a| o.posted(a));
        }
    }

    /// A line passed, for the account's frame: its row, and the post that says
    /// the work goes on.
    fn stage_over(
        &self,
        p: &Passed,
        branch: Option<&str>,
        day: &str,
    ) -> Result<(Option<theseus_kernel::Action>, Vec<NewRecord>)> {
        let f = BudgetOver {
            branch: branch.filter(|_| p.line == Line::Branch),
            line: p.line.name(),
            line_usd: micros_to_usd(p.limit),
            spent_usd: micros_to_usd(p.held),
            multiple: p.multiple,
        };
        let mut rows = vec![crate::fact::row(&f, None, None)?];
        let Some(o) = &self.outbox else {
            return Ok((None, rows));
        };
        let (what, scope, key) = match (p.line, branch) {
            (Line::Branch, Some(b)) => (
                format!("Self-improvement build {b}"),
                b,
                "[self.budget] branch_usd",
            ),
            _ => (
                "Today's self-improvement".to_string(),
                day,
                "[self.budget] day_usd",
            ),
        };
        let over = crate::rule_notice::Over {
            what: &what,
            scope,
            key,
            line: p.limit,
            spent: p.held,
            stop: crate::rule_notice::stops_at(p.limit, self.times),
        };
        let text = crate::rule_notice::over_text(&over, p.was, p.multiple);
        let (post, records) = o.stage_line(text)?;
        rows.extend(records);
        Ok((Some(post), rows))
    }

    /// A first stop (theseus-3i6d1, D2 and D3), in one frame: its `row`, the
    /// owner's post, and the `account` that says it was told. A frame that was
    /// not written told nothing, and the next refusal tells it.
    fn stopped_frame(
        &self,
        scope: &str,
        (row, account): (NewRecord, NewRecord),
        stopped: &Stopped,
    ) -> Result<()> {
        let mut frame = vec![row, account];
        let Some(o) = &self.outbox else {
            self.store.append(&frame)?;
            return Ok(());
        };
        let rule = match stopped.line {
            Line::Branch => crate::rule_notice::Rule::D2,
            _ => crate::rule_notice::Rule::D3,
        };
        let staged = o.stage_rule(
            None,
            crate::rule_notice::Notice {
                rule,
                limit_usd: stopped.line_usd,
                spent_usd: stopped.spent_usd,
                or_held: true,
                next_usd: stopped.asked_usd,
                scope,
                name: scope,
                ..crate::rule_notice::Notice::default()
            },
        );
        let written = staged.and_then(|staged| {
            let post = staged.map(|(a, records)| {
                frame.extend(records);
                a
            });
            self.store.append(&frame)?;
            Ok(post)
        });
        match written {
            Ok(post) => {
                self.posted(post.as_slice());
                Ok(())
            }
            Err(e) => {
                o.rule_unsaid(rule, scope);
                Err(e)
            }
        }
    }

    /// Whether self steps may spend at all (`[self] mode`).
    pub fn on(&self) -> bool {
        self.mode == SelfMode::Act
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Read the account at the first use after the start, and settle what an
    /// earlier process left open, at its worst case.
    fn load(&self, inner: &mut Inner, now_ms: u64) -> Result<()> {
        if inner.loaded {
            return Ok(());
        }
        let mut st = self
            .store
            .get_meta::<State>(BUDGET_KEY)?
            .unwrap_or_default();
        st.roll(&day_of(now_ms));
        if !st.open.is_empty() {
            let settled = st.settle_all_open(now_ms);
            let mut records = Vec::with_capacity(settled.len() + 1);
            for (o, id) in &settled {
                let f = BudgetSettled {
                    reservation: id,
                    branch: o.branch.as_deref(),
                    kind: &o.kind,
                    spent_usd: micros_to_usd(o.micros),
                    released_usd: 0.0,
                    recovered: true,
                };
                records.push(crate::fact::row(&f, None, None)?);
            }
            records.push(st.record()?);
            self.store.append(&records)?;
        }
        inner.st = st;
        inner.loaded = true;
        Ok(())
    }

    /// Hold `worst_case_usd` for a self step of `kind` (`"turn"`,
    /// `"backlog"`, `"review"`, `"bench"`, `"exam"`, …) on the day and, when it
    /// is on a branch, on the branch. Refused, with nothing spent, when either
    /// line would pass.
    pub fn reserve(
        &self,
        kind: &str,
        branch: Option<&str>,
        worst_case_usd: f64,
    ) -> Result<Reserved> {
        let asked = usd_to_micros(worst_case_usd);
        if !self.on() {
            return Ok(self.off(asked));
        }
        let now = theseus_protocol::now_unix_ms();
        let mut g = self.lock();
        self.load(&mut g, now)?;
        g.st.roll(&day_of(now));
        self.write_ended(&mut g, now);
        let st = &mut g.st;
        // The branch's line first, then the day's. Each stops at `times` it.
        let branch_stop = crate::rule_notice::stops_at(self.branch_line, self.times);
        let day_stop = crate::rule_notice::stops_at(self.day_line, self.times);
        let line = branch
            .map(|b| (Line::Branch, branch_stop, st.branch_total(b)))
            .filter(|(_, stop, held)| held.saturating_add(asked) > *stop)
            .or_else(|| {
                let held = st.day_spent + st.open_total();
                (held.saturating_add(asked) > day_stop).then_some((Line::Day, day_stop, held))
            });
        if let Some((line, limit, held)) = line {
            let stopped = Stopped {
                line,
                line_usd: micros_to_usd(limit),
                times: self.times,
                spent_usd: micros_to_usd(held),
                left_usd: micros_to_usd(limit.saturating_sub(held)),
                asked_usd: micros_to_usd(asked),
            };
            let key = match line {
                Line::Day => format!("day:{}", st.day),
                _ => line.name().to_string(),
            };
            let seen = st.stopped_at(branch).clone();
            if seen.as_ref() != Some(&key) {
                let day_seen = st.stopped.clone();
                // The day has one stop, and every branch runs into the same one.
                let told = line == Line::Day && day_seen.as_ref() == Some(&key);
                *st.stopped_at(branch) = Some(key.clone());
                if line == Line::Day {
                    st.stopped = Some(key.clone());
                }
                let f = BudgetStopped {
                    branch,
                    line: line.name(),
                    line_usd: stopped.line_usd,
                    spent_usd: stopped.spent_usd,
                    asked_usd: stopped.asked_usd,
                    kind,
                };
                let scope = match (line, branch) {
                    (Line::Branch, Some(b)) => b.to_string(),
                    _ => key,
                };
                // Told once with the row, in its frame.
                let row = crate::fact::row(&f, None, None);
                let written = row
                    .and_then(|r| Ok((r, st.record()?)))
                    .and_then(|(r, account)| match told {
                        true => self.store.append(&[r, account]).map(|_| ()),
                        false => self.stopped_frame(&scope, (r, account), &stopped),
                    });
                if let Err(e) = written {
                    *st.stopped_at(branch) = seen;
                    st.stopped = day_seen;
                    return Err(e);
                }
            }
            return Ok(Reserved::Stopped(stopped));
        }
        let id = crate::new_id("sbr");
        st.open.insert(
            id.clone(),
            Open {
                branch: branch.map(str::to_string),
                kind: kind.to_string(),
                micros: asked,
                at_ms: now,
            },
        );
        let f = BudgetReserved {
            reservation: &id,
            branch,
            kind,
            reserved_usd: micros_to_usd(asked),
            day_usd: micros_to_usd(st.day_spent + st.open_total()),
        };
        // Each line passed, told at each multiple of it, in this frame.
        let mut told = self.tell_over(st, branch);
        let rows = told.frame(crate::fact::row(&f, None, None), st);
        if let Err(e) = rows.and_then(|r| self.store.append(&r)) {
            st.open.remove(&id);
            unmark_over(st, branch, &told.over);
            return Err(e);
        }
        self.posted(&told.posts);
        Ok(Reserved::Granted(Reservation {
            id,
            branch: branch.map(str::to_string),
            micros: asked,
        }))
    }

    /// The lines `st` has newly passed a multiple of, marked as told.
    fn mark_over(&self, st: &mut State, branch: Option<&str>) -> Vec<Passed> {
        let mut over = Vec::new();
        if let Some(b) = branch {
            let held = st.branch_total(b);
            let multiple = held.checked_div(self.branch_line).unwrap_or(0);
            let acct = st.branches.entry(b.to_string()).or_default();
            if multiple > acct.told {
                over.push(Passed {
                    line: Line::Branch,
                    limit: self.branch_line,
                    held,
                    multiple,
                    was: acct.told,
                });
                acct.told = multiple;
            }
        }
        let held = st.day_spent + st.open_total();
        let multiple = held.checked_div(self.day_line).unwrap_or(0);
        if multiple > st.day_told {
            over.push(Passed {
                line: Line::Day,
                limit: self.day_line,
                held,
                multiple,
                was: st.day_told,
            });
            st.day_told = multiple;
        }
        over
    }

    /// The mode off: nothing is granted, and nothing is written.
    fn off(&self, asked: Micros) -> Reserved {
        Reserved::Stopped(Stopped {
            line: Line::Off,
            line_usd: 0.0,
            times: self.times,
            spent_usd: 0.0,
            left_usd: 0.0,
            asked_usd: micros_to_usd(asked),
        })
    }

    /// Settle a reservation at what the step spent: the spend joins the day
    /// and the branch, and the rest of the hold is released. Spend past the
    /// hold counts in full (it was spent). A reservation a restart already
    /// settled changes nothing.
    pub fn settle(&self, r: Reservation, actual_usd: f64) -> Result<()> {
        if !self.on() {
            return Ok(());
        }
        let now = theseus_protocol::now_unix_ms();
        let mut g = self.lock();
        self.load(&mut g, now)?;
        g.st.roll(&day_of(now));
        self.write_ended(&mut g, now);
        let e = Ended {
            id: r.id,
            branch: r.branch,
            spent: usd_to_micros(actual_usd),
            day: day_of(now),
        };
        let written = self.settle_ended(&mut g.st, &e, now);
        if written.is_err() {
            g.unwritten.push(e);
        }
        written
    }

    /// Write the settlements whose own frame was not written. One that fails
    /// again waits for the next use, its hold still open.
    fn write_ended(&self, g: &mut Inner, now: u64) {
        for e in std::mem::take(&mut g.unwritten) {
            if let Err(why) = self.settle_ended(&mut g.st, &e, now) {
                tracing::warn!(reservation = %e.id, error = %format!("{why:#}"), "self budget: a settlement is still not written");
                g.unwritten.push(e);
            }
        }
    }

    /// Settle what a step spent, in one frame with its row. A frame that is not
    /// written leaves the hold open, at its worst case, which is the safe side.
    fn settle_ended(&self, st: &mut State, e: &Ended, now: u64) -> Result<()> {
        let Some(open) = st.open.remove(&e.id) else {
            return Ok(());
        };
        // One of an earlier day counts to its branch and not to today.
        let of_today = match e.day == st.day {
            true => e.spent,
            false => 0,
        };
        st.day_spent += of_today;
        if let Some(b) = &e.branch {
            let acct = st.branches.entry(b.clone()).or_default();
            acct.spent += e.spent;
            acct.last_ms = now;
        }
        let f = BudgetSettled {
            reservation: &e.id,
            branch: e.branch.as_deref(),
            kind: &open.kind,
            spent_usd: micros_to_usd(e.spent),
            released_usd: micros_to_usd(open.micros.saturating_sub(e.spent)),
            recovered: false,
        };
        // Spend past the hold, or a hold of yesterday's, may pass a line here.
        let mut told = self.tell_over(st, e.branch.as_deref());
        let rows = told.frame(crate::fact::row(&f, None, None), st);
        if let Err(why) = rows.and_then(|r| self.store.append(&r)) {
            unmark_over(st, e.branch.as_deref(), &told.over);
            st.open.insert(e.id.clone(), open);
            st.day_spent -= of_today;
            if let Some(acct) = e.branch.as_ref().and_then(|b| st.branches.get_mut(b)) {
                acct.spent -= e.spent;
            }
            return Err(why);
        }
        self.posted(&told.posts);
        Ok(())
    }

    /// The branch a session's spend counts to, when it is a `"self"` task's
    /// session: the root task of its tree (a subtask's spend is its branch's).
    /// Found once and kept; `None` for any other session.
    pub fn branch_of(&self, session_id: &str) -> Option<String> {
        if let Some(b) = self
            .sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(session_id)
        {
            return b.clone();
        }
        let found = self.find_branch(session_id);
        self.sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(session_id.to_string(), found.clone());
        found
    }

    /// The branch of a session with no task of its own, opened under the
    /// `"self"` principal (`principal` reads its execution's, once): the
    /// backlog starts an item this way (seam S3), so its spend counts to the
    /// item whose `session` it is, else to the session. `None` for any other
    /// principal. Found once and kept, as [`Budget::branch_of`] does.
    pub fn branch_of_principal(
        &self,
        session_id: &str,
        principal: impl FnOnce() -> String,
    ) -> Option<String> {
        if let Some(b) = self
            .principals
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(session_id)
        {
            return b.clone();
        }
        let found = (principal() == super::SELF_PRINCIPAL).then(|| {
            crate::task_graph::all(&self.store)
                .ok()
                .and_then(|all| {
                    all.into_iter().find(|t| {
                        t.session.as_deref() == Some(session_id)
                            && t.origin.principal == super::SELF_PRINCIPAL
                    })
                })
                .map_or_else(|| session_id.to_string(), |t| self.root_of(t))
        });
        self.principals
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(session_id.to_string(), found.clone());
        found
    }

    fn find_branch(&self, session_id: &str) -> Option<String> {
        use crate::task_graph as g;
        let rec = g::get(&self.store, &g::of_session(session_id))
            .ok()
            .flatten()?;
        if rec.origin.principal != super::SELF_PRINCIPAL {
            return None;
        }
        Some(self.root_of(rec))
    }

    /// The root of a task's tree: a bounded walk up, through the ancestors
    /// that have a session (a parent with none, as the backlog's, is a
    /// folder of branches, not a branch).
    fn root_of(&self, rec: crate::task_graph::TaskRecord) -> String {
        root_in(&self.store, rec)
    }

    /// The account as `self.log` and health show it: none while the mode is
    /// off. Reads the store once if nothing has used the budget since the
    /// start, and writes nothing (a reservation an earlier process left open
    /// counts as spent here, as the first use will settle it).
    pub fn view(&self) -> Option<SelfBudgetView> {
        if !self.on() {
            return None;
        }
        let now = theseus_protocol::now_unix_ms();
        let day = day_of(now);
        let kept = {
            let g = self.lock();
            g.loaded.then(|| g.st.clone())
        };
        let unread = kept.is_none();
        let mut st = kept.unwrap_or_else(|| {
            self.store
                .get_meta::<State>(BUDGET_KEY)
                .ok()
                .flatten()
                .unwrap_or_default()
        });
        st.roll(&day);
        if unread {
            // As `load` will count them: another day's are not today's.
            st.settle_all_open(now);
        }
        let mut branches: Vec<(u64, SelfBranchSpend)> = st
            .branches
            .iter()
            .map(|(name, a)| {
                let open = st.branch_open(name);
                (
                    a.last_ms,
                    SelfBranchSpend {
                        branch: name.clone(),
                        spent_usd: micros_to_usd(a.spent + open),
                        open_usd: micros_to_usd(open),
                        stopped: a.stopped.is_some(),
                    },
                )
            })
            .collect();
        branches.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.branch.cmp(&b.1.branch)));
        Some(SelfBudgetView {
            day,
            day_spent_usd: micros_to_usd(st.day_spent + st.open_total()),
            day_line_usd: micros_to_usd(self.day_line),
            branch_line_usd: micros_to_usd(self.branch_line),
            branches: branches.into_iter().map(|(_, b)| b).collect(),
        })
    }
}
