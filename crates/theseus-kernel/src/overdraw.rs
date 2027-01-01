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
//! session, a place's ceiling). A task notifies when what it hangs from at
//! the top does, however deep it is (build 306): its carve is pinned, but it
//! is that limit, divided, and nobody named the figure. A sum the owner named
//! is the core's to hold (`crate`'s caller, `turn/sum_step.rs`): there a call
//! asks before it is planned, for the task and for all below it.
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
//!
//! **A conversation has no limit by default** (`Budget::unlimited`): nothing
//! is told, asked or stopped for one, and it bounds no task under it.

use crate::kernel::{Kernel, KernelError};
use crate::types::*;
use theseus_store::kinds;

/// `[kernel] spend_limit_usd`'s default: a job that names no budget gets a
/// quarter of it.
pub(crate) fn default_job_pool() -> Micros {
    100 * MICROS_PER_USD
}

impl Kernel {
    /// What a default budget under `parent` is a share of: its limit, or what
    /// is left of one that asks; with no limit, `job_pool_micros`.
    pub fn carve_pool(&self, parent: &Execution) -> Micros {
        let left = self.room(parent);
        match self.overdraws(parent) {
            _ if parent.budget.unlimited() => self.config().job_pool_micros,
            true => left.max(parent.budget.limit_micros),
            false => left,
        }
    }

    /// Whether `e`'s spend limit notifies instead of asking: the config says
    /// so, and its limit is the config's, or it is a task and what it hangs
    /// from at the top has such a limit or is a routine (theseus-pvm5c): a run
    /// nobody is awake for never waits on a question. A run still stops at the
    /// hard multiple of its own limit, and at the routine's month's stop, which
    /// holds where a run is carved (`routines.rs`) and at each of its calls
    /// ([`Self::hard_stop`]).
    pub fn overdraws(&self, e: &Execution) -> bool {
        if !self.config().spend_limit_notify {
            return false;
        }
        match (&e.parent, e.kind) {
            (Some(p), SessionKind::Task) => self
                .execution(p)
                .ok()
                .flatten()
                .is_some_and(|parent| self.task_overdraws(&parent)),
            _ => !e.budget.pinned,
        }
    }

    /// Whether the limit of a task under `parent` notifies, asked before the task is there (issue 163): the one rule for
    /// both. A task above it is a limit divided again, so the rule goes up to what is no task (build 306); a chain that
    /// cannot be read to its top asks.
    pub fn task_overdraws(&self, parent: &Execution) -> bool {
        if !self.config().spend_limit_notify {
            return false;
        }
        let mut seen = std::collections::HashSet::from([parent.id.clone()]);
        let mut top = parent.clone();
        while let (Some(p), SessionKind::Task) = (top.parent.clone(), top.kind) {
            match self.execution(&p) {
                Ok(Some(above)) if seen.insert(p) => top = above,
                _ => return false,
            }
        }
        !top.budget.pinned || self.is_routine(&top)
    }

    /// Whether `e` is a routine's execution. The run its series ends with has
    /// no wake after it, so the routine's record says it then: that run spends
    /// as the ones before it did. One keyed read, for a pinned limit alone.
    pub fn is_routine(&self, e: &Execution) -> bool {
        e.is_routine()
            || (e.budget.pinned && {
                let key = format!("{}{}", theseus_protocol::routines::KEY_PREFIX, e.session_id);
                let kept = self.store().latest_by_key(kinds::META, &key);
                kept.is_ok_and(|r| r.is_some())
            })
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
    /// task itself notifies. What is in flight under that
    /// execution counts: its own calls, and those of every task below it. What
    /// a task's carve holds is not a call in flight: it is spend as the task
    /// spends it, so a big carve does not stop the parent's own calls.
    ///
    /// **A routine's month is held the same way**, though its limit is pinned:
    /// a run may spend past its carve, so the carve alone does not keep the
    /// month under its stop. What may still be owed of the month counts too
    /// ([`Self::month_owed`]), as it does where a run is carved.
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
        let mut below = e.clone();
        while let Some(id) = below.parent.clone().filter(|id| seen.insert(id.clone())) {
            let Some(above) = self.execution(&id).ok().flatten() else {
                break;
            };
            if self.config().spend_limit_notify && self.is_routine(&above) {
                let owed = self.month_owed(&above, &below);
                self.past_multiple(&above, owed, need, multiple)?;
            } else if above.budget.limit_micros > 0 && self.overdraws(&above) {
                let below = self.in_flight_below(&above, &e.id);
                let own = calls_held(&above.budget);
                self.past_multiple(
                    &above,
                    held.saturating_add(own).saturating_add(below),
                    need,
                    multiple,
                )?;
            }
            below = above;
        }
        Ok(())
    }

    /// What `routine`'s month may still owe beside what it has spent, while its
    /// `run` goes: the calls the run and the tasks below it have out, those cut
    /// short that may have cost, and what earlier runs left held. The run's
    /// carve is no part of it: it is spent as the run spends it. Reads the
    /// run's own tasks, never the runs before it.
    fn month_owed(&self, routine: &Execution, run: &Execution) -> Micros {
        let b = &routine.budget;
        let carve = (b.reservations.get(&crate::tasks::carve_key(&run.id))).copied();
        b.reserved_micros
            .saturating_sub(carve.unwrap_or(0))
            .saturating_add(b.held_unknown_micros)
            .saturating_add(self.owed(run).total())
    }

    /// What calls in flight hold of `e` and of every task below it, and apart from that what calls cut short there may have
    /// cost, which nobody knows. No carve is in either (build 306): it is not spent and may never be, and a task that has not
    /// begun holds one. Both are owed, so a sum is judged on them with what is spent.
    pub fn owed(&self, e: &Execution) -> Owed {
        let below = self.task_tree(&e.id).unwrap_or_default();
        let all = || std::iter::once(e).chain(below.iter());
        Owed {
            in_flight: all()
                .map(|x| calls_held(&x.budget))
                .fold(0, Micros::saturating_add),
            unknown: (all().map(|x| x.budget.held_unknown_micros)).fold(0, Micros::saturating_add),
        }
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
            of: x.id.clone(),
            multiple,
            limit,
            spent,
            held,
            needed: need,
            window_ms: self.limit_window_ms(x),
        })))
    }
}

/// What an execution and the tasks below it owe besides what they have spent ([`Kernel::owed`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Owed {
    pub in_flight: Micros,
    pub unknown: Micros,
}

impl Owed {
    pub fn total(self) -> Micros {
        self.in_flight.saturating_add(self.unknown)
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
    /// The execution whose limit it is: the one that called, or one above it.
    pub of: String,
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

/// What happened, with "it" for the task or conversation (issue 163): what it spent, and apart from that what the call that was
/// not made could have cost. The setting comes last.
impl std::fmt::Display for HardStop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let over = match self.window_ms {
            0 => String::new(),
            w => format!(" in the last {}", crate::spend_window::window_words(w)),
        };
        let spent = match self.spent {
            0 => "nothing".to_string(),
            s => usd_short(s),
        };
        let held = match self.held {
            0 => String::new(),
            h => format!(
                ", and {} may still be spent by calls under way",
                usd_short(h)
            ),
        };
        write!(
            f,
            "it has spent {spent}{over}{held}. It may spend at most {} times its {} limit ({}), and this call could have cost \
             up to {}, so the call was not made",
            self.multiple,
            usd_short(self.limit),
            usd_short(self.cap()),
            usd_short(self.needed),
        )?;
        match self.window_ms {
            0 => write!(f, ". A higher limit lets it go on (`[kernel] spend_limit_hard_multiple`)"),
            w => write!(
                f,
                ". It goes on once enough of that spend is more than {} old, or, from the daemon's next start, with a higher \
                 `[kernel] session_limit_usd` or `spend_limit_hard_multiple`",
                crate::spend_window::window_words(w)
            ),
        }
    }
}

/// An amount as a person reads it: to the cent, or whole where it is, and to four places under a cent.
fn usd_short(m: Micros) -> String {
    match m {
        1..10_000 => usd(m.div_ceil(100) * 100),
        m => usd((m + 5_000) / 10_000 * 10_000),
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
