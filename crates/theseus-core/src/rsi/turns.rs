//! Theseus's own heavy compiles take turns on one machine (issue 171). On 2026-12-24 a self build's own `cargo test` and
//! the reviewer's compiled the same crate side by side, 7 to 13 GB each: the machine swapped, and what else ran on it
//! stood still. The loop's launcher knew only its own runs, and the hold for memory (`toolrun::build_hold`) reads what has
//! already gone wrong.
//!
//! [`Turns`] is the one book of who compiles, and everything the loop starts that can compile asks it first:
//!
//! - what runs through [`super::launch::Launcher`]: a branch's gate, the gate on a merge, the tests run again, the planted
//!   check, the install's build;
//! - the check before a gate ([`super::precheck`]);
//! - a self session's own command, a builder's or a reviewer's, that is a build (`toolrun::build_hold::is_build`).
//!
//! **The rule.** One runs. Another starts beside it only where the machine has memory for all of them at their largest
//! ([`HEAVY_GB`] each, of what is available now): never on a machine of 24 GB, and on one of 64 it does. First come, first
//! served, so a gate is not passed over by one short command after another.
//!
//! **A conversation's build** is in the book, and waits for no turn: the owner's work goes first, and the loop's waits for
//! it. A revert that he asked for stands first in line.
//!
//! **A wait costs the one that waits nothing**: a command's time counts from its start, the time a reviewer's or a fixer's
//! turn has does not run while it stands in line ([`Turns::waited`]), and a command's turn lends its admission to another. The
//! wait has no end of its own where the loop's launcher waits, since whatever it waits for has one, and the owner is told
//! every half hour; a command is answered after [`LONGEST`], and says what it waited for.
//!
//! **A place is held while something compiles, and not for what a build leaves running**: a job's ends with the job, and once
//! the command has reported (or for [`QUIET`]) only a compiler among its processes holds it ([`Line::over`]).
//!
//! What runs on over a restart of the daemon is in the new one's book from its start ([`Turns::adopt`], [`Turns::find`]).
//!
//! What it does not see: a build inside a script of somebody's own (`bash ./x.sh`), or typed into a terminal.

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use theseus_kernel::{job::wrapper_alive, tree, Spool};
use tokio::time::Instant;

use super::watch::procs;

/// The memory one heavy compile takes at its largest: 7.2 to 13.2 GB seen for this repository's largest crate with its
/// tests (2026-12-24).
pub const HEAVY_GB: u64 = 13;
/// How often one that waits looks again: a job's end and the memory are nobody's word to it.
pub const LOOK: Duration = Duration::from_secs(2);
/// The longest a command waits for its turn before the call is answered.
pub const LONGEST: Duration = Duration::from_secs(2 * 3600);

/// How long a job that still runs may show no compiler before its place is given back, for good: a server that `cargo run`
/// became, but not a script on its way to its next compile.
pub const QUIET: Duration = Duration::from_secs(600);
/// How long the first compile waits for jobs that are none to leave it room under the bound on all jobs' memory; then it
/// starts all the same: one of them may hold that memory for good.
pub const FOR_ROOM: Duration = Duration::from_secs(600);
/// What it waits for then, in words.
const HELD: &str = "the jobs that run, which hold the memory all jobs together may have";

/// Who compiles on this machine, and who waits to.
#[derive(Default)]
pub struct Turns {
    book: Mutex<Book>,
    moved: Condvar,
}

#[derive(Default)]
struct Book {
    /// In the order they came.
    lines: Vec<Line>,
    last: u64,
    /// What each session has waited in all, for the waits that are over.
    waited: HashMap<String, Duration>,
    /// A test's memory, in GB.
    memory: Option<u64>,
    /// A test's group of all jobs: the room in it and its bound, in GB.
    group: Option<(u64, u64)>,
}

struct Line {
    id: u64,
    what: String,
    session: Option<String>,
    since: Instant,
    runs: bool,
    /// What it is once it runs apart from the one that asked.
    apart: Option<Apart>,
}

/// What runs apart from the one that asked, and when a compiler was last seen among its processes.
struct Apart {
    of: Of,
    seen: Instant,
}

enum Of {
    /// A job of the spool's: its wrapper, and its id.
    Job(u32, String, Spool),
    /// What a daemon that was killed left behind: its first process, and whether its command had reported.
    Left(tree::Proc, bool),
}

impl Of {
    fn pid(&self) -> u32 {
        match self {
            Of::Job(pid, ..) => *pid,
            Of::Left(p, _) => p.pid,
        }
    }

    fn lives(&self) -> bool {
        match self {
            Of::Job(pid, id, _) => wrapper_alive(*pid, id),
            Of::Left(p, _) => tree::stat(p.pid).is_some_and(|s| s.start == p.start),
        }
    }

    fn reported(&self) -> bool {
        match self {
            Of::Job(pid, id, spool) => spool.read_pid(id) != Some(*pid),
            Of::Left(_, reported) => *reported,
        }
    }
}

impl From<Of> for Apart {
    fn from(of: Of) -> Self {
        let seen = Instant::now();
        Self { of, seen }
    }
}

/// Whether a program is cargo, one of its own that compiles, or a compiler of Rust's.
fn compiler(comm: &str) -> bool {
    [
        "cargo",
        "cargo-nextest",
        "cargo-clippy",
        "clippy-driver",
        "rustc",
        "rustdoc",
    ]
    .contains(&comm.trim())
}

fn comm(pid: u32) -> String {
    std::fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default()
}

impl Line {
    /// Whether what it was compiles no more (the module's doc).
    fn over(&mut self) -> bool {
        let Some(a) = &mut self.apart else {
            return false;
        };
        if !a.of.lives() {
            return true;
        }
        let pid = a.of.pid();
        let under = tree::descendants(pid).into_iter().map(|p| p.pid);
        if under.chain([pid]).any(|p| compiler(&comm(p))) {
            a.seen = Instant::now();
            return false;
        }
        a.of.reported() || a.seen.elapsed() >= QUIET
    }
}

/// One line of the book, for a reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compiling {
    pub what: String,
    pub secs: u64,
    pub waits: bool,
}

/// A place in the book, from the moment it is asked for. It is given back when this drops.
pub struct Turn {
    turns: Arc<Turns>,
    id: u64,
    /// The line is a job's now, and ends with that.
    handed: bool,
}

impl std::fmt::Debug for Turns {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Turns({:?})", self.now())
    }
}

/// What a compile could take now, in GB: what is available on this machine, or less where jobs have a bound of their
/// own (build 313), past which the kernel would kill one.
fn available_gb() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    let machine = theseus_tools::sys::parse_meminfo(&text)?.available;
    let jobs = theseus_kernel::cgroup::ready_jobs().and_then(theseus_kernel::cgroup::memory_room);
    Some(jobs.map_or(machine, |j| j.min(machine)) >> 30)
}

/// The room under the bound on all jobs' memory, and the bound, in GB; none where they have none.
fn group_gb() -> Option<(u64, u64)> {
    use theseus_kernel::cgroup::{memory_max, memory_room, ready_jobs};
    let jobs = ready_jobs()?;
    Some((memory_room(jobs)? >> 30, memory_max(jobs)? >> 30))
}

impl Book {
    /// Whether the line `id`, with nothing else compiling, has room among the jobs that are no compiles. A bound too small
    /// for a heavy compile asks for half of itself.
    fn first_has_room(&self, id: u64) -> bool {
        let Some((room, max)) = self.group.or_else(group_gb) else {
            return true;
        };
        let line = self.lines.iter().find(|l| l.id == id);
        room >= HEAVY_GB.min(max / 2) || line.is_some_and(|l| l.since.elapsed() >= FOR_ROOM)
    }

    /// What compiles no more is no line any more.
    fn tidy(&mut self) {
        self.lines.retain_mut(|l| !l.over());
    }

    /// Whether the line `id` may start now; else what it waits for.
    fn start(&mut self, id: u64) -> Result<(), String> {
        self.tidy();
        if self.lines.iter().any(|l| l.id == id && l.runs) {
            return Ok(());
        }
        let first = self.lines.iter().find(|l| !l.runs).map(|l| l.id);
        let runs: Vec<&str> = self
            .lines
            .iter()
            .filter(|l| l.runs)
            .map(|l| l.what.as_str())
            .collect();
        let room = if runs.is_empty() {
            self.first_has_room(id)
        } else {
            let all = HEAVY_GB * (runs.len() as u64 + 1);
            self.memory.or_else(available_gb).is_some_and(|m| m >= all)
        };
        match first {
            Some(f) if f != id => {
                let before = self.lines.iter().find(|l| l.id == f);
                let before = before.map_or("", |l| l.what.as_str());
                Err([runs.as_slice(), &[before]].concat().join(", then "))
            }
            _ if !room && runs.is_empty() => Err(HELD.to_string()),
            _ if !room => Err(runs.join(" and ")),
            _ => {
                if let Some(l) = self.lines.iter_mut().find(|l| l.id == id) {
                    l.runs = true;
                    if let Some(s) = &l.session {
                        *self.waited.entry(s.clone()).or_default() += l.since.elapsed();
                    }
                    l.since = Instant::now();
                }
                Ok(())
            }
        }
    }
}

impl Turns {
    fn book(&self) -> MutexGuard<'_, Book> {
        self.book.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn enter(&self, what: &str, session: Option<&str>, apart: Option<Of>) -> u64 {
        let mut b = self.book();
        b.last += 1;
        let id = b.last;
        b.lines.push(Line {
            id,
            what: what.to_string(),
            session: session.map(str::to_string),
            since: Instant::now(),
            runs: apart.is_some(),
            apart: apart.map(Apart::from),
        });
        id
    }

    /// Stand in line for a turn, as `what`; `session` is whose time the wait is not to use up.
    pub fn line_up(self: &Arc<Self>, what: &str, session: Option<&str>) -> Turn {
        Turn {
            id: self.enter(what, session, None),
            turns: self.clone(),
            handed: false,
        }
    }

    /// A build of the owner's: it runs from now, whoever else does.
    pub fn at_once(self: &Arc<Self>, what: &str) -> Turn {
        let turn = self.line_up(what, None);
        for l in &mut self.book().lines {
            l.runs |= l.id == turn.id;
        }
        turn
    }

    /// The builds among the jobs that run on from before this daemon's start.
    pub fn adopt(&self, spool: &Spool) {
        for (id, pid) in spool.running() {
            let Ok(argv) = Spool::read_argv_in(spool.dir(), &id) else {
                continue;
            };
            if wrapper_alive(pid, &id) && crate::toolrun::build_hold::is_build(&argv) {
                self.enter(&called(&argv), None, Some(Of::Job(pid, id, spool.clone())));
            }
        }
    }

    /// What the runs of a daemon that was killed go on with, by the mark every process of the loop's carries: a gate's script
    /// has its place from here to its end, whichever cargo it is at. What a job in the book holds is there already. It
    /// reads every process, so not on a runtime worker.
    pub fn find(&self) {
        let all = procs::scan();
        let mut known: Vec<u32> = Vec::new();
        for l in &self.book().lines {
            if let Some(pid) = l.apart.as_ref().map(|a| a.of.pid()) {
                known.push(pid);
                known.extend(tree::descendants(pid).iter().map(|p| p.pid));
            }
        }
        for (pid, p) in &all {
            let Some(mark) = p.mark.as_deref().filter(|m| left_behind(m)) else {
                continue;
            };
            let first = all.get(&p.ppid).is_none_or(|over| over.mark != p.mark);
            if first && !known.contains(pid) {
                if let Some(s) = tree::stat(*pid) {
                    let left = tree::Proc {
                        pid: *pid,
                        start: s.start,
                    };
                    // A command that had not reported is a job of the spool's.
                    let reported = mark.starts_with("command-");
                    let what = format!("what ran on from before the restart ({mark})");
                    self.enter(&what, None, Some(Of::Left(left, reported)));
                }
            }
        }
    }

    /// What `session` has waited for its turns, a wait that still goes on included.
    pub fn waited(&self, session: &str) -> Duration {
        let b = self.book();
        let now = b
            .lines
            .iter()
            .filter(|l| !l.runs && l.session.as_deref() == Some(session))
            .map(|l| l.since.elapsed())
            .sum::<Duration>();
        b.waited.get(session).copied().unwrap_or_default() + now
    }

    /// The book as it stands: who compiles, then who waits, first come first.
    pub fn now(&self) -> Vec<Compiling> {
        let mut b = self.book();
        b.tidy();
        let mut out: Vec<Compiling> = b
            .lines
            .iter()
            .map(|l| Compiling {
                what: l.what.clone(),
                secs: l.since.elapsed().as_secs(),
                waits: !l.runs,
            })
            .collect();
        out.sort_by_key(|c| c.waits);
        out
    }

    /// A test's group of all jobs, in GB: the room in it, and its bound.
    #[cfg(test)]
    pub fn set_group(&self, room: u64, max: u64) {
        self.book().group = Some((room, max));
        self.moved.notify_all();
    }

    /// A test's memory, in GB.
    #[cfg(test)]
    pub fn set_memory(&self, gb: u64) {
        self.book().memory = Some(gb);
        self.moved.notify_all();
    }
}

impl Turn {
    /// Start, where the rule lets it; else what it waits for.
    pub fn start(&self) -> Result<(), String> {
        self.turns.book().start(self.id)
    }

    /// Wait for the turn on this thread, until it comes or `ended`, asked what it waits for, says why not to wait on. How
    /// long it waited, and for what, when it did.
    pub fn wait_blocking(
        &self,
        mut ended: impl FnMut(&str) -> Option<String>,
    ) -> Result<Option<String>, String> {
        let (t0, mut first) = (Instant::now(), None);
        while let Err(on) = self.start() {
            if let Some(why) = ended(&on) {
                return Err(why);
            }
            first.get_or_insert(on);
            let b = self.turns.book();
            drop(self.turns.moved.wait_timeout(b, LOOK));
        }
        Ok(first.map(|on| said(t0, &on)))
    }

    /// [`Self::wait_blocking`] for a turn of the daemon's runtime, for at most [`LONGEST`].
    pub async fn wait(&self, ended: impl Fn() -> Option<String>) -> Result<Option<String>, String> {
        let (t0, mut first) = (Instant::now(), None);
        while let Err(on) = self.start() {
            if let Some(why) = ended() {
                return Err(why);
            }
            if t0.elapsed() >= LONGEST {
                return Err(format!(
                    "Not started: after {} minutes it still waits for its turn to compile. This compiles now: {on}. Run \
                     it again to wait on.",
                    LONGEST.as_secs() / 60
                ));
            }
            first.get_or_insert(on);
            tokio::time::sleep(LOOK).await;
        }
        Ok(first.map(|on| said(t0, &on)))
    }

    /// Stand first among those that wait: what the owner asked for himself.
    pub fn goes_first(&self) {
        let mut b = self.turns.book();
        if let Some(i) = b.lines.iter().position(|l| l.id == self.id) {
            let mine = b.lines.remove(i);
            b.lines.insert(0, mine);
        }
    }

    /// The turn is the job `id` of wrapper `pid` from here on, and ends when that compiles no more.
    pub fn is_job(mut self, pid: u32, id: &str, spool: &Spool) {
        for l in &mut self.turns.book().lines {
            if l.id == self.id {
                l.apart = Some(Of::Job(pid, id.to_string(), spool.clone()).into());
            }
        }
        self.handed = true;
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        if self.handed {
            return;
        }
        let mut b = self.turns.book();
        if let Some(i) = b.lines.iter().position(|l| l.id == self.id) {
            let l = b.lines.remove(i);
            if let (false, Some(s)) = (l.runs, l.session) {
                *b.waited.entry(s).or_default() += l.since.elapsed();
            }
        }
        drop(b);
        self.turns.moved.notify_all();
    }
}

/// Whether the daemon that gave a run its mark (`watch::mark`: kind, pid, time, count) is gone. A run of a living one's is
/// that one's to wait for, and may hold this whole process (a gate whose tests start daemons).
fn left_behind(mark: &str) -> bool {
    let daemon = mark.rsplit('-').nth(2).and_then(|p| p.parse().ok());
    daemon.is_some_and(|pid| tree::stat(pid).is_none())
}

/// A command as the book names it.
pub fn called(argv: &[String]) -> String {
    let whole = argv.join(" ");
    let (line, more) = crate::scrub::safe::head(&whole, 120);
    format!("`{line}{}`", if more { "…" } else { "" })
}

fn said(t0: Instant, on: &str) -> String {
    format!(
        "[This waited {} s for its turn to compile, and its own time began after that. Before it: {on}.]",
        t0.elapsed().as_secs().max(1)
    )
}

#[cfg(test)]
#[path = "tests_turns.rs"]
mod tests;
