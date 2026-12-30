//! Routines in the core (theseus-pvm5c; the horizon report's §5.1, §5.4):
//! recurring work done right. A routine is a conversation's execution of its own
//! with one pending wake (`purpose: Routine`, `run: Task`) and a record, the
//! META key `routine:<session id>` (`RoutineSpec`). Each occurrence that fires
//! opens a fresh task under the routine's execution, so a run's context never
//! grows with the runs before it; its cost is the routine's month, its limit,
//! and each run carves its own budget from what the month has left.
//!
//! - **Shared by the owner's verbs and the model's tool** (`create`): nothing
//!   here needs the `Core`, only the kernel, the store and the outbox, so the
//!   tool the harness runs behind a card (`routine_tool.rs`) and the RPC
//!   (`rpc/routines.rs`) make a routine the same way.
//! - **The firing decision** (`plan`): the kernel (`Kernel::fire_routines`) gives
//!   what the wake and the budget say; this decides, in order: after downtime,
//!   `catch_up` (one run saying how many were missed, or none); a run still going
//!   (`overlap`: a routine never runs twice at once); the month's money (`budget`:
//!   skipped, said once a month); else the run, its brief headed with the run's
//!   number, its due time, when it started, what was missed and what the last run
//!   reported. The kernel applies it in one frame.
//! - **The month** is the routine execution's limit; the 1st of the local month
//!   starts it again at the first run of the month (`budget.reset { why: "month" }`).
//! - **`Book`** holds the records in memory (one META prefix scan, the first
//!   time something needs them), so the commitments block of a turn reads memory.

pub mod grant;
pub mod watch;

use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use anyhow::{bail, Result};
use serde_json::json;
use theseus_kernel::cron::{describe, hm, hms_tenths, local, month_key, parse_schedule, when};
use theseus_kernel::TimeZone;
use theseus_kernel::{
    micros_to_usd, usd_to_micros, ExecState, Execution, Kernel, NewWake, Post, Purpose, RetryClass,
    RoutineDue, RoutinePlan, RunPlan, SessionKind, TaskRun, WakeRun,
};
use theseus_protocol::routines::{
    Carry, CatchUp, RoutineBlocked, RoutineInfo, RoutineSpec, RoutineStop, RunMark, RunRow, Speak,
    WrittenRun, BLOCKED_PREFIX, KEY_PREFIX, NOTHING_NEW, RUN_PREFIX,
};
use theseus_protocol::LedgerKind;
use theseus_store::{kinds, NewRecord, Store as _};

use crate::config::RoutinesConfig;
use crate::node::{Node, Origin};
use crate::outbox::{Outbox, NONCE_KEY};
use crate::session::{SessionRecord, TaskOf};
use crate::store::Store;

/// A title is a line, and a brief is not a document.
const MAX_TITLE: usize = 120;
const MAX_BRIEF: usize = 8_000;

/// The most of the last run's report a run is given (theseus-97b8c). It is
/// there so run N reports the change, not so it reads a transcript: a report
/// longer than this is carried head and tail with the middle left out.
const MAX_CARRY: usize = 2_000;

/// The live routines by session id.
type Specs = BTreeMap<String, Arc<RoutineSpec>>;

/// The routines in memory, and the defaults a new one takes.
#[derive(Debug, Default)]
pub struct Book {
    pub cfg: RoutinesConfig,
    specs: RwLock<Option<Arc<Specs>>>,
    writes: std::sync::Mutex<()>,
    warmed: std::sync::atomic::AtomicBool,
    /// Each routine's grant by its session id, read from its wake once and
    /// kept (`grant_for`); a change to the routine drops its entry.
    grants: RwLock<BTreeMap<String, Arc<grant::Grant>>>,
    /// The runs not yet settled (`watch.rs`), by their task session.
    pub(crate) open: std::sync::Mutex<BTreeMap<String, String>>,
    /// Questions a run asked outside its grant that passed the run's deadline,
    /// for the tick to end their runs blocked (`rpc/routines_watch.rs`).
    pub(crate) blocked: std::sync::Mutex<Vec<theseus_kernel::Action>>,
    /// The open set was seeded from the last runs after the start.
    pub(crate) seeded: std::sync::atomic::AtomicBool,
}

impl Book {
    pub fn new(cfg: &RoutinesConfig) -> Self {
        Self {
            cfg: cfg.clone(),
            ..Default::default()
        }
    }

    /// Read the records now (the harness's first tick; or the first reader).
    pub fn load(&self, store: &Store) -> Result<Arc<Specs>> {
        if let Some(b) = self.held() {
            return Ok(b);
        }
        theseus_store::blocking(|| {
            let _w = self.writes.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(b) = self.held() {
                return Ok(b);
            }
            let mut all = BTreeMap::new();
            for r in store.inner().latest_with_prefix(kinds::META, KEY_PREFIX)? {
                match r.decode::<RoutineSpec>() {
                    Ok(s) if s.deleted_ms.is_none() => {
                        all.insert(s.session_id.clone(), Arc::new(s));
                    }
                    Ok(_) => {}
                    Err(_) => {
                        tracing::warn!(key = ?r.key, "a routine's record does not read: left out")
                    }
                }
            }
            let all = Arc::new(all);
            *self.specs.write().unwrap_or_else(|e| e.into_inner()) = Some(all.clone());
            Ok(all)
        })
    }

    /// Read the records, once, on the driver's first tick after serving.
    pub fn warm_once(&self, store: &Store) {
        if !self.warmed.swap(true, std::sync::atomic::Ordering::Relaxed) {
            if let Err(e) = self.load(store) {
                tracing::warn!(error = %format!("{e:#}"), "the routines' records cannot be read");
            }
        }
    }

    /// The snapshot if it is loaded; a turn's reads use this and never load.
    pub fn held(&self) -> Option<Arc<Specs>> {
        self.specs.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The grant of the routine a task is the run of (theseus-52tut), or none:
    /// the book not loaded yet, a task whose parent is not a routine (a task a
    /// run starts has the run as its parent), or a routine with no grant. One
    /// map lookup; the first call of a routine's run reads its wake.
    pub fn grant_for(
        &self,
        kernel: &Kernel,
        _store: &Store,
        task: &TaskOf,
    ) -> Option<Arc<grant::Grant>> {
        let specs = self.held()?;
        let spec = specs.get(&task.parent_session)?;
        if spec.execution_id != task.parent_execution {
            return None;
        }
        let cached = self
            .grants
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(&spec.session_id)
            .cloned();
        let g = match cached {
            Some(g) => g,
            None => {
                let tools = kernel
                    .execution(&spec.execution_id)
                    .ok()
                    .flatten()
                    .and_then(|e| written_grant(&e))
                    .unwrap_or_default();
                let g = Arc::new(grant::Grant::of(&tools));
                self.grants
                    .write()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(spec.session_id.clone(), g.clone());
                g
            }
        };
        (!g.is_empty()).then_some(g)
    }

    /// Keep `spec` after its record was written (a deleted one leaves).
    pub fn set(&self, spec: &RoutineSpec) {
        self.grants
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&spec.session_id);
        let _w = self.writes.lock().unwrap_or_else(|e| e.into_inner());
        let mut g = self.specs.write().unwrap_or_else(|e| e.into_inner());
        let Some(all) = g.as_ref() else {
            return;
        };
        let mut next = (**all).clone();
        match spec.deleted_ms {
            Some(_) => next.remove(&spec.session_id),
            None => next.insert(spec.session_id.clone(), Arc::new(spec.clone())),
        };
        *g = Some(Arc::new(next));
    }

    /// Every live routine, oldest first.
    pub fn all(&self, store: &Store) -> Result<Vec<Arc<RoutineSpec>>> {
        let mut v: Vec<Arc<RoutineSpec>> = self.load(store)?.values().cloned().collect();
        v.sort_by(|a, b| (a.created_ms, &a.session_id).cmp(&(b.created_ms, &b.session_id)));
        Ok(v)
    }

    /// The routine `name` names: its session id, or the end of it (four
    /// characters at least), or its title (whole or a part of it, any case),
    /// when exactly one matches.
    pub fn find(&self, store: &Store, name: &str) -> Result<Arc<RoutineSpec>, String> {
        let all = self.all(store).map_err(|e| format!("{e:#}"))?;
        let n = name.trim().trim_start_matches('…');
        let by_id: Vec<&Arc<RoutineSpec>> = all
            .iter()
            .filter(|s| n.len() >= 4 && (s.session_id == n || s.session_id.ends_with(n)))
            .collect();
        let lower = n.to_lowercase();
        let by_title: Vec<&Arc<RoutineSpec>> = all
            .iter()
            .filter(|s| !lower.is_empty() && s.title.to_lowercase().contains(&lower))
            .collect();
        let hits = if by_id.is_empty() { by_title } else { by_id };
        match hits[..] {
            [one] => Ok(one.clone()),
            [] if n.len() < 4 => Err(format!(
                "`{name}` names no routine: give at least four characters of its id, or its title"
            )),
            [] => Err(format!("no routine is named `{name}`")),
            _ => Err(format!(
                "`{name}` names {} routines: give more of its id or title",
                hits.len()
            )),
        }
    }

    pub fn by_execution(&self, store: &Store, execution_id: &str) -> Option<Arc<RoutineSpec>> {
        self.load(store)
            .ok()?
            .values()
            .find(|s| s.execution_id == execution_id)
            .cloned()
    }

    /// The routines a conversation made, from memory alone (a turn's
    /// commitments block): none while the book is not loaded.
    pub fn made_in(&self, session_id: &str) -> Vec<Arc<RoutineSpec>> {
        let Some(all) = self.held() else {
            return vec![];
        };
        let mut v: Vec<Arc<RoutineSpec>> = all
            .values()
            .filter(|s| s.created_in.as_deref() == Some(session_id))
            .cloned()
            .collect();
        v.sort_by_key(|s| s.created_ms);
        v
    }
}

/// The routine whose conversation `session` is, deleted or not, by its own record.
pub(crate) fn spec_of(store: &Store, session: &str) -> Option<RoutineSpec> {
    store.get_meta(&format!("{KEY_PREFIX}{session}")).ok()?
}

/// How people name a routine: the last six characters of its id.
pub fn short(id: &str) -> String {
    crate::task::short(id)
}

/// The grant as written, from the routine's wake (its `TaskRun.tools`).
pub fn written_grant(e: &Execution) -> Option<Vec<String>> {
    e.wakes.iter().find_map(|w| match (&w.purpose, &w.run) {
        (Purpose::Routine, WakeRun::Task(t)) => Some(t.tools.clone()),
        _ => None,
    })
}

pub fn spec_record(spec: &RoutineSpec) -> Result<NewRecord> {
    NewRecord::json(
        kinds::META,
        Some(&format!("{KEY_PREFIX}{}", spec.session_id)),
        spec,
    )
}

/// A `routine.changed` row, for the frame that writes the record.
pub fn changed_row(spec: &RoutineSpec, what: &str, by: &str) -> Result<NewRecord> {
    let row = crate::ledger::LedgerRow::new(
        LedgerKind::RoutineChanged,
        Some(&spec.session_id),
        None,
        json!({"execution_id": spec.execution_id, "wake_id": spec.wake_id, "what": what,
               "by": by, "title": spec.title, "schedule": spec.schedule,
               "run_usd": micros_to_usd(spec.run_micros),
               "month_usd": micros_to_usd(spec.month_micros)}),
    );
    NewRecord::json(kinds::LEDGER, None, &row)
}

/// The first line of a text, clipped.
pub fn first_line(text: &str) -> String {
    let l = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    crate::scrub::safe::head_marked(l, 160)
}

/// What the owner or the model asks for.
#[derive(Debug, Clone, Default)]
pub struct NewRoutine {
    pub title: String,
    pub schedule: String,
    pub brief: String,
    pub budget_usd: Option<f64>,
    pub month_usd: Option<f64>,
    pub deliver_to: Option<String>,
    pub catch_up: Option<String>,
    pub speak: Option<String>,
    /// The first occurrence is the first at or after this time, as a person
    /// writes one (`mon 9:00`, `in 2h`).
    pub start: Option<String>,
    /// Where the series ends: `after N runs`, or a time.
    pub stop: Option<String>,
    /// What each run is given of the run before it.
    pub carry: Option<String>,
    /// The tools its runs use without asking (`grant::check` has read them).
    pub grant: Vec<String>,
}

/// Read a stop: `after 3 runs` (or `3 runs`), else a time as `parse_when`
/// reads one. Nothing else: a condition to check on a timer is a `watch`
/// (`watch_tool.rs`), which already evaluates one with no model.
pub fn parse_stop(
    text: &str,
    now_ms: u64,
    zone: &TimeZone,
    max_ahead_ms: u64,
) -> Result<RoutineStop, String> {
    let lower = text.trim().to_ascii_lowercase();
    let body = lower.strip_prefix("after ").unwrap_or(&lower).trim();
    let count = body
        .strip_suffix("runs")
        .or_else(|| body.strip_suffix("run"))
        .unwrap_or(body)
        .trim();
    if let Ok(n) = count.parse::<u32>() {
        if n == 0 {
            return Err("a stop of `after N runs` needs at least one run".into());
        }
        return Ok(RoutineStop {
            text: format!("after {n} run{}", if n == 1 { "" } else { "s" }),
            after_runs: Some(n),
            at_ms: None,
        });
    }
    let at_ms = crate::wake_when::parse_when(text.trim(), now_ms, zone, max_ahead_ms)?;
    Ok(RoutineStop {
        text: local(zone, at_ms, "%Y-%m-%d %H:%M"),
        after_runs: None,
        at_ms: Some(at_ms),
    })
}

/// Whether a stop has been used up: its runs are done, or its time has come.
pub fn stop_spent(stop: &RoutineStop, runs: u32, now_ms: u64) -> bool {
    stop.spent_after(runs) || stop.at_ms.is_some_and(|t| now_ms >= t)
}

/// Where a request's series begins and ends (theseus-97b8c), read and checked
/// once so the owner's verb, the model's tool and the card all say the same.
#[derive(Debug, Clone, Default)]
pub struct Bounds {
    /// The start: the first occurrence is the first at or after it.
    pub start_ms: Option<u64>,
    pub stop: Option<RoutineStop>,
}

/// The start a request asks for, before its schedule is read: the schedule is
/// then read from there rather than from now.
pub fn start_of(
    n: &NewRoutine,
    zone: &TimeZone,
    now_ms: u64,
    max_ahead_ms: u64,
) -> Result<Option<u64>, String> {
    match n.start.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => Ok(Some(crate::wake_when::parse_when(
            s,
            now_ms,
            zone,
            max_ahead_ms,
        )?)),
        None => Ok(None),
    }
}

/// The stop a request asks for, once its first occurrence is known: a stop
/// that comes before it would run nothing, and says so.
pub fn stop_of(
    n: &NewRoutine,
    zone: &TimeZone,
    now_ms: u64,
    max_ahead_ms: u64,
    first_ms: u64,
) -> Result<Option<RoutineStop>, String> {
    let Some(text) = n.stop.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let stop = parse_stop(text, now_ms, zone, max_ahead_ms)?;
    if stop.at_ms.is_some_and(|at| at < first_ms) {
        return Err(format!(
            "the stop ({}) comes before the first run ({}): nothing would run",
            stop.text,
            when(zone, first_ms)
        ));
    }
    Ok(Some(stop))
}

/// The stop as the card and the lists word it.
fn stop_words(stop: Option<&RoutineStop>) -> String {
    match stop {
        Some(s) => s.words(),
        None => "it runs until it is paused".to_string(),
    }
}

/// A request read and checked, nothing written: what the card says.
#[derive(Debug, Clone)]
pub struct Prepared {
    pub spec: RoutineSpec,
    pub repeat: theseus_kernel::Repeat,
    pub first_ms: u64,
    /// The next occurrences, for the card.
    pub next: Vec<u64>,
    /// The grant, checked, as the wake will carry it.
    pub grant: Vec<String>,
    /// The series' `until`, when the stop is a time: the wake carries it.
    pub until_ms: Option<u64>,
}

/// A dollar figure a person may name: finite and above zero.
pub fn usd_ok(usd: f64) -> bool {
    usd.is_finite() && usd > 0.0
}

/// A routine's own run and month figures: above 0, a run within the month, and within the
/// config's ceilings (5 and 50 until the owner sets others). The `default_*` keys are what a
/// routine that names none gets, not caps, so a figure above a ceiling is refused (never clamped),
/// naming the key (theseus-tclcj).
pub fn check_budgets(cfg: &RoutinesConfig, run_usd: f64, month_usd: f64) -> Result<(), String> {
    if !(usd_ok(run_usd) && usd_ok(month_usd)) || run_usd > month_usd {
        return Err(format!(
            "a run's budget (${run_usd}) must be above 0 and no more than the month's (${month_usd})"
        ));
    }
    for (what, usd, key, ceiling) in [
        ("a run's budget", run_usd, "max_run_usd", cfg.max_run_usd),
        (
            "a month's budget",
            month_usd,
            "max_month_usd",
            cfg.max_month_usd,
        ),
    ] {
        if usd > ceiling {
            return Err(format!(
                "{what} (${usd}) is above the ${ceiling} that `[routines] {key}` allows a routine"
            ));
        }
    }
    Ok(())
}

fn dollars(usd: f64) -> String {
    if (usd - usd.round()).abs() < 0.005 {
        format!("${}", usd.round() as i64)
    } else {
        format!("${usd:.2}")
    }
}

/// A routine's own figures, and how many times each a run and a month stop at.
#[derive(Debug, Clone, Copy)]
pub struct Money {
    pub run_usd: f64,
    pub month_usd: f64,
    /// 1: at the figures themselves; 0: never ([`stop_times`]).
    pub times: u64,
}

/// How many times its own figures a routine may spend: the hard multiple under
/// a limit that notifies, else once.
pub fn stop_times(c: &theseus_kernel::KernelConfig) -> u64 {
    match c.spend_limit_notify {
        true => c.spend_hard_multiple,
        false => 1,
    }
}

/// The routine's own budget as a card spells it: figures the routine carries
/// (the model's, else the defaults), bounded only by `[routines] max_run_usd`
/// and `max_month_usd`, so never read as a system cap. Where they only tell,
/// the card says so, and where the spending stops: that is what a yes allows.
pub(crate) fn budget_words(m: Money) -> String {
    let own = "its own budget, not a system cap:";
    let (run, month) = (dollars(m.run_usd), dollars(m.month_usd));
    match m.times {
        1 => format!("{own} up to {run} a run, {month} a month"),
        0 => {
            format!("{own} you are told past {run} a run or {month} a month, and neither stops it")
        }
        n => format!(
            "{own} you are told past {run} a run or {month} a month, and it stops at {} and {}",
            dollars(m.run_usd * n as f64),
            dollars(m.month_usd * n as f64)
        ),
    }
}

impl Prepared {
    /// The card from its parts, before a routine is prepared (the tool's plan).
    pub fn words(
        n: &NewRoutine,
        repeat: &theseus_kernel::Repeat,
        next: &[u64],
        money: Money,
        zone: &TimeZone,
        bounds: &Bounds,
    ) -> String {
        let speak = Speak::parse(n.speak.as_deref().unwrap_or("")).unwrap_or_default();
        let to = n.deliver_to.as_deref().unwrap_or("dm");
        card_text(
            &CardParts {
                title: n.title.trim(),
                described: &describe(repeat, zone),
                start_ms: bounds.start_ms,
                next,
                stop: bounds.stop.as_ref(),
                money,
                delivery: &deliver_words(to, speak),
                trust: &trust_words(&n.grant),
            },
            zone,
        )
    }

    /// `Create routine "Morning digest": weekdays at 08:00 (next: Fri 08:00,
    /// Mon 08:00, Tue 08:00) · its own budget, not a system cap: you are told past $0.50 a run or
    /// $10 a month, and it stops at $2.50 and $50 · posts to your DM`
    pub fn card(&self, zone: &TimeZone, times: u64) -> String {
        let s = &self.spec;
        card_text(
            &CardParts {
                title: &s.title,
                described: &describe(&self.repeat, zone),
                start_ms: s.start_ms,
                next: &self.next,
                stop: s.stop.as_ref(),
                money: Money {
                    run_usd: micros_to_usd(s.run_micros),
                    month_usd: micros_to_usd(s.month_micros),
                    times,
                },
                delivery: &deliver_words(&s.deliver_to, s.speak),
                trust: &trust_words(&self.grant),
            },
            zone,
        )
    }
}

/// The creation card's one sentence. `Prepared::words` (what the owner sees,
/// from the tool's plan) and `Prepared::card` (the prepared routine's) both
/// build it here, so they cannot drift.
struct CardParts<'a> {
    title: &'a str,
    described: &'a str,
    start_ms: Option<u64>,
    next: &'a [u64],
    stop: Option<&'a RoutineStop>,
    money: Money,
    delivery: &'a str,
    trust: &'a str,
}

fn card_text(c: &CardParts<'_>, zone: &TimeZone) -> String {
    let next: Vec<String> = c.next.iter().map(|m| when(zone, *m)).collect();
    format!(
        "Create routine \"{}\": {}{} (next: {}) · {} · {} · {} · {}",
        c.title,
        at_words(c.described),
        c.start_ms
            .map_or(String::new(), |m| format!(" from {}", when(zone, m))),
        next.join(", "),
        stop_words(c.stop),
        budget_words(c.money),
        c.delivery,
        c.trust,
    )
}

/// What a run may do unasked, for the creation card: the grant, or the
/// plain rule. A call outside the grant asks, and with nobody there the run
/// ends blocked, naming it (theseus-52tut).
pub fn trust_words(grant: &[String]) -> String {
    if grant.is_empty() {
        "each run asks before it uses a tool, as any task does".to_string()
    } else {
        format!(
            "runs use without asking: {} · any other tool asks, and a run nobody answers ends \
             blocked, naming it",
            grant.join(", ")
        )
    }
}

/// `weekdays 08:00` as `weekdays at 08:00`.
fn at_words(series: &str) -> String {
    match series.rsplit_once(' ') {
        Some((a, clock)) if clock.contains(':') && !a.starts_with("every") => {
            format!("{a} at {clock}")
        }
        _ => series.to_string(),
    }
}

fn deliver_words(to: &str, speak: Speak) -> String {
    let base = match to {
        "dm" => "posts to your DM".to_string(),
        "none" => "posts nowhere, it only logs".to_string(),
        other => format!("posts to {other}"),
    };
    match speak {
        Speak::Always => base,
        Speak::WhenNotable => format!("{base} only when there is something new"),
    }
}

/// The first `n` occurrences of a read schedule, for the card: fewer when the
/// series ends (a stop that is a time) before there are `n` of them.
pub fn occurrences(parsed: &theseus_kernel::cron::Parsed, zone: &TimeZone, n: usize) -> Vec<u64> {
    let mut out = vec![parsed.first_ms];
    while out.len() < n {
        match parsed
            .repeat
            .next_after(zone, *out.last().unwrap_or(&parsed.first_ms))
        {
            Some(t) => out.push(t),
            None => break,
        }
    }
    out
}

/// A schedule's shortest gap over its next few occurrences, which
/// `catch_up: auto` reads; its nominal span when it has only one.
fn period_of(parsed: &theseus_kernel::cron::Parsed, zone: &TimeZone) -> u64 {
    let mut gap = u64::MAX;
    let mut prev = parsed.first_ms;
    for _ in 0..8 {
        let Some(next) = parsed.repeat.next_after(zone, prev) else {
            break;
        };
        gap = gap.min(next - prev);
        prev = next;
    }
    match gap {
        u64::MAX => parsed.repeat.every.nominal_ms(),
        g => g,
    }
}

/// Read and check a request. `by` and `created_in` go in the record.
pub fn prepare(
    kernel: &Kernel,
    cfg: &RoutinesConfig,
    n: &NewRoutine,
    by: &str,
    created_in: Option<&str>,
) -> Result<Prepared, String> {
    let title = n.title.trim();
    if title.is_empty() || title.chars().count() > MAX_TITLE || title.contains('\n') {
        return Err(format!(
            "a routine's title is one line of at most {MAX_TITLE} characters"
        ));
    }
    let brief = n.brief.trim();
    if brief.is_empty() {
        return Err("a routine needs a brief: say what each run does".into());
    }
    if brief.chars().count() > MAX_BRIEF {
        return Err(format!("the brief is over {MAX_BRIEF} characters"));
    }
    let kc = kernel.config();
    let now = kernel.now_ms();
    // The start moves the first occurrence, so the series is read from there
    // rather than from now; a stop that is a time becomes the series' own
    // `until`, which the kernel already ends a series at (theseus-97b8c).
    let ahead = kc.wakes.max_ahead_ms;
    let start_ms = start_of(n, &kc.zone, now, ahead)?;
    let mut parsed = parse_schedule(
        &n.schedule,
        &kc.zone,
        start_ms.unwrap_or(now),
        kc.min_repeat_ms,
    )?;
    let stop = stop_of(n, &kc.zone, now, ahead, parsed.first_ms)?;
    parsed.repeat.until_ms = stop.as_ref().and_then(|s| s.at_ms);
    let carry = match &n.carry {
        Some(c) => Carry::parse(c).ok_or("carry is last_report or none")?,
        None => Carry::LastReport,
    };
    let run_usd = n.budget_usd.unwrap_or(cfg.default_run_usd);
    let month_usd = n.month_usd.unwrap_or(cfg.default_month_usd);
    check_budgets(cfg, run_usd, month_usd)?;
    let catch_up = match &n.catch_up {
        Some(c) => CatchUp::parse(c).ok_or("catch_up is auto, one, or none")?,
        None => CatchUp::Auto,
    };
    let speak = match &n.speak {
        Some(s) => Speak::parse(s).ok_or("speak is always or when_notable")?,
        None => Speak::Always,
    };
    let deliver_to = match n.deliver_to.as_deref().map(str::trim) {
        None | Some("") | Some("dm") => "dm".to_string(),
        Some("none") => "none".to_string(),
        Some(p) if p.starts_with("discord:") => p.to_string(),
        Some(p) => {
            return Err(format!(
                "deliver_to is `dm`, `none`, or a place such as `discord:channel:<id>`, not `{p}`"
            ))
        }
    };
    let next = occurrences(&parsed, &kc.zone, 3);
    let spec = RoutineSpec {
        title: title.to_string(),
        schedule: n.schedule.trim().to_string(),
        brief: brief.to_string(),
        run_micros: usd_to_micros(run_usd),
        month_micros: usd_to_micros(month_usd),
        catch_up,
        speak,
        carry,
        start_ms,
        stop,
        deliver_to,
        period_ms: period_of(&parsed, &kc.zone),
        created_ms: now,
        created_by: by.to_string(),
        created_in: created_in.map(str::to_string),
        month: month_key(&kc.zone, now),
        ..Default::default()
    };
    Ok(Prepared {
        spec,
        first_ms: parsed.first_ms,
        until_ms: parsed.repeat.until_ms,
        repeat: parsed.repeat,
        next,
        grant: n.grant.clone(),
    })
}

/// Make the routine: its conversation (a session and an execution whose limit
/// is the month), then its wake and its record in one frame.
pub fn create(
    kernel: &Kernel,
    store: &Store,
    book: &Book,
    p: Prepared,
    by: &str,
) -> Result<RoutineSpec> {
    create_with(kernel, store, book, p, by, |_| Ok(vec![]))
}

/// [`create`], with what `with` adds to the frame that sets its wake: what must not be there without it, nor it without
/// that (a project and its weekly review, issue 157).
pub fn create_with(
    kernel: &Kernel,
    store: &Store,
    book: &Book,
    p: Prepared,
    by: &str,
    with: impl FnOnce(&RoutineSpec) -> Result<Vec<NewRecord>>,
) -> Result<RoutineSpec> {
    let live = book.all(store)?.len();
    if live >= book.cfg.max_routines {
        bail!(
            "the daemon already holds {live} routines, the most it may ({}): delete one first",
            book.cfg.max_routines
        );
    }
    let mut spec = p.spec;
    let mut rec = SessionRecord::new(
        SessionKind::Conversation,
        Some(format!("Routine: {}", spec.title)),
    );
    let authority = theseus_kernel::Authority {
        principal: crate::turn::OPERATOR.to_string(),
        ..Default::default()
    };
    let exec = kernel.frame(&[], |k| {
        let exec = k.open_execution(
            &rec.session_id,
            rec.kind,
            authority,
            Some(spec.month_micros),
            None,
        )?;
        rec.execution_id = Some(exec.id.clone());
        let opened = crate::ledger::LedgerRow::new(
            LedgerKind::SessionOpened,
            Some(&rec.session_id),
            None,
            json!({"execution_id": exec.id, "routine": true}),
        );
        k.stage(&[
            NewRecord::json(kinds::SESSION, Some(&rec.session_id), &rec)?,
            NewRecord::json(kinds::LEDGER, None, &opened)?,
        ])?;
        Ok(exec)
    })?;
    spec.session_id = rec.session_id;
    spec.execution_id = exec.id.clone();
    spec.wake_id = theseus_kernel::wake_id(&crate::new_id("act"));
    let row = changed_row(&spec, "created", by)?;
    let new = NewWake {
        due_at_ms: p.first_ms,
        note: spec.title.clone(),
        target: None,
        repeat: Some(p.repeat),
        purpose: Purpose::Routine,
        run: WakeRun::Task(TaskRun {
            brief: spec.brief.clone(),
            limit_micros: spec.run_micros,
            tools: p.grant,
        }),
    };
    let mut records = vec![spec_record(&spec)?, row];
    records.extend(with(&spec)?);
    kernel.create_wake_with(&exec.id, Some(spec.wake_id.clone()), new, by, records)?;
    book.set(&spec);
    Ok(spec)
}

/// What a firing reads and writes beside the kernel.
pub struct Env<'a> {
    pub kernel: &'a Kernel,
    pub store: &'a Store,
    pub outbox: &'a Outbox,
    /// Where a run's report and the month's notice go.
    pub target: Option<String>,
}

fn run_state(e: &Execution) -> &'static str {
    match e.state {
        ExecState::Complete => "complete",
        ExecState::Failed => "failed",
        ExecState::Cancelled => "cancelled",
        ExecState::Queued => "queued",
        _ => "running",
    }
}

/// One run, as `routine.runs` and the list show it.
pub fn run_row(env: &Env<'_>, execution_id: &str) -> Result<Option<RunRow>> {
    let Some(e) = env.kernel.execution(execution_id)? else {
        return Ok(None);
    };
    let zone = &env.kernel.config().zone;
    let mark: Option<RunMark> = env
        .store
        .get_meta(&format!("{RUN_PREFIX}{}", e.session_id))?;
    let blocked: Option<RoutineBlocked> = env
        .store
        .get_meta(&format!("{BLOCKED_PREFIX}{}", e.session_id))?;
    let report = if let Some(b) = &blocked {
        Some(format!("blocked: {} {}", b.tool, b.reason))
    } else if e.state.is_terminal() {
        match crate::task::load_report(env.store, env.kernel, &e.id)? {
            Some(r) if r.outcome == "complete" => r.text.as_deref().map(first_line),
            Some(r) => Some(format!(
                "{}: {}",
                r.outcome,
                r.reason.as_deref().unwrap_or("no reason given")
            )),
            None => None,
        }
    } else {
        None
    };
    let end = if e.state.is_terminal() {
        e.updated_at_ms
    } else {
        env.kernel.now_ms()
    };
    Ok(Some(RunRow {
        task: e.session_id.clone(),
        short: crate::task::short(&e.session_id),
        run: mark.map_or(0, |m| m.run),
        state: match &blocked {
            Some(_) => "blocked".to_string(),
            None => run_state(&e).to_string(),
        },
        started_ms: e.created_at_ms,
        started_local: local(zone, e.created_at_ms, "%Y-%m-%d %H:%M:%S"),
        duration_ms: end.saturating_sub(e.created_at_ms),
        cost_usd: micros_to_usd(e.budget.spent_micros),
        report,
        blocked,
    }))
}

/// A routine as the verbs show it.
pub fn info_of(env: &Env<'_>, spec: &RoutineSpec) -> Result<RoutineInfo> {
    let kc = env.kernel.config();
    let e = env.kernel.execution(&spec.execution_id)?;
    let wake = e
        .as_ref()
        .and_then(|e| e.wakes.iter().find(|w| w.purpose == Purpose::Routine));
    let spent = match (&e, spec.month == month_key(&kc.zone, env.kernel.now_ms())) {
        (Some(e), true) => e.budget.spent_micros,
        _ => 0,
    };
    let running = match &spec.last_task {
        Some(t) => env
            .kernel
            .execution(t)?
            .is_some_and(|t| !t.state.is_terminal()),
        None => false,
    };
    let last = match &spec.last_task {
        Some(t) => run_row(env, t)?,
        None => None,
    };
    let last = (last
        .into_iter()
        .chain(written_rows(env, spec).into_iter().next()))
    .max_by_key(|r| r.started_ms);
    let series = wake
        .and_then(|w| w.repeat.as_ref())
        .map(|r| describe(r, &kc.zone))
        .unwrap_or_else(|| spec.schedule.clone());
    Ok(RoutineInfo {
        id: spec.session_id.clone(),
        short: short(&spec.session_id),
        title: spec.title.clone(),
        schedule: spec.schedule.clone(),
        series,
        brief: spec.brief.clone(),
        paused: wake.is_some_and(|w| w.paused_at_ms.is_some()),
        next_ms: wake.map(|w| w.due_at_ms),
        next: wake.map(|w| when(&kc.zone, w.due_at_ms)),
        run_usd: micros_to_usd(spec.run_micros),
        month_usd: micros_to_usd(spec.month_micros),
        month_spent_usd: micros_to_usd(spent),
        deliver_to: spec.deliver_to.clone(),
        catch_up: spec.catch_up.as_str().to_string(),
        speak: spec.speak.as_str().to_string(),
        carry: spec.carry.as_str().to_string(),
        stop: spec.stop.as_ref().map(|s| s.text.clone()),
        stop_ms: spec.stop.as_ref().and_then(|s| s.at_ms),
        stopped: spec
            .stopped_ms
            .and(spec.stop.as_ref().map(|s| s.text.clone())),
        start_ms: spec.start_ms,
        runs: spec.runs,
        grant: e.as_ref().and_then(written_grant).unwrap_or_default(),
        streak: watch::streak(env, spec),
        running,
        last,
    })
}

/// Whether the daemon being down across occurrences runs one anyway.
pub fn catches_up(spec: &RoutineSpec) -> bool {
    match spec.catch_up {
        CatchUp::One => true,
        CatchUp::None => false,
        CatchUp::Auto => spec.period_ms >= 3_600_000,
    }
}

/// A fire's decision and the record as it will be once the kernel writes the frame.
type Planned = (RoutinePlan, RoutineSpec);

fn skipped(why: &'static str, post: Option<Post>, next: RoutineSpec) -> Result<Planned> {
    let extra = vec![spec_record(&next)?];
    Ok((RoutinePlan::Skip { why, post, extra }, next))
}

/// The run's budget: the wake's, else the routine's.
fn wanted(spec: &RoutineSpec, due: &RoutineDue) -> u64 {
    match due.task.limit_micros {
        0 => spec.run_micros,
        n => n,
    }
}

/// Decide a due routine's fire (see the module's doc).
pub fn plan(env: &Env<'_>, spec: &RoutineSpec, due: &RoutineDue) -> Result<Planned> {
    plan_as(env, spec, due, false)
}

/// `plan` for "Try it now" (theseus-52tut): occurrence 0, run while the
/// owner watches. It is run 0 in the log and does not count among the
/// routine's runs, so the first scheduled run is still run 1.
pub fn plan_trial(env: &Env<'_>, spec: &RoutineSpec, due: &RoutineDue) -> Result<Planned> {
    plan_as(env, spec, due, true)
}

fn plan_as(env: &Env<'_>, spec: &RoutineSpec, due: &RoutineDue, trial: bool) -> Result<Planned> {
    // A project's weekly review opens no run, whoever asks and whatever its record of before says: it is written.
    if crate::project::review::of_a_project(env.store, &spec.session_id)? {
        bail!(
            "{} is a project's weekly review, which is written and not run",
            spec.title
        );
    }
    // The stop is a fact the daemon keeps, not a memory: once it is used up
    // the series runs nothing, whether or not anything is awake to notice
    // (theseus-97b8c). The occurrence that finds it spent records the time and
    // is skipped `stopped`; the core then holds the series, so there is one
    // such skip and not one an occurrence for ever. A run asked for by hand
    // still runs: the stop ends the schedule, not the owner's own verb.
    if let Some(stop) = spec.stop.as_ref().filter(|_| !trial && !due.manual) {
        if stop_spent(stop, spec.runs, due.now_ms) {
            let mut next = spec.clone();
            next.stopped_ms = Some(next.stopped_ms.unwrap_or(due.now_ms));
            return skipped("stopped", None, next);
        }
    }
    let month = month_key(&env.kernel.config().zone, due.now_ms);
    let reset = spec.month != month;
    match held_back(env, spec, due, reset)? {
        Some(skip) => Ok(skip),
        None => run_plan(env, spec, due, reset.then_some(month), trial),
    }
}

/// A project's weekly review: `text`, its week as the records say it, posted where the routine speaks. It opens no run and
/// spends nothing, so no month and no run before it holds it back.
pub fn plan_written(
    env: &Env<'_>,
    spec: &RoutineSpec,
    due: &RoutineDue,
    (text, trial): (&str, bool),
) -> Result<Planned> {
    let stop = spec.stop.as_ref().filter(|_| !due.manual && !trial);
    let spent = stop.is_some_and(|s| stop_spent(s, spec.runs, due.now_ms));
    if spent || crate::project::review::over(env.store, &spec.session_id)? {
        let mut next = spec.clone();
        next.stopped_ms = spent.then_some(next.stopped_ms.unwrap_or(due.now_ms));
        return skipped("stopped", None, next);
    }
    let f = &due.fired;
    if !due.manual && (f.while_down || f.missed > 0) && !catches_up(spec) {
        return skipped("catch_up", None, spec.clone());
    }
    let mut next = spec.clone();
    // A trial is none of the series' runs: it is run 0, as another routine's is.
    next.runs += u32::from(!trial);
    next.written.push(WrittenRun {
        run: if trial { 0 } else { next.runs },
        at_ms: due.now_ms,
    });
    let old = next.written.len().saturating_sub(WRITTEN_KEPT);
    next.written.drain(..old);
    let post = env.target.clone().map(|target| Post {
        session_id: spec.session_id.clone(),
        execution_id: spec.execution_id.clone(),
        target,
        body: json!({"kind": "notice", "text": text}),
        retry_class: RetryClass::IdempotentWithKey {
            key: NONCE_KEY.into(),
        },
    });
    skipped(WRITTEN, post, next)
}

/// Why a review opens no run: it is written.
pub const WRITTEN: &str = "written";

/// What a written week says in place of a run's report.
pub const WRITTEN_SAYS: &str = "its week is written from the records";

/// The most of them that a routine's record keeps.
const WRITTEN_KEPT: usize = 120;

/// The weeks that were written, as rows beside the runs', the newest first.
pub fn written_rows(env: &Env<'_>, spec: &RoutineSpec) -> Vec<RunRow> {
    let zone = &env.kernel.config().zone;
    (spec.written.iter().rev())
        .map(|w| RunRow {
            task: String::new(),
            short: String::new(),
            run: w.run,
            state: "complete".into(),
            started_ms: w.at_ms,
            started_local: local(zone, w.at_ms, "%Y-%m-%d %H:%M:%S"),
            duration_ms: 0,
            cost_usd: 0.0,
            report: Some(WRITTEN_SAYS.into()),
            blocked: None,
        })
        .collect()
}

/// The reasons not to run: after downtime with no catch-up, a run still going,
/// and a spent month. `None`: run it. A run by hand is refused in words instead.
fn held_back(
    env: &Env<'_>,
    spec: &RoutineSpec,
    due: &RoutineDue,
    reset: bool,
) -> Result<Option<Planned>> {
    let f = &due.fired;
    // After downtime (or a long wait for the scan): one catch-up run, or none.
    if !due.manual && (f.while_down || f.missed > 0) && !catches_up(spec) {
        return skipped("catch_up", None, spec.clone()).map(Some);
    }
    // A routine never runs twice at once.
    if let Some(t) = match &spec.last_task {
        Some(last) => env.kernel.execution(last)?,
        None => None,
    }
    .filter(|t| !t.state.is_terminal())
    {
        if due.manual {
            bail!(
                "{} has a run going ({}): a routine never runs twice at once",
                spec.title,
                crate::task::short(&t.session_id)
            );
        }
        return skipped("overlap", None, spec.clone()).map(Some);
    }
    // The month's money: a run is carved whole from what is left before the month stops.
    let want = wanted(spec, due);
    let avail = match reset {
        true => due.available_after_reset_micros,
        false => due.available_micros,
    };
    if avail >= want {
        month_over(env, spec, due, avail - want);
        return Ok(None);
    }
    if due.manual {
        bail!(
            "{}'s month stops at ${:.2}, with ${:.2} left, and a run is carved at ${:.2}: raise the month with \
             `routine update`",
            spec.title,
            micros_to_usd(due.stop_micros),
            micros_to_usd(avail),
            micros_to_usd(want)
        );
    }
    let mut next = spec.clone();
    let tell = !std::mem::replace(&mut next.month_told, true);
    // The owner hears of a skipped run with the rule and the figure
    // (theseus-3i6d1), D14; the figure is what the month holds spent plus this run's carve.
    let stop_usd = micros_to_usd(due.stop_micros);
    // Said once (issue 163): a routine that reports to his direct messages says it there itself, below.
    let at_home = (env.target.as_deref()).is_some_and(|t| t.starts_with("discord:dm:"));
    let rule_tells = |n: crate::rule_notice::Notice<'_>| {
        if !at_home {
            env.outbox.notify_rule(None, n);
        }
    };
    rule_tells(crate::rule_notice::Notice {
        rule: crate::rule_notice::Rule::D14,
        limit_usd: stop_usd,
        spent_usd: stop_usd - micros_to_usd(avail),
        next_usd: micros_to_usd(want),
        scope: &format!("{}:{}", spec.session_id, spec.month),
        name: &spec.title,
        ids: &format!("routine {}", short(&spec.session_id)),
        ..crate::rule_notice::Notice::default()
    });
    let post = env.target.clone().filter(|_| tell).map(|target| Post {
        session_id: spec.session_id.clone(),
        execution_id: spec.execution_id.clone(),
        target,
        body: json!({"kind": "notice", "text": month_spent_text(
            &spec.title, (micros_to_usd(spec.month_micros), stop_usd), micros_to_usd(avail), micros_to_usd(want), &short(&spec.session_id))}),
        retry_class: RetryClass::IdempotentWithKey {
            key: NONCE_KEY.into(),
        },
    });
    skipped("budget", post, next).map(Some)
}

/// A run goes on past the month's own money: the owner is told once at the month and once at each multiple of it. `left` is
/// what is left before the stop once this run is carved.
fn month_over(env: &Env<'_>, spec: &RoutineSpec, due: &RoutineDue, left: u64) {
    let now = month_key(&env.kernel.config().zone, due.now_ms);
    let held = match due.stop_micros {
        // Never stops: what is left says nothing of what is held.
        u64::MAX => match spec.month == now {
            true => due.spent_micros.saturating_add(wanted(spec, due)),
            false => wanted(spec, due),
        },
        stop => stop.saturating_sub(left),
    };
    tell_month(env.outbox, spec, &now, held, due.stop_micros);
}

/// A call of `run`, or of a task below it, was paid: when that took its
/// routine's month past its own money, or a further multiple of it, the owner
/// is told now, and not when the next run is due. Nothing for any other task.
pub(crate) fn month_checked(
    (kernel, store, outbox): (&Kernel, &Store, &Outbox),
    run: &Execution,
) -> Result<()> {
    let mut top = run.clone();
    while let (Some(p), SessionKind::Task) = (top.parent.clone(), top.kind) {
        let Some(above) = kernel.execution(&p)? else {
            return Ok(());
        };
        top = above;
    }
    let spent = top.budget.spent_micros;
    if !kernel.is_routine(&top) || spent < top.budget.limit_micros {
        return Ok(());
    }
    if let Some(spec) = spec_of(store, &top.session_id) {
        tell_month(outbox, &spec, &spec.month, spent, kernel.month_stop(&top));
    }
    Ok(())
}

fn tell_month(outbox: &Outbox, spec: &RoutineSpec, month: &str, held: u64, stop: u64) {
    outbox.notify_over(crate::rule_notice::Over {
        what: &format!("{}'s month", spec.title),
        scope: &format!("{}:{month}", spec.session_id),
        key: &format!(
            "theseus routine update {} --month <usd>",
            short(&spec.session_id)
        ),
        line: spec.month_micros,
        spent: held,
        stop,
    });
}

/// A routine's month spent (theseus-x8b9k).
pub(crate) fn month_spent_text(
    title: &str,
    (month_usd, stop_usd): (f64, f64),
    left_usd: f64,
    run_usd: f64,
    id: &str,
) -> String {
    use crate::owner_note::money;
    let of = match stop_usd > month_usd {
        true => format!(
            "the {} where its own {} a month stops",
            money(stop_usd),
            money(month_usd)
        ),
        false => format!("its own {} a month", money(month_usd)),
    };
    let said = crate::owner_note::note(
        crate::owner_note::Kind::Action,
        &format!("{title} does not run again until the 1st"),
        &format!(
            "{} of {of} is left, and a run may cost up to {}. To have it run sooner, give it more a month.",
            money(left_usd),
            money(run_usd)
        ),
        "",
    );
    crate::owner_note::detailed(
        &said,
        &[&format!("`theseus routine update {id} --month <usd>`")],
    )
}

/// The run: its task's session, brief, binding and mark, and the routine's record.
/// `new_month` is the month the spend starts again in, when it turned.
fn run_plan(
    env: &Env<'_>,
    spec: &RoutineSpec,
    due: &RoutineDue,
    new_month: Option<String>,
    trial: bool,
) -> Result<Planned> {
    let mut next = spec.clone();
    let reset_month = new_month.is_some();
    if let Some(month) = new_month {
        next.month = month;
        next.month_told = false;
    }
    if !trial {
        next.runs += 1;
    }
    next.last_task = Some(due.task_id.clone());
    let run_no = if trial { 0 } else { next.runs };
    let mut brief = spec.brief.clone();
    if spec.speak == Speak::WhenNotable {
        brief.push_str(&format!(
            "\n\nIf there is nothing new to report, end your report with exactly {NOTHING_NEW} on \
             a line of its own."
        ));
    }
    let text = format!(
        "{}\n\n{}",
        header(env, spec, due, run_no)?,
        crate::task::brief_text(&due.session_id, &spec.session_id, &brief)
    );
    let mut rec = SessionRecord::with_id(
        due.session_id.clone(),
        SessionKind::Task,
        Some("task".into()),
    );
    rec.title = Some(format!("{} #{run_no}", spec.title));
    rec.execution_id = Some(due.task_id.clone());
    // A run carries the labels of the session that made the routine
    // (`created_in`; `spec.session_id` is the routine's own, which reads nothing),
    // as that session has them now (theseus-gyjyo.5).
    rec.data = spec
        .created_in
        .as_deref()
        .map(|s| env.store.get_session::<SessionRecord>(s))
        .transpose()?
        .flatten()
        .and_then(|r| r.data)
        .and_then(|f| f.inherited());
    rec.task = Some(TaskOf {
        parent_session: spec.session_id.clone(),
        parent_execution: spec.execution_id.clone(),
        by: due.fired.wake.id.clone(),
        target: env.target.clone(),
        arrangement: None,
        check: None,
        notify_done: false,
    });
    let author = format!("session:{}", spec.session_id);
    let node = Node::relayed(&due.session_id, None, Origin::Agent, &author, &text);
    let mut records = vec![
        NewRecord::json(kinds::SESSION, Some(&rec.session_id), &rec)?,
        node.record()?,
        NewRecord::json(
            kinds::META,
            Some(&format!("{RUN_PREFIX}{}", due.session_id)),
            &RunMark {
                routine: spec.session_id.clone(),
                run: run_no,
                speak: spec.speak,
            },
        )?,
    ];
    if let Some(t) = &env.target {
        records.push(env.outbox.task_record(&due.session_id, t)?);
    }
    let plan = RoutinePlan::Run(RunPlan {
        want_micros: wanted(spec, due),
        reset_month,
        reports_to: env.target.clone(),
        records,
        extra: vec![spec_record(&next)?],
    });
    Ok((plan, next))
}

/// `Run 22 of Morning digest, due 08:00, started 08:00:00.3 (2 missed while
/// the daemon was down); the last run reported: <first line>`
fn header(env: &Env<'_>, spec: &RoutineSpec, due: &RoutineDue, run_no: u32) -> Result<String> {
    let zone = &env.kernel.config().zone;
    let f = &due.fired;
    let mut out = format!(
        "Run {run_no} of {}, due {}, started {}",
        spec.title,
        hm(zone, f.wake.due_at_ms),
        hms_tenths(zone, due.now_ms)
    );
    if run_no == 0 {
        out.push_str(" (a trial: the owner is watching)");
    }
    out.push_str(&match (f.missed, f.while_down, due.manual) {
        (0, _, true) => " (run by hand)".to_string(),
        (0, true, _) => " (late: the daemon was down at the due time)".to_string(),
        (n, true, _) => format!(" ({n} missed while the daemon was down)"),
        (n, false, _) if n > 0 => format!(" ({n} missed)"),
        _ => String::new(),
    });
    if let Some(last) = &spec.last_task {
        if let Some(r) = run_row(env, last)? {
            out.push_str(&match r.report {
                Some(line) if r.state == "complete" => {
                    format!("; the last run reported: {line}")
                }
                Some(line) => format!("; the last run ended: {line}"),
                None => format!("; the last run is {}", r.state),
            });
            if r.state == "complete" {
                out.push_str(&carried(env, spec, last)?);
            }
        }
    }
    Ok(out)
}

/// What the last run saw, for the run that follows it (theseus-97b8c): the
/// whole of its report, clipped, and the one line that says what to do with it.
/// This is what makes a routine that watches something different from one that
/// runs the same brief on a timer: run N reports the change, not the state.
/// The daemon reads it from the run's own report; nothing is re-derived, and a
/// report whose whole text is the first line the clause already carries adds
/// nothing, so it is left out.
fn carried(env: &Env<'_>, spec: &RoutineSpec, last_task: &str) -> Result<String> {
    if spec.carry == Carry::None {
        return Ok(String::new());
    }
    let Some(text) = crate::task::load_report(env.store, env.kernel, last_task)?
        .filter(|r| r.outcome == "complete")
        .and_then(|r| r.text)
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty() && *t != first_line(t))
    else {
        return Ok(String::new());
    };
    Ok(format!(
        "\n\nWhat the last run reported, in full, so that you can report what has changed \
         since rather than saying it again:\n---\n{}\n---",
        clip(&text, MAX_CARRY)
    ))
}

/// A text at most `max` characters, its head and its tail kept.
fn clip(text: &str, max: usize) -> String {
    let n = text.chars().count();
    if n <= max {
        return text.to_string();
    }
    let head = max * 2 / 3;
    let from = (n - max / 3).max(head);
    let (out, tail, _) = crate::scrub::safe::ends(text, head, n - from);
    let left = n - out.chars().count() - tail.chars().count();
    format!("{out}\n[… {left} characters left out …]\n{tail}")
}

/// Whether a finished run's report is not posted: its routine speaks only when
/// notable and the report ends with the marker.
pub fn quiet(store: &Store, task_session: &str, report: Option<&str>) -> bool {
    let Some(text) = report else {
        return false;
    };
    let mark: Option<RunMark> = store
        .get_meta(&format!("{RUN_PREFIX}{task_session}"))
        .ok()
        .flatten();
    mark.is_some_and(|m| m.speak == Speak::WhenNotable && text.trim_end().ends_with(NOTHING_NEW))
}

/// The commitments block's lines for the routines a conversation made:
/// `🔁 a41d04 weekdays 08:00 Morning digest (next Fri)`.
pub fn lines(kernel: &Kernel, specs: &[Arc<RoutineSpec>]) -> Vec<String> {
    let zone = &kernel.config().zone;
    specs
        .iter()
        .filter_map(|s| {
            let e = kernel.execution(&s.execution_id).ok().flatten()?;
            if e.state.is_terminal() {
                return None;
            }
            let w = e.wakes.iter().find(|w| w.purpose == Purpose::Routine)?;
            let series = w
                .repeat
                .as_ref()
                .map(|r| describe(r, zone))
                .unwrap_or_else(|| s.schedule.clone());
            let day = local(zone, w.due_at_ms, "%a");
            let paused = if w.paused_at_ms.is_some() {
                " (paused)"
            } else {
                ""
            };
            Some(format!(
                "🔁 {} {series} {} (next {day}){paused}",
                short(&s.session_id),
                s.title
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests_cut;
