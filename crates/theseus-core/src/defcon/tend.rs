//! DEFCON's tender (issue 87, slice 4): one task after serving that reads the new signal rows, applies the rules of
//! `floor.rs`, asks the judge, writes the rows and the cache, and DMs the owner once per worsening.
//!
//! - **Woken** by the push's observer when a frame holds a row of a watched kind ([`watched`]), and by its own
//!   timer: the next judge slot, the next decay step, the ledger walk, and a minute's poll in case no observer
//!   is installed.
//! - **At start** (design §4.6): the window's rows (30 days) are read, the floor recomputed, and the display serves
//!   the worse of the cache and the floor until the judge answers; a failed recomputation serves 2 and says why in
//!   health. The start is a phase of the daemon's start (`startup.rs`), `defcon`, after serving: begun at its first
//!   attempt, open while the read fails, and ended once a start has run, after the frame it writes (the cache on a
//!   store without one, or a raise). So health says when the start ran and what it found, and a client that counts
//!   frames from outside knows, once the phase has ended, that the start's frame is behind it.
//! - **The open hard signals survive the cache and the window.** Every DEFCON row carries the checkpoint: the open
//!   hard signals after it (ids, kinds, times and source-row kinds; never a row's contents). The start reads the
//!   newest DEFCON row whatever its age, so a hard signal older than the window and a lost cache together still
//!   hold the floor. Until the start has recovered them after a lost or unreadable cache, the display serves
//!   [`super::DEGRADED`] at best and health says why: never 4.
//! - **A read that fails is not a quiet interval.** The cursor and the state stay; no decay and no reading runs; the
//!   display serves [`super::DEGRADED`] at best with the reason in health; the read is tried again shortly. A row
//!   that does not decode fails the read rather than being passed over.
//! - **One frame a move**: the move's row, the META cache and the DM's post, together. A move that could not be
//!   written is kept and written again at the next tick; across a restart, the start's recomputation against the
//!   cache (which the failed frame did not move) raises it again, with its DM.
//! - **The ledger walk** (`theseus_store::chain_walk::verify`), daily and ten minutes after a start, against the
//!   last good head: a broken link writes `ledger.unverified` once, which is the `chain_failed` signal (floor 1).

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock, Weak};
use std::time::Duration;

use anyhow::Result;
use serde_json::{json, Value};
use theseus_protocol::defcon::{DefconStatus, DefconStep};
use theseus_store::{kinds, NewRecord};

use super::floor::{self, NORMAL};
use super::signals::{self, Row, Signal};
use super::words::{self, Reading};
use super::{
    Cache, KeptSignal, Snapshot, State, CACHE_KEY, JUDGE_EVERY_MS, VERIFIED_KEY, WINDOW_MS,
};
use crate::fact::defcon as rows;
use crate::rpc::Core;

/// The minute's poll.
const POLL: Duration = Duration::from_secs(60);
/// A failed read is tried again this soon.
const RETRY_MS: u64 = 10_000;
/// DEFCON's own rows, each carrying the checkpoint of the open hard signals.
const OWN: &[&str] = &[
    "defcon.acked",
    "defcon.decayed",
    "defcon.raised",
    "defcon.read",
];
/// At most this many unwritten moves are kept for the next tick.
const PENDING_MAX: usize = 16;
/// The ledger walk: ten minutes after a start, then daily.
const VERIFY_FIRST_MS: u64 = 10 * 60_000;
const VERIFY_EVERY_MS: u64 = 24 * 3_600_000;
/// The defcon rows the history lists.
const STEPS: &[&str] = &[
    "defcon.raised",
    "defcon.decayed",
    "defcon.acked",
    "defcon.locked",
];
/// The history's length.
const HISTORY: usize = 20;
/// The longest wait, in judge periods, before an unanswered reading is asked again.
const RETRY_MAX: u64 = 16;

/// The judge periods to wait before the next reading, after `unanswered` in a row: 1, 1, 2, 4, ... `RETRY_MAX`.
pub(super) fn retry_after(unanswered: u32) -> u64 {
    (1u64 << unanswered.saturating_sub(1).min(4)).min(RETRY_MAX)
}

/// The tender's state, shared by the footer, the turn's block, `defcon.*` and health.
pub struct DefconTender {
    state: Mutex<State>,
    snap: RwLock<Snapshot>,
    /// Woken by the push's observer.
    pub(crate) wake: Arc<tokio::sync::Notify>,
    last_judge_ms: AtomicU64,
    /// The newest signal time a reading covered.
    judged_through: AtomicU64,
    /// A reading is owed at start, and again after one the judge did not answer. (The acknowledgement's reading is the
    /// state's `ack_permit`.)
    owed: AtomicBool,
    /// The readings in a row the judge did not answer with signals open: the next is asked again, later each time
    /// (issue 93).
    unanswered: AtomicU32,
    next_verify_ms: AtomicU64,
    started: AtomicBool,
    /// The start's phase in the startup log (its index there): begun at the start's first attempt, so a start that
    /// is tried again a minute on keeps the one phase, and ended by the start that runs.
    phase: OnceLock<usize>,
    /// Moves whose frame failed, written again at the next tick (their DM with them).
    pending: Mutex<Vec<Move>>,
    /// The judge's answers, scripted by a test.
    #[cfg(test)]
    pub(crate) scripted:
        Mutex<std::collections::VecDeque<Option<crate::judge::defcon::DefconVerdict>>>,
}

impl Default for DefconTender {
    fn default() -> Self {
        Self {
            state: Mutex::new(State::from_cache(None)),
            snap: RwLock::new(Snapshot::default()),
            wake: Arc::default(),
            last_judge_ms: AtomicU64::new(0),
            judged_through: AtomicU64::new(0),
            owed: AtomicBool::new(false),
            unanswered: AtomicU32::new(0),
            next_verify_ms: AtomicU64::new(u64::MAX),
            started: AtomicBool::new(false),
            phase: OnceLock::new(),
            pending: Mutex::new(Vec::new()),
            #[cfg(test)]
            scripted: Mutex::default(),
        }
    }
}

/// The rows the tender reads: the classifier's, and the owner's marks on the notices some of them are.
fn read_kinds() -> impl Iterator<Item = &'static str> {
    signals::ROWS.iter().copied().chain([super::marks::ROW])
}

/// Whether a ledger row's payload is of a kind the tender reads: a look at its first bytes, on the committing
/// thread, as `push::work::wanted` looks.
pub fn watched(payload: &[u8]) -> bool {
    let head = &payload[..payload.len().min(160)];
    const KEY: &[u8] = b"\"kind\":\"";
    let Some(at) = head.windows(KEY.len()).position(|w| w == KEY) else {
        return false;
    };
    let rest = &head[at + KEY.len()..];
    read_kinds().any(|k| rest.starts_with(k.as_bytes()) && rest.get(k.len()) == Some(&b'"'))
}

impl DefconTender {
    /// The level and its block, as the footer and the turn read them.
    pub fn snapshot(&self) -> Snapshot {
        self.snap
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The footer's item and block, at `now`: the soft count's age is read against it (issue 109), and the tick
    /// publishes at least once a minute, so a soft signal leaves the count within a minute of turning old.
    fn publish(&self, s: &State, now: u64) {
        *self.snap.write().unwrap_or_else(PoisonError::into_inner) = s.snapshot(now);
    }

    /// `defcon.status`'s state part, now.
    pub fn status(&self) -> DefconStatus {
        self.lock().status(theseus_protocol::now_unix_ms())
    }

    /// Whether the start has run (the footer's level is the cache's until then).
    pub fn started(&self) -> bool {
        self.started.load(Ordering::SeqCst)
    }
}

/// The row of a LEDGER record, as the classifier reads it. A row that does not decode is an error, never passed
/// over: a signal row nobody could read must not read as no signal.
pub(super) fn row_of(r: &theseus_store::Record) -> Result<Row> {
    let lr: crate::ledger::LedgerRow = r
        .decode()
        .map_err(|e| anyhow::anyhow!("the ledger row at @{} does not decode: {e:#}", r.position))?;
    Ok(Row {
        position: r.position,
        at_ms: lr.at_unix_ms,
        kind: lr.kind,
        session_id: lr.session_id,
        data: lr.data,
    })
}

/// The newest row of `names`, whatever its age. `Ok(None)` while the index's shape is built; `Ok(Some(None))` when
/// there is none. A newest row that is listed but cannot be read is an error.
fn newest_of(store: &crate::store::Store, names: &[&str]) -> Result<Option<Option<Row>>> {
    let page = theseus_store::Page {
        kind: kinds::LEDGER,
        tags: names
            .iter()
            .map(|n| theseus_store::pages::ledger_kind(n))
            .collect(),
        after: None,
        before: None,
        since_ms: None,
        until_ms: None,
        limit: 1,
    };
    let Some(got) = store.ledger_page(&page)? else {
        return Ok(None);
    };
    anyhow::ensure!(
        got.omitted == 0,
        "the newest DEFCON row is listed and could not be read"
    );
    match got.records.last() {
        Some(r) => Ok(Some(Some(row_of(r)?))),
        None if got.last.is_some() => {
            anyhow::bail!("the newest DEFCON row is listed and could not be read")
        }
        None => Ok(Some(None)),
    }
}

/// The checkpoint a DEFCON row carries: the open hard signals after it. A row without one keeps none.
fn checkpoint_of(r: &Row) -> Result<Vec<KeptSignal>> {
    match r.data.get("hard") {
        None | Some(Value::Null) => Ok(vec![]),
        Some(v) => serde_json::from_value(v.clone()).map_err(|e| {
            anyhow::anyhow!(
                "the DEFCON checkpoint at @{} does not decode: {e}",
                r.position
            )
        }),
    }
}

/// Rows of `names`, after `after` and at or after `since_ms`, oldest first. `None` while the index's shape is
/// still being built after serving.
fn read_after(
    store: &crate::store::Store,
    names: &[&str],
    after: u64,
    since_ms: Option<u64>,
) -> Result<Option<Vec<Row>>> {
    let tags: Vec<String> = names
        .iter()
        .map(|n| theseus_store::pages::ledger_kind(n))
        .collect();
    let mut out = Vec::new();
    let mut after = after;
    loop {
        let page = theseus_store::Page {
            kind: kinds::LEDGER,
            tags: tags.clone(),
            after: Some(after),
            before: None,
            since_ms,
            until_ms: None,
            limit: 256,
        };
        let Some(got) = store.ledger_page(&page)? else {
            return Ok(None);
        };
        // A record the index lists and the log refuses is not an absent row: the read fails, the cursor stays.
        anyhow::ensure!(
            got.omitted == 0,
            "{} ledger row(s) the index lists could not be read",
            got.omitted
        );
        for r in &got.records {
            out.push(row_of(r)?);
        }
        match (got.more, got.last) {
            (true, Some(last)) => after = last,
            _ => break,
        }
    }
    Ok(Some(out))
}

/// The DEFCON input the judge reads: the open signals, with sessions and hosts as aliases.
pub(super) fn input_of(open: &[&Signal], now: u64) -> crate::judge::defcon::DefconInput {
    let mut sessions: Vec<String> = Vec::new();
    let mut hosts: Vec<String> = Vec::new();
    let alias = |list: &mut Vec<String>, word: &str, v: &Option<String>| {
        v.as_ref().map(|id| {
            let n = list.iter().position(|x| x == id).unwrap_or_else(|| {
                list.push(id.clone());
                list.len() - 1
            });
            format!("{word} {}", n + 1)
        })
    };
    let mut ordered: Vec<&&Signal> = open.iter().collect();
    ordered.sort_by_key(|s| s.at_ms);
    crate::judge::defcon::DefconInput {
        signals: ordered
            .into_iter()
            .map(|s| crate::judge::defcon::DefconSignal {
                kind: s.kind.into(),
                minutes_ago: now.saturating_sub(s.at_ms) / 60_000,
                session: alias(&mut sessions, "session", &s.session_id),
                host: alias(&mut hosts, "host", &s.host),
                labels: s.labels.clone(),
                rows: s.rows,
            })
            .collect(),
    }
}

/// A move to write: its row, and whether it worsened the display (then the DM goes with it).
#[derive(Clone)]
struct Move {
    fact: Value,
    kind: theseus_protocol::LedgerKind,
    worse: Option<(u8, u8)>,
}

impl Core {
    /// Start the tender after serving: the start's read, then the loop. Holds the core weakly.
    pub fn defcon_after_serving(self: &Arc<Self>) {
        let degraded = self.defcon_initial();
        let weak = Arc::downgrade(self);
        tokio::spawn(async move { run(weak, degraded).await });
    }

    /// What the footer serves before the start has read the rows: the cache's level and its kept hard signals, one
    /// META read. With no cache, a store that never held a signal or a DEFCON row is honestly normal; any other store
    /// (a lost or unreadable cache) serves [`super::DEGRADED`] at best, saying why, until the start has recovered the
    /// open hard signals from the ledger: never a default 4. Whether it is degraded.
    pub(crate) fn defcon_initial(&self) -> bool {
        let (cache, problem): (Option<Cache>, Option<String>) =
            match self.store.get_meta::<Cache>(CACHE_KEY) {
                Ok(Some(c)) => (Some(c), None),
                Ok(None) => {
                    let mut any: Vec<&str> = signals::ROWS.to_vec();
                    any.extend_from_slice(OWN);
                    match newest_of(&self.store, &any) {
                        Ok(Some(None)) => (None, None),
                        Ok(Some(Some(_))) => (
                            None,
                            Some(
                                "the DEFCON cache is missing: the open hard signals are being recovered from the ledger"
                                    .into(),
                            ),
                        ),
                        Ok(None) | Err(_) => (
                            None,
                            Some(
                                "the DEFCON cache is missing and the ledger could not yet be read: recovering"
                                    .into(),
                            ),
                        ),
                    }
                }
                Err(e) => (
                    None,
                    Some(format!(
                        "the DEFCON cache could not be read ({e:#}): the open hard signals are being recovered from \
                         the ledger"
                    )),
                ),
            };
        let t = &self.runner.defcon;
        let mut s = t.lock();
        *s = State::from_cache(cache.as_ref());
        s.problem = problem;
        t.publish(&s, theseus_protocol::now_unix_ms());
        s.problem.is_some()
    }

    /// The tender's start (design §4.6), on the blocking pool. Its phase of the daemon's start, `defcon`, is begun at
    /// the first attempt and ended here once a start has run, after the frame it writes.
    pub(crate) fn defcon_start(&self, now: u64) {
        let t = &self.runner.defcon;
        let began = std::time::Instant::now();
        let phase = *t
            .phase
            .get_or_init(|| self.startup_log.begin("defcon", true, began));
        t.started.store(false, Ordering::SeqCst);
        let cache_read = self.store.get_meta::<Cache>(CACHE_KEY);
        let cache_bad = cache_read.as_ref().err().map(|e| format!("{e:#}"));
        let cache: Option<Cache> = cache_read.ok().flatten();
        let found = match (&cache_bad, &cache) {
            (Some(_), _) => "unreadable",
            (None, Some(_)) => "read",
            (None, None) => "missing",
        };
        let read = read_window(&self.store, now);
        let mut s = t.lock();
        *s = State::from_cache(cache.as_ref());
        let before = s.level;
        match read {
            Ok(Some(w)) => {
                restore(&mut s, &w.own, w.newest.as_ref(), cache.is_none());
                s.keep(&w.checkpoint);
                s.take(w.sig, now);
                s.problem = None;
                let fl = s.floor();
                s.level = s.level.min(fl);
                s.reading = if s.level < before {
                    Reading::Start
                } else {
                    s.reading
                };
                if s.open().is_empty() {
                    s.level = s.level.min(NORMAL);
                } else {
                    t.owed.store(true, Ordering::SeqCst);
                }
            }
            Ok(None) | Err(_) => {
                let why = match &read {
                    Err(e) => format!("the signal rows could not be read at start: {e:#}"),
                    _ => "the ledger's index was not ready at start".into(),
                };
                tracing::warn!(why = %why, "defcon: the start's recomputation failed; the display serves Guarded");
                // The display serves DEGRADED at best (`State::shown`) while the problem stands.
                s.problem = Some(why);
            }
        }
        t.publish(&s, now);
        if s.problem.is_some() {
            // The fallback Guarded is the display's alone: no row, no cache, so a passing fault leaves nothing that
            // outlives it. The start is not done: the next tick tries it again, and its phase stays open.
            return;
        }
        if let Some(e) = cache_bad {
            tracing::warn!(error = %e, "defcon: the cache did not decode; recovered from the ledger and written again");
        }
        let worse = (s.level < before).then_some((before, s.level));
        let open_ids: Vec<String> = s.open().iter().map(|x| x.id.clone()).collect();
        let open = open_ids.len();
        let fl = s.floor();
        t.started.store(true, Ordering::SeqCst);
        t.next_verify_ms
            .store(now + VERIFY_FIRST_MS, Ordering::SeqCst);
        if let Some((from, to)) = worse {
            let fact = json!({"from": from, "to": to, "floor": fl, "signals": open_ids,
                "why": "at start: the worse of the cache and the recomputed floor"});
            let m = Move {
                fact,
                kind: theseus_protocol::LedgerKind::DefconRaised,
                worse: Some((from, to)),
            };
            // Under the state's lock, so no older move's cache can land after a newer one's.
            self.defcon_write(&s, vec![m], now);
        } else if cache.is_none() {
            // A missing or unreadable cache is written again (the cache alone), so the next start has one.
            self.defcon_write(&s, vec![], now);
        }
        // After that frame, never before it: whoever waits for the phase's end does not meet the frame after it.
        self.startup_log.end(
            phase,
            json!({"level": s.level, "floor": fl, "open": open, "cache": found}),
        );
    }

    /// One tick: new rows, the floor, decay, then a reading if one is owed and the minute allows. The next time
    /// the tick wants to run.
    pub(crate) async fn defcon_tick(self: &Arc<Self>, now: u64) -> u64 {
        let c = self.clone();
        let due = tokio::task::spawn_blocking(move || c.defcon_step(now))
            .await
            .unwrap_or(now + POLL.as_millis() as u64);
        let t = &self.runner.defcon;
        if t.lock().problem.is_some() {
            // The level cannot be computed: no reading may move it until the rows read again.
            return due;
        }
        let judge_at = t.last_judge_ms.load(Ordering::SeqCst)
            + JUDGE_EVERY_MS * retry_after(t.unanswered.load(Ordering::SeqCst));
        let owed = self.defcon_owed();
        if owed && now >= judge_at {
            self.defcon_read(now).await;
        }
        if now >= t.next_verify_ms.load(Ordering::SeqCst) {
            t.next_verify_ms
                .store(now + VERIFY_EVERY_MS, Ordering::SeqCst);
            let c = self.clone();
            let _ = tokio::task::spawn_blocking(move || c.defcon_verify(now)).await;
        }
        let mut next = due.min(t.next_verify_ms.load(Ordering::SeqCst));
        if owed && now < judge_at {
            next = next.min(judge_at);
        }
        next
    }

    /// Whether a reading is owed: a signal newer than the last reading, the owner's acknowledgement with signals
    /// still open, or the start, with a signal open.
    fn defcon_owed(&self) -> bool {
        let t = &self.runner.defcon;
        let mut s = t.lock();
        if s.open().is_empty() {
            t.owed.store(false, Ordering::SeqCst);
            s.ack_permit = None;
            return false;
        }
        if s.ack_permit.is_some() {
            return true;
        }
        let newest = s.open().iter().map(|x| x.at_ms).max().unwrap_or(0);
        t.owed.load(Ordering::SeqCst) || newest > t.judged_through.load(Ordering::SeqCst)
    }

    /// The blocking half of a tick: the new rows, the floor's move, and the clock's. The next decay time.
    pub(crate) fn defcon_step(&self, now: u64) -> u64 {
        let t = &self.runner.defcon;
        if !t.started() {
            self.defcon_start(now);
            if !t.started() {
                // The start's read failed: the display serves Guarded and health says why; try again in a minute.
                return now + POLL.as_millis() as u64;
            }
        }
        self.defcon_retry(now);
        let cursor = t.lock().cursor;
        let fresh = match read_after(&self.store, &read_kinds().collect::<Vec<_>>(), cursor, None) {
            Ok(Some(r)) => r,
            failed => {
                // Not a quiet interval: the cursor and the state stay, nothing decays or improves, the display
                // serves DEGRADED at best with the reason in health, and the read is tried again shortly.
                let why = match failed {
                    Err(e) => format!("the new signal rows could not be read: {e:#}"),
                    _ => "the ledger's index was not ready for the new signal rows".into(),
                };
                tracing::warn!(why = %why, "defcon: the new signal rows were not read; the display serves Guarded");
                let mut s = t.lock();
                s.problem = Some(why);
                t.publish(&s, now);
                return now + RETRY_MS;
            }
        };
        let mut s = t.lock();
        s.problem = None;
        if !fresh.is_empty() {
            s.take(fresh, now);
        }
        let mut moves = vec![];
        // The floor moves the display at once, before the judge answers.
        let fl = s.floor();
        if fl < s.level {
            let from = s.level;
            s.level = fl;
            s.reading = Reading::Floor;
            let ids: Vec<String> = s
                .open()
                .iter()
                .filter(|x| x.hard)
                .map(|x| x.id.clone())
                .collect();
            moves.push(Move {
                fact: json!({"from": from, "to": fl, "floor": fl, "signals": ids, "why": "a hard signal sets the floor"}),
                kind: theseus_protocol::LedgerKind::DefconRaised,
                worse: Some((from, fl)),
            });
        }
        // The clock.
        let (_, soft) = s.counts();
        if let Some((to, clears)) = floor::decay(s.level, fl, s.quiet_ms(now), soft) {
            let from = s.level;
            let quiet = s.quiet_ms(now);
            s.level = to;
            s.reading = Reading::Decay;
            s.last_step_ms = now;
            if clears {
                s.last_clear_ms = now;
                s.concern = None;
            }
            moves.push(Move {
                fact: json!({"from": from, "to": to, "quiet_ms": quiet, "cleared": clears}),
                kind: theseus_protocol::LedgerKind::DefconDecayed,
                worse: None,
            });
        }
        let next_decay = {
            let (_, soft) = s.counts();
            let quiet = s.quiet_ms(now);
            let need = match s.level {
                3 => Some(floor::WATCH_QUIET_MS),
                NORMAL if soft > 0 => Some(floor::WATCH_QUIET_MS),
                2 if s.floor() == NORMAL => Some(floor::GUARDED_QUIET_MS),
                _ => None,
            };
            need.map_or(u64::MAX, |n| now + n.saturating_sub(quiet).max(1_000))
        };
        t.publish(&s, now);
        if !moves.is_empty() {
            self.defcon_write(&s, moves, now);
        }
        drop(s);
        next_decay.min(now + POLL.as_millis() as u64)
    }

    /// Ask the judge over the open signals and apply its reading (or its silence).
    pub(crate) async fn defcon_read(self: &Arc<Self>, now: u64) {
        let t = &self.runner.defcon;
        let (input, newest, permit, through) = {
            let mut s = t.lock();
            // The first reading after the acknowledgement takes its permit, whatever it finds.
            let permit = s.ack_permit.take();
            let open = s.open();
            (
                input_of(&open, now),
                open.iter().map(|x| x.at_ms).max().unwrap_or(0),
                permit,
                s.closed_through,
            )
        };
        t.owed.store(false, Ordering::SeqCst);
        t.last_judge_ms.store(now, Ordering::SeqCst);
        t.judged_through.store(newest, Ordering::SeqCst);
        let asked = !input.signals.is_empty();
        let verdict = if asked {
            self.defcon_judge(input).await
        } else {
            None
        };
        // A reading the judge did not answer is owed again, so the display does not stay on "the judge did not
        // answer" while the judge is up (issue 93): a minute on, then twice as long each time, at most RETRY_MAX
        // minutes. The retry reads the signals open then, and writes its own `defcon.read`.
        if asked && verdict.is_none() {
            t.unanswered.fetch_add(1, Ordering::SeqCst);
            t.owed.store(true, Ordering::SeqCst);
        } else {
            t.unanswered.store(0, Ordering::SeqCst);
        }
        let c = self.clone();
        let _ = tokio::task::spawn_blocking(move || {
            c.defcon_apply_bound(verdict, permit, through, now)
        })
        .await;
    }

    /// The judge's answer: `defcon.v1`, or a test's scripted one.
    async fn defcon_judge(
        &self,
        input: crate::judge::defcon::DefconInput,
    ) -> Option<crate::judge::defcon::DefconVerdict> {
        #[cfg(test)]
        {
            let next = self
                .runner
                .defcon
                .scripted
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .pop_front();
            if let Some(v) = next {
                return v;
            }
        }
        self.runner.judge.judge_defcon(input).await
    }

    /// [`Core::defcon_apply_bound`], for the tests: `after_ack` binds the permit to the signals open now.
    #[cfg(test)]
    pub(crate) fn defcon_apply(
        &self,
        verdict: Option<crate::judge::defcon::DefconVerdict>,
        after_ack: bool,
        now: u64,
    ) {
        let permit = after_ack.then(|| self.runner.defcon.lock().open_ids());
        let through = self.runner.defcon.lock().closed_through;
        self.defcon_apply_bound(verdict, permit, through, now);
    }

    /// A reading applied under the rules: it can only worsen the display, unless it was made after the owner's
    /// acknowledgement over exactly the signals open after it (`permit`), with the level computable. `through` is the
    /// reset's bound when the reading began: a reading the owner's reset overtook read signals he has closed, so it moves
    /// nothing and only its row is written.
    pub(crate) fn defcon_apply_bound(
        &self,
        verdict: Option<crate::judge::defcon::DefconVerdict>,
        permit: Option<Vec<String>>,
        through: u64,
        now: u64,
    ) {
        let t = &self.runner.defcon;
        let mut s = t.lock();
        if s.closed_through != through {
            let fact = json!({"from": s.level, "to": s.level, "floor": s.floor(),
                "outcome": "the owner reset DEFCON during the reading", "after_ack": false,
                "judged": verdict.as_ref().map(|v| v.level),
                "pack": crate::judge::defcon::PACK,
                "judgment": verdict.as_ref().map(|v| v.judgment.clone())});
            let read = Move {
                fact,
                kind: theseus_protocol::LedgerKind::DefconRead,
                worse: None,
            };
            self.defcon_write(&s, vec![read], now);
            return;
        }
        let after_ack = s.problem.is_none() && permit.as_ref().is_some_and(|p| *p == s.open_ids());
        let (hard, soft, fl, ids, empty) = {
            let open = s.open();
            let hard = open.iter().filter(|x| x.hard).count();
            let ids: Vec<String> = open.iter().map(|x| x.id.clone()).collect();
            (
                hard,
                open.len() - hard,
                floor::floor(open.iter().copied()),
                ids,
                open.is_empty(),
            )
        };
        let judged = verdict.as_ref().map(|v| floor::judged(v.level, hard, fl));
        let reading = floor::reading(judged, fl, !empty);
        let from = s.level;
        let to = floor::next(from, reading, fl, after_ack);
        let outcome = match (&verdict, empty) {
            (_, true) => "no open signal",
            (Some(_), _) => "answered",
            (None, _) => "the judge did not answer",
        };
        if to != from || verdict.is_some() || after_ack {
            s.reading = match (&verdict, empty) {
                (_, true) => Reading::Code,
                (Some(_), _) => Reading::Jev,
                (None, _) => Reading::Unanswered,
            };
            s.concern = verdict.as_ref().and_then(|v| v.concern.clone());
        }
        s.level = to;
        let mut moves = vec![Move {
            fact: json!({"from": from, "to": to, "judged": judged, "concern": s.concern, "floor": fl,
                "outcome": outcome, "after_ack": after_ack,
                "ack_permit_stale": permit.is_some() && !after_ack, "hard_open": hard, "soft": soft,
                "pack": crate::judge::defcon::PACK,
                "judgment": verdict.as_ref().map(|v| v.judgment.clone())}),
            kind: theseus_protocol::LedgerKind::DefconRead,
            worse: None,
        }];
        if to < from {
            moves.push(Move {
                fact: json!({"from": from, "to": to, "floor": fl, "signals": ids, "why": outcome}),
                kind: theseus_protocol::LedgerKind::DefconRaised,
                worse: Some((from, to)),
            });
        }
        t.publish(&s, now);
        self.defcon_write(&s, moves, now);
    }

    /// Write again the moves whose frame failed, under the state's lock (so the cache is the newest state's).
    fn defcon_retry(&self, now: u64) {
        let t = &self.runner.defcon;
        let moves = std::mem::take(&mut *t.pending.lock().unwrap_or_else(PoisonError::into_inner));
        if moves.is_empty() {
            return;
        }
        let s = t.lock();
        self.defcon_write(&s, moves, now);
    }

    /// One frame: the moves' rows (each carrying the checkpoint of the open hard signals), the cache, and a DM for
    /// a worsening. A write that fails is said in the log and kept, so the next tick writes it again, its DM
    /// included; the display has moved in memory either way, and a restart's recomputation against the unmoved
    /// cache raises it again.
    fn defcon_write(&self, s: &State, moves: Vec<Move>, now: u64) {
        let checkpoint = json!(s.checkpoint());
        let go = || -> Result<Option<theseus_kernel::Action>> {
            let mut records: Vec<NewRecord> = Vec::new();
            let mut worse: Option<(u8, u8)> = None;
            for m in &moves {
                let mut fact = m.fact.clone();
                fact["hard"] = checkpoint.clone();
                records.push(row_record(m.kind, &fact)?);
                if let Some(w) = m.worse {
                    worse = Some((worse.map_or(w.0, |x| x.0), w.1));
                }
            }
            records.push(NewRecord::json(
                kinds::META,
                Some(CACHE_KEY),
                &s.cache(now),
            )?);
            let mut post = None;
            if let Some((from, to)) = worse.filter(|_| self.runner.place_rule.owner_dm_bound()) {
                let (staged, more) = self
                    .outbox
                    .stage_to_operator(None, dm_body(s, from, to, now))?;
                records.extend(more);
                post = Some(staged);
            }
            self.store.append(&records)?;
            Ok(post)
        };
        match go() {
            Ok(Some(p)) => self.outbox.posted(&p),
            Ok(None) => {}
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "defcon: a move was not written; kept for the next tick");
                let mut pending = self
                    .runner
                    .defcon
                    .pending
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                pending.extend(moves);
                let over = pending.len().saturating_sub(PENDING_MAX);
                // The queue is bounded by dropping its oldest moves; a worsening among them is carried onto the
                // oldest move kept, so its DM is not lost with it.
                let dropped: Option<(u8, u8)> = pending
                    .drain(..over)
                    .filter_map(|m| m.worse)
                    .reduce(join_worse);
                if let (Some(w), Some(first)) = (dropped, pending.first_mut()) {
                    first.worse = Some(first.worse.map_or(w, |x| join_worse(w, x)));
                }
            }
        }
    }

    /// The ledger walk against the last good head; a broken link writes `ledger.unverified` once.
    pub(crate) fn defcon_verify(&self, now: u64) {
        let inner = self.store.inner();
        if inner.index_gap().is_some() {
            // A hole and a removed row look the same while the index has a gap: walk again tomorrow.
            return;
        }
        #[derive(serde::Serialize, serde::Deserialize, Default)]
        struct Verified {
            seq: u64,
            digest: String,
            #[serde(default)]
            broken_at: Option<u64>,
        }
        let last: Verified = self
            .store
            .get_meta(VERIFIED_KEY)
            .ok()
            .flatten()
            .unwrap_or_default();
        let anchor = (!last.digest.is_empty()).then(|| theseus_store::chain_walk::Anchor {
            seq: last.seq,
            digest: last.digest.clone(),
        });
        let report = match theseus_store::chain_walk::verify(inner.as_ref(), None, anchor) {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "defcon: the ledger walk did not run");
                return;
            }
        };
        let write = || -> Result<()> {
            match (&report.broken, &report.head) {
                (Some(b), _) => {
                    if last.broken_at == Some(b.position) {
                        return Ok(());
                    }
                    let fact = json!({"position": b.position, "kind": b.kind, "seq": b.seq,
                        "fault": b.fault.word(), "at_ms": now});
                    let mark = Verified {
                        broken_at: Some(b.position),
                        ..last
                    };
                    self.store.append(&[
                        row_record(theseus_protocol::LedgerKind::LedgerUnverified, &fact)?,
                        NewRecord::json(kinds::META, Some(VERIFIED_KEY), &mark)?,
                    ])?;
                    self.runner.defcon.wake.notify_one();
                }
                (None, Some(h)) => {
                    let mark = Verified {
                        seq: h.link.seq,
                        digest: theseus_store::chain::hex(&h.link.digest),
                        broken_at: last.broken_at,
                    };
                    self.store.put_meta(VERIFIED_KEY, &mark)?;
                }
                (None, None) => {}
            }
            Ok(())
        };
        if let Err(e) = write() {
            tracing::warn!(error = %format!("{e:#}"), "defcon: the ledger walk's result was not written");
        }
    }

    /// `defcon.status`: the state, and the newest steps from the rows.
    pub fn defcon_status(&self) -> DefconStatus {
        let mut st = self.runner.defcon.status();
        let since = theseus_protocol::now_unix_ms().saturating_sub(WINDOW_MS);
        if let Ok(Some(rows)) = read_after(&self.store, STEPS, 0, Some(since)) {
            st.history = rows
                .iter()
                .rev()
                .take(HISTORY)
                .map(|r| DefconStep {
                    at_ms: r.at_ms,
                    kind: r.kind.clone(),
                    from: r.data["from"].as_u64().unwrap_or(0) as u8,
                    to: r.data["to"].as_u64().unwrap_or(0) as u8,
                    why: step_why(r),
                })
                .collect();
        }
        st
    }

    /// The owner's acknowledgement, after the press was judged his (`rpc/defcon.rs`): the named hard signals (or
    /// every open one the card listed, `before_ms` bounding them), one `defcon.acked` row, the display recomputed
    /// under the floor, and a reading owed that may improve it. It locks and unlocks nothing.
    pub(crate) fn defcon_acknowledge(
        &self,
        ids: Option<Vec<String>>,
        before_ms: Option<u64>,
        by: &str,
        via: &str,
        now: u64,
    ) -> Result<Vec<String>> {
        let t = &self.runner.defcon;
        // Every open one the card listed, or the ones named (a `before_ms` with names only bounds them).
        let all = ids.is_none() && before_ms.is_some();
        let mut s = t.lock();
        let open_hard: Vec<String> = s
            .open()
            .iter()
            .filter(|x| x.hard && before_ms.is_none_or(|b| x.at_ms <= b))
            .map(|x| x.id.clone())
            .collect();
        let acked: Vec<String> = match ids {
            Some(ids) => {
                for id in &ids {
                    anyhow::ensure!(
                        open_hard.contains(id),
                        "{id} is not an open hard signal (`theseus defcon` lists them)"
                    );
                }
                ids
            }
            None => open_hard,
        };
        let from = s.level;
        let before_ack = s.clone();
        for id in &acked {
            s.acked.insert(id.clone());
        }
        let (fl, any_open) = {
            let open = s.open();
            (floor::floor(open.iter().copied()), !open.is_empty())
        };
        // Until the judge reads what is left: the floor, and Watch while anything stays open; normal with nothing.
        let to = floor::reading(None, fl, any_open);
        s.level = to;
        s.last_step_ms = now;
        if !any_open {
            s.last_clear_ms = now;
            s.concern = None;
            s.reading = Reading::Code;
        }
        // The reading the acknowledgement owes, bound to exactly the signals still open after it.
        s.ack_permit = any_open.then(|| s.open_ids());
        let fact = json!({"signals": acked, "all": all, "by": by, "via": via, "from": from, "to": to,
            "hard": s.checkpoint()});
        // Written under the state's lock; the display moves only once the row is written.
        let written =
            row_record(theseus_protocol::LedgerKind::DefconAcked, &fact).and_then(|row| {
                let cache = NewRecord::json(kinds::META, Some(CACHE_KEY), &s.cache(now))?;
                self.store.append(&[row, cache])
            });
        if let Err(e) = written {
            *s = before_ack;
            return Err(e);
        }
        t.publish(&s, now);
        drop(s);
        if any_open {
            // The owed reading runs at once, not at the next minute's slot.
            t.last_judge_ms.store(0, Ordering::SeqCst);
        }
        t.wake.notify_one();
        Ok(acked)
    }

    /// The owner's reset to normal, after the press was judged his (`reset.rs`): of the hard signals its card named
    /// (`hard`) those still open are acknowledged, and every open soft one raised by a row up to `through` is closed, in
    /// one `defcon.acked` row. The level is the floor's own reading of what is left. It locks and unlocks nothing.
    /// Refused while the level cannot be computed. With nothing left to close and the level normal, nothing is written.
    pub(crate) fn defcon_reset(
        &self,
        hard: &[String],
        through: u64,
        by: &str,
        via: &str,
        now: u64,
    ) -> Result<super::reset::Closed> {
        let t = &self.runner.defcon;
        anyhow::ensure!(
            t.started(),
            "DEFCON has not read its signals yet since the daemon started"
        );
        let mut s = t.lock();
        if let Some(why) = &s.problem {
            anyhow::bail!("DEFCON's level cannot be computed now ({why})");
        }
        let before = s.clone();
        let was_open = s.open_ids();
        for id in hard.iter().filter(|id| was_open.contains(id)) {
            s.acked.insert(id.clone());
        }
        s.closed_through = s.closed_through.max(through);
        let left = s.open_ids();
        let (hard, soft): (Vec<String>, Vec<String>) = was_open
            .into_iter()
            .filter(|id| !left.contains(id))
            .partition(|id| hard.contains(id));
        let from = s.level;
        let any_open = !left.is_empty();
        let to = floor::reading(None, s.floor(), any_open);
        let closed = super::reset::Closed {
            hard,
            soft,
            from,
            level: to,
        };
        if closed.hard.is_empty() && closed.soft.is_empty() && (any_open || from == to) {
            // Everything the card covered was closed since: the display is what the signals still open make it.
            *s = before;
            return Ok(super::reset::Closed {
                level: from,
                ..closed
            });
        }
        s.level = to;
        s.last_step_ms = now;
        // The concern and who read it were of the signals just closed.
        s.concern = None;
        s.reading = Reading::Code;
        // A reading owed over exactly what is left, as after an acknowledgement.
        s.ack_permit = any_open.then_some(left);
        let fact = json!({"reset": true, "signals": closed.hard, "soft": closed.soft,
            "soft_through": s.closed_through, "all": true, "by": by, "via": via, "from": from, "to": to,
            "hard": s.checkpoint()});
        // Written under the state's lock; the display moves only once the row is written.
        let written =
            row_record(theseus_protocol::LedgerKind::DefconAcked, &fact).and_then(|row| {
                let cache = NewRecord::json(kinds::META, Some(CACHE_KEY), &s.cache(now))?;
                self.store.append(&[row, cache])
            });
        if let Err(e) = written {
            *s = before;
            return Err(e);
        }
        t.publish(&s, now);
        drop(s);
        if any_open {
            // The owed reading runs at once, not at the next minute's slot.
            t.last_judge_ms.store(0, Ordering::SeqCst);
        }
        t.wake.notify_one();
        Ok(closed)
    }

    /// The owner's Lock, after the press was judged his: a `defcon.locked` row, which is the `owner_lock` signal
    /// (floor 1) until he acknowledges it. It closes nothing.
    pub(crate) fn defcon_lock(&self, by: &str, via: &str) -> Result<()> {
        let from = self.runner.defcon.lock().level;
        let fact = json!({"by": by, "via": via, "from": from, "to": 1});
        self.store.append(&[row_record(
            theseus_protocol::LedgerKind::DefconLocked,
            &fact,
        )?])?;
        let now = theseus_protocol::now_unix_ms();
        self.defcon_step(now);
        Ok(())
    }
}

/// The weekly digest's DEFCON line: how many times it worsened in `since..until`, and how each ended (the owner
/// acknowledged it, it decayed, or it is still open). Fixed words; an empty week says so in one line.
pub fn week_words(rows: &[Row], since: u64, until: u64) -> String {
    let raised: Vec<&Row> = rows
        .iter()
        .filter(|r| r.kind == "defcon.raised" && (since..until).contains(&r.at_ms))
        .collect();
    if raised.is_empty() {
        return "DEFCON: it did not worsen this week.\n".into();
    }
    let (mut acked, mut decayed, mut open) = (0, 0, 0);
    for w in &raised {
        let to = w.data["to"].as_u64().unwrap_or(4);
        let ended = rows.iter().find(|r| {
            r.at_ms > w.at_ms
                && matches!(r.kind.as_str(), "defcon.acked" | "defcon.decayed")
                && r.data["to"].as_u64().unwrap_or(0) > to
        });
        match ended.map(|r| r.kind.as_str()) {
            Some("defcon.acked") => acked += 1,
            Some(_) => decayed += 1,
            None => open += 1,
        }
    }
    format!(
        "DEFCON: it worsened {} time{} this week; {acked} cleared by your acknowledgement, {decayed} decayed, {open} \
         still open (`theseus defcon`).\n",
        raised.len(),
        if raised.len() == 1 { "" } else { "s" }
    )
}

impl Core {
    /// [`week_words`] for the week, from the rows.
    pub fn defcon_week(&self, since: u64, until: u64) -> String {
        match read_after(&self.store, STEPS, 0, Some(since)) {
            Ok(Some(rows)) => week_words(&rows, since, until),
            _ => "DEFCON: this week's moves could not be read.\n".into(),
        }
    }
}

/// The start's read: the signal rows of the window, DEFCON's own rows of the window, and the newest DEFCON row
/// whatever its age with its checkpoint of the open hard signals.
struct Window {
    sig: Vec<Row>,
    own: Vec<Row>,
    newest: Option<Row>,
    checkpoint: Vec<KeptSignal>,
}

/// [`Window`]; `None` while the index's shape is built.
fn read_window(store: &crate::store::Store, now: u64) -> Result<Option<Window>> {
    let since = Some(now.saturating_sub(WINDOW_MS));
    let Some(sig) = read_after(store, &read_kinds().collect::<Vec<_>>(), 0, since)? else {
        return Ok(None);
    };
    let Some(own) = read_after(store, OWN, 0, since)? else {
        return Ok(None);
    };
    // The checkpoint is read whatever its age: a hard signal holds until the owner acknowledges it, however long
    // after the window that is, and with no cache.
    let Some(newest) = newest_of(store, OWN)? else {
        return Ok(None);
    };
    let checkpoint = match &newest {
        Some(r) => checkpoint_of(r)?,
        None => vec![],
    };
    Ok(Some(Window {
        sig,
        own,
        newest,
        checkpoint,
    }))
}

/// What the start takes from DEFCON's own rows: the acknowledged signals, the resets' bound, and, when the cache is lost, the newest
/// move's level (so a lost cache cannot improve the display; the newest DEFCON row's when the window holds none)
/// and the clocks' last steps.
fn restore(s: &mut State, own: &[Row], newest: Option<&Row>, cache_lost: bool) {
    for r in own.iter().filter(|r| r.kind == "defcon.acked") {
        for id in r.data["signals"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            s.acked.insert(id.to_string());
        }
        // A reset's bound on the soft signals it closed: read from its row whether or not the cache is there.
        if let Some(through) = r.data["soft_through"].as_u64() {
            s.closed_through = s.closed_through.max(through);
        }
    }
    if !cache_lost {
        return;
    }
    let newest_to = own
        .iter()
        .rev()
        .find_map(|r| r.data["to"].as_u64())
        .or_else(|| newest.and_then(|r| r.data["to"].as_u64()));
    if let Some(to) = newest_to {
        s.level = theseus_protocol::defcon::shown(u8::try_from(to).unwrap_or(1));
    }
    let step = |r: &&Row| matches!(r.kind.as_str(), "defcon.decayed" | "defcon.acked");
    s.last_step_ms = own.iter().filter(step).map(|r| r.at_ms).max().unwrap_or(0);
    s.last_clear_ms = own
        .iter()
        .filter(step)
        // A reset closes by its bound, never by its time: a signal raised between its card and its press stays open.
        .filter(|r| r.data["to"] == 4 && r.data["soft_through"].is_null())
        .map(|r| r.at_ms)
        .max()
        .unwrap_or(0);
}

/// Two worsenings as one: from the earlier's start to the worse end.
fn join_worse(a: (u8, u8), b: (u8, u8)) -> (u8, u8) {
    (a.0, a.1.min(b.1))
}

fn row_record(kind: theseus_protocol::LedgerKind, data: &Value) -> Result<NewRecord> {
    use theseus_protocol::LedgerKind as K;
    match kind {
        K::DefconRaised => crate::fact::row(&rows::DefconRaised(data), None, None),
        K::DefconRead => crate::fact::row(&rows::DefconRead(data), None, None),
        K::DefconDecayed => crate::fact::row(&rows::DefconDecayed(data), None, None),
        K::DefconAcked => crate::fact::row(&rows::DefconAcked(data), None, None),
        K::DefconLocked => crate::fact::row(&rows::DefconLocked(data), None, None),
        K::LedgerUnverified => crate::fact::row(&rows::LedgerUnverified(data), None, None),
        other => anyhow::bail!("defcon writes no {} row", other.as_str()),
    }
}

/// A step's why, in fixed words.
fn step_why(r: &Row) -> String {
    match r.kind.as_str() {
        "defcon.raised" => match r.data["why"].as_str() {
            Some("a hard signal sets the floor") => "a hard signal set the floor".into(),
            Some("answered") => "Jev's reading".into(),
            Some("the judge did not answer") => "the judge did not answer".into(),
            _ => "worsened".into(),
        },
        "defcon.decayed" => "soft signals quiet long enough".into(),
        "defcon.acked" => format!(
            "{} by {}",
            if r.data["reset"] == true {
                "reset to normal"
            } else {
                "acknowledged"
            },
            r.data["by"]
                .as_str()
                .unwrap_or("the owner")
                .chars()
                // plain cut: the label of who pressed (a surface's word), never a value
                .take(60)
                .collect::<String>()
        ),
        "defcon.locked" => "the owner pressed Lock".into(),
        _ => String::new(),
    }
}

/// The DM for a worsening: an Alert, one per step, naming the rows (design §4.7). Fixed words only; the card's
/// Acknowledge button carries the time the card was made, so a press clears the hard signals it listed and no later
/// one.
fn dm_body(s: &State, from: u8, to: u8, now: u64) -> Value {
    use theseus_protocol::defcon::name;
    let open = s.open();
    let mut list: Vec<String> = open
        .iter()
        .rev()
        .take(8)
        .map(|x| {
            format!(
                "- {}, at {}{}",
                words::risk(x.kind),
                crate::push::hm(x.at_ms),
                if x.hard { " (a sure sign)" } else { "" },
            )
        })
        .collect();
    if open.len() > 8 {
        list.push(format!("- and {} more", open.len() - 8));
    }
    let meaning = words::meaning(to, s.reading, s.concern.as_deref(), &open);
    let hard = open.iter().any(|x| x.hard);
    let mut body = format!("{meaning}\n{}", list.join("\n"));
    body.push_str("\nThis only tells you: nothing is closed by it.");
    if hard {
        body.push_str("\nPress **Acknowledge** once you have looked: it clears this, and locks and unlocks nothing.");
    }
    let title = format!(
        "Theseus sees more to worry about: DEFCON {to} ({})",
        name(to)
    );
    let trigger = format!("It was DEFCON {from} ({}).", name(from));
    let rows: Vec<String> = (open.iter().rev().take(8))
        .map(|x| format!("{} `{}`", x.kind, x.row))
        .collect();
    let text = crate::owner_note::note(crate::owner_note::Kind::Alert, &title, &trigger, &body);
    json!({
        "kind": "defcon",
        "text": crate::owner_note::detailed(&text, &["`theseus defcon`, `theseus defcon ack`", &rows.join(", ")]),
        "level": to,
        "hard": hard,
        "card_ms": now,
    })
}

/// [`dm_body`], for the tests.
#[cfg(test)]
pub(crate) fn dm_body_for_tests(s: &State, from: u8, to: u8, now: u64) -> Value {
    dm_body(s, from, to, now)
}

/// The loop: the start, then a tick at each wake or due time.
async fn run(weak: Weak<Core>, degraded: bool) {
    let wake = match weak.upgrade() {
        Some(c) => c.runner.defcon.wake.clone(),
        None => return,
    };
    // Two seconds after serving, as the index tender starts: the window's read is never on the start's path. A
    // degraded display (a lost cache) recovers at once instead.
    let mut due = theseus_protocol::now_unix_ms() + if degraded { 0 } else { 2_000 };
    loop {
        let now = theseus_protocol::now_unix_ms();
        if due > now {
            let wait = Duration::from_millis((due - now).min(POLL.as_millis() as u64));
            tokio::select! {
                () = wake.notified() => {}
                () = tokio::time::sleep(wait) => {}
            }
        }
        let Some(core) = weak.upgrade() else { return };
        due = core.defcon_tick(theseus_protocol::now_unix_ms()).await;
    }
}
