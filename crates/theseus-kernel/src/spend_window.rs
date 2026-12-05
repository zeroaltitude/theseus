//! A conversation's spend limit over a trailing window (issue 75).
//!
//! The owner, 2026-12-04, shown "This session has spent $200.01, past 2 times
//! its $100 limit": "What does it mean that 'this session' cost $$ when the
//! sessions are universal, blended, and continuous? [...] Maybe we just report
//! the last [...] 168 [hours]". So a conversation's limit (the config's,
//! `[kernel] spend_limit_usd`: no parent, `Budget::pinned` unset) is judged on
//! what the conversation spent in the trailing `[kernel] spend_window_hours`
//! (168 by default), not in its whole life: its notices (`turn/budget_step.rs`
//! in the core), the hard multiple (`overdraw.rs`), the question under
//! `spend_limit_mode = "ask"`, and what a task's carve reads as left. `0`
//! keeps the whole spend, as before. A task's budget as carved, a pinned
//! limit (a place's ceiling, an MCP client's, a routine's month), the day
//! ceiling, the burn line, and the runaway line keep their meaning.
//!
//! - **One count, in memory, fed where every execution record is written**
//!   (`Kernel::commit`): what a conversation's `spent_micros` grew by since its
//!   record before, at the kernel's clock, by the minute. Every way spend
//!   reaches a conversation (its calls' settles, a task's carry, speech, a
//!   judgment's charge, an unknown call resolved) counts once, with no list of
//!   sources to keep in step. A drop, or one more `resets`, is a reset: the
//!   window starts again there. A conversation the count does not know yet has
//!   its record before read first, before the append; a read that fails fails
//!   the frame, so no change is ever counted from a guess.
//! - **A start rebuilds it from the WAL, off the start path**: the first read
//!   of a window (`Kernel::limit_spent`, `Kernel::recent_spend`) reads the
//!   execution records of the window and a day before it, by the kind's index,
//!   up to the position the store had when this kernel was made; what is
//!   written after that is the live count's. A conversation whose first record
//!   read falls inside the window has its record before found through its
//!   session's scope, so its first change counts too. While the rebuild has
//!   not landed, or failed (it is tried again after a minute), the limit
//!   counts the whole spend since a reset, never less, and no notice is
//!   judged: the money gate errs closed.
//! - **Exact to the minute**: spend leaves the window a minute at a time, and
//!   the window never holds more than `spent_micros` (what a reset left).
//! - **The lowest point between two checks**: each addition notes what the
//!   window held just before it (`Track::low`), so a notice check sees a band
//!   the spend fell below and rose back into between two checks, and tells it
//!   again (`Kernel::notice_spend`).

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::Deserialize;
use theseus_store::{kinds, NewRecord, Record, Store};

use crate::kernel::Kernel;
use crate::types::*;

/// A day: the footer's shorter window.
pub const DAY_MS: u64 = 24 * 60 * 60 * 1000;

/// `[kernel] spend_window_hours`' default: a week (the owner, 2026-12-04).
pub const DEFAULT_WINDOW_HOURS: u64 = 168;

/// The longest window: a year.
pub const MAX_WINDOW_HOURS: u64 = 24 * 366;

/// Spend is kept by the minute.
const MINUTE_MS: u64 = 60_000;

/// How far before the window the rebuild starts reading: each conversation's
/// spend as its last record before the window said, so the first record in
/// the window adds only what it added.
const BEFORE_MS: u64 = DAY_MS;

/// The rebuild's page of execution records.
const PAGE: usize = 512;

/// Past this many conversations kept, those with no spend left in the
/// window are let go (their next record reads its spend before again).
const TRACKS_MAX: usize = 1024;

/// How long a failed rebuild waits before it is tried again.
const RETRY_MS: u64 = 60_000;

/// How many of a session's records the search for a conversation's record
/// before steps back over before it gives up (and counts the first record's
/// whole spend, erring closed).
const WALK_MAX: usize = 256;

/// The rebuild's states.
const NOT_YET: u8 = 0;
const DONE: u8 = 1;
const FAILED: u8 = 2;

/// The window's count. Shared by every view of a kernel.
pub struct SpendWindow {
    /// The limit's window; 0 keeps the whole spend, and counts nothing.
    window_ms: u64,
    /// The store this kernel was made on, which the rebuild reads.
    store: Arc<dyn Store>,
    /// The store's last position when this kernel was made: the rebuild
    /// reads up to it, and the live count is everything after it.
    start_position: u64,
    /// `NOT_YET`, `DONE`, or `FAILED` at `failed_at_ms`.
    state: AtomicU8,
    failed_at_ms: AtomicU64,
    /// One rebuild at a time: a read that finds one running waits for it.
    rebuilding: Mutex<()>,
    st: Mutex<State>,
}

impl std::fmt::Debug for SpendWindow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpendWindow")
            .field("window_ms", &self.window_ms)
            .field("start_position", &self.start_position)
            .finish_non_exhaustive()
    }
}

#[derive(Default)]
struct State {
    tracks: HashMap<ExecutionId, Track>,
    rebuilt: Option<Rebuilt>,
}

/// What the start's rebuild read (`Kernel::spend_window_rebuilt`): its last
/// try.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rebuilt {
    /// Execution records read.
    pub records: u64,
    /// Conversations whose spend it found.
    pub conversations: u64,
    /// Conversations whose record before the range was looked up.
    pub looked_back: u64,
    /// The positions it read after, and up to.
    pub after_position: u64,
    pub to_position: u64,
    pub elapsed_ms: u64,
    /// It failed: the limit counts the whole spend until a try succeeds.
    pub error: Option<String>,
}

/// One conversation's spend, by the minute it was added in.
#[derive(Debug, Clone, Default)]
struct Track {
    /// `spent_micros` and `resets` as its last record said.
    seen: Micros,
    resets: u32,
    /// When its last record was read, so its time never goes back.
    at_ms: u64,
    /// What its spend grew by, each minute, oldest first.
    minutes: VecDeque<(u64, Micros)>,
    /// When it was last reset: nothing before it is in the window.
    reset_at_ms: Option<u64>,
    /// The least the window held just before an addition since the last
    /// notice check took it (`SpendWindow::take_low`).
    low: Option<Micros>,
}

impl Track {
    fn new(spent: Micros, resets: u32, at_ms: u64) -> Self {
        Self {
            seen: spent,
            resets,
            at_ms,
            ..Self::default()
        }
    }

    /// Its record at `at_ms` says `spent` and `resets`: what the spend grew
    /// by since the record before is spend of that minute. A lower spend or
    /// another reset starts the window again. With `window_ms`, a live
    /// record, what the window held just before an addition joins `low`.
    fn note(&mut self, spent: Micros, resets: u32, at_ms: u64, window_ms: Option<u64>) {
        let at = at_ms.max(self.at_ms);
        if resets != self.resets || spent < self.seen {
            self.minutes.clear();
            self.reset_at_ms = Some(at);
            self.seen = 0;
        }
        let grew = spent.saturating_sub(self.seen);
        if grew > 0 {
            if let Some(w) = window_ms {
                let held = self.spent_in(at, w);
                self.low = Some(self.low.map_or(held, |l| l.min(held)));
            }
            self.add(at, grew);
        }
        (self.seen, self.resets, self.at_ms) = (spent, resets, at);
    }

    /// `grew` spent in `at`'s minute, after every minute before it.
    fn add(&mut self, at: u64, grew: Micros) {
        let minute = at - at % MINUTE_MS;
        match self.minutes.back_mut() {
            Some((m, s)) if *m == minute => *s = s.saturating_add(grew),
            _ => self.minutes.push_back((minute, grew)),
        }
    }

    /// `grew` spent in `at`'s minute, before every minute kept: the change of
    /// the first record the rebuild read, priced once its record before is
    /// found.
    fn add_first(&mut self, at: u64, grew: Micros) {
        let minute = at - at % MINUTE_MS;
        match self.minutes.front_mut() {
            Some((m, s)) if *m == minute => *s = s.saturating_add(grew),
            _ => self.minutes.push_front((minute, grew)),
        }
    }

    /// Let go of the minutes that left every window kept by `now`.
    fn prune(&mut self, now: u64, keep_ms: u64) {
        while self
            .minutes
            .front()
            .is_some_and(|(m, _)| m + MINUTE_MS + keep_ms <= now)
        {
            self.minutes.pop_front();
        }
    }

    /// What was added in the `span_ms` before `now`: each minute that ends
    /// after the span's start.
    fn spent_in(&self, now: u64, span_ms: u64) -> Micros {
        let from = now.saturating_sub(span_ms);
        self.minutes
            .iter()
            .rev()
            .take_while(|(m, _)| m + MINUTE_MS > from)
            .map(|(_, s)| *s)
            .fold(0, Micros::saturating_add)
    }

    /// `older` is what the rebuild read of this conversation before the
    /// live count began: its minutes go first, unless the live count saw a
    /// reset, which left them out of the window.
    fn after(&mut self, older: Track) {
        if self.reset_at_ms.is_some() {
            return;
        }
        let mut minutes = older.minutes;
        for (m, s) in std::mem::take(&mut self.minutes) {
            match minutes.back_mut() {
                Some((last, sum)) if *last == m => *sum = sum.saturating_add(s),
                _ => minutes.push_back((m, s)),
            }
        }
        self.minutes = minutes;
        self.reset_at_ms = older.reset_at_ms;
    }
}

/// What the window reads of an execution's record. A record it cannot read
/// (an old unit budget, a field gone) is left out.
#[derive(Deserialize)]
struct Peek {
    #[serde(default)]
    kind: Option<SessionKind>,
    #[serde(default)]
    parent: Option<String>,
    #[serde(default)]
    updated_at_ms: u64,
    #[serde(default)]
    budget: PeekBudget,
}

#[derive(Default, Deserialize)]
struct PeekBudget {
    #[serde(default)]
    spent_micros: Option<Micros>,
    #[serde(default)]
    resets: u32,
}

/// A conversation's record, as the window reads it.
#[derive(Debug, Clone, Copy)]
struct Seen {
    spent: Micros,
    resets: u32,
    at_ms: u64,
}

impl Seen {
    /// A conversation's record (no parent, not a task): its spend, resets,
    /// and time; `None` for any other record, or one it cannot read.
    fn of(payload: &[u8]) -> Option<Self> {
        let p: Peek = serde_json::from_slice(payload).ok()?;
        if p.kind != Some(SessionKind::Conversation) || p.parent.is_some() {
            return None;
        }
        Some(Self {
            spent: p.budget.spent_micros?,
            resets: p.budget.resets,
            at_ms: p.updated_at_ms,
        })
    }

    /// What this record added after `before`, its record before (`None`: it
    /// had none, it opened here): all its spend after a reset.
    fn grew_since(&self, before: Option<Seen>) -> Micros {
        match before {
            Some(b) if b.resets == self.resets && self.spent >= b.spent => self.spent - b.spent,
            _ => self.spent,
        }
    }
}

/// A conversation's record in a frame about to be written, and, when the
/// count does not know it yet, its record before (`None` inside: it had
/// none, a new execution).
#[derive(Debug)]
pub(crate) struct Noted {
    id: ExecutionId,
    seen: Seen,
    before: Option<Option<Seen>>,
}

/// The first record the rebuild read of a conversation: where it is, its
/// session's scope, and what it said.
struct First {
    position: u64,
    scope: Option<String>,
    seen: Seen,
}

impl SpendWindow {
    pub fn new(window_ms: u64, store: Arc<dyn Store>) -> Self {
        let start_position = store.last_position();
        Self {
            window_ms,
            store,
            start_position,
            state: AtomicU8::new(NOT_YET),
            failed_at_ms: AtomicU64::new(0),
            rebuilding: Mutex::new(()),
            st: Mutex::default(),
        }
    }

    /// The limit's window; 0: the limit reads the whole spend.
    pub fn window_ms(&self) -> u64 {
        self.window_ms
    }

    /// How long spend is kept: the window, and a day at least for the
    /// footer's last 24 hours.
    fn keep_ms(&self) -> u64 {
        self.window_ms.max(DAY_MS)
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The conversations' records in `frame`, before it is written: for one
    /// the count does not know, its record before, read now (the frame is
    /// not written yet). A read that fails fails the frame. Nothing when no
    /// window is kept.
    pub(crate) fn peek(&self, frame: &[NewRecord]) -> anyhow::Result<Vec<Noted>> {
        if self.window_ms == 0 {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for r in frame.iter().filter(|r| r.kind == kinds::EXECUTION) {
            let (Some(id), Some(seen)) = (&r.key, Seen::of(&r.payload)) else {
                continue;
            };
            let known = self.lock().tracks.contains_key(id);
            let before = match known {
                true => None,
                false => Some(self.before(id, seen)?),
            };
            out.push(Noted {
                id: id.clone(),
                seen,
                before,
            });
        }
        Ok(out)
    }

    /// The record of `id` before this one: none (a new execution), or what
    /// it says; one that cannot be read as a conversation's counts as this
    /// one, adding nothing.
    fn before(&self, id: &str, seen: Seen) -> anyhow::Result<Option<Seen>> {
        let r = self
            .store
            .latest_by_key(kinds::EXECUTION, id)
            .map_err(|e| e.context(format!("spend window: reading {id}'s record before")))?;
        Ok(r.map(|r| Seen::of(&r.payload).unwrap_or(seen)))
    }

    /// The frame `noted` came from is written, at `now`.
    pub(crate) fn note(&self, noted: Vec<Noted>, now: u64) {
        if noted.is_empty() {
            return;
        }
        let keep = self.keep_ms();
        let mut st = self.lock();
        for n in noted {
            let t = st.tracks.entry(n.id).or_insert_with(|| match n.before {
                Some(Some(b)) => Track::new(b.spent, b.resets, b.at_ms),
                Some(None) => Track::default(),
                None => Track::new(n.seen.spent, n.seen.resets, n.seen.at_ms),
            });
            t.note(n.seen.spent, n.seen.resets, now, Some(self.window_ms));
            t.prune(now, keep);
        }
        // Never before the rebuild has landed: a conversation let go then
        // would take the rebuild's older count back at the merge.
        if st.rebuilt.as_ref().is_some_and(|r| r.error.is_none()) && st.tracks.len() > TRACKS_MAX {
            st.tracks.retain(|_, t| !t.minutes.is_empty());
        }
    }

    /// What `id` spent in the `span_ms` before `now`.
    fn spent_in(&self, id: &str, now: u64, span_ms: u64) -> Micros {
        let keep = self.keep_ms();
        let mut st = self.lock();
        st.tracks.get_mut(id).map_or(0, |t| {
            t.prune(now, keep);
            t.spent_in(now, span_ms)
        })
    }

    /// The least `id`'s window held just before an addition since this was
    /// last asked, and none again until the next addition.
    fn take_low(&self, id: &str) -> Option<Micros> {
        self.lock().tracks.get_mut(id).and_then(|t| t.low.take())
    }

    /// Whether the start's rebuild has landed: tried once here (or waited for
    /// while another read tries it), and again a minute after a failure.
    fn ready(&self, now: u64) -> bool {
        let settled = |w: &Self| match w.state.load(Ordering::Acquire) {
            DONE => Some(true),
            FAILED
                if now
                    < w.failed_at_ms
                        .load(Ordering::Acquire)
                        .saturating_add(RETRY_MS) =>
            {
                Some(false)
            }
            _ => None,
        };
        if let Some(ready) = settled(self) {
            return ready;
        }
        theseus_store::blocking(|| {
            let _one = self
                .rebuilding
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if let Some(ready) = settled(self) {
                return ready;
            }
            let ok = self.rebuild(now);
            if !ok {
                self.failed_at_ms.store(now, Ordering::Release);
            }
            self.state
                .store(if ok { DONE } else { FAILED }, Ordering::Release);
            ok
        })
    }

    /// Read the window's spend from the WAL, up to `start_position`, and put
    /// what the live count found since after it. False when a read failed:
    /// nothing of it is kept.
    fn rebuild(&self, now: u64) -> bool {
        let t0 = std::time::Instant::now();
        let mut report = Rebuilt {
            to_position: self.start_position,
            ..Rebuilt::default()
        };
        let read = self.read(now, &mut report);
        report.elapsed_ms = t0.elapsed().as_millis() as u64;
        let keep = self.keep_ms();
        let mut st = self.lock();
        let ok = match read {
            Ok(older) => {
                report.conversations = older.len() as u64;
                for (id, mut t) in older {
                    t.prune(now, keep);
                    match st.tracks.get_mut(&id) {
                        Some(live) => live.after(t),
                        None => {
                            st.tracks.insert(id, t);
                        }
                    }
                }
                tracing::info!(
                    records = report.records,
                    conversations = report.conversations,
                    looked_back = report.looked_back,
                    ms = report.elapsed_ms,
                    "spend window: rebuilt from the WAL"
                );
                true
            }
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "spend window: not rebuilt; the limit counts the whole spend until a try succeeds");
                report.error = Some(format!("{e:#}"));
                false
            }
        };
        st.rebuilt = Some(report);
        ok
    }

    /// Every conversation's spend by minute from the execution records
    /// written from a day before the window to `start_position`. A
    /// conversation's first record read is its starting point; when it falls
    /// inside the window, its record before is found and its change counted.
    fn read(&self, now: u64, report: &mut Rebuilt) -> anyhow::Result<HashMap<ExecutionId, Track>> {
        let mut tracks: HashMap<ExecutionId, Track> = HashMap::new();
        let end = self.start_position;
        if end == 0 {
            return Ok(tracks);
        }
        let mut firsts: HashMap<ExecutionId, First> = HashMap::new();
        let mut after = self.after_position(now.saturating_sub(self.keep_ms() + BEFORE_MS), end)?;
        report.after_position = after;
        loop {
            let page = self.store.of_kind_after(kinds::EXECUTION, after, PAGE)?;
            let Some(last) = page.last().map(|r| r.position) else {
                break;
            };
            for r in page.iter().filter(|r| r.position <= end) {
                report.records += 1;
                let (Some(id), Some(s)) = (&r.key, Seen::of(&r.payload)) else {
                    continue;
                };
                match tracks.get_mut(id) {
                    Some(t) => t.note(s.spent, s.resets, s.at_ms, None),
                    None => {
                        tracks.insert(id.clone(), Track::new(s.spent, s.resets, s.at_ms));
                        firsts.insert(id.clone(), first_of(r, s));
                    }
                }
            }
            if last >= end {
                break;
            }
            after = last;
        }
        self.price_firsts(now, firsts, &mut tracks, report)?;
        Ok(tracks)
    }

    /// The change each conversation's first record read made, when that
    /// record is still inside the window: priced against its record before,
    /// found through its session's scope.
    fn price_firsts(
        &self,
        now: u64,
        firsts: HashMap<ExecutionId, First>,
        tracks: &mut HashMap<ExecutionId, Track>,
        report: &mut Rebuilt,
    ) -> anyhow::Result<()> {
        let keep = self.keep_ms();
        for (id, f) in firsts {
            if f.seen.at_ms + MINUTE_MS + keep <= now || f.seen.spent == 0 {
                continue;
            }
            report.looked_back += 1;
            let grew = match &f.scope {
                Some(scope) => match self.record_before(scope, &id, f.position)? {
                    Some(before) => f.seen.grew_since(before),
                    None => f.seen.spent,
                },
                None => f.seen.spent,
            };
            if grew > 0 {
                if let Some(t) = tracks.get_mut(&id) {
                    t.add_first(f.seen.at_ms, grew);
                }
            }
        }
        Ok(())
    }

    /// The execution record of `id` before position `pos` in its session's
    /// scope: `Some(None)` inside when it had none (it opened at `pos`). Past
    /// `WALK_MAX` of the session's records, `None` inside too, so the first
    /// record's whole spend counts: erring closed.
    fn record_before(
        &self,
        scope: &str,
        id: &str,
        pos: u64,
    ) -> anyhow::Result<Option<Option<Seen>>> {
        let mut before = pos;
        for _ in 0..WALK_MAX {
            let Some(r) = self.last_in_scope_before(scope, before)? else {
                return Ok(Some(None));
            };
            if r.kind == kinds::EXECUTION && r.key.as_deref() == Some(id) {
                return Ok(Some(Seen::of(&r.payload)));
            }
            before = r.position;
        }
        tracing::warn!(
            execution = id,
            "spend window: no record before within {WALK_MAX} of its session's; its first change counts its whole spend"
        );
        Ok(None)
    }

    /// The last record of `scope` before position `before`, by halving over
    /// the scope's index.
    fn last_in_scope_before(&self, scope: &str, before: u64) -> anyhow::Result<Option<Record>> {
        let (mut lo, mut hi) = (0u64, before);
        let mut last = None;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            match self
                .store
                .scan_scope(scope, mid, 1)?
                .into_iter()
                .next()
                .filter(|r| r.position < before)
            {
                Some(r) => {
                    lo = r.position;
                    last = Some(r);
                }
                None => hi = mid,
            }
        }
        Ok(last)
    }

    /// The position the rebuild reads after: the last execution record's
    /// before `from_ms`, found by halving over the kind's positions (the
    /// records' times rise with their positions). 0 reads from the start.
    fn after_position(&self, from_ms: u64, end: u64) -> anyhow::Result<u64> {
        let (mut lo, mut hi) = (0u64, end);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let first = self.store.of_kind_after(kinds::EXECUTION, mid, 1)?;
            let before = first.first().filter(|r| r.position <= end).and_then(|r| {
                let at = serde_json::from_slice::<Peek>(&r.payload)
                    .ok()?
                    .updated_at_ms;
                (at < from_ms).then_some(r.position)
            });
            match before {
                Some(p) => lo = p,
                None => hi = mid,
            }
        }
        Ok(lo)
    }
}

/// A conversation's first record the rebuild read.
fn first_of(r: &Record, seen: Seen) -> First {
    First {
        position: r.position,
        scope: r.scope.clone(),
        seen,
    }
}

/// A conversation's spend in the footer's windows (issue 75).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Recent {
    /// In the last 24 hours.
    pub day: Micros,
    /// In the limit's window.
    pub window: Micros,
    pub window_ms: u64,
}

impl Recent {
    /// In dollars, as the protocol carries it.
    pub fn usd(&self) -> theseus_protocol::RecentSpend {
        theseus_protocol::RecentSpend {
            day_usd: micros_to_usd(self.day),
            window_usd: micros_to_usd(self.window),
            window_hours: self.window_ms / 3_600_000,
        }
    }
}

/// What a notice check reads (`Kernel::notice_spend`): the spend the limit
/// counts now, and the least the window held just before an addition since
/// the last check (none for a whole spend, which never falls but by a reset).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoticeSpend {
    pub spent: Micros,
    pub low: Option<Micros>,
}

impl Kernel {
    /// Whether `e`'s limit is judged on its spend in the window: a
    /// conversation's (no parent), whose limit is the config's, under a
    /// window.
    pub fn windowed(&self, e: &Execution) -> bool {
        self.window.window_ms > 0
            && e.parent.is_none()
            && e.kind == SessionKind::Conversation
            && !e.budget.pinned
    }

    /// The window `e`'s limit reads, in ms: 0 when it reads the whole spend.
    pub fn limit_window_ms(&self, e: &Execution) -> u64 {
        if self.windowed(e) {
            self.window.window_ms
        } else {
            0
        }
    }

    /// The spend `e`'s limit is judged on: its spend in the trailing window
    /// when it is windowed (never more than its spend since a reset), else
    /// its spend since it opened or was last reset. While the start's rebuild
    /// has not landed (it failed: it is tried again after a minute), the whole
    /// spend since a reset, which the window's never passes.
    pub fn limit_spent(&self, e: &Execution) -> Micros {
        if !self.windowed(e) {
            return e.budget.spent_micros;
        }
        let now = self.now_ms();
        if !self.window.ready(now) {
            return e.budget.spent_micros;
        }
        self.window
            .spent_in(&e.id, now, self.window.window_ms)
            .min(e.budget.spent_micros)
    }

    /// What `e` may still reserve under its limit: `Budget::available`,
    /// with the spend the limit is judged on.
    pub fn room(&self, e: &Execution) -> Micros {
        e.budget.available_with(self.limit_spent(e))
    }

    /// What a notice check of `e`'s limit reads: the spend it counts, and the
    /// least its window held between this check and the last (taken). `None`
    /// while the start's rebuild has not landed: no notice is judged on a
    /// window not yet read.
    pub fn notice_spend(&self, e: &Execution) -> Option<NoticeSpend> {
        if !self.windowed(e) {
            return Some(NoticeSpend {
                spent: e.budget.spent_micros,
                low: None,
            });
        }
        let now = self.now_ms();
        if !self.window.ready(now) {
            return None;
        }
        let spent = e.budget.spent_micros;
        Some(NoticeSpend {
            spent: self
                .window
                .spent_in(&e.id, now, self.window.window_ms)
                .min(spent),
            low: self.window.take_low(&e.id).map(|l| l.min(spent)),
        })
    }

    /// A conversation's spend in the last 24 hours and in the window its
    /// limit counts, for the footer; `None` where the limit counts the whole
    /// spend (a task, a pinned limit, no window), whose footer keeps its
    /// total, and while the start's rebuild has not landed.
    pub fn recent_spend(&self, e: &Execution) -> Option<Recent> {
        let w = &self.window;
        if !self.windowed(e) {
            return None;
        }
        let now = self.now_ms();
        if !w.ready(now) {
            return None;
        }
        let spent = e.budget.spent_micros;
        Some(Recent {
            day: w.spent_in(&e.id, now, DAY_MS).min(spent),
            window: w.spent_in(&e.id, now, w.window_ms).min(spent),
            window_ms: w.window_ms,
        })
    }

    /// What the start's rebuild of the window read, at its last try.
    pub fn spend_window_rebuilt(&self) -> Option<Rebuilt> {
        self.window.lock().rebuilt.clone()
    }
}

/// A window of `window_ms` in words: `7 days`, `36 hours`
/// (`theseus_protocol::window_words`).
pub fn window_words(window_ms: u64) -> String {
    theseus_protocol::window_words(window_ms / 3_600_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: u64 = MINUTE_MS;

    #[test]
    fn a_track_counts_what_each_record_adds_by_the_minute() {
        let mut t = Track::new(100, 0, 0);
        t.note(150, 0, 10 * M + 5, None);
        t.note(170, 0, 10 * M + 30_000, None);
        t.note(200, 0, 12 * M, None);
        assert_eq!(t.minutes, VecDeque::from([(10 * M, 70), (12 * M, 30)]));
        assert_eq!(t.spent_in(12 * M + 1, M), 30);
        assert_eq!(t.spent_in(12 * M + 1, 3 * M), 100);
        // A minute counts while it ends after the span's start: never a
        // minute early, at most a minute late.
        assert_eq!(t.spent_in(14 * M - 1, M), 30);
        assert_eq!(t.spent_in(14 * M, M), 0);
    }

    #[test]
    fn a_lower_spend_or_another_reset_starts_the_window_again() {
        let mut t = Track::new(0, 0, 0);
        t.note(500, 0, M, None);
        t.note(0, 1, 2 * M, None);
        assert_eq!(t.spent_in(3 * M, 10 * M), 0);
        assert_eq!(t.reset_at_ms, Some(2 * M));
        // A reset whose frame also spent: what is spent after it counts.
        t.note(400, 1, 3 * M, None);
        t.note(30, 2, 4 * M, None);
        assert_eq!(t.spent_in(5 * M, 10 * M), 30);
        // Time never goes back within a conversation.
        t.note(40, 2, M, None);
        assert_eq!(t.minutes.back(), Some(&(4 * M, 40)));
    }

    #[test]
    fn the_live_count_goes_after_what_the_rebuild_read_unless_it_saw_a_reset() {
        let mut older = Track::new(0, 0, 0);
        older.note(10, 0, M, None);
        older.note(25, 0, 5 * M, None);
        let mut live = Track::new(25, 0, 5 * M);
        live.note(40, 0, 5 * M + 1, None);
        live.note(41, 0, 9 * M, None);
        live.after(older.clone());
        assert_eq!(
            live.minutes,
            VecDeque::from([(M, 10), (5 * M, 30), (9 * M, 1)])
        );
        let mut reset = Track::new(25, 0, 5 * M);
        reset.note(0, 1, 6 * M, None);
        reset.note(3, 1, 7 * M, None);
        reset.after(older);
        assert_eq!(reset.minutes, VecDeque::from([(7 * M, 3)]));
    }

    /// Each live addition notes what the window held just before it, the
    /// least since it was last taken: a fall below a band between two checks
    /// is seen even when an addition brings the spend back.
    #[test]
    fn an_addition_notes_the_least_the_window_held_before_it() {
        let w = 10 * M;
        let mut t = Track::new(0, 0, 0);
        t.note(60, 0, 0, Some(w));
        t.note(110, 0, 5 * M, Some(w));
        assert_eq!(t.low.take(), Some(0));
        // The 60 leaves the window at 11 minutes; 60 more come at 12.
        t.note(170, 0, 12 * M, Some(w));
        assert_eq!(t.spent_in(12 * M, w), 110);
        assert_eq!(t.low.take(), Some(50), "the window held 50 just before");
        // The rebuild's records note no low.
        t.note(171, 0, 13 * M, None);
        assert_eq!(t.low, None);
    }

    #[test]
    fn a_records_change_is_what_it_added_after_the_one_before() {
        let s = |spent, resets| Seen {
            spent,
            resets,
            at_ms: 0,
        };
        assert_eq!(s(500, 0).grew_since(Some(s(300, 0))), 200);
        assert_eq!(s(500, 0).grew_since(None), 500, "opened here");
        assert_eq!(s(40, 1).grew_since(Some(s(300, 0))), 40, "after a reset");
        assert_eq!(
            s(40, 0).grew_since(Some(s(300, 0))),
            40,
            "a drop is a reset"
        );
    }

    #[test]
    fn a_window_in_words() {
        assert_eq!(window_words(168 * 3_600_000), "7 days");
        assert_eq!(window_words(24 * 3_600_000), "1 day");
        assert_eq!(window_words(36 * 3_600_000), "36 hours");
        assert_eq!(window_words(3_600_000), "1 hour");
    }
}
