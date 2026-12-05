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
//!   window starts again there.
//! - **A start rebuilds it from the WAL, off the start path**: the first read
//!   of a window (`Kernel::limit_spent`, `Kernel::recent_spend`) reads the
//!   execution records of the window and a day before it, by the kind's index,
//!   up to the position the store had when this kernel was made; what is
//!   written after that is the live count's. Behind a `Once`, so a read waits
//!   for the rebuild rather than seeing a part of it, and a store a test just
//!   made reads nothing.
//! - **Exact to the minute**: spend leaves the window a minute at a time, and
//!   the window never holds more than `spent_micros` (what a reset left).

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, Once, PoisonError};

use serde::Deserialize;
use theseus_store::{kinds, NewRecord, Store};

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

/// The window's count. Shared by every view of a kernel.
pub struct SpendWindow {
    /// The limit's window; 0 keeps the whole spend, and counts nothing.
    window_ms: u64,
    /// The store this kernel was made on, which the rebuild reads.
    store: Arc<dyn Store>,
    /// The store's last position when this kernel was made: the rebuild
    /// reads up to it, and the live count is everything after it.
    start_position: u64,
    rebuilt: Once,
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

/// What the start's rebuild read (`Kernel::spend_window_rebuilt`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rebuilt {
    /// Execution records read.
    pub records: u64,
    /// Conversations whose spend it found.
    pub conversations: u64,
    /// The positions it read after, and up to.
    pub after_position: u64,
    pub to_position: u64,
    pub elapsed_ms: u64,
    /// It failed: the window holds only what was written since the start.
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
    /// another reset starts the window again.
    fn note(&mut self, spent: Micros, resets: u32, at_ms: u64) {
        let at = at_ms.max(self.at_ms);
        if resets != self.resets || spent < self.seen {
            self.minutes.clear();
            self.reset_at_ms = Some(at);
            self.seen = 0;
        }
        let grew = spent.saturating_sub(self.seen);
        if grew > 0 {
            let minute = at - at % MINUTE_MS;
            match self.minutes.back_mut() {
                Some((m, s)) if *m == minute => *s = s.saturating_add(grew),
                _ => self.minutes.push_back((minute, grew)),
            }
        }
        (self.seen, self.resets, self.at_ms) = (spent, resets, at);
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

impl SpendWindow {
    pub fn new(window_ms: u64, store: Arc<dyn Store>) -> Self {
        let start_position = store.last_position();
        Self {
            window_ms,
            store,
            start_position,
            rebuilt: Once::new(),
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
    /// not written yet). Nothing when no window is kept.
    pub(crate) fn peek(&self, frame: &[NewRecord]) -> Vec<Noted> {
        if self.window_ms == 0 {
            return Vec::new();
        }
        let mut out = Vec::new();
        for r in frame.iter().filter(|r| r.kind == kinds::EXECUTION) {
            let (Some(id), Some(seen)) = (&r.key, Seen::of(&r.payload)) else {
                continue;
            };
            let known = self.lock().tracks.contains_key(id);
            let before = (!known).then(|| self.before(id, seen));
            out.push(Noted {
                id: id.clone(),
                seen,
                before,
            });
        }
        out
    }

    /// The record of `id` before this one: none (a new execution), or what
    /// it says; one that cannot be read counts as this one, adding nothing.
    fn before(&self, id: &str, seen: Seen) -> Option<Seen> {
        match self.store.latest_by_key(kinds::EXECUTION, id) {
            Ok(None) => None,
            Ok(Some(r)) => Some(Seen::of(&r.payload).unwrap_or(seen)),
            Err(e) => {
                tracing::warn!(execution = id, error = %e, "spend window: the record before was not read; its first change counts nothing");
                Some(seen)
            }
        }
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
            t.note(n.seen.spent, n.seen.resets, now);
            t.prune(now, keep);
        }
        // Never before the rebuild has landed: a conversation let go then
        // would take the rebuild's older count back at the merge.
        if st.rebuilt.is_some() && st.tracks.len() > TRACKS_MAX {
            st.tracks.retain(|_, t| !t.minutes.is_empty());
        }
    }

    /// What `id` spent in the `span_ms` before `now`, once the start's
    /// rebuild has landed.
    fn spent_in(&self, id: &str, now: u64, span_ms: u64) -> Micros {
        let keep = self.keep_ms();
        let mut st = self.lock();
        st.tracks.get_mut(id).map_or(0, |t| {
            t.prune(now, keep);
            t.spent_in(now, span_ms)
        })
    }

    /// The start's rebuild, once: every read of a window waits for it.
    fn ready(&self, now: u64) {
        if self.rebuilt.is_completed() {
            return;
        }
        theseus_store::blocking(|| self.rebuilt.call_once(|| self.rebuild(now)));
    }

    /// Read the window's spend from the WAL, up to `start_position`, and put
    /// what the live count found since after it.
    fn rebuild(&self, now: u64) {
        let t0 = std::time::Instant::now();
        let from_ms = now.saturating_sub(self.keep_ms() + BEFORE_MS);
        let mut report = Rebuilt {
            to_position: self.start_position,
            ..Rebuilt::default()
        };
        let read = self.read(from_ms, &mut report);
        report.elapsed_ms = t0.elapsed().as_millis() as u64;
        let keep = self.keep_ms();
        let mut st = self.lock();
        match read {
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
                    ms = report.elapsed_ms,
                    "spend window: rebuilt from the WAL"
                );
            }
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "spend window: not rebuilt; it holds what was spent since the start");
                report.error = Some(format!("{e:#}"));
            }
        }
        st.rebuilt = Some(report);
    }

    /// Every conversation's spend by minute from the execution records
    /// written from `from_ms` to `start_position`. A conversation's first
    /// record read is where its count starts: it adds nothing.
    fn read(
        &self,
        from_ms: u64,
        report: &mut Rebuilt,
    ) -> anyhow::Result<HashMap<ExecutionId, Track>> {
        let mut tracks: HashMap<ExecutionId, Track> = HashMap::new();
        let end = self.start_position;
        if end == 0 {
            return Ok(tracks);
        }
        let mut after = self.after_position(from_ms, end)?;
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
                    Some(t) => t.note(s.spent, s.resets, s.at_ms),
                    None => {
                        tracks.insert(id.clone(), Track::new(s.spent, s.resets, s.at_ms));
                    }
                }
            }
            if last >= end {
                break;
            }
            after = last;
        }
        Ok(tracks)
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
    /// its spend since it opened or was last reset.
    pub fn limit_spent(&self, e: &Execution) -> Micros {
        if !self.windowed(e) {
            return e.budget.spent_micros;
        }
        let now = self.now_ms();
        self.window.ready(now);
        self.window
            .spent_in(&e.id, now, self.window.window_ms)
            .min(e.budget.spent_micros)
    }

    /// What `e` may still reserve under its limit: `Budget::available`,
    /// with the spend the limit is judged on.
    pub fn room(&self, e: &Execution) -> Micros {
        e.budget.available_with(self.limit_spent(e))
    }

    /// A conversation's spend in the last 24 hours and in the window its
    /// limit counts, for the footer; `None` where the limit counts the whole
    /// spend (a task, a pinned limit, no window), whose footer keeps its total.
    pub fn recent_spend(&self, e: &Execution) -> Option<Recent> {
        let w = &self.window;
        if !self.windowed(e) {
            return None;
        }
        let now = self.now_ms();
        w.ready(now);
        let spent = e.budget.spent_micros;
        Some(Recent {
            day: w.spent_in(&e.id, now, DAY_MS).min(spent),
            window: w.spent_in(&e.id, now, w.window_ms).min(spent),
            window_ms: w.window_ms,
        })
    }

    /// What the start's rebuild of the window read, once it has run.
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
        t.note(150, 0, 10 * M + 5);
        t.note(170, 0, 10 * M + 30_000);
        t.note(200, 0, 12 * M);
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
        t.note(500, 0, M);
        t.note(0, 1, 2 * M);
        assert_eq!(t.spent_in(3 * M, 10 * M), 0);
        assert_eq!(t.reset_at_ms, Some(2 * M));
        // A reset whose frame also spent: what is spent after it counts.
        t.note(400, 1, 3 * M);
        t.note(30, 2, 4 * M);
        assert_eq!(t.spent_in(5 * M, 10 * M), 30);
        // Time never goes back within a conversation.
        t.note(40, 2, M);
        assert_eq!(t.minutes.back(), Some(&(4 * M, 40)));
    }

    #[test]
    fn the_live_count_goes_after_what_the_rebuild_read_unless_it_saw_a_reset() {
        let mut older = Track::new(0, 0, 0);
        older.note(10, 0, M);
        older.note(25, 0, 5 * M);
        let mut live = Track::new(25, 0, 5 * M);
        live.note(40, 0, 5 * M + 1);
        live.note(41, 0, 9 * M);
        live.after(older.clone());
        assert_eq!(
            live.minutes,
            VecDeque::from([(M, 10), (5 * M, 30), (9 * M, 1)])
        );
        let mut reset = Track::new(25, 0, 5 * M);
        reset.note(0, 1, 6 * M);
        reset.note(3, 1, 7 * M);
        reset.after(older);
        assert_eq!(reset.minutes, VecDeque::from([(7 * M, 3)]));
    }

    #[test]
    fn a_window_in_words() {
        assert_eq!(window_words(168 * 3_600_000), "7 days");
        assert_eq!(window_words(24 * 3_600_000), "1 day");
        assert_eq!(window_words(36 * 3_600_000), "36 hours");
        assert_eq!(window_words(3_600_000), "1 hour");
    }
}
