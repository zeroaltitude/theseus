//! The slow retry of a failed MCP server (issue 81).
//!
//! After three crashes in ten minutes the board parks a server `failed` (`McpBoard::crashed`). Until
//! now it then waited for one signal, a restart from a person (`theseus mcp restart`, or the
//! `mcp.restart` tool of issue 70), so a fix on the provider's side (a 403 right after a good
//! sign-in, say) waited for someone to notice. Now the parked server is also tried again on its own:
//!
//! - **How slowly.** After 10 minutes, then 18, then 27, which repeats: never over [`RETRY_CAP`]
//!   (30 minutes). Each wait adds up to a tenth, spread by the server's name and the try's number, so
//!   servers parked together do not wake together. No config key: the intervals are constants.
//! - **One attempt.** A retry is one start, not a new round of three. If it crashes, the server is
//!   `failed` again at once; the next wait is longer. A retry that came up is on probation until it
//!   has stayed up for the crash window: a crash before that parks it again at once, and the waits
//!   keep growing, so a server that comes up and falls over does not cost a connection every ten
//!   minutes. A server that stayed up starts again from the first wait.
//! - **One at a time.** A start under way for a retry holds the board's single retry permit, so two
//!   failed servers never open connections together, however their waits fall.
//! - **No new noise.** The failure is told once (the narration, the ledger row, and the note the
//!   attaching conversation reads). A retry that fails again says nothing but a log line. A retry
//!   that comes up is told once, by a narrative line ([`McpRetried`]) and the same "connected
//!   again" note a restart's coming up writes (`attached::tell_ready`). A server that came up and
//!   fails again later is told as a new failure, since the owner was told it was back.
//! - **What it never does.** It never retries a server that `needs sign-in` (that path is the
//!   sign-in's own: nothing is tried until a restart), nor a disabled one (never tended), and a
//!   restart from a person wins at any moment: it starts the server at once and the waits begin
//!   again. A daemon that stops ends every wait.
//!
//! Time here is tokio's, so the board's tests run it on the paused clock.

use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio::sync::OwnedSemaphorePermit;

use super::{Live, McpBoard, Server, State};
use crate::fact::mcp::{McpFailed, McpRetried};

/// The waits before a failed server's retries: the first, the second, and every later one's (each
/// plus up to a tenth of itself, [`retry_delay`]).
pub const RETRY_AFTER: [Duration; 3] = [
    Duration::from_secs(10 * 60),
    Duration::from_secs(18 * 60),
    Duration::from_secs(27 * 60),
];
/// No wait is longer than this, its spread included.
pub const RETRY_CAP: Duration = Duration::from_secs(30 * 60);

/// How long a failed server waits before its `tries`-th retry (0 for the first): [`RETRY_AFTER`]
/// plus a spread of less than a tenth, from the server's name and the number alone, so a test
/// knows it and two servers differ.
pub fn retry_delay(server: &str, tries: usize) -> Duration {
    let base = RETRY_AFTER[tries.min(RETRY_AFTER.len() - 1)];
    let mut h = Sha256::new();
    h.update(server.as_bytes());
    h.update((tries as u64).to_le_bytes());
    let sum = h.finalize();
    let mut eight = [0u8; 8];
    eight.copy_from_slice(&sum[..8]);
    let room = (base.as_millis() as u64 / 10).max(1);
    (base + Duration::from_millis(u64::from_le_bytes(eight) % room)).min(RETRY_CAP)
}

/// What `tend` keeps of one server between its starts, for the slow retry.
#[derive(Default)]
pub(super) struct Parked {
    /// Retries made since the server last stayed up, which is also the next wait's index.
    pub tries: usize,
    /// The start under way is a retry: one attempt, and a crash parks the server again.
    pub retrying: bool,
    /// A retry came up and has not yet stayed up for the crash window: a crash parks it again.
    pub probation: bool,
    /// The failure was told, and nothing since said the server is back.
    pub told: bool,
    /// The board's one retry permit, held while a retry's start is under way.
    pub permit: Option<OwnedSemaphorePermit>,
}

/// A restart from a person: the crashes are forgotten and the waits begin again. True, to go on.
pub(super) fn restarted(s: &Server, p: &mut Parked) -> bool {
    s.set(Live::forget_crashes);
    *p = Parked::default();
    true
}

impl McpBoard {
    /// A server that crashed to `failed`: told once, then waiting for a restart or the next retry.
    /// False once the daemon stops.
    pub(super) async fn park_failed(
        &self,
        s: &Server,
        why: String,
        crashes: u64,
        p: &mut Parked,
    ) -> bool {
        p.retrying = false;
        p.probation = false;
        s.set(|l| l.state = Some(State::Failed));
        if p.told {
            // A retry failed again: the failure notice stands, and nothing new is said.
            tracing::info!(server = %s.name, why = %why, tries = p.tries,
                "a retry of a failed MCP server failed again");
        } else {
            p.told = true;
            tracing::warn!(server = %s.name, why = %why, "MCP server failed");
            self.tell_failed(&s.name, &why);
            self.record(McpFailed {
                server: s.name.clone(),
                why,
                crashes,
            });
        }
        self.park(s, p).await
    }

    /// Wait in `failed` for a restart (which starts the server at once, its crashes forgotten and the
    /// waits begun again) or for the next retry's turn, which starts it once. False once the daemon
    /// stops.
    async fn park(&self, s: &Server, p: &mut Parked) -> bool {
        let delay = retry_delay(&s.name, p.tries);
        let permit = tokio::select! {
            () = s.restart.notified() => return restarted(s, p),
            () = self.stopped() => return false,
            permit = async {
                tokio::time::sleep(delay).await;
                // One failed server's start at a time, whatever its wait was.
                self.retry_gate.clone().acquire_owned().await.ok()
            } => permit,
        };
        // Only a server that is still failed, and may be tended, is tried.
        if !s.cfg.enabled || s.state() != State::Failed {
            return true;
        }
        p.tries += 1;
        p.retrying = true;
        p.permit = permit;
        tracing::info!(server = %s.name, tries = p.tries, waited_s = delay.as_secs(),
            "retrying a failed MCP server");
        true
    }

    /// A restart from a person: the crashes are forgotten and the waits begin again.
    /// A retry's start came up: said once, and on probation until it stays up.
    pub(super) fn back(&self, s: &Server, p: &mut Parked) {
        p.told = false;
        if !std::mem::take(&mut p.retrying) {
            return;
        }
        p.probation = true;
        let tools = s.live().tools.iter().filter(|t| s.offers(&t.name)).count();
        self.record(McpRetried {
            server: s.name.clone(),
            tries: p.tries,
            tools,
        });
    }
}
