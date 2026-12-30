//! What a job's wrapper does once its command has ended and its report is made: it keeps what the command left
//! running until the last of it is gone, says what it could not say before, and ends what is left at the job's
//! limit. Whatever fails here, a full disk or a stop that something outlives, the wrapper stays: it is the only
//! process that knows what its job left, and a daemon started since reads its exit as the job's.

use std::time::{Duration, Instant};

use crate::job::{
    reap_all, say, stop_asked, stop_tree, Left, Marked, StopAsked, WrapperArgs, OWN_RUNTIME,
    STOP_GRACE,
};
use crate::spool::Spool;

/// After the report: wait for every descendant that outlived the command,
/// each reparented here as its parent exited (theseus-6qy). While any
/// remains, the spool's `lingering/<id>` names this wrapper, which health
/// counts; it was written before the report (theseus-v18k), or is tried again
/// here at each look. A report that could not be written is tried again every
/// `SAY_AGAIN`, and once more at the end, whose error is this one's.
///
/// **It ends.** The job's limit is its whole tree's: at `end`, the limit
/// counted from the wrapper's start (at once when the command itself ran past
/// it, printing), what is left is stopped as a stop does it
/// (`stop_at_the_limit`), and stopped again, less and less often, while
/// something outlives the stop. With no such end one forgotten browser kept its
/// wrapper for as long as it lived, and a daemon started since, which takes the
/// wrapper for a job of before, would not unlock the signing key.
///
/// Before that the wrapper signals nothing unless it is asked to stop (18a):
/// then it stops what is left of its tree, and a cancel gets its verdict. One
/// exception: a job whose runtime directory was its own ([`OWN_RUNTIME`]), and
/// nothing left of it but key agents ([`agents_left_alone`]), which are ended.
pub(crate) fn linger(
    spool: &Spool,
    args: &WrapperArgs,
    left: Left,
    mut end: Option<Instant>,
) -> anyhow::Result<()> {
    let id = &args.correlation_id;
    let Left { marked, mut unsaid } = left;
    #[cfg(unix)]
    {
        let own_runtime = OWN_RUNTIME.load(std::sync::atomic::Ordering::Relaxed);
        let me = std::process::id();
        // Its pid file is there until it has said both its report and, in the marker, who it is.
        let mut by_pid = unsaid.is_some() || marked == Marked::Failed;
        let mut marked = marked == Marked::Yes;
        let mut stopped = false;
        let mut again = STOP_GRACE;
        let mut later = || {
            let at = Instant::now().checked_add(again);
            again = (again * 2).min(STOP_AGAIN_MAX);
            at
        };
        let mut say_at = Instant::now() + SAY_AGAIN;
        loop {
            if own_runtime {
                for agent in agents_left_alone() {
                    crate::tree::signal(agent, libc::SIGKILL);
                }
            }
            if let Some(asked) = stop_asked().filter(|_| !stopped) {
                stopped = true;
                let v = stop_tree(asked.grace(), &mut serde_json::json!({}));
                // A stop that ended the command has written its verdict, unless it could not.
                if matches!(asked, StopAsked::Cancel { .. }) && spool.read_stop(id).is_none() {
                    let _ = spool.write_stop(id, &v);
                }
                if v.survivors != Some(0) {
                    end = [end, later()].into_iter().flatten().min();
                }
            }
            if end.is_some_and(|e| Instant::now() >= e) {
                end = match stop_at_the_limit(own_runtime) {
                    true => None,
                    false => later(),
                };
            }
            if unsaid.is_some() && Instant::now() >= say_at {
                unsaid.take_if(|c| say(spool, args, c).is_ok());
                say_at = Instant::now() + SAY_AGAIN;
            }
            let mut status = 0;
            // SAFETY: waitpid writes the status alone.
            match unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) } {
                0 => {
                    // Descendants remain, and none has exited: say so, then sleep
                    // until one does, a stop is asked, or the limit comes.
                    marked = marked || spool.write_lingering(id, me).is_ok();
                    if by_pid && marked && unsaid.is_none() {
                        spool.remove_pid_of(id, me);
                        by_pid = false;
                    }
                    let sleep = end.map_or(Duration::MAX, |e| {
                        e.saturating_duration_since(Instant::now())
                    });
                    crate::job_wait::wait_woken(match by_pid || !marked {
                        true => sleep.min(SAY_AGAIN),
                        false => sleep,
                    });
                }
                -1 if std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) => {}
                // ECHILD: no descendant remains.
                -1 => break,
                _ => {}
            }
        }
        let said = unsaid.map_or(Ok(()), |c| say(spool, args, &c));
        if marked {
            spool.remove_lingering_of(id, me);
        }
        if by_pid && said.is_ok() {
            spool.remove_pid_of(id, me);
        }
        said
    }
    #[cfg(not(unix))]
    {
        let _ = (marked, &mut end);
        unsaid.map_or(Ok(()), |c| say(spool, args, &c))
    }
}

/// How often a report or a marker that could not be written is tried again.
const SAY_AGAIN: Duration = Duration::from_secs(5);

/// The longest between two stops of what outlived one.
const STOP_AGAIN_MAX: Duration = Duration::from_secs(300);

/// Stop what a job left running, its limit past: the whole tree, as a stop
/// does. In the operator's own view (not `own_runtime`) all but the key agents
/// and what they started: an agent there may serve programs that are no part of
/// the job, and the wrapper stays for it, as it does before the limit. False when
/// something outlived the stop, or the looks could not say that nothing else is
/// left: it is stopped again.
fn stop_at_the_limit(own_runtime: bool) -> bool {
    if own_runtime {
        return stop_tree(STOP_GRACE, &mut serde_json::json!({})).survivors == Some(0);
    }
    let mut sure = true;
    let mut scan = |_: u32| {
        let left = all_but_agents();
        sure = left.is_some();
        left.unwrap_or_default()
    };
    // An agent left is a child left, so the reap cannot say the rest is gone:
    // a scan that finds nothing does.
    let mut reap = || match reap_all() {
        crate::tree::Left::Some => crate::tree::Left::Unknown,
        left => left,
    };
    let s = crate::tree::stop_with(std::process::id(), STOP_GRACE, &mut reap, &mut scan);
    sure && s.left() == 0
}

/// The daemons GnuPG starts by itself and leaves running, by process name.
const KEY_AGENTS: [&str; 4] = ["gpg-agent", "keyboxd", "dirmngr", "scdaemon"];

/// What is left below this wrapper, when all of it is GnuPG's own daemons;
/// nothing when any other process is. A `gpg` that finds no agent (a `git
/// commit -S`, a listing of secret keys) starts one, which never ends by
/// itself. In a job whose runtime directory is its own, that agent's sockets
/// are in that directory: once the job's last process is gone nobody can reach
/// it, and it kept the wrapper, and so the job, running past its limit without
/// end; the daemon, started again, then took it for a job of before and would
/// not unlock the signing key.
///
/// A look at a live tree can miss a process whose parent exits meanwhile
/// (`tree::descendants`), and one missed may be using the agent. Whatever is
/// left hangs below the wrapper's own children, so such an exit is one of
/// theirs, and the wrapper's to reap: with none to reap once the look is over,
/// it missed nothing; with one, it looks again. The agents alone are ended,
/// each by its own pid.
fn agents_left_alone() -> Vec<crate::tree::Proc> {
    loop {
        reap_all();
        let left = crate::tree::descendants(std::process::id());
        if !left.iter().all(is_key_agent) {
            return Vec::new();
        }
        let mut status = 0;
        // SAFETY: waitpid writes the status alone.
        match unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) } {
            0 => return left,
            // None is left at all, or the wait was cut short: the caller's own says which.
            -1 => return Vec::new(),
            _ => {}
        }
    }
}

/// Whether `p` is one of GnuPG's own daemons, by its name.
fn is_key_agent(p: &crate::tree::Proc) -> bool {
    std::fs::read_to_string(format!("/proc/{}/comm", p.pid))
        .is_ok_and(|c| KEY_AGENTS.contains(&c.trim_end()))
}

/// How often [`all_but_agents`] looks again for what a look may have missed.
const LOOKS: u32 = 100;

/// What is below this wrapper but the key agents and what they started. One look
/// is enough while it finds something, which the stop then sees to; that nothing
/// is left is said only of a look that missed nothing (`agents_left_alone`).
/// None when `LOOKS` of them did: a tree that never rests holds up no stop.
fn all_but_agents() -> Option<Vec<crate::tree::Proc>> {
    for _ in 0..LOOKS {
        reap_all();
        let mut left = crate::tree::descendants(std::process::id());
        let agents: Vec<_> = left.iter().copied().filter(is_key_agent).collect();
        for agent in &agents {
            let below = crate::tree::descendants(agent.pid);
            left.retain(|p| p != agent && !below.contains(p));
        }
        let mut status = 0;
        // SAFETY: waitpid writes the status alone.
        let missed = unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) } > 0;
        if !left.is_empty() || !missed {
            return Some(left);
        }
    }
    None
}
