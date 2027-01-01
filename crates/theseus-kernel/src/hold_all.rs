//! Everything is held (issue 325): while the owner holds all work, no wake of an execution is taken or queued for the
//! driver. What the core keeps in its store (`theseus-core`'s `hold.rs`) is told to the kernel here, at a start and at each
//! change; one flag shared by every view.

use std::collections::HashSet;

use crate::kernel::Kernel;
use crate::types::{Execution, ExecutionId};

/// The hold of everything: since when, and the tasks let go by themselves since.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HoldAll {
    pub at_ms: u64,
    pub free: HashSet<ExecutionId>,
}

impl Kernel {
    /// Hold everything as `hold` says, or nothing.
    pub fn hold_all(&self, hold: Option<HoldAll>) {
        *self.all.write().unwrap_or_else(|e| e.into_inner()) = hold;
    }

    /// Since when everything is held, if it is.
    pub fn held_since(&self) -> Option<u64> {
        let all = self.all.read().unwrap_or_else(|e| e.into_inner());
        all.as_ref().map(|h| h.at_ms)
    }

    /// Whether the hold of everything holds `e`: neither it nor one above it was let go.
    pub fn holds(&self, e: &Execution) -> bool {
        let all = self.all.read().unwrap_or_else(|e| e.into_inner());
        let Some(h) = all.as_ref() else {
            return false;
        };
        h.free.is_empty()
            || !(self.family(&e.id).unwrap_or_default().iter()).any(|id| h.free.contains(id))
    }
}
