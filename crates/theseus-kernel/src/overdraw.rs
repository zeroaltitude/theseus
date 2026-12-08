//! A spend limit that notifies (theseus-usei): with `[kernel]
//! spend_limit_mode = "notify"` (`KernelConfig::spend_limit_notify`), a
//! provider call whose reservation passes its execution's limit is still
//! planned, reserved, and recorded, never refused, and the turn that made it
//! tells the session's place once the spend reaches the limit, and once at
//! each multiple after. A task's carve is then what it asked for, even past
//! what its parent has left and past its parent's whole limit (issue 90).
//!
//! What still asks: every other reservation (an AWS hands group's), and a
//! limit its opener or a place named (`Budget::pinned`: an MCP client's
//! session, a place's ceiling). A task notifies when its parent does: its
//! carve is pinned, but it is the parent's limit, divided.
//!
//! **The hard multiple** (theseus-jse4): a limit that notifies still stops a
//! stuck loop. At `KernelConfig::spend_hard_multiple` times it (`[kernel]
//! spend_limit_hard_multiple`, 10 by default; 0 never) a provider call whose
//! reservation would take the spend, with what calls in flight hold, past
//! that multiple is refused with `KernelError::HardStop`, nothing written, as
//! a reservation over a limit that asks is: money is a gate, so the spend
//! never passes it. The core ends the turn and says why. A conversation's
//! spend is its spend in the limit's window (issue 75, `spend_window.rs`), so
//! its calls go on once enough of it leaves the window.

use crate::kernel::{Kernel, KernelError};
use crate::types::*;

impl Kernel {
    /// Whether `e`'s spend limit notifies instead of asking: the config says
    /// so, and its limit is the config's, or it is a task whose parent's is,
    /// or whose parent is a routine (theseus-pvm5c): a run nobody is awake for
    /// never waits on a question. The routine's month is held where the run is
    /// carved from it (`routines.rs`), and a run still stops at the hard
    /// multiple.
    pub fn overdraws(&self, e: &Execution) -> bool {
        if !self.config().spend_limit_notify {
            return false;
        }
        match (&e.parent, e.kind) {
            (Some(p), SessionKind::Task) => self
                .execution(p)
                .ok()
                .flatten()
                .is_some_and(|parent| !parent.budget.pinned || parent.is_routine()),
            _ => !e.budget.pinned,
        }
    }

    /// Whether a reservation for `tool` may pass `e`'s limit: a provider
    /// call's, under a limit that notifies.
    pub(crate) fn overdraws_for(&self, e: &Execution, tool: &str) -> bool {
        tool == PROVIDER_TOOL && self.overdraws(e)
    }

    /// Refuse a reservation of `need` for `tool` that a limit that notifies
    /// lets past `e`'s limit, when it would pass the hard multiple.
    ///
    /// **A task is held to the chain above it too** (issue 90). A task's limit
    /// may be past its parent's (the owner's yes, a raise), so ten times its
    /// own limit is no bound on a runaway: each execution above it that
    /// notifies counts the task's settled spend as its own (`carry`), and a
    /// provider call whose reservation would take any of them past its own
    /// multiple is refused, with that execution's figures, whether or not the
    /// task itself notifies (a task of a task asks at its own limit, which may
    /// be a thousand times the conversation's). What is in flight under that
    /// execution counts: its own calls, and those of every task below it. What
    /// a task's carve holds is not a call in flight: it is spend as the task
    /// spends it, so a big carve does not stop the parent's own calls.
    pub fn hard_stop(&self, e: &Execution, tool: &str, need: Micros) -> Result<(), KernelError> {
        let multiple = self.config().spend_hard_multiple;
        if multiple == 0 || tool != PROVIDER_TOOL {
            return Ok(());
        }
        let held = calls_held(&e.budget);
        if e.budget.limit_micros > 0 && self.overdraws(e) {
            self.past_multiple(e, held, need, multiple)?;
        }
        let mut seen = std::collections::HashSet::from([e.id.clone()]);
        let mut at = e.parent.clone();
        while let Some(id) = at.filter(|id| seen.insert(id.clone())) {
            let Some(above) = self.execution(&id).ok().flatten() else {
                break;
            };
            if above.budget.limit_micros > 0 && self.overdraws(&above) {
                let below = self.in_flight_below(&above, &e.id);
                let own = calls_held(&above.budget);
                self.past_multiple(
                    &above,
                    held.saturating_add(own).saturating_add(below),
                    need,
                    multiple,
                )?;
            }
            at = above.parent;
        }
        Ok(())
    }

    /// What the tasks below `above` (but `except`, whose calls the caller
    /// counts) have in flight.
    fn in_flight_below(&self, above: &Execution, except: &str) -> Micros {
        self.task_tree(&above.id)
            .unwrap_or_default()
            .iter()
            .filter(|t| t.id != except)
            .map(|t| calls_held(&t.budget))
            .fold(0, Micros::saturating_add)
    }

    /// `HardStop` when `x`'s spend, with `held` in flight below it and `need`
    /// more, passes `multiple` times its limit.
    fn past_multiple(
        &self,
        x: &Execution,
        held: Micros,
        need: Micros,
        multiple: u64,
    ) -> Result<(), KernelError> {
        let limit = x.budget.limit_micros;
        let cap = limit.saturating_mul(multiple);
        let spent = self.limit_spent(x);
        let after = spent.saturating_add(held).saturating_add(need);
        if after <= cap {
            return Ok(());
        }
        Err(KernelError::HardStop(Box::new(HardStop {
            multiple,
            limit,
            spent,
            held,
            needed: need,
            window_ms: self.limit_window_ms(x),
        })))
    }
}

/// What `b` holds for calls in flight: its reservations but the carves of its
/// tasks, which are spend as their tasks spend it.
fn calls_held(b: &Budget) -> Micros {
    let carved: Micros = b
        .reservations
        .iter()
        .filter(|(k, _)| k.starts_with(crate::tasks::CARVE_PREFIX))
        .map(|(_, v)| *v)
        .sum();
    b.reserved_micros.saturating_sub(carved)
}

/// `[kernel] spend_limit_hard_multiple`'s default: 10 times the limit.
pub fn default_hard_multiple() -> u64 {
    10
}

/// A provider call the hard multiple refused (theseus-jse4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HardStop {
    pub multiple: u64,
    pub limit: Micros,
    /// Its spend in the limit's window, or its whole spend (`window_ms` 0).
    pub spent: Micros,
    /// What its other calls in flight hold.
    pub held: Micros,
    pub needed: Micros,
    /// The limit's window (issue 75); 0 judges the whole spend.
    pub window_ms: u64,
}

impl HardStop {
    /// The hard stop's amount: the multiple of the limit.
    pub fn cap(&self) -> Micros {
        self.limit.saturating_mul(self.multiple)
    }
}

impl std::fmt::Display for HardStop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.window_ms > 0 {
            let w = crate::spend_window::window_words(self.window_ms);
            return write!(
                f,
                "its spend in the last {w} reached its hard stop, {} times its {} limit ({}): {} \
                 spent in the last {w}, {} held by calls in flight, and this call needs {}, so the \
                 call was not made and the turn ends; below the stop the limit only notifies, its \
                 calls go on once enough of that spend is more than {w} old, and a higher \
                 `[kernel] spend_limit_usd` or `spend_limit_hard_multiple` lets it go on from the \
                 daemon's next start",
                self.multiple,
                usd(self.limit),
                usd(self.cap()),
                usd(self.spent),
                usd(self.held),
                usd(self.needed),
            );
        }
        write!(
            f,
            "the session's spend reached its hard stop, {} times its {} limit ({}): {} spent, {} \
             held by calls in flight, and this call needs {}, so the call was not made and \
             the turn ends; below the stop the limit only notifies, and a higher `[kernel] \
             spend_limit_usd` or `spend_limit_hard_multiple` lets the session go on from the \
             daemon's next start",
            self.multiple,
            usd(self.limit),
            usd(self.cap()),
            usd(self.spent),
            usd(self.held),
            usd(self.needed),
        )
    }
}

impl Kernel {
    /// Refuse a provider call of `e`'s when its settled spend in the last ten
    /// minutes has reached the burn-rate line (theseus-9e02, `[kernel]
    /// runaway_usd_per_10min`): one comparison over a small in-memory ring,
    /// nothing written. The core asks the owner to resume.
    pub(crate) fn burn_stopped(&self, e: &Execution, tool: &str) -> Result<(), KernelError> {
        if tool != PROVIDER_TOOL {
            return Ok(());
        }
        match self.ceiling.burn_stop(self.now_ms(), &e.id) {
            Some(b) => Err(KernelError::BurnRate(Box::new(b))),
            None => Ok(()),
        }
    }
}
