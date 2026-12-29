//! How a serving loop ends: for good, or to restart in place (build 313).
//!
//! The two look alike from inside, since a restart in place is the clean stop and then an exec, and each wakes the
//! same loops. Outside they are opposites. **systemd holds a unit that said `STOPPING=1` to it**: `READY=1` said again
//! takes nothing back, and a process still there after `TimeoutStopSec=` (90 s by default) is killed. So the end is
//! decided here, once, by what was asked and never by which arm of the loop's `select!` happened to win:
//!
//! - **a restart was asked for**: systemd is told nothing. The unit is `Type=notify`; the main pid lives through the
//!   exec, so to systemd the unit is active all along, which is true: the next image serves in a moment. Not
//!   `RELOADING=1` either: it would put the unit in a state of its own, with a time limit and the next image's
//!   `READY=1` to end it, for a reader that does not exist (nothing here reloads a unit, or waits for one that does).
//!   The next image says `READY=1` when it serves, which an active unit takes as no more than its new status;
//! - **a client's `shutdown`, or `--stdio`'s client gone, with no restart asked for**: `STOPPING=1`, and the process
//!   ends. A restart asked for by then goes first, as it always did;
//! - **SIGINT or SIGTERM**: a stop, also during a restart in place. systemd's stop is this signal, and it kills what is
//!   still there at its timeout, a restarted daemon as much as any. The loop hears it while it runs; one that comes
//!   after the loop, while the restart closes the store, is found by [`signalled`] right before the exec.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use theseus_core::rpc::Core;
use theseus_protocol::ConfigRestart;

use crate::systemd::Notify;

/// How the serving loop ended. What comes after it asks this, never the core again: a restart asked for once the
/// init system has heard of a stop comes too late.
pub(crate) enum Ended {
    Stop,
    Restart(ConfigRestart),
}

impl Ended {
    /// The loop was woken by the protocol: by a client's `shutdown` or by a restart in place, which wakes both arms.
    pub(crate) fn asked(core: &Core, notify: &Notify) -> Ended {
        let ended = Self::of(core, notify);
        match &ended {
            Ended::Stop => tracing::info!("shutdown requested over protocol"),
            Ended::Restart(r) => tracing::info!("{}", crate::restart_words(Some(r))),
        }
        ended
    }

    /// A restart if one was asked for, else a stop, which the init system is told.
    pub(crate) fn of(core: &Core, notify: &Notify) -> Ended {
        if let Some(r) = core.restart_requested() {
            return Ended::Restart(r);
        }
        notify.stopping();
        Ended::Stop
    }

    /// A signal is a stop, whatever else was asked for.
    pub(crate) fn on_signal(core: &Core, notify: &Notify, signal: &'static str) -> Ended {
        tracing::info!(signal, "stopping on a signal");
        notify.stopping();
        core.stopping_on(signal);
        Ended::Stop
    }

    pub(crate) fn restarts(&self) -> bool {
        matches!(self, Ended::Restart(_))
    }
}

/// `Core::restart_asked`, for the loop's `select!`. A debug build's plant, `THESEUS_TEST_RESTART_ARM_LAST`: this arm
/// is never ready, so the arm of the `shutdown` wake, which a restart rings too, ends the loop every time. Unplanted
/// both are ready at once and `select!` takes either.
pub(crate) async fn restart_asked(core: &Core) {
    #[cfg(debug_assertions)]
    if std::env::var_os("THESEUS_TEST_RESTART_ARM_LAST").is_some() {
        std::future::pending::<()>().await;
    }
    core.restart_asked().await;
}

/// Set by the handlers of SIGINT and SIGTERM.
static SIGNALLED: OnceLock<Arc<AtomicBool>> = OnceLock::new();

/// Remember SIGINT and SIGTERM from here to the process's end, beside tokio's own handlers, which nobody reads once
/// the serving loop is over. Called once those stand: the flag is read before an exec alone, so a signal that found
/// only the flag would be lost to a daemon that goes on to serve.
pub(crate) fn remember_signals() -> std::io::Result<()> {
    let flag = SIGNALLED.get_or_init(Arc::default);
    for signal in [libc::SIGINT, libc::SIGTERM] {
        signal_hook::flag::register(signal, flag.clone())?;
    }
    Ok(())
}

/// Whether a signal asked this process to stop: the last look before an exec. From here on either signal ends the
/// process by its default action, as it does the next image until that registers its own, so one that comes between
/// this look and the exec is not swallowed. The stop's checkpoint is durable by now. A debug build's plant, `THESEUS_TEST_EXEC_HOLD`, holds the
/// process right before the look, at a FIFO (`theseus_store::hold_by_fifo`).
pub(crate) fn signalled() -> bool {
    #[cfg(debug_assertions)]
    theseus_store::hold_by_fifo("THESEUS_TEST_EXEC_HOLD");
    for signal in [libc::SIGINT, libc::SIGTERM] {
        // SAFETY: sets the default action; no handler of ours is installed by it.
        unsafe { libc::signal(signal, libc::SIG_DFL) };
    }
    SIGNALLED.get().is_some_and(|f| f.load(Ordering::SeqCst))
}
