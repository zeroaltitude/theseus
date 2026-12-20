//! A server's life past its start (build 263, item 1): servers that start
//! and stay usable.
//!
//! - **Cold and warm bounds.** A request to a server not yet ready (its
//!   index loading: rust-analyzer took about 140 s on this repository) waits
//!   up to `[lsp] cold_timeout_secs`; one to a ready server, up to
//!   `request_timeout_secs` ([`Board::bound_for`]).
//! - **A timeout cancels, and does not kill.** The request is cancelled at
//!   the server (`$/cancelRequest`, the client's), and the server is asked a
//!   probe: a `$/` request, which a server answers at once ("method not
//!   found") while its main loop is alive. Answered, the server stays up;
//!   unanswered within [`PROBE_WITHIN`], it is stopped (`unresponsive`). After
//!   [`TIMEOUTS_IN_A_ROW`] timeouts in a row it is stopped with no probe
//!   (`timeouts`). Each timeout is an `lsp.timeout` fact.
//! - **Loading is said.** A result from a server whose index is still loading
//!   says so, in one line the same in every tool ([`LOADING`]).
//! - **A cap on servers, by class** (issue 140). At most `[lsp] max_servers`
//!   heavy servers are up (rust-analyzer, the operator's own), and at most
//!   `max_light_servers` light ones (`super::LIGHT`), counted apart; a start
//!   past its class's cap stops the least recently used server of that class
//!   with no request in flight (`lsp.stopped`, `why=lru`), and is refused,
//!   saying why, when every one has a request in flight. A light start never
//!   stops a heavy server, so a Python file beside a large Rust workspace
//!   does not cost rust-analyzer's cold start again.

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;

use super::{lock, Board, Key, Live};
use crate::fact::lsp::LspTimeout;

/// The words a result from a loading server carries, in every tool.
pub const LOADING: &str = "index still loading: answers may be partial";

/// The timeouts in a row after which a server is stopped with no probe.
pub const TIMEOUTS_IN_A_ROW: u32 = 3;

/// How long a probe after a timeout may take.
pub const PROBE_WITHIN: Duration = Duration::from_secs(5);

/// What the board's own bound adds to a request's, so the client's bound
/// (a diagnostics wait's, which answers stale rather than fail) ends first.
pub(super) const GRACE: Duration = Duration::from_secs(1);

impl Live {
    /// Whether its index is loaded: no work-done progress running and, for
    /// a server that reports a status, quiescent (the client's own reading,
    /// which `lsp.ready` records once).
    pub fn is_ready(&self) -> bool {
        lock(&self.ready_ms).is_some() || self.client.is_ready()
    }
}

impl Board {
    /// The cold bound: a request to a server whose index is still loading.
    pub fn cold_timeout(&self) -> Duration {
        self.cold
    }

    /// How long a request to `live` may wait: the warm bound once it is
    /// ready, the cold one before.
    pub fn bound_for(&self, live: &Live) -> Duration {
        match live.is_ready() {
            true => self.timeout,
            false => self.cold,
        }
    }

    /// A request to `live` timed out after `after`: it was cancelled at the
    /// server. Probe the server, or stop it after the timeouts in a row,
    /// record it, and say what happened in a sentence.
    pub(super) async fn timed_out(
        &self,
        live: &Arc<Live>,
        method: &str,
        after: Duration,
    ) -> String {
        let n = live.timeouts.fetch_add(1, Ordering::SeqCst) + 1;
        let alive = match n >= TIMEOUTS_IN_A_ROW {
            true => None,
            false => Some(probe(live).await),
        };
        let stop = alive != Some(true);
        self.record(&LspTimeout {
            server: live.server(),
            root: live.root(),
            pid: live.pid,
            method,
            after_ms: after.as_millis() as u64,
            in_row: n,
            alive,
            action: if stop { "stopped" } else { "cancelled" },
        });
        let (server, root) = (live.server(), live.root().display());
        let head = format!("{method} got no answer within {} s", after.as_secs());
        if !stop {
            let loading = match live.is_ready() {
                true => String::new(),
                false => format!(" ({LOADING})"),
            };
            return format!(
                "{head}, and was cancelled; {server} on {root} answered a probe and stays up{loading}. \
                 Ask again, or something narrower ({TIMEOUTS_IN_A_ROW} timeouts in a row stop it)."
            );
        }
        let why = if alive.is_none() {
            "timeouts"
        } else {
            "unresponsive"
        };
        if let Some(board) = self.me() {
            let l = live.clone();
            tokio::spawn(async move { board.stop_live(&l, why).await });
        }
        match alive {
            None => format!(
                "{head}: {n} timeouts in a row, so {server} on {root} was stopped; the next call \
                 starts it again."
            ),
            Some(_) => format!(
                "{head}, and {server} on {root} did not answer a probe within {} s: it was stopped; \
                 the next call starts it again.",
                PROBE_WITHIN.as_secs()
            ),
        }
    }

    /// Whether the server named `server` is counted under `max_servers` (heavy) or
    /// `max_light_servers`; one the board has no spec for, heavy.
    pub(super) fn heavy(&self, server: &str) -> bool {
        self.specs
            .iter()
            .find(|s| s.name == server)
            .is_none_or(|s| s.heavy)
    }

    /// Room for one more server under its class's cap (`[lsp] max_servers` for a heavy one,
    /// `max_light_servers` for a light one, issue 140), reserved for `key` until the
    /// returned slot drops (its start has put it up, failed, or been dropped): servers up,
    /// starts reserved and servers still stopping count alike, across roots, so two starts at
    /// once cannot both see room (review r1, finding 6), nor can a start that comes while another
    /// start's eviction waits on its stop (review r2, finding 6). The least recently used server up with no request in flight is
    /// stopped (`lru`) to make room; none such (every one busy or still starting) is a refusal
    /// that says so. Servers of the other class are neither counted nor stopped.
    pub(super) async fn make_room(&self, key: &Key) -> Result<Slot<'_>, String> {
        let heavy = self.heavy(&key.0);
        let (cap, setting, what) = match heavy {
            true => (self.max_servers, "max_servers", ""),
            false => (self.max_light, "max_light_servers", "light "),
        };
        loop {
            let victim = {
                let mut reserved = lock(&self.reserved);
                let up = lock(&self.up);
                let others = up
                    .keys()
                    .chain(reserved.iter().filter(|k| !up.contains_key(*k)))
                    .filter(|k| *k != key && self.heavy(&k.0) == heavy)
                    .count()
                    + self.draining[usize::from(heavy)].load(Ordering::SeqCst);
                if others < cap {
                    reserved.insert(key.clone());
                    return Ok(Slot {
                        board: self,
                        key: key.clone(),
                    });
                }
                up.values()
                    .filter(|l| {
                        l.key != *key
                            && self.heavy(l.server()) == heavy
                            && l.busy.load(Ordering::SeqCst) == 0
                            && !l.ended.load(Ordering::SeqCst)
                    })
                    .min_by_key(|l| *lock(&l.last_used))
                    .cloned()
            };
            let Some(l) = victim else {
                return Err(format!(
                    "{cap} {what}language servers are up or starting, the most [lsp] {setting} \
                     allows, and each is starting or answering a request: ask again when one has \
                     answered"
                ));
            };
            self.stop_live(&l, "lru").await;
        }
    }

    /// The line a result of an `lsp.*` call gets when the server it came
    /// from (its `meta.server` and `meta.root`) is still loading its index.
    pub fn loading_note(&self, meta: &Value) -> Option<String> {
        let server = meta.get("server")?.as_str()?;
        let root = PathBuf::from(meta.get("root")?.as_str()?);
        let live = lock(&self.up).get(&(server.to_string(), root)).cloned()?;
        (!live.is_ready()).then(|| format!("{server}: {LOADING}"))
    }
}

/// A start's place under `[lsp] max_servers` ([`Board::make_room`]), given back when it drops:
/// after its server is up (then counted there), or at its failure or cancellation.
pub(super) struct Slot<'a> {
    board: &'a Board,
    key: Key,
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        lock(&self.board.reserved).remove(&self.key);
    }
}

/// A server's stop under way ([`Board::stop_live`]): it is off `up` but still running, so it is
/// counted under `max_servers` until the stop has ended, or been dropped.
pub(super) struct Draining<'a>(&'a std::sync::atomic::AtomicUsize);

impl<'a> Draining<'a> {
    pub(super) fn new(n: &'a std::sync::atomic::AtomicUsize) -> Self {
        n.fetch_add(1, Ordering::SeqCst);
        Self(n)
    }
}

impl Drop for Draining<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Whether `live` answers a `$/` request within [`PROBE_WITHIN`]: any
/// answer, "method not found" included, is a live main loop.
async fn probe(live: &Live) -> bool {
    let r = live
        .client
        .request_within("$/theseus/probe", Value::Null, PROBE_WITHIN)
        .await;
    matches!(r, Ok(_) | Err(theseus_lsp::Error::Rpc { .. }))
}
