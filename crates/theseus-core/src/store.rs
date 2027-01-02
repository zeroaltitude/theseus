//! The kernel's view of storage: sessions, ledger rows, and small runtime
//! state, written through `theseus_store::WalStore` (spec §6, M1 Keel).
//!
//! Every write is a WAL frame, in the index when the call returns and durable
//! once its sync, or any later frame's, has returned Ok (theseus-7yhp: the
//! store's writer answers before it syncs, so a turn's model request leaves
//! while the disk works). Sessions and meta are "latest by key"; the ledger
//! is an append-only kind. The index is rebuilt from the WAL on open if it
//! lost anything, so this module never has to think about recovery.
//!
//! A turn writes through its own handle (`for_turn`), and so does the kernel
//! for it (`shared`, into `Kernel::view`). Such a handle keeps the turn's
//! observability rows (`defer`) and puts them at the front of the next frame
//! it commits, whoever commits it (theseus-qa0: every frame is an fdatasync).
//! A row deferred with `defer_waiting` on a handle that is **no** turn's —
//! a binding's ledger rows — waits for the next frame any writer on this
//! store commits, and for at most `DEFER_WITHIN` (one second), after which
//! the store writes it on its own (theseus-ht8b; the owner's call of
//! 2026-11-12: "all rows ride along", and his shape of 20:46, "a binding row
//! with no frame behind it waits at most ONE SECOND before the store syncs it
//! on its own"). So a binding that writes N rows during a turn costs no
//! frame and no fdatasync of its own, and a crash between a row and its
//! frame loses that row, deliberately. A plain `defer` on such a handle
//! still writes at once: its callers read their own row back as soon as the
//! call returns.
//! A state transition or a node is never deferred: it is in the index when
//! the call that wrote it returns. A crash can lose rows still waiting, and
//! the frames whose sync had not landed (theseus-7yhp).
//!
//! The handle also keeps the turn's view of its own session's transcript
//! (`transcript`): read once, at the turn's first reader, then extended with
//! every node the turn's frames write, so a turn decodes it once, not once
//! per reader and per loop (theseus-qa0). Nodes never change, so the view
//! stays exact. Only its own: another session's nodes are written by other
//! turns, whose frames never reach this handle, so another session is read
//! from the store at each call and never takes the own session's place.
//!
//! A session's record has more than one writer: its turns, a
//! `session.recompile`, and a task's end. Each change is a read, a change,
//! and a write, under the session's lock from the read until the write is
//! indexed (`update_session`, theseus-xeo), as K1 does for executions. So a
//! writer never puts back a copy it read before another's write.

use std::collections::HashMap;
use std::marker::PhantomData;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use anyhow::{Context, Result};
use serde::{de::DeserializeOwned, Serialize};
use theseus_store::{
    kinds, NewRecord, Projection, Record, RecordKind, Store as _, StoreStats, Sums, WalConfig,
    WalStore,
};

use crate::node_cache::NodeCache;

/// The index's projection for a daemon's store (theseus-lv2): the kernel's
/// terms for each execution and action, and for each session the numbers
/// health adds up (sessions, turns, the five token counts, the cost), and an
/// imported session's book terms (`books::session_terms`, theseus-civ0). A
/// change to what these say renames it, and every store builds them again
/// once, after serving (`projection.core.5`: no `e`, a session that held
/// external text, which the hold's removal ended, theseus-gyjyo.8; before it,
/// `r`, a session retired by the owner or by a supersession, theseus-g00vv;
/// before that, the kernel's `ot`, a task not ended, theseus-id8d).
pub static PROJECTION: Projection = Projection {
    name: "projection.core.5",
    kinds: &[kinds::EXECUTION, kinds::ACTION, kinds::SESSION],
    terms: terms_of,
    sums: sums_of,
};

/// The term of a session whose record says it was retired (health's split of
/// the executions at rest on input).
pub const RETIRED: &str = "r";

fn terms_of(kind: RecordKind, payload: &[u8]) -> Vec<String> {
    #[derive(serde::Deserialize)]
    struct Held {
        #[serde(default)]
        retired: Option<serde::de::IgnoredAny>,
    }
    match kind {
        kinds::SESSION => {
            let mut terms = Vec::new();
            if let Ok(h) = serde_json::from_slice::<Held>(payload) {
                if h.retired.is_some() {
                    terms.push(RETIRED.to_string());
                }
            }
            terms.extend(crate::books::session_terms(payload));
            terms
        }
        _ => theseus_kernel::terms::of(kind, payload),
    }
}

/// A session's numbers: [1, turns, input, output, cache read, cache
/// creation, of it with the 1-hour TTL, cost in `COST_ONE`ths of a dollar].
fn sums_of(kind: RecordKind, payload: &[u8]) -> Option<Sums> {
    if kind != kinds::SESSION {
        return None;
    }
    let s: crate::session::SessionRecord = serde_json::from_slice(payload).ok()?;
    let u = &s.usage;
    Some([
        1,
        s.turns.into(),
        u.input_tokens.into(),
        u.output_tokens.into(),
        u.cache_read_input_tokens.into(),
        u.cache_creation_input_tokens.into(),
        u.cache_creation_1h_input_tokens.into(),
        cost_fixed(s.cost_usd),
    ])
}

/// The fixed point a session's cost is added up in: 2⁻⁸⁰ of a dollar. A
/// cost of 2⁻²⁸ dollars or more converts exactly, so the total is the exact
/// sum, rounded once when it is read, and one session's total is its cost.
const COST_ONE: f64 = (1u128 << 80) as f64;

/// A cost in the fixed point; a negative or not-finite one is none.
pub fn cost_fixed(usd: f64) -> u128 {
    if usd.is_finite() && usd > 0.0 {
        (usd * COST_ONE) as u128
    } else {
        0
    }
}

/// A cost from the fixed point, in dollars.
pub fn cost_usd(fixed: u128) -> f64 {
    fixed as f64 / COST_ONE
}

#[derive(Clone)]
pub struct Store {
    inner: Arc<WalStore>,
    dir: std::path::PathBuf,
    /// Image bytes beside the WAL, by digest (theseus-9g2).
    blobs: Arc<crate::blobs::Blobs>,
    /// A turn's handle: its waiting rows and its transcript.
    turn: Option<Arc<TurnState>>,
    /// The rows no turn's frame is coming for (theseus-ht8b), shared by
    /// every handle on this store.
    pending: Arc<Pending>,
    /// Decoded nodes by position, shared by every handle (M6 step 33).
    cache: Arc<crate::node_cache::NodeCache>,
    /// Each session's transcript as last read, kept across turns as cold
    /// stubs (theseus-0l3g), shared by every handle.
    kept: Arc<crate::transcripts::Kept>,
    /// The session records being written now (theseus-xeo), shared by every
    /// handle on this store.
    sessions: Arc<SessionLocks>,
    /// Who watches this store's writes (the push), shared by every handle.
    watcher: Seen,
    /// The task records being written now (39a): the same lock, by `tsk_…`
    /// id, taken after a session's and before an execution's.
    tasks: Arc<SessionLocks>,
    /// One held-call map transaction across every cloned and turn handle.
    pub(crate) held_writes: Arc<Mutex<()>>,
    /// Full transcript reads, by this store and its turn handles.
    #[cfg(test)]
    reads: Arc<std::sync::atomic::AtomicU64>,
    /// A turn frame a test makes fail (`fail_turn_frame`).
    #[cfg(test)]
    faults: Arc<Faults>,
    /// A write outside any turn a test makes fail (`fail_plain_frame`): the
    /// slot `fail_turn_frame` leaves alone, since its callers match turn
    /// frames only.
    #[cfg(test)]
    plain_faults: Arc<Faults>,
    /// A write outside any turn whose frame the log keeps while its append
    /// fails (`retain_plain_frame`).
    #[cfg(test)]
    retained_faults: Arc<Faults>,
    /// Whether a ledger page read fails (`fail_ledger_pages`).
    #[cfg(test)]
    page_fault: Arc<std::sync::atomic::AtomicBool>,
    /// Whether a ledger page read answers none, as it does while the index's shape is built after a
    /// start (`shape_window`).
    #[cfg(test)]
    page_window: Arc<std::sync::atomic::AtomicBool>,
    /// A ledger row kind whose records a page leaves out and counts as omitted, as the store does a corrupt
    /// frame's (`omit_ledger_kind`).
    #[cfg(test)]
    page_omit: Arc<Mutex<Option<String>>>,
    /// Whether a scope read fails (`fail_scope_reads`).
    #[cfg(test)]
    scope_fault: Arc<std::sync::atomic::AtomicBool>,
    /// Whether nothing written is said to be on disk (`fail_durable`).
    #[cfg(test)]
    durable_fault: Arc<std::sync::atomic::AtomicBool>,
}

/// One writer at a time per session record (theseus-xeo): the ids being
/// written, each with the thread that writes it, and a condvar for the
/// writers that wait. An id is in the map exactly while it is held, so there
/// is nothing to prune. A second lock of one id on one thread would wait on
/// itself forever, so it panics instead.
#[derive(Default)]
struct SessionLocks {
    held: Mutex<HashMap<String, std::thread::ThreadId>>,
    freed: Condvar,
    /// Writers waiting now (a test's way to see one blocked).
    waiting: std::sync::atomic::AtomicUsize,
}

/// A session record locked by one writer; released when dropped. It is its
/// thread's, so it is `!Send` (Review 2's R7): held across an `.await` in a
/// spawned future, it is a compile error.
#[must_use = "the lock is released when this is dropped"]
pub struct SessionLock<'a> {
    locks: &'a SessionLocks,
    id: String,
    _thread: PhantomData<*const ()>,
}

/// A session record's lock, owned: a turn keeps it from its session write,
/// which waits for the turn's last frame, until that frame is committed
/// (theseus-l6y). Released when dropped, after writing whatever still waits
/// on the turn's handle: the record is never written without its lock, even
/// when the turn fails before its last frame.
///
/// It is its thread's, so it is `!Send` (Review 2's R7): a spawned future
/// that holds one across an `.await` doesn't compile.
///
/// ```compile_fail
/// fn spawned<F: std::future::Future + Send + 'static>(_: F) {}
/// fn turn(store: theseus_core::store::Store) {
///     spawned(async move {
///         let hold = store.defer_session("ses_x", |_| {}).unwrap();
///         std::future::ready(()).await;
///         drop(hold);
///     });
/// }
/// ```
#[must_use = "the lock is released when this is dropped"]
pub struct SessionHold {
    /// The turn's handle, whose waiting rows carry the record.
    store: Store,
    id: String,
    _thread: PhantomData<*const ()>,
}

// R7, held at build time: a session lock that became `Send` fails to compile
// here (the gate runs no doctests). Two impls apply to a `Send` type, so the
// trait's parameter is ambiguous for it.
const _: fn() = || {
    trait AmbiguousIfSend<A> {
        fn some_item() {}
    }
    impl<T: ?Sized> AmbiguousIfSend<()> for T {}
    #[allow(dead_code)]
    struct Invalid;
    impl<T: ?Sized + Send> AmbiguousIfSend<Invalid> for T {}
    let _ = <SessionHold as AmbiguousIfSend<_>>::some_item;
    let _ = <SessionLock<'static> as AmbiguousIfSend<_>>::some_item;
};

impl SessionLocks {
    fn lock(&self, id: &str) -> SessionLock<'_> {
        self.acquire(id);
        SessionLock {
            locks: self,
            id: id.to_string(),
            _thread: PhantomData,
        }
    }

    fn acquire(&self, id: &str) {
        use std::sync::atomic::Ordering::SeqCst;
        let me = std::thread::current().id();
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            match held.get(id) {
                None => break,
                Some(t) if *t == me => {
                    drop(held);
                    panic!("store: session {id} locked twice on one thread");
                }
                Some(_) => {
                    self.waiting.fetch_add(1, SeqCst);
                    // Its holder may be in an fsync: the wait holds no
                    // runtime worker (theseus-vni9).
                    held = theseus_store::blocking(|| {
                        self.freed
                            .wait(held)
                            .unwrap_or_else(PoisonError::into_inner)
                    });
                    self.waiting.fetch_sub(1, SeqCst);
                }
            }
        }
        held.insert(id.to_string(), me);
    }

    fn release(&self, id: &str) {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        held.remove(id);
        drop(held);
        self.freed.notify_all();
    }
}

impl Drop for SessionLock<'_> {
    fn drop(&mut self) {
        self.locks.release(&self.id);
    }
}

impl Drop for SessionHold {
    fn drop(&mut self) {
        // Nothing waits once the turn's last frame is written: a no-op then.
        if let Err(e) = self.store.flush() {
            tracing::warn!(error = %format!("{e:#}"), session_id = %self.id, "a turn's session write failed");
        }
        self.store.sessions.release(&self.id);
    }
}

/// A frame a test makes fail, once, as a full disk would (theseus-l6y's
/// fault injection): the first turn frame whose records the check matches.
#[cfg(test)]
type FaultCheck = Box<dyn Fn(&[NewRecord]) -> bool + Send>;

#[cfg(test)]
#[derive(Default)]
struct Faults(Mutex<Option<FaultCheck>>, Mutex<Option<String>>);

#[cfg(test)]
impl Faults {
    /// Whether this frame is the one to fail; the check is spent if so.
    fn hit(&self, records: &[NewRecord]) -> bool {
        let mut g = self.0.lock().unwrap();
        if g.as_ref().is_some_and(|f| f(records)) {
            *g = None;
            return true;
        }
        false
    }
}

/// The observer of the core's own writes (theseus-hkx30): the push's, which
/// also sees the kernel's frames. Shared by every handle on a store.
type Seen = Arc<Mutex<Option<theseus_kernel::Observer>>>;

/// Write the rows waiting for a frame as one frame of their own
/// (theseus-ht8b): the flusher's write, and `Store::flush_waiting`'s. Rows a
/// failed frame leaves wait again, in front of what came since, for the next
/// frame or the next flush. Not a method, so the flusher task holds only
/// these three and no turn's state.
fn write_waiting(
    inner: &WalStore,
    watcher: &Seen,
    pending: &Pending,
    rows: Vec<NewRecord>,
) -> bool {
    match inner.append(&rows) {
        Ok(positions) => {
            seen(watcher, &rows, &positions);
            pending.recovered();
            true
        }
        Err(e) => {
            tracing::warn!(
                error = %format!("{e:#}"),
                rows = rows.len(),
                "store: a deferred frame failed; only rows absent from the WAL wait for the next"
            );
            if !e.is::<theseus_store::store::RetainedFrame>() {
                pending.give_back(rows);
            }
            false
        }
    }
}

/// How many flushes in a row the flusher may fail before it stops trying. A store that has
/// failed a sync refuses every later frame, so a flusher that went on retried once a second
/// for the life of the process, one warning each time (issue 6). It stops, says so once, and
/// is not armed again until a frame has been written.
pub(crate) const FLUSH_TRIES: u32 = 5;

/// Hand a frame just written to the observer, if one watches.
fn seen(seen: &Seen, records: &[NewRecord], positions: &[u64]) {
    let Some(o) = seen.lock().unwrap().clone() else {
        return;
    };
    o(theseus_kernel::Committed { records, positions });
}

/// A session's nodes with their WAL positions, in order (§4.1): each a
/// stub until a reader touches its node (M6 step 33).
pub type Transcript = Vec<(u64, crate::stub::Stub)>;

/// How long a row deferred with no turn behind it waits before the store
/// writes it on its own (theseus-ht8b, the owner's one-second bound). A test
/// lowers it through `Store::defer_within`.
pub const DEFER_WITHIN: std::time::Duration = std::time::Duration::from_secs(1);

/// The rows no turn's frame is coming for (theseus-ht8b): a binding's ledger
/// rows, which used to take a frame and an fdatasync each. They ride the next
/// frame any writer on this store commits, and the flusher writes whatever is
/// still here within `DEFER_WITHIN`. Shared by every handle on the store.
struct Pending {
    rows: Mutex<Vec<NewRecord>>,
    /// Whether a flusher is awake for them: one at a time.
    flushing: std::sync::atomic::AtomicBool,
    /// `DEFER_WITHIN` in milliseconds, which a test lowers.
    within_ms: std::sync::atomic::AtomicU64,
    /// The flusher failed `FLUSH_TRIES` in a row and stopped: none is armed until a frame is
    /// written, so a store that refuses every frame is not retried for the life of the process.
    gave_up: std::sync::atomic::AtomicBool,
}

impl Default for Pending {
    fn default() -> Self {
        Self {
            rows: Mutex::default(),
            gave_up: std::sync::atomic::AtomicBool::new(false),
            flushing: std::sync::atomic::AtomicBool::new(false),
            within_ms: std::sync::atomic::AtomicU64::new(DEFER_WITHIN.as_millis() as u64),
        }
    }
}

impl Pending {
    /// Park a row for the next frame.
    fn park(&self, record: NewRecord) {
        self.rows.lock().unwrap().push(record);
    }

    /// Take what waits, for a frame that carries it.
    fn take(&self) -> Vec<NewRecord> {
        std::mem::take(&mut *self.rows.lock().unwrap())
    }

    /// Whether any row waits now.
    fn any(&self) -> bool {
        !self.rows.lock().unwrap().is_empty()
    }

    /// Put rows back, in front of what came since: a frame that failed, or
    /// one the store never wrote.
    fn give_back(&self, mut rows: Vec<NewRecord>) {
        let mut waiting = self.rows.lock().unwrap();
        rows.append(&mut waiting);
        *waiting = rows;
    }

    /// A frame was written: the store takes frames, so a flusher that gave up may be armed
    /// again (`FLUSH_TRIES`).
    fn recovered(&self) {
        self.gave_up
            .store(false, std::sync::atomic::Ordering::SeqCst);
    }

    fn within(&self) -> std::time::Duration {
        std::time::Duration::from_millis(self.within_ms.load(std::sync::atomic::Ordering::Relaxed))
    }
}

/// What a turn's handle keeps (theseus-qa0).
#[derive(Default)]
struct TurnState {
    /// The turn's own session: the one session its transcript is kept for.
    session: String,
    /// Rows that are no state transition, waiting for the turn's next frame,
    /// and the turn's session record at its end (`defer_session`).
    waiting: Mutex<Vec<NewRecord>>,
    /// The own session's transcript as the turn knows it, once a reader asked.
    transcript: Mutex<Option<Transcript>>,
    /// The frames the turn has written (theseus-wz4y): each this handle
    /// committed, and those its admission wrote before the handle existed
    /// (`count_frames`).
    frames: std::sync::atomic::AtomicU64,
    #[cfg(test)]
    faults: Arc<Faults>,
}

impl TurnState {
    /// Commit `records` with the store's parked rows and then the turn's
    /// waiting rows in front, as one frame, and return the positions of
    /// `records`. A frame that fails is not written, so its rows wait again
    /// for the next (each where it waited: theseus-ht8b's parked rows in the
    /// store, the turn's on its handle).
    fn commit(
        &self,
        inner: &WalStore,
        cache: &NodeCache,
        watcher: &Seen,
        pending: &Pending,
        kernels: bool,
        records: &[NewRecord],
    ) -> Result<Vec<u64>> {
        #[cfg(test)]
        if self.faults.hit(records) {
            let said = self.faults.1.lock().unwrap().take();
            anyhow::bail!(
                "{}",
                said.unwrap_or_else(|| "an injected fault: this frame was not written".into())
            );
        }
        // What the turn, the cache and the watchers keep of it is what is written, of the kernel's frames too.
        let records = &*inner.without(records);
        let parked = pending.take();
        let rows = std::mem::take(&mut *self.waiting.lock().unwrap());
        if parked.is_empty() && rows.is_empty() && records.is_empty() {
            return Ok(vec![]);
        }
        let (p, n) = (parked.len(), parked.len() + rows.len());
        let mut frame = parked;
        frame.extend(rows);
        frame.extend_from_slice(records);
        match inner.append(&frame) {
            Ok(mut positions) => {
                pending.recovered();
                self.frames
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                // The kernel's own observer has the records its frame holds:
                // a frame it wrote shows the rows that rode it alone.
                let shown = if kernels { n } else { frame.len() };
                if shown > 0 {
                    seen(watcher, &frame[..shown], &positions[..shown]);
                }
                let positions = positions.split_off(n);
                self.wrote(records, &positions, cache);
                Ok(positions)
            }
            Err(e) => {
                if e.is::<theseus_store::store::RetainedFrame>() {
                    return Err(e);
                }
                frame.truncate(n);
                let mut mine = frame.split_off(p);
                pending.give_back(frame);
                let mut waiting = self.waiting.lock().unwrap();
                mine.append(&mut waiting);
                *waiting = mine;
                Err(e)
            }
        }
    }

    /// The nodes a committed frame wrote join the turn's transcript, from
    /// the bytes just written, at their positions: two frames committed at
    /// once may return in the other order (theseus-a60). A node that does not
    /// decode drops the transcript, so the next reader reads it again from
    /// the store.
    fn wrote(&self, records: &[NewRecord], positions: &[u64], cache: &NodeCache) {
        let mut t = self.transcript.lock().unwrap();
        if t.is_none() {
            return;
        }
        let session = self.session.as_str();
        let new: Result<Transcript> = records
            .iter()
            .zip(positions)
            .filter(|(r, _)| r.kind == kinds::NODE && r.scope.as_deref() == Some(session))
            .map(|(r, p)| {
                let n = cache.node(*p, &r.payload)?;
                Ok((*p, crate::stub::Stub::hydrated(*p, n)))
            })
            .collect();
        match (new, t.as_mut()) {
            (Ok(new), Some(nodes)) => {
                for (p, n) in new {
                    // Nearly always at the end: then this is a push.
                    let at = nodes.partition_point(|(q, _)| *q < p);
                    nodes.insert(at, (p, n));
                }
            }
            (Err(_), _) => {
                tracing::warn!(
                    "a node the turn wrote did not decode; its transcript is read again"
                );
                *t = None;
            }
            (Ok(_), None) => {}
        }
    }
}

/// The kernel's handle on a turn's store: every frame it commits carries the
/// turn's waiting rows, and its nodes join the turn's transcript
/// (`Kernel::view`).
struct TurnFrames {
    inner: Arc<WalStore>,
    cache: Arc<NodeCache>,
    turn: Arc<TurnState>,
    watcher: Seen,
    /// The store's parked rows, which this handle's frames carry too
    /// (theseus-ht8b).
    pending: Arc<Pending>,
}

impl theseus_store::Store for TurnFrames {
    fn append(&self, batch: &[NewRecord]) -> Result<Vec<u64>> {
        self.turn.commit(
            &self.inner,
            &self.cache,
            &self.watcher,
            &self.pending,
            true,
            batch,
        )
    }
    fn get(&self, position: u64) -> Result<Option<Record>> {
        self.inner.get(position)
    }
    fn scan(&self, from: u64, to: Option<u64>, limit: usize) -> Result<Vec<Record>> {
        self.inner.scan(from, to, limit)
    }
    fn latest_by_key(&self, kind: u16, key: &str) -> Result<Option<Record>> {
        self.inner.latest_by_key(kind, key)
    }
    fn latest_of_kind(&self, kind: u16) -> Result<Vec<Record>> {
        self.inner.latest_of_kind(kind)
    }
    fn tail_of_kind(&self, kind: u16, n: usize) -> Result<Vec<Record>> {
        self.inner.tail_of_kind(kind, n)
    }
    fn count_of_kind(&self, kind: u16) -> Result<u64> {
        self.inner.count_of_kind(kind)
    }
    fn scan_scope(&self, scope: &str, after: u64, limit: usize) -> Result<Vec<Record>> {
        self.inner.scan_scope(scope, after, limit)
    }
    fn count_in_scope(&self, scope: &str) -> Result<u64> {
        self.inner.count_in_scope(scope)
    }
    fn last_position(&self) -> u64 {
        self.inner.last_position()
    }
    fn checkpoint(&self) -> Result<u64> {
        self.inner.checkpoint()
    }
    fn stats(&self) -> Result<StoreStats> {
        self.inner.stats()
    }
    fn latest_by_terms(&self, kind: u16, lo: &str, hi: &str) -> Result<Option<Vec<Record>>> {
        self.inner.latest_by_terms(kind, lo, hi)
    }
    fn count_by_terms(&self, kind: u16, lo: &str, hi: &str) -> Result<Option<u64>> {
        self.inner.count_by_terms(kind, lo, hi)
    }
    fn latest_with_prefix(&self, kind: u16, prefix: &str) -> Result<Vec<Record>> {
        self.inner.latest_with_prefix(kind, prefix)
    }
    fn count_keys(&self, kind: u16) -> Result<u64> {
        self.inner.count_keys(kind)
    }
    fn totals(&self, kind: u16) -> Result<Option<Sums>> {
        self.inner.totals(kind)
    }
}

/// How many records [`Store::last_node_holding`] reads at a time.
const NOTE_PAGE: usize = 256;

impl Store {
    /// Open the store directory. A store whose manifest names another format
    /// or engine is refused.
    pub fn open(dir: &Path) -> Result<Self> {
        Self::open_with(dir, WalConfig::default())
    }

    /// The store at `dir` with no fsync per frame: for a test that writes
    /// thousands of frames and times nothing (theseus-in3's lag prove), whose
    /// store is a temp dir thrown away when the run ends.
    pub fn open_unsynced(dir: &Path) -> Result<Self> {
        Self::open_with(
            dir,
            WalConfig {
                fsync: false,
                ..WalConfig::default()
            },
        )
    }

    /// The store at `dir`, whose WAL holds every position to `synced_to`
    /// synced (theseus-gt12): a repair's staged WAL, whose store's index
    /// says so. A frame of its last segment that does not check at or
    /// before it is refused, not cut as a torn tail.
    pub fn open_synced_to(dir: &Path, synced_to: u64) -> Result<Self> {
        Self::open_with(
            dir,
            WalConfig {
                synced_to,
                ..WalConfig::default()
            },
        )
    }

    fn open_with(dir: &Path, cfg: WalConfig) -> Result<Self> {
        // The index keeps the kernel's terms, so the kernel's readers ask by
        // state, and each session's numbers, so health adds up none
        // (theseus-lv2).
        let inner = WalStore::open_projected(dir, cfg, &PROJECTION)
            .with_context(|| format!("opening store {}", dir.display()))?;
        let st = inner.stats()?;
        if st.truncated_bytes > 0 || st.replayed_into_index > 0 {
            tracing::warn!(
                truncated_bytes = st.truncated_bytes,
                replayed = st.replayed_into_index,
                "store recovered on open"
            );
        }
        Ok(Self {
            inner: Arc::new(inner),
            dir: dir.to_path_buf(),
            blobs: Arc::new(crate::blobs::Blobs::new(dir)),
            turn: None,
            pending: Arc::default(),
            cache: Arc::default(),
            kept: Arc::default(),
            sessions: Arc::default(),
            watcher: Arc::default(),
            tasks: Arc::default(),
            held_writes: Arc::default(),
            #[cfg(test)]
            reads: Default::default(),
            #[cfg(test)]
            faults: Default::default(),
            #[cfg(test)]
            plain_faults: Default::default(),
            #[cfg(test)]
            retained_faults: Default::default(),
            #[cfg(test)]
            page_fault: Default::default(),
            #[cfg(test)]
            page_window: Default::default(),
            #[cfg(test)]
            page_omit: Default::default(),
            #[cfg(test)]
            scope_fault: Default::default(),
            #[cfg(test)]
            durable_fault: Default::default(),
        })
    }

    /// A handle for one turn of `session`: the same store, with the turn's own
    /// waiting rows and its session's transcript (theseus-qa0).
    pub fn for_turn(&self, session: &str) -> Store {
        #[cfg(test)]
        let state = TurnState {
            session: session.to_string(),
            faults: self.faults.clone(),
            ..TurnState::default()
        };
        #[cfg(not(test))]
        let state = TurnState {
            session: session.to_string(),
            ..TurnState::default()
        };
        Store {
            turn: Some(Arc::new(state)),
            ..self.clone()
        }
    }

    /// Make the first turn frame whose records `check` matches fail, once,
    /// as a full disk would (theseus-l6y's fault injection).
    #[cfg(test)]
    pub fn fail_turn_frame(&self, check: impl Fn(&[NewRecord]) -> bool + Send + 'static) {
        *self.faults.0.lock().unwrap() = Some(Box::new(check));
    }

    /// [`Store::fail_turn_frame`], its error saying `said`.
    #[cfg(test)]
    pub fn fail_turn_frame_saying(
        &self,
        said: String,
        check: impl Fn(&[NewRecord]) -> bool + Send + 'static,
    ) {
        *self.faults.1.lock().unwrap() = Some(said);
        self.fail_turn_frame(check);
    }

    /// Make the first write outside a turn whose records `check` matches fail,
    /// once, as a full disk would: the non-turn arm of `commit`, which
    /// `fail_turn_frame` never reaches.
    #[cfg(test)]
    pub fn fail_plain_frame(&self, check: impl Fn(&[NewRecord]) -> bool + Send + 'static) {
        *self.plain_faults.0.lock().unwrap() = Some(Box::new(check));
    }

    /// Make the first write outside a turn whose records `check` matches keep
    /// its frame in the log while its append fails, once: the index refuses
    /// it past its retries (`WalStore::fail_next_index_writes`), the append
    /// answers `RetainedFrame`, and the next open indexes the frame.
    #[cfg(test)]
    pub fn retain_plain_frame(&self, check: impl Fn(&[NewRecord]) -> bool + Send + 'static) {
        *self.retained_faults.0.lock().unwrap() = Some(Box::new(check));
    }

    /// Whether `records` is the frame `fail_plain_frame` was set to fail (the
    /// check is spent if so), for a frame the kernel commits, which never
    /// reaches `commit`'s arm.
    #[cfg(test)]
    pub fn plain_fault_hit(&self, records: &[NewRecord]) -> bool {
        self.plain_faults.hit(records)
    }

    /// Make every ledger page read fail from now on, as a bad disk would.
    #[cfg(test)]
    pub fn fail_ledger_pages(&self) {
        self.page_fault
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// Let ledger page reads succeed again after [`Store::fail_ledger_pages`], as a disk that came back would.
    #[cfg(test)]
    pub fn heal_ledger_pages(&self) {
        self.page_fault
            .store(false, std::sync::atomic::Ordering::Relaxed);
    }

    /// Leave the ledger rows of `kind` out of every page and count them as omitted (`None`: none), as the store
    /// does a record whose frame it refuses.
    #[cfg(test)]
    pub fn omit_ledger_kind(&self, kind: Option<&str>) {
        *self.page_omit.lock().unwrap() = kind.map(str::to_string);
    }

    /// Make every ledger page read answer none while `on`, as the store does while the index's shape is
    /// built after a start: the caller reads the tail instead.
    #[cfg(test)]
    pub fn shape_window(&self, on: bool) {
        self.page_window
            .store(on, std::sync::atomic::Ordering::Relaxed);
    }

    /// Make every scope read fail while `on`, as a bad disk would: the read
    /// a ledger scope is walked by, and the one the ladder is read on
    /// (`judge::ladder::Ladder::load`). Switched off again, the store reads
    /// as before.
    #[cfg(test)]
    pub fn fail_scope_reads(&self, on: bool) {
        self.scope_fault
            .store(on, std::sync::atomic::Ordering::Relaxed);
    }

    /// Say of every record from now on that it did not reach the disk ([`Store::durable`]), as a
    /// disk whose sync fails would.
    #[cfg(test)]
    pub fn fail_durable(&self) {
        self.durable_fault
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// A turn's session write, which rides in the turn's next frame
    /// (theseus-l6y): its end's, with the rows that wait for it. Under the
    /// record's lock, read the latest record, let `f` apply the turn's
    /// fields, and put the record with the waiting rows, where the write
    /// stood when it was a frame of its own. The returned hold keeps the lock
    /// until the caller has committed that frame (or `flush`ed it), so no
    /// other writer's change is lost to this copy. None, and nothing done,
    /// when there is no such session. A handle that is not a turn's writes
    /// the record at once.
    pub fn defer_session(
        &self,
        id: &str,
        f: impl FnOnce(&mut crate::session::SessionRecord),
    ) -> Result<Option<SessionHold>> {
        self.sessions.acquire(id);
        let deferred = (|| -> Result<bool> {
            let Some(mut rec) = self.get_session::<crate::session::SessionRecord>(id)? else {
                return Ok(false);
            };
            f(&mut rec);
            self.defer(NewRecord::json(kinds::SESSION, Some(id), &rec)?)?;
            Ok(true)
        })();
        match deferred {
            Ok(true) => Ok(Some(SessionHold {
                store: self.clone(),
                id: id.to_string(),
                _thread: PhantomData,
            })),
            // Nothing of this write waits: the lock goes, and the rows that
            // do wait keep waiting for the turn's next frame.
            other => {
                self.sessions.release(id);
                other.map(|_| None)
            }
        }
    }

    /// An observability row that is no state transition: on a turn's handle
    /// it waits for the turn's next frame; otherwise it is written now. A
    /// caller whose row may wait for any frame, and for the bound, asks
    /// `defer_waiting` instead.
    pub fn defer(&self, record: NewRecord) -> Result<()> {
        match &self.turn {
            Some(t) => {
                t.waiting.lock().unwrap().push(record);
                Ok(())
            }
            None => self.write_now(record),
        }
    }

    /// A row that may wait for ANY writer's next frame, and for at most
    /// `DEFER_WITHIN` after which the store writes it on its own
    /// (theseus-ht8b): a binding's ledger rows, which rode a frame and an
    /// fdatasync of their own until then. On a turn's handle it is the
    /// turn's next frame, as `defer` says. Outside a runtime there is no
    /// timer to wait with, so it is written now, as it always was.
    ///
    /// Only a row no reader may miss for a second belongs here. Every other
    /// deferred row keeps `defer`'s own rule: 97 tests in this workspace
    /// read a row of their own writing back the moment the call returns, and
    /// each one is a caller for whom "within a second" is not the contract.
    pub fn defer_waiting(&self, record: NewRecord) -> Result<()> {
        match (&self.turn, tokio::runtime::Handle::try_current()) {
            (Some(t), _) => {
                t.waiting.lock().unwrap().push(record);
                Ok(())
            }
            (None, Ok(rt)) => {
                self.pending.park(record);
                self.arm_pending(&rt);
                Ok(())
            }
            (None, Err(_)) => self.write_now(record),
        }
    }

    /// A ledger row that waits as `defer_waiting` says.
    pub fn defer_ledger<T: Serialize>(&self, row: &T) -> Result<()> {
        self.defer_waiting(NewRecord::json(kinds::LEDGER, None, row)?)
    }

    /// One record as its own frame, now.
    fn write_now(&self, record: NewRecord) -> Result<()> {
        let positions = self.inner.append(std::slice::from_ref(&record))?;
        self.pending.recovered();
        seen(&self.watcher, &[record], &positions);
        Ok(())
    }

    /// Start the flusher for the parked rows, unless one is awake: it waits
    /// `DEFER_WITHIN`, writes whatever is still parked as one frame off the
    /// runtime's workers, and stops once nothing waits. A task, not a
    /// thread, so it dies with the runtime and never writes into a store
    /// that is closing (theseus-ht8b).
    fn arm_pending(&self, rt: &tokio::runtime::Handle) {
        use std::sync::atomic::Ordering::SeqCst;
        if self.pending.gave_up.load(SeqCst) || self.pending.flushing.swap(true, SeqCst) {
            return;
        }
        // Only what the flush needs, never the whole handle: the task holds
        // no turn's state and keeps no transcript alive.
        let (pending, inner, watcher) = (
            self.pending.clone(),
            self.inner.clone(),
            self.watcher.clone(),
        );
        rt.spawn(async move {
            let mut failed = 0u32;
            loop {
                tokio::time::sleep(pending.within()).await;
                let rows = pending.take();
                if rows.is_empty() {
                    pending.flushing.store(false, SeqCst);
                    // A row parked while this was deciding saw a flusher
                    // awake and armed none: take it over, or stop.
                    if !pending.any() || pending.flushing.swap(true, SeqCst) {
                        return;
                    }
                    continue;
                }
                let (p, i, w) = (pending.clone(), inner.clone(), watcher.clone());
                // The disk wait goes off the runtime's workers.
                let wrote = tokio::task::spawn_blocking(move || write_waiting(&i, &w, &p, rows))
                    .await
                    .unwrap_or(false);
                failed = if wrote { 0 } else { failed + 1 };
                if failed >= FLUSH_TRIES {
                    tracing::warn!(
                        tries = failed,
                        "store: the rows waiting for a frame could not be written {failed} times \
                         in a row, so the flusher stopped; they wait for the next frame any \
                         writer commits"
                    );
                    pending.gave_up.store(true, SeqCst);
                    pending.flushing.store(false, SeqCst);
                    return;
                }
            }
        });
    }

    /// Write whatever waits for a frame now, as one frame: a test that reads
    /// a deferred row back, and any caller that wants them down before it
    /// goes. Nothing waiting is no frame. (A stop needs no call: its own
    /// row's frame carries them.)
    pub fn flush_waiting(&self) {
        let rows = self.pending.take();
        if !rows.is_empty() {
            let _ = write_waiting(&self.inner, &self.watcher, &self.pending, rows);
        }
    }

    /// How long a parked row may wait, lowered by a test so the bound can be
    /// proved without a second of waiting (`DEFER_WITHIN` is the daemon's).
    #[cfg(test)]
    pub fn defer_within(&self, d: std::time::Duration) {
        self.pending
            .within_ms
            .store(d.as_millis() as u64, std::sync::atomic::Ordering::Relaxed);
    }

    /// Take the rows waiting for the turn's next frame, for a frame that
    /// places them itself (theseus-2uby: after the admission it carries).
    /// A frame that fails gives them back with `defer`. None on a handle
    /// that is not a turn's.
    pub fn take_waiting(&self) -> Vec<NewRecord> {
        self.turn
            .as_ref()
            .map(|t| std::mem::take(&mut *t.waiting.lock().unwrap()))
            .unwrap_or_default()
    }

    /// The frames this turn has written so far (theseus-wz4y): those its
    /// handle committed, and those counted to it. None on a handle that is
    /// not a turn's.
    pub fn turn_frames(&self) -> Option<u64> {
        let t = self.turn.as_ref()?;
        Some(t.frames.load(std::sync::atomic::Ordering::Relaxed))
    }

    /// The slowest frame the store's writer answered since `since`, as a
    /// turn's trace carries it (theseus-w7dk): `{"first": <position>, "us":
    /// <writer microseconds>}`, null when none was answered. A free-form
    /// attribute of the trace, which owes the store's format nothing.
    pub fn slowest_frame_since(&self, since: std::time::Instant) -> serde_json::Value {
        self.inner.slowest_frame_since(since).map_or(
            serde_json::Value::Null,
            |f| serde_json::json!({ "first": f.first, "us": f.us }),
        )
    }

    /// Count `n` frames the turn wrote by another way than this handle: its
    /// admission's, written before the handle was made (theseus-wz4y).
    pub fn count_frames(&self, n: u64) {
        if let Some(t) = &self.turn {
            t.frames.fetch_add(n, std::sync::atomic::Ordering::Relaxed);
        }
    }

    /// Write the rows still waiting, in a frame of their own. A turn does
    /// this at its end, when its last frame failed or wrote none.
    pub fn flush(&self) -> Result<()> {
        self.commit(&[]).map(|_| ())
    }

    /// Every write: one frame, with the store's parked rows and a turn's
    /// waiting rows in front.
    fn commit(&self, records: &[NewRecord]) -> Result<Vec<u64>> {
        match &self.turn {
            Some(t) => t.commit(
                &self.inner,
                &self.cache,
                &self.watcher,
                &self.pending,
                false,
                records,
            ),
            None if records.is_empty() => Ok(vec![]),
            None => {
                #[cfg(test)]
                if self.plain_faults.hit(records) {
                    anyhow::bail!("an injected fault: this frame was not written");
                }
                // The index's retry bound, three: each try of this frame fails.
                #[cfg(test)]
                if self.retained_faults.hit(records) {
                    self.inner.fail_next_index_writes(3);
                }
                let records = &*self.inner.without(records);
                // The rows waiting for a frame ride this one (theseus-ht8b).
                let parked = self.pending.take();
                if parked.is_empty() {
                    let positions = self.inner.append(records)?;
                    self.pending.recovered();
                    seen(&self.watcher, records, &positions);
                    return Ok(positions);
                }
                let n = parked.len();
                let mut frame = parked;
                frame.extend_from_slice(records);
                match self.inner.append(&frame) {
                    Ok(mut positions) => {
                        self.pending.recovered();
                        seen(&self.watcher, &frame, &positions);
                        Ok(positions.split_off(n))
                    }
                    Err(e) => {
                        if !e.is::<theseus_store::store::RetainedFrame>() {
                            frame.truncate(n);
                            self.pending.give_back(frame);
                        }
                        Err(e)
                    }
                }
            }
        }
    }

    /// Watch what the core writes through this store (turn frames, session
    /// and task records, ledger rows): the push's observer, which the kernel
    /// has for its own frames. False when one watches already.
    pub fn observe(&self, o: theseus_kernel::Observer) -> bool {
        let mut w = self.watcher.lock().unwrap();
        if w.is_some() {
            return false;
        }
        *w = Some(o);
        true
    }

    /// The store's image blobs (theseus-9g2).
    pub fn blobs(&self) -> &crate::blobs::Blobs {
        &self.blobs
    }

    /// The blobs, for a future that outlives the call that started it
    /// (`file.read`, theseus-c9l6).
    pub fn blobs_handle(&self) -> Arc<crate::blobs::Blobs> {
        self.blobs.clone()
    }

    /// The same store as the kernel's `Store` trait object (one WAL, one
    /// index). On a turn's handle, the kernel's frames carry the turn's
    /// waiting rows.
    pub fn shared(&self) -> Arc<dyn theseus_store::Store> {
        match &self.turn {
            Some(t) => Arc::new(TurnFrames {
                inner: self.inner.clone(),
                cache: self.cache.clone(),
                turn: t.clone(),
                watcher: self.watcher.clone(),
                pending: self.pending.clone(),
            }),
            None => self.inner.clone(),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn stats(&self) -> Result<StoreStats> {
        self.inner.stats()
    }

    pub fn checkpoint(&self) -> Result<u64> {
        self.inner.checkpoint()
    }

    pub fn put_meta<T: Serialize>(&self, key: &str, value: &T) -> Result<()> {
        self.commit(&[NewRecord::json(kinds::META, Some(key), value)?])?;
        Ok(())
    }

    /// End META key `key` (theseus-1kw2v): it reads as never written, and a
    /// write of it later starts it afresh.
    pub fn delete_meta(&self, key: &str) -> Result<()> {
        self.delete_meta_keys(&[key.to_string()])
    }

    /// End each of `keys`, in one frame.
    pub fn delete_meta_keys(&self, keys: &[String]) -> Result<()> {
        if keys.is_empty() {
            return Ok(());
        }
        let records: Vec<NewRecord> = keys.iter().map(|k| NewRecord::delete_meta(k)).collect();
        self.commit(&records)?;
        Ok(())
    }

    pub fn get_meta<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        match self.inner.latest_by_key(kinds::META, key)? {
            Some(r) => Ok(Some(r.decode()?)),
            None => Ok(None),
        }
    }

    pub fn put_session<T: Serialize>(&self, id: &str, value: &T) -> Result<()> {
        self.commit(&[NewRecord::json(kinds::SESSION, Some(id), value)?])?;
        Ok(())
    }

    pub fn get_session<T: DeserializeOwned>(&self, id: &str) -> Result<Option<T>> {
        match self.inner.latest_by_key(kinds::SESSION, id)? {
            Some(r) => Ok(Some(r.decode()?)),
            None => Ok(None),
        }
    }

    /// Change a session's record (theseus-xeo): under its lock, read the
    /// latest record, let `f` change it and name the other records of the
    /// same frame, and write them with it, the record last. The lock is held
    /// until the frame is indexed, so no other writer's change is lost to a
    /// copy read before it. Returns the record as written; None, and nothing
    /// written, when there is no such session. A writer that holds a copy
    /// for long (a turn) applies only the fields it owns.
    pub fn update_session(
        &self,
        id: &str,
        f: impl FnOnce(&mut crate::session::SessionRecord) -> Result<Vec<NewRecord>>,
    ) -> Result<Option<crate::session::SessionRecord>> {
        let _held = self.sessions.lock(id);
        let Some(mut rec) = self.get_session::<crate::session::SessionRecord>(id)? else {
            return Ok(None);
        };
        let mut frame = f(&mut rec)?;
        frame.push(NewRecord::json(kinds::SESSION, Some(id), &rec)?);
        self.commit(&frame)?;
        Ok(Some(rec))
    }

    /// Hold a session record's lock while `f` writes a frame that carries a
    /// change to it (theseus-9bp): `f` gets the latest record, and a frame it
    /// writes through this store, or through the kernel's view of it, is
    /// indexed before the lock is released. So a change can ride in another
    /// writer's frame (a completion's, a task's reports') and lose no other
    /// writer's change. None, and `f` not called, when there is no such
    /// session. `f` must not take the lock again; a kernel lock inside it is
    /// fine, since no kernel transition takes a session's.
    pub fn with_session<R>(
        &self,
        id: &str,
        f: impl FnOnce(crate::session::SessionRecord) -> Result<R>,
    ) -> Result<Option<R>> {
        let _held = self.sessions.lock(id);
        let Some(rec) = self.get_session::<crate::session::SessionRecord>(id)? else {
            return Ok(None);
        };
        f(rec).map(Some)
    }

    /// Hold a task record's lock (39a) while its edit reads it, checks the
    /// version it names, and writes the frame that changes it. The order is
    /// a session's lock, then a task's, then an execution's.
    pub fn lock_task(&self, id: &str) -> SessionLock<'_> {
        self.tasks.lock(id)
    }

    /// Hold a session record's lock, as a writer between its read and its
    /// write does (a test's way to stop one there).
    #[cfg(test)]
    pub fn lock_session(&self, id: &str) -> SessionLock<'_> {
        self.sessions.lock(id)
    }

    /// Writers waiting for a task's lock now.
    #[cfg(test)]
    pub fn task_writers_waiting(&self) -> usize {
        self.tasks.waiting.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Writers waiting for a session record's lock now.
    #[cfg(test)]
    pub fn session_writers_waiting(&self) -> usize {
        self.sessions
            .waiting
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Every session record, imported ones included: for a reader whose
    /// answer counts them. A list of the sessions that take turns reads
    /// `live_sessions`.
    pub fn list_sessions<T: DeserializeOwned>(&self) -> Result<Vec<T>> {
        self.inner
            .latest_of_kind(kinds::SESSION)?
            .iter()
            .map(|r| r.decode())
            .collect()
    }

    /// Every session record but the imported ones (theseus-7087): an
    /// imported session is told by its key (`import::SESSION_PREFIX`), and
    /// their keys are one run in key order, which the index's walk steps
    /// past without visiting (theseus-26jo), so a list of the live sessions
    /// costs them alone however large the import.
    pub fn live_sessions<T: DeserializeOwned>(&self) -> Result<Vec<T>> {
        self.inner
            .latest_of_kind_except(kinds::SESSION, crate::import::SESSION_PREFIX)?
            .iter()
            .map(|r| r.decode())
            .collect()
    }

    /// How many sessions there are, from the index's keys alone: no record
    /// is read (theseus-byu).
    pub fn session_count(&self) -> Result<u64> {
        self.inner.count_keys(kinds::SESSION)
    }

    /// Append a ledger row; returns its position in the WAL.
    pub fn append_ledger<T: Serialize>(&self, row: &T) -> Result<u64> {
        let p = self.commit(&[NewRecord::json(kinds::LEDGER, None, row)?])?;
        Ok(p[0])
    }

    pub fn ledger_len(&self) -> Result<u64> {
        self.inner.count_of_kind(kinds::LEDGER)
    }

    /// Newest `n` ledger rows, oldest first, as (position, row).
    pub fn ledger_tail<T: DeserializeOwned>(&self, n: usize) -> Result<Vec<(u64, T)>> {
        self.inner
            .tail_of_kind(kinds::LEDGER, n)?
            .iter()
            .map(|r| Ok((r.position, r.decode()?)))
            .collect()
    }

    /// One page of the ledger through the index (theseus-vm3n.5).
    /// `None` while the index's shape is built after serving, for a page by
    /// tag or by time: the caller scans, as before.
    pub fn ledger_page(
        &self,
        page: &theseus_store::Page,
    ) -> Result<Option<theseus_store::PageOut>> {
        debug_assert_eq!(page.kind, kinds::LEDGER);
        #[cfg(test)]
        if self.page_fault.load(std::sync::atomic::Ordering::Relaxed) {
            anyhow::bail!("an injected fault: the ledger page was not read");
        }
        #[cfg(test)]
        if self.page_window.load(std::sync::atomic::Ordering::Relaxed) {
            return Ok(None);
        }
        #[cfg(test)]
        if let Some(kind) = self.page_omit.lock().unwrap().clone() {
            let tag = format!("\"kind\":\"{kind}\"");
            return Ok(self.inner.page(page)?.map(|mut out| {
                let before = out.records.len();
                out.records
                    .retain(|r| !String::from_utf8_lossy(&r.payload).contains(&tag));
                out.omitted += before - out.records.len();
                out
            }));
        }
        self.inner.page(page)
    }

    /// The first `n` ledger rows after position `after`, oldest first, as
    /// (position, row): one page of a walk from the start (theseus-xo0m).
    pub fn ledger_after<T: DeserializeOwned>(&self, after: u64, n: usize) -> Result<Vec<(u64, T)>> {
        self.inner
            .of_kind_after(kinds::LEDGER, after, n)?
            .iter()
            .map(|r| Ok((r.position, r.decode()?)))
            .collect()
    }

    /// The WAL's last position: everything the kernel has ever written.
    pub fn last_position(&self) -> u64 {
        self.inner.last_position()
    }

    /// The last position known synced (`WalStore::synced_to`): how far the
    /// durability tender ships (theseus-mgw.12).
    pub fn synced_to(&self) -> u64 {
        self.inner.synced_to()
    }

    /// Wait until the record at `position`, which [`Store::append`] gave, is on disk, with every one
    /// before it (`WalStore::durable`): for what may not happen while a crash could still lose the
    /// record that tells of it. An error is that it may not be.
    pub fn durable(&self, position: u64) -> Result<()> {
        #[cfg(test)]
        if self
            .durable_fault
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            anyhow::bail!("an injected fault: the disk did not take this record");
        }
        self.inner.durable(position)
    }

    /// Append records as one atomic frame.
    pub fn append(&self, records: &[NewRecord]) -> Result<Vec<u64>> {
        self.commit(records)
    }

    /// A session's transcript. On a turn's handle its own session's is read at
    /// the first call and kept: every node the turn's frames write joins it, so
    /// the turn reads it once (theseus-qa0). Another session, and any session
    /// off a turn's handle, is read now: its nodes are other turns' to write.
    pub fn transcript(&self, session_id: &str) -> Result<Transcript> {
        let read = || -> Result<Transcript> {
            #[cfg(test)]
            self.reads
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            self.scan_kept(session_id)
        };
        let Some(turn) = self.turn.as_ref().filter(|t| t.session == session_id) else {
            return read();
        };
        let mut t = turn.transcript.lock().unwrap();
        let nodes = match t.as_ref() {
            Some(nodes) => nodes.clone(),
            None => {
                let nodes = read()?;
                *t = Some(nodes.clone());
                nodes
            }
        };
        drop(t);
        // Tests hold the kept transcript to the store's: a node the turn
        // wrote past its handle would be missing here, and the model would
        // never read it.
        #[cfg(debug_assertions)]
        {
            let stored = self.transcript_records(session_id)?;
            let kept: Vec<(u64, &str)> = nodes.iter().map(|(p, n)| (*p, n.id.as_str())).collect();
            let stored: Vec<(u64, &str)> = stored
                .iter()
                .map(|r| (r.position, r.key.as_deref().unwrap_or_default()))
                .collect();
            assert_eq!(
                kept, stored,
                "the turn's transcript differs from the store's"
            );
        }
        Ok(nodes)
    }

    /// Every node of a session with its WAL position, in order (§4.1: order is positional).
    pub fn session_nodes(&self, session_id: &str) -> Result<Vec<(u64, crate::node::Node)>> {
        #[cfg(test)]
        self.reads
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.scan_nodes(session_id)
    }

    /// The transcripts kept across turns: stubs and sessions (theseus-0l3g).
    pub fn kept_transcripts(&self) -> (usize, usize) {
        self.kept.size()
    }

    /// The records the transcript's reads scanned (tests).
    #[cfg(test)]
    pub fn kept_scanned(&self) -> u64 {
        self.kept.scanned.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// How many times the transcript was read in full (tests).
    #[cfg(test)]
    pub fn transcript_reads(&self) -> u64 {
        self.reads.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// [`Store::session_nodes`] for a pass that reads each session once (the
    /// import's people steps, an append's check, an erase, the identity-file
    /// read): what it decodes is not kept in the heat cache, which holds what
    /// turns come back to.
    pub fn session_nodes_once(&self, session_id: &str) -> Result<Vec<(u64, crate::node::Node)>> {
        self.node_records(session_id)?
            .into_iter()
            .map(|r| {
                let n = self.cache.node_once(r.position, &r.payload)?;
                Ok((r.position, Arc::unwrap_or_clone(n)))
            })
            .collect()
    }

    /// The newest node of a session whose stored bytes hold `needle` and that `keep` takes. The
    /// session is read in pages of [`NOTE_PAGE`] records, one held at a time, and only the nodes whose
    /// bytes hold the needle are decoded: a reader after one kind of note in a long session (the MCP
    /// board's last word on a server, issue 74) holds one page and decodes none of the rest. It still
    /// reads the whole session, so its reader asks once and keeps the answer.
    pub fn last_node_holding(
        &self,
        session_id: &str,
        needle: &str,
        keep: impl Fn(&crate::node::Node) -> bool,
    ) -> Result<Option<crate::node::Node>> {
        let needle = needle.as_bytes();
        let mut found = None;
        let mut after = 0u64;
        loop {
            let page = self.inner.scan_scope(session_id, after, NOTE_PAGE)?;
            let Some(last) = page.last().map(|r| r.position) else {
                break;
            };
            for r in page.iter().filter(|r| r.kind == kinds::NODE) {
                let holds =
                    needle.is_empty() || r.payload.windows(needle.len()).any(|w| w == needle);
                if holds {
                    let n = self.cache.node_once(r.position, &r.payload)?;
                    if keep(&n) {
                        found = Some(Arc::unwrap_or_clone(n));
                    }
                }
            }
            if page.len() < NOTE_PAGE {
                break;
            }
            after = last;
        }
        Ok(found)
    }

    /// A session's nodes whose stored bytes hold `needle`, oldest first, read as [`Self::last_node_holding`] reads:
    /// in pages of [`NOTE_PAGE`] records, decoding only the nodes whose bytes hold the needle. A turn's own calls,
    /// read at its end by their turn's id (`ladder::ran`, issue 103), decode the turn's nodes and none of the rest;
    /// those are kept in the cache, as the next turn reads them.
    pub fn nodes_holding(
        &self,
        session_id: &str,
        needle: &str,
    ) -> Result<Vec<Arc<crate::node::Node>>> {
        let needle = needle.as_bytes();
        let mut out = Vec::new();
        let mut after = 0u64;
        loop {
            let page = self.inner.scan_scope(session_id, after, NOTE_PAGE)?;
            let Some(last) = page.last().map(|r| r.position) else {
                break;
            };
            for r in page.iter().filter(|r| r.kind == kinds::NODE) {
                if needle.is_empty() || r.payload.windows(needle.len()).any(|w| w == needle) {
                    out.push(self.cache.node(r.position, &r.payload)?);
                }
            }
            if page.len() < NOTE_PAGE {
                break;
            }
            after = last;
        }
        Ok(out)
    }

    fn scan_nodes(&self, session_id: &str) -> Result<Vec<(u64, crate::node::Node)>> {
        self.node_records(session_id)?
            .into_iter()
            .map(|r| {
                let n = self.cache.node(r.position, &r.payload)?;
                Ok((r.position, Arc::unwrap_or_clone(n)))
            })
            .collect()
    }

    /// A session's node records, undecoded: position, id (the key), bytes.
    fn node_records(&self, session_id: &str) -> Result<Vec<Record>> {
        let mut out = self.inner.scan_scope(session_id, 0, usize::MAX)?;
        out.retain(|r| r.kind == kinds::NODE);
        Ok(out)
    }

    /// A session's transcript's records: its own, after the nodes it
    /// inherits when it is a fork (theseus-2qzx, `fork`).
    fn transcript_records(&self, session_id: &str) -> Result<Vec<Record>> {
        let mut out = match crate::fork::origin_of(self, session_id)? {
            Some(o) => crate::fork::prefix_records(self, &o)?,
            None => Vec::new(),
        };
        out.extend(self.node_records(session_id)?);
        Ok(out)
    }

    /// A session's nodes as stubs (M6 step 33): what each record gives
    /// without a decode, its node decoded at a reader's first touch, or
    /// served by position from the heat cache when a reader decoded it before.
    ///
    /// The session's stubs read before are kept across turns
    /// (`transcripts`, theseus-0l3g): a read takes them and reads only the
    /// session's own records after them.
    fn scan_kept(&self, session_id: &str) -> Result<Transcript> {
        let stubs = |records: Vec<Record>| -> Result<Transcript> {
            records
                .into_iter()
                .map(|r| {
                    let p = r.position;
                    Ok((
                        p,
                        crate::stub::Stub::of_record(r, &self.cache, &self.inner)?,
                    ))
                })
                .collect()
        };
        let (nodes, through) = match self.kept.take(session_id) {
            Some((mut nodes, through)) => {
                let mut new = self.inner.scan_scope(session_id, through, usize::MAX)?;
                #[cfg(test)]
                self.kept
                    .scanned
                    .fetch_add(new.len() as u64, std::sync::atomic::Ordering::Relaxed);
                let through = new.last().map_or(through, |r| r.position);
                new.retain(|r| r.kind == kinds::NODE);
                nodes.extend(stubs(new)?);
                (nodes, through)
            }
            None => {
                let records = self.transcript_records(session_id)?;
                #[cfg(test)]
                self.kept
                    .scanned
                    .fetch_add(records.len() as u64, std::sync::atomic::Ordering::Relaxed);
                // A fork's own records follow the ones it inherits.
                let through = records
                    .iter()
                    .rev()
                    .find(|r| r.scope.as_deref() == Some(session_id))
                    .map_or(0, |r| r.position);
                (stubs(records)?, through)
            }
        };
        let cold = nodes
            .iter()
            .map(|(p, n)| (*p, n.cold(&self.cache, &self.inner)))
            .collect();
        self.kept.put(session_id, cold, through);
        Ok(nodes)
    }

    /// The heat cache of decoded nodes (M6 step 33).
    pub fn node_cache(&self) -> &Arc<NodeCache> {
        &self.cache
    }

    /// A session's first node, with its WAL position: a task's brief
    /// (theseus-jpff). Its records are read from the start a few at a time,
    /// so a long session is not read whole.
    pub fn first_node(&self, session_id: &str) -> Result<Option<(u64, crate::node::Node)>> {
        let mut after = 0;
        loop {
            let records = self.inner.scan_scope(session_id, after, 8)?;
            let Some(last) = records.last() else {
                return Ok(None);
            };
            after = last.position;
            if let Some(r) = records.iter().find(|r| r.kind == kinds::NODE) {
                let n = self.cache.node(r.position, &r.payload)?;
                return Ok(Some((r.position, Arc::unwrap_or_clone(n))));
            }
        }
    }

    /// Newest `n` nodes across every session, oldest first.
    pub fn recent_nodes(&self, n: usize) -> Result<Vec<(u64, crate::node::Node)>> {
        self.inner
            .tail_of_kind(kinds::NODE, n)?
            .iter()
            .map(|r| {
                let n = self.cache.node(r.position, &r.payload)?;
                Ok((r.position, Arc::unwrap_or_clone(n)))
            })
            .collect()
    }

    pub fn node_count(&self) -> Result<u64> {
        self.inner.count_of_kind(kinds::NODE)
    }

    /// A node by its id, with its WAL position.
    pub fn get_node(&self, id: &str) -> Result<Option<(u64, crate::node::Node)>> {
        match self.inner.latest_by_key(kinds::NODE, id)? {
            Some(r) => {
                let n = self.cache.node(r.position, &r.payload)?;
                Ok(Some((r.position, Arc::unwrap_or_clone(n))))
            }
            None => Ok(None),
        }
    }

    /// The newest ledger row keyed `key` (a judgment's `jdg_…`).
    pub fn ledger_by_key(&self, key: &str) -> Result<Option<Record>> {
        self.inner.latest_by_key(kinds::LEDGER, key)
    }

    /// Every record of a scope after the position `after`, oldest first: a
    /// session's, or the edges into a node (`in:<node>`, 12a).
    pub fn scope_after(&self, scope: &str, after: u64) -> Result<Vec<Record>> {
        #[cfg(test)]
        if self.scope_fault.load(std::sync::atomic::Ordering::Relaxed) {
            anyhow::bail!("an injected fault: the scope was not read");
        }
        self.inner.scan_scope(scope, after, usize::MAX)
    }

    /// A scope's records after `after`, oldest first, at most `limit`: a
    /// page of `scope_after`, for a reader that holds one page at a time.
    pub fn scope_page(&self, scope: &str, after: u64, limit: usize) -> Result<Vec<Record>> {
        self.inner.scan_scope(scope, after, limit)
    }

    pub fn get_compilation(&self, id: &str) -> Result<Option<crate::compiler::Compilation>> {
        match self.inner.latest_by_key(kinds::COMPILATION, id)? {
            Some(r) => Ok(Some(r.decode()?)),
            None => Ok(None),
        }
    }

    /// A session's compilations, oldest first.
    pub fn session_compilations(
        &self,
        session_id: &str,
    ) -> Result<Vec<crate::compiler::Compilation>> {
        let mut out = Vec::new();
        for r in self.inner.scan_scope(session_id, 0, usize::MAX)? {
            if r.kind == kinds::COMPILATION {
                out.push(r.decode()?);
            }
        }
        Ok(out)
    }

    /// Newest `n` compilations across every session, oldest first.
    pub fn recent_compilations(&self, n: usize) -> Result<Vec<crate::compiler::Compilation>> {
        self.inner
            .tail_of_kind(kinds::COMPILATION, n)?
            .iter()
            .map(|r| r.decode())
            .collect()
    }

    /// The same store as the kernel's `Store` trait object (one WAL, one index).
    pub fn inner(&self) -> &Arc<WalStore> {
        &self.inner
    }
}

#[cfg(test)]
mod tests_flush;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::ledger::LedgerRow;
    use crate::node::Node;
    use std::collections::BTreeMap;

    fn row(kind: &str) -> NewRecord {
        let r = LedgerRow::named(kind, Some("ses_t"), Some("turn_t"), serde_json::Value::Null);
        NewRecord::json(kinds::LEDGER, None, &r).unwrap()
    }

    fn labels(s: &Store, after: u64) -> Vec<String> {
        s.inner
            .scan(after + 1, None, 100)
            .unwrap()
            .iter()
            .map(|r| match r.kind {
                kinds::LEDGER => r.decode::<LedgerRow>().unwrap().kind,
                k => kinds::name(k).to_string(),
            })
            .collect()
    }

    /// A turn's rows wait for its next frame, whoever commits it: the turn's
    /// own write or the kernel through `shared` (theseus-qa0). They go in
    /// front, in the order written, and the caller gets its own positions. A
    /// crash loses only the rows still waiting.
    #[test]
    fn a_turns_rows_ride_in_its_next_frame_and_a_crash_loses_only_those() {
        let d = tempfile::tempdir().unwrap();
        let store = Store::open(d.path()).unwrap();
        let frames = |s: &Store| s.stats().unwrap().frames_appended;
        let t = store.for_turn("ses_t");
        let (f0, p0) = (frames(&store), store.last_position());
        t.defer(row("turn.started")).unwrap();
        t.defer(row("context.compiled")).unwrap();
        assert_eq!(frames(&store), f0, "a deferred row writes nothing");
        t.put_session("ses_t", &serde_json::json!({"n": 1}))
            .unwrap();
        assert_eq!(frames(&store), f0 + 1);
        assert_eq!(
            labels(&store, p0),
            [
                "ledger.chain_started",
                "turn.started",
                "context.compiled",
                "session"
            ]
        );
        let p1 = store.last_position();
        t.defer(row("loop.started")).unwrap();
        let at = t
            .shared()
            .append(&[NewRecord::json(kinds::META, Some("m"), &1).unwrap()])
            .unwrap();
        assert_eq!(
            at,
            vec![p1 + 2],
            "the kernel gets its own record's position"
        );
        assert_eq!(labels(&store, p1), ["loop.started", "meta"]);
        // Another handle's writes do not carry the turn's rows.
        t.defer(row("loop.ended")).unwrap();
        store.put_meta("other", &2).unwrap();
        assert_eq!(labels(&store, p1 + 2), ["meta"]);
        // The process dies with a row still waiting.
        drop((t, store));
        let reopened = Store::open(d.path()).unwrap();
        assert_eq!(reopened.last_position(), p1 + 3);
        assert!(!labels(&reopened, p0).contains(&"loop.ended".to_string()));
    }

    /// A row deferred with no turn behind it (a binding's: theseus-ht8b, the
    /// owner's "all rows ride along", 2026-11-12) rides the next frame any
    /// writer on the store commits, and costs no frame and no fdatasync of
    /// its own. Until that frame it is in no WAL, so a crash loses it,
    /// deliberately: the log is the truth and the row is not in it.
    #[tokio::test]
    async fn binding_rows_ride_the_next_frame_and_a_crash_before_it_loses_them() {
        let d = tempfile::tempdir().unwrap();
        let store = Store::open(d.path()).unwrap();
        // Long enough that only a frame can carry them here; the bound has
        // its own test below.
        store.defer_within(std::time::Duration::from_secs(600));
        let frames = |s: &Store| s.stats().unwrap().frames_appended;
        let (f0, p0) = (frames(&store), store.last_position());
        for kind in ["discord.message.in", "discord.reply.posted"] {
            store
                .defer_ledger(&LedgerRow::named(
                    kind,
                    Some("ses_t"),
                    None,
                    serde_json::Value::Null,
                ))
                .unwrap();
        }
        assert_eq!(frames(&store), f0, "no frame of their own");
        assert_eq!(
            (store.last_position(), store.ledger_len().unwrap()),
            (p0, 0),
            "and nothing in the log or the index: a crash here loses them"
        );
        // The turn's next frame carries them, in front of its own rows.
        let t = store.for_turn("ses_t");
        t.defer(row("turn.started")).unwrap();
        t.put_session("ses_t", &serde_json::json!({"n": 1}))
            .unwrap();
        assert_eq!(frames(&store), f0 + 1, "one frame for all of it");
        assert_eq!(
            labels(&store, p0),
            [
                "ledger.chain_started",
                "discord.message.in",
                "discord.reply.posted",
                "turn.started",
                "session"
            ]
        );
    }

    /// A row with no frame behind it waits at most `DEFER_WITHIN` before the
    /// store writes it on its own: the owner's bound of 2026-11-12 20:46, "a
    /// binding row with no frame behind it waits at most ONE SECOND before
    /// the store syncs it on its own". The bound itself is asserted here;
    /// the wait is lowered so the test costs milliseconds, and the loop ends
    /// on the frame, never on a sleep's length. The frame counts when the log
    /// has taken it and the writer indexes it a moment later, which is where a
    /// read of the row looks (`scan`), so the loop waits for the row to be
    /// readable as well: under load the 5 ms poll looked between the two and
    /// read an empty log (the row was there, once, a moment after).
    #[tokio::test]
    async fn a_row_with_no_frame_behind_it_is_written_within_the_bound() {
        assert_eq!(
            super::DEFER_WITHIN,
            std::time::Duration::from_secs(1),
            "the owner's bound"
        );
        let d = tempfile::tempdir().unwrap();
        let store = Store::open(d.path()).unwrap();
        store.defer_within(std::time::Duration::from_millis(20));
        let frames = |s: &Store| s.stats().unwrap().frames_appended;
        let (f0, p0) = (frames(&store), store.last_position());
        store
            .defer_ledger(&LedgerRow::named(
                "discord.message.in",
                Some("ses_t"),
                None,
                serde_json::Value::Null,
            ))
            .unwrap();
        assert_eq!(frames(&store), f0, "not on the caller's path");
        let t0 = std::time::Instant::now();
        while frames(&store) == f0 || labels(&store, p0).is_empty() {
            assert!(
                t0.elapsed() < std::time::Duration::from_secs(20),
                "the row waited {:?} with no frame behind it",
                t0.elapsed()
            );
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        assert_eq!(frames(&store), f0 + 1, "one frame, the store's own");
        assert_eq!(
            labels(&store, p0),
            ["ledger.chain_started", "discord.message.in"]
        );
    }

    /// The stop writes a row of its own, and that frame carries whatever
    /// waits, so a clean stop loses no binding row (theseus-ht8b). A frame
    /// that fails gives the rows back, in front of what came since, and the
    /// next frame carries them.
    #[tokio::test]
    async fn a_failed_frame_gives_the_waiting_rows_back_and_the_stops_frame_carries_them() {
        let d = tempfile::tempdir().unwrap();
        let store = Store::open(d.path()).unwrap();
        store.defer_within(std::time::Duration::from_secs(600));
        let frames = |s: &Store| s.stats().unwrap().frames_appended;
        let (f0, p0) = (frames(&store), store.last_position());
        store
            .defer_ledger(&LedgerRow::named(
                "discord.message.in",
                Some("ses_t"),
                None,
                serde_json::Value::Null,
            ))
            .unwrap();
        store.fail_plain_frame(|_| true);
        store.put_meta("m", &1).unwrap_err();
        assert_eq!(frames(&store), f0, "nothing was written");
        // The stop's own row, which is a plain append (`stop_record`).
        store
            .append_ledger(&LedgerRow::named(
                "server.stopping",
                None,
                None,
                serde_json::Value::Null,
            ))
            .unwrap();
        assert_eq!(frames(&store), f0 + 1);
        assert_eq!(
            labels(&store, p0),
            [
                "ledger.chain_started",
                "discord.message.in",
                "server.stopping"
            ],
            "the row the failed frame gave back rode the stop's"
        );
    }

    /// A turn's transcript is read at its first reader and kept (theseus-qa0):
    /// the nodes its frames write join it with their positions, the kernel's
    /// frames included, and no later reader reads it again. Another session's
    /// node does not join, and a node written past the handle is not in it
    /// (in a test build, `transcript` would then panic naming the gap).
    #[test]
    fn a_turns_transcript_is_read_once_and_keeps_what_the_turn_writes() {
        let d = tempfile::tempdir().unwrap();
        let store = Store::open(d.path()).unwrap();
        let node = |sid: &str, text: &str| Node::user(sid, None, "op", text);
        let ids = |v: &Transcript| -> Vec<(u64, String)> {
            v.iter().map(|(p, n)| (*p, n.id.clone())).collect()
        };
        let n1 = node("ses_t", "one");
        let p1 = store.append(&[n1.record().unwrap()]).unwrap()[0];
        let t = store.for_turn("ses_t");
        let r0 = store.transcript_reads();
        assert_eq!(ids(&t.transcript("ses_t").unwrap()), [(p1, n1.id.clone())]);
        let (n2, n3, other) = (
            node("ses_t", "two"),
            node("ses_t", "three"),
            node("ses_o", "x"),
        );
        t.defer(row("loop.started")).unwrap();
        let p2 = t.append(&[n2.record().unwrap()]).unwrap()[0];
        let p3 = t.shared().append(&[n3.record().unwrap()]).unwrap()[0];
        t.append(&[other.record().unwrap()]).unwrap();
        let kept = t.transcript("ses_t").unwrap();
        assert_eq!(ids(&kept), [(p1, n1.id), (p2, n2.id), (p3, n3.id.clone())]);
        assert_eq!(kept[2].1.body, n3.body, "decoded from the bytes written");
        assert_eq!(store.transcript_reads() - r0, 1, "read once");
        // Another turn reads its own.
        assert_eq!(
            store.for_turn("ses_t").transcript("ses_t").unwrap().len(),
            3
        );
        assert_eq!(store.transcript_reads() - r0, 2);
        // A node written through another handle does not join the kept one.
        store
            .append(&[node("ses_t", "four").record().unwrap()])
            .unwrap();
        let held = t.turn.as_ref().unwrap().transcript.lock().unwrap();
        assert_eq!(held.as_ref().unwrap().len(), 3);
    }

    /// Two frames committed at once can return in the other order than their
    /// positions (theseus-a60). Their nodes still join the kept transcript at
    /// their positions, as a fresh read has them (in a test build,
    /// `transcript` compares the two).
    #[test]
    fn nodes_join_the_kept_transcript_at_their_positions() {
        let d = tempfile::tempdir().unwrap();
        let store = Store::open(d.path()).unwrap();
        let t = store.for_turn("ses_t");
        let node = |text: &str| Node::user("ses_t", None, "op", text);
        let first = node("first");
        let p0 = t.append(&[first.record().unwrap()]).unwrap()[0];
        assert_eq!(t.transcript("ses_t").unwrap().len(), 1);
        let (a, b) = (node("a"), node("b"));
        let (ra, rb) = (vec![a.record().unwrap()], vec![b.record().unwrap()]);
        // Both frames are written; the later one's commit returns first.
        let pa = store.inner.append(&ra).unwrap();
        let pb = store.inner.append(&rb).unwrap();
        let turn = t.turn.as_ref().unwrap();
        turn.wrote(&rb, &pb, &store.cache);
        turn.wrote(&ra, &pa, &store.cache);
        let kept: Vec<(u64, String)> = t
            .transcript("ses_t")
            .unwrap()
            .iter()
            .map(|(p, n)| (*p, n.id.clone()))
            .collect();
        assert_eq!(kept, [(p0, first.id), (pa[0], a.id), (pb[0], b.id)]);
    }

    /// A turn's handle keeps only its own session: another session
    /// is read from the store at each call, so a node its own turn writes after
    /// this turn's first read is in this turn's next read of it.
    #[test]
    fn another_sessions_transcript_is_read_fresh_on_a_turns_handle() {
        let d = tempfile::tempdir().unwrap();
        let store = Store::open(d.path()).unwrap();
        let (x, y) = (store.for_turn("ses_x"), store.for_turn("ses_y"));
        let node = |text: &str| Node::user("ses_y", None, "op", text);
        let one = node("one");
        let p1 = y.append(&[one.record().unwrap()]).unwrap()[0];
        assert_eq!(x.transcript("ses_y").unwrap().len(), 1);
        let two = node("two");
        let p2 = y.append(&[two.record().unwrap()]).unwrap()[0];
        let seen: Vec<(u64, String)> = (x.transcript("ses_y").unwrap().iter())
            .map(|(p, n)| (*p, n.id.clone()))
            .collect();
        assert_eq!(seen, [(p1, one.id), (p2, two.id)], "Y's own turn wrote it");
    }

    /// Reading another session never evicts the turn's own: its own is read
    /// once, before and after, and its frames' nodes join it meanwhile.
    #[test]
    fn reading_another_session_keeps_the_turns_own() {
        let d = tempfile::tempdir().unwrap();
        let store = Store::open(d.path()).unwrap();
        let mine = |text: &str| Node::user("ses_x", None, "op", text);
        let n1 = mine("one");
        store.append(&[n1.record().unwrap()]).unwrap();
        store
            .append(&[Node::user("ses_y", None, "op", "y").record().unwrap()])
            .unwrap();
        let x = store.for_turn("ses_x");
        let r0 = store.transcript_reads();
        assert_eq!(x.transcript("ses_x").unwrap().len(), 1);
        assert_eq!(store.transcript_reads() - r0, 1);
        assert_eq!(x.transcript("ses_y").unwrap().len(), 1);
        assert_eq!(store.transcript_reads() - r0, 2, "another session is read");
        let n2 = mine("two");
        let p2 = x.append(&[n2.record().unwrap()]).unwrap()[0];
        let own = x.transcript("ses_x").unwrap();
        assert_eq!(
            store.transcript_reads() - r0,
            2,
            "its own is not read again"
        );
        assert_eq!(
            own.last().map(|(p, n)| (*p, n.id.clone())),
            Some((p2, n2.id))
        );
    }

    /// `flush` writes what still waits in one frame, and nothing when
    /// nothing waits; a frame that fails leaves its rows waiting.
    #[test]
    fn flush_writes_what_waits_and_a_failed_frame_keeps_its_rows() {
        let d = tempfile::tempdir().unwrap();
        let store = Store::open(d.path()).unwrap();
        let t = store.for_turn("ses_t");
        let f0 = store.stats().unwrap().frames_appended;
        t.flush().unwrap();
        assert_eq!(store.stats().unwrap().frames_appended, f0, "nothing waits");
        t.defer(row("turn.ended")).unwrap();
        t.defer(row("turn.trace")).unwrap();
        let p0 = store.last_position();
        t.flush().unwrap();
        assert_eq!(store.stats().unwrap().frames_appended, f0 + 1);
        assert_eq!(
            labels(&store, p0),
            ["ledger.chain_started", "turn.ended", "turn.trace"]
        );

        // A WAL with room for one small frame only: the second append fails.
        let full = tempfile::tempdir().unwrap();
        let wal = WalStore::open(
            full.path(),
            WalConfig {
                max_total_bytes: Some(600),
                ..WalConfig::default()
            },
        )
        .unwrap();
        let small = Store {
            inner: Arc::new(wal),
            dir: full.path().to_path_buf(),
            blobs: Arc::new(crate::blobs::Blobs::new(full.path())),
            turn: None,
            pending: Arc::default(),
            cache: Arc::default(),
            kept: Arc::default(),
            sessions: Arc::default(),
            watcher: Arc::default(),
            tasks: Arc::default(),
            held_writes: Arc::default(),
            reads: Default::default(),
            faults: Default::default(),
            plain_faults: Default::default(),
            retained_faults: Default::default(),
            page_fault: Default::default(),
            page_window: Default::default(),
            page_omit: Default::default(),
            scope_fault: Default::default(),
            durable_fault: Default::default(),
        }
        .for_turn("ses_t");
        small.put_meta("a", &1).unwrap();
        small.defer(row("loop.ended")).unwrap();
        let big = "x".repeat(1000);
        assert!(small.put_meta("b", &big).is_err(), "the WAL is full");
        let waiting = small.turn.as_ref().unwrap().waiting.lock().unwrap().len();
        assert_eq!(waiting, 1, "the row waits for the next frame");
    }

    /// A copy of the store an older binary wrote (460a35b, before F2; see the
    /// fixture's README), in a temporary directory.
    pub(crate) fn older_store() -> tempfile::TempDir {
        let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/store-460a35b");
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("wal")).unwrap();
        for f in ["MANIFEST.json", "index.redb", "wal/000000001.seg"] {
            std::fs::copy(from.join(f), d.path().join(f)).unwrap();
        }
        d
    }

    /// The versioned-reader rule (P5b, theseus-qa0 F4a): today's binary
    /// opens a store an older one wrote, as it is, and reads every record in
    /// it into today's types: sessions, executions, actions, completions,
    /// nodes, the compilation, and the ledger. Reading marks nothing.
    #[test]
    fn a_store_an_older_binary_wrote_reads_every_record() {
        use theseus_kernel::{Action, Completion, Execution};
        let d = older_store();
        let store = Store::open(d.path()).unwrap();
        let st = store.stats().unwrap();
        assert_eq!(st.last_position, 121);
        assert!(
            store.inner.recovery().checked_from.is_some() && st.history_bytes > 0,
            "the old index's checkpoint spares the open its history: {st:?}"
        );
        let all = store.inner.scan(1, None, usize::MAX).unwrap();
        assert_eq!(all.len(), 121, "every position reads");
        let mut by_kind: BTreeMap<&str, usize> = BTreeMap::new();
        for r in &all {
            let name = kinds::name(r.kind);
            *by_kind.entry(name).or_default() += 1;
            let read = match r.kind {
                kinds::SESSION => r.decode::<crate::session::SessionRecord>().map(|_| ()),
                kinds::LEDGER => r.decode::<LedgerRow>().map(|_| ()),
                kinds::EXECUTION => Execution::from_stored(&r.payload, 100_000_000).map(|_| ()),
                kinds::ACTION | kinds::OUTBOX => r.decode::<Action>().map(|_| ()),
                kinds::COMPLETION => r.decode::<Completion>().map(|_| ()),
                kinds::NODE => r.decode::<crate::node::Node>().map(|_| ()),
                kinds::COMPILATION => r.decode::<crate::compiler::Compilation>().map(|_| ()),
                _ => r.decode::<serde_json::Value>().map(|_| ()),
            };
            read.unwrap_or_else(|e| panic!("{name} at {}: {e:#}", r.position));
        }
        let want: BTreeMap<&str, usize> = [
            ("session", 6),
            ("ledger", 76),
            ("execution", 17),
            ("action", 14),
            ("completion", 2),
            ("node", 5),
            ("compilation", 1),
        ]
        .into_iter()
        .collect();
        assert_eq!(by_kind, want);

        // Through the product's own reads: every session, and the turn's
        // transcript.
        let sessions: Vec<crate::session::SessionRecord> = store.list_sessions().unwrap();
        assert_eq!(sessions.len(), 4);
        let nodes: usize = sessions
            .iter()
            .map(|s| store.session_nodes(&s.session_id).unwrap().len())
            .sum();
        assert_eq!(nodes, 5, "every node belongs to a session");
        assert!(store.recent_compilations(5).unwrap().len() == 1);
        let kinds_seen: Vec<String> = store
            .ledger_tail::<LedgerRow>(200)
            .unwrap()
            .into_iter()
            .map(|(_, r)| r.kind)
            .collect();
        assert!(kinds_seen.iter().any(|k| k == "tool.job_started"));
        let m: serde_json::Value =
            serde_json::from_slice(&std::fs::read(d.path().join("MANIFEST.json")).unwrap())
                .unwrap();
        assert_eq!(m["format"], 2, "reading marks nothing: {m}");
    }

    /// An older store's `context.recompiled` rows (no longer written, issue 46) still read: through
    /// the product's ledger read, as a kind the protocol still names, naming a compilation.
    #[test]
    fn an_older_stores_recompiled_rows_still_read() {
        let d = older_store();
        let store = Store::open(d.path()).unwrap();
        let old: Vec<LedgerRow> = store
            .ledger_tail::<LedgerRow>(200)
            .unwrap()
            .into_iter()
            .map(|(_, r)| r)
            .filter(|r| r.kind == "context.recompiled")
            .collect();
        assert!(!old.is_empty(), "the fixture holds an old recompiled row");
        assert_eq!(
            theseus_protocol::LedgerKind::parse(&old[0].kind),
            Some(theseus_protocol::LedgerKind::ContextRecompiled)
        );
        assert!(
            old.iter().all(|r| r.data["compilation_id"].is_string()),
            "{old:?}"
        );
    }

    /// The first write into an older binary's store (theseus-ptx1): its
    /// manifest moves to this build's format first, so an older build now
    /// refuses it, and the store opens again here and reads the edge from
    /// the scope into its target.
    #[test]
    fn a_write_moves_an_older_store_to_this_builds_format() {
        use crate::graph::{Edge, EdgeKind, VIA_REPORT};
        let edge = Edge::new(EdgeKind::DerivedFrom, "msg_copy", "msg_first", VIA_REPORT);
        let d = older_store();
        let store = Store::open(d.path()).unwrap();
        store.append(&[edge.record().unwrap()]).unwrap();
        drop(store);
        let m: serde_json::Value =
            serde_json::from_slice(&std::fs::read(d.path().join("MANIFEST.json")).unwrap())
                .unwrap();
        assert_eq!(m["format"], 63, "the write moved it: {m}");
        let store = Store::open(d.path()).unwrap();
        let into = store.scope_after("in:msg_first", 0).unwrap();
        assert_eq!(into.len(), 1);
        assert_eq!(into[0].decode::<Edge>().unwrap(), edge);
        assert_eq!(store.stats().unwrap().last_position, 122);
    }

    /// theseus-7nfj: an older binary's log is unmarked. Its torn tail is cut
    /// as before; this build's first write goes on with marked frames, and
    /// the mixed log opens whole. Once this build's writer has synced, its
    /// marks cover the old frames too: rot in the last old frame is refused
    /// with no index, where it was cut.
    #[test]
    fn an_older_stores_log_goes_on_marked_and_its_marks_cover_the_old_frames() {
        use std::os::unix::fs::FileExt;
        use theseus_store::wal::{Layout, WholeAfter};
        let open = |d: &Path| WalStore::open(d, WalConfig::default());
        // The old log alone, its last frame torn, with no index: cut as
        // before, with nothing known synced.
        let d = older_store();
        let seg = d.path().join("wal/000000001.seg");
        std::fs::remove_file(d.path().join("index.redb")).unwrap();
        let len = std::fs::metadata(&seg).unwrap().len();
        std::fs::OpenOptions::new()
            .write(true)
            .open(&seg)
            .unwrap()
            .set_len(len - 3)
            .unwrap();
        let st = open(d.path()).unwrap().stats().unwrap();
        assert_eq!(st.last_position, 120);
        let cut = st.cut.expect("the cut is reported");
        assert_eq!(
            (cut.offset, cut.position, cut.whole_after, cut.synced_to),
            (59_770, 121, None::<WholeAfter>, 0)
        );

        // A mixed log: the old frames, then this build's.
        let d = older_store();
        let seg = d.path().join("wal/000000001.seg");
        let s = open(d.path()).unwrap();
        for i in 0..2 {
            s.append(&[row(&format!("test.mixed{i}"))]).unwrap();
        }
        drop(s);
        let bytes = std::fs::read(&seg).unwrap();
        assert_eq!(Layout::at(&bytes, 59_770), Some(Layout::Unmarked));
        assert_eq!(Layout::at(&bytes, 59_867), Some(Layout::Marked));
        let s = open(d.path()).unwrap();
        // The old frames, the chain's start row, and the two rows.
        assert_eq!(s.last_position(), 124);
        assert_eq!(s.scan(1, None, usize::MAX).unwrap().len(), 124);
        drop(s);

        // Rot in the last old frame's body (position 121), with no index.
        std::fs::remove_file(d.path().join("index.redb")).unwrap();
        let f = std::fs::OpenOptions::new().write(true).open(&seg).unwrap();
        f.write_all_at(&[bytes[59_800] ^ 0x08], 59_800).unwrap();
        let rotten = std::fs::read(&seg).unwrap();
        let e = format!("{:#}", open(d.path()).err().expect("refused, not cut"));
        for says in [
            "at offset 59770",
            "at position 121, which was synced",
            "(its mark)",
            "nothing was cut",
        ] {
            assert!(e.contains(says), "{says}: {e}");
        }
        assert_eq!(std::fs::read(&seg).unwrap(), rotten, "nothing was cut");
    }
}
