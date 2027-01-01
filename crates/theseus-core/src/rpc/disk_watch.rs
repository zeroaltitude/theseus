//! The disk's crossings (theseus-f337): when free space under the state dir
//! crosses `[server] disk_warn_mb` or `disk_floor_mb`, or comes back, one
//! ledger row (`disk.low`, `disk.below_floor`, `disk.ok`) and one notice on
//! the operator's lane. The heartbeat's timer calls it, a minute apart, and
//! not a wrapper's notice, which comes in bursts; the check is one `statvfs`.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::Core;
use crate::disk::{Crossing, Level};
use crate::fact;
use crate::toolrun::own_builds::{self, Cleared};

/// How long after a pass that could remove nothing the next one comes: each reads every folder and every program.
const AGAIN: Duration = Duration::from_secs(600);

/// When the next pass may come, after one that removed nothing; locked while a pass is under way.
static NEXT: Mutex<Option<Instant>> = Mutex::new(None);

/// The operator's notice for a crossing: kind `disk`, which theseus-discord's
/// courier words.
pub(crate) fn notice(c: &Crossing) -> Value {
    json!({"kind": "disk", "state": c.state.as_str(), "left": c.left.map(|l| l.as_str()),
        "free_mb": c.free_mb, "total_mb": c.total_mb, "warn_mb": c.warn_mb,
        "floor_mb": c.floor_mb})
}

impl Core {
    /// Write the crossing's row and notice, if free space has crossed a line
    /// since the last call. Returns the crossing.
    pub fn watch_disk(&self) -> Option<Crossing> {
        let c = self.tools.disk.crossing()?;
        let rec = self.rec(None);
        match c.state {
            Level::Ok => rec.record(&fact::disk::DiskOk(&c)),
            Level::Low => rec.record(&fact::disk::DiskLow(&c)),
            Level::BelowFloor => rec.record(&fact::disk::DiskBelowFloor(&c)),
        }
        if let Err(e) = self.outbox.to_operator(None, notice(&c)) {
            tracing::warn!(error = %format!("{e:#}"), "the disk's notice was not written");
        }
        tracing::warn!(
            state = c.state.as_str(),
            free_mb = c.free_mb,
            warn_mb = c.warn_mb,
            floor_mb = c.floor_mb,
            "free space under the state dir crossed a line"
        );
        Some(c)
    }

    /// Remove finished build folders while the disk they are on is short (`own_builds::room`), one pass at a time. The
    /// pass is given back to run on a thread of its own, since a large folder takes a while, and it reaches the core
    /// only to write its row: a shutdown waits for the store, and so for whoever holds the core. A pass that removed
    /// something has its `disk.cleared` row, and so has the first of those that could not. No notice: where it does
    /// not help, the start that waits says so.
    pub(crate) fn clear_old_builds(self: &Arc<Self>) -> Option<impl FnOnce() -> Option<Cleared>> {
        let (root, keep) = own_builds::kept(&self.tools)?;
        let (disk, core) = (self.tools.disk.clone(), Arc::downgrade(self));
        Some(move || {
            let mut next = NEXT.try_lock().ok()?;
            if next.is_some_and(|at| Instant::now() < at) {
                return None;
            }
            let Some(c) = own_builds::clear(root, keep, &disk) else {
                *next = None;
                return None;
            };
            if !c.gone.is_empty() || next.is_none() {
                core.upgrade()?
                    .rec(None)
                    .record(&fact::disk::DiskCleared(&c));
                tracing::info!(root = %c.root.display(), removed = c.gone.len(), stayed = c.stayed.len(), "the build folders' disk is short");
            }
            *next = c.gone.is_empty().then(|| Instant::now() + AGAIN);
            Some(c)
        })
    }
}
