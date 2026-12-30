//! The jobs a restart left running, which hold the daemon's preset (review r2's B1): each may hold an
//! older view in which it can reach the agent, so nothing is preset while one runs. That rule has no
//! exception here: a job once found holds the preset until its wrapper is seen to have exited, whatever later
//! looks can or cannot read ([`Watch`]), and a process whose command line does not say whether it is such a
//! wrapper refuses the preset too. What this adds is an end to the ones that have no more business running.
//!
//! A job's wrapper stays for whatever its command left running, and ends that itself at the job's limit
//! (`theseus_kernel::job::run_wrapper_process`). One started by a build from before that rule never does, and on
//! 2026-12-29 a forgotten headless browser kept its wrapper, and so the key locked, for hours. So a wrapper of
//! before is asked to stop what is left of its job when, and only when, all of this holds:
//!
//! - **its command has ended**, by the job's report as the daemon took it into its record: it names this very
//!   wrapper (its producer is the pid), and how the command it waited for exited, which a wrapper writes of no
//!   other end. The spool must say the same: its lingering marker names the wrapper, and its pid file is gone;
//! - **its limit has passed**, counted from the wrapper's own start;
//! - **every process it left has a runtime directory of its own**, read from the view each has now
//!   (`theseus_kernel::own_view`), and its job was asked for one: a process in the operator's view may be the key
//!   agent all of it uses, which the stop would take along. The mask a wrapper was asked for is no evidence of it:
//!   a directory that was not there when the job started was passed over, and may have come since;
//! - **it stops its tree itself** at the asking (`catches_sigterm`), and leaves only once nothing of the job is
//!   left. It is never killed: a wrapper killed over its job would let the rest of it escape unseen.
//!
//! One that lacks any of these is left alone, and why is said ([`Alone`]).
//!
//! **What a report is trusted for.** The record holds a report as the spool gave it: its producer and its exit
//! are what its writer said, and nothing authenticates the writer. That the report, the marker and the pid file
//! agree is a check of consistency, not a proof of who wrote them. What keeps a job from writing them is its view:
//! the mask and L1 hide the spool and the store. A job of an older build may have had a view that did not. One that
//! forged them would bring on the stop of its own processes, in its own private view, by its own wrapper, and no
//! more: no report unlocks the key, which waits for the wrapper's exit whatever the record says.
//!
//! A wrapper is told by its command line (its spool, its job) and its start, and asked through a pidfd checked
//! against both, never by a pid alone. Each is asked once, by a plain SIGTERM, which leaves no verdict in the
//! spool for a cancel to mistake for its own.

use std::collections::{BTreeMap, HashSet};
use std::os::fd::OwnedFd;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use theseus_kernel::proc_read::Read;
use theseus_kernel::{job, own_view, proc_read, tree, Completion, Outcome, Spool};
use theseus_store::Store as _;

/// What the daemon remembers of the wrappers of before, from one try to the next.
#[derive(Default)]
pub(super) struct Watch(Mutex<Known>);

#[derive(Default)]
struct Known {
    /// Those asked to stop what is left, once each.
    asked: HashSet<tree::Proc>,
    /// Every one found and not yet seen to exit, as it last stood, with the pidfd that tells its exit.
    held: BTreeMap<tree::Proc, (Before, Option<OwnedFd>)>,
}

/// How far a job of before has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stage {
    /// Its command runs: its pid file names its wrapper, and the record holds no report of it.
    Runs,
    /// Something of it runs with the job's limit still to run: its command, or what that left.
    Left,
    /// Its command has ended and the limit has passed: what is left is to be asked to end.
    Over,
    /// It is left alone, and does not end by itself as far as is known.
    Stays(Alone),
}

/// Why a job of before is left alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Alone {
    /// Nothing shows that its command has ended.
    Unproven,
    /// What it left may be in the operator's own view.
    View,
    /// Its wrapper does not stop its job at the asking.
    Deaf,
    /// It was asked, and is still there.
    Asked,
    /// It was found before, was not seen to exit, and does not read as a job's wrapper now.
    Unread,
}

/// A job wrapper of this daemon's spool that started before the runtime was built.
#[derive(Debug, Clone)]
pub(super) struct Before {
    pub proc: tree::Proc,
    /// The job's id, or `?` for one no daemon gives.
    pub job: String,
    pub stage: Stage,
    /// When it started, and when its limit is up, on the wall's clock.
    pub at_ms: u64,
    pub limit_ms: Option<u64>,
}

/// The value of the wrapper's own argument `name` (those before `--`).
fn own_arg(cmdline: &[u8], name: &str) -> Option<String> {
    let own: Vec<&[u8]> = cmdline
        .split(|&b| b == 0)
        .take_while(|a| *a != b"--")
        .collect();
    own.windows(2)
        .find(|w| w[0] == name.as_bytes())
        .map(|w| String::from_utf8_lossy(w[1]).into_owned())
}

/// Whether `id` is one a daemon gives: it names files of the spool, so nothing else is looked up by it.
fn is_job_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// How `/proc/<pid>/<file>` is read: [`proc_read::read`], or a test's stand-in for what it cannot bring about.
type Look<'a> = &'a dyn Fn(u32, &str) -> Read;

/// A wrapper of before, and its command line.
struct Live {
    proc: tree::Proc,
    cmdline: Vec<u8>,
}

/// What a process is to the preset.
enum Told {
    /// No wrapper of before of this spool's: gone, started since, or another program.
    Not,
    Wrapper(Live),
    /// It may be one: why that could not be told.
    Unsure(String),
}

/// What `pid` is, as `look` reads it.
fn told(pid: u32, spool: &Spool, since: u64, look: Look) -> Told {
    let unsure = |why: String| {
        Told::Unsure(format!(
            "whether process {pid} is a job of before the last restart could not be told: {why}"
        ))
    };
    let stat = match look(pid, "stat") {
        Read::Bytes(b) => b,
        Read::Gone | Read::Others => return Told::Not,
        Read::Failed(e) => return unsure(e.to_string()),
    };
    let start = start_in(&stat);
    if start.is_some_and(|s| s > since) {
        return Told::Not;
    }
    let cmdline = match look(pid, "cmdline") {
        Read::Bytes(b) => b,
        Read::Gone | Read::Others => return Told::Not,
        Read::Failed(e) => return unsure(e.to_string()),
    };
    if super::wrapper_of(&cmdline, spool.dir()) {
        return match start {
            Some(start) => Told::Wrapper(Live {
                proc: tree::Proc { pid, start },
                cmdline,
            }),
            None => unsure("its start could not be read".into()),
        };
    }
    if !may_be_cut(&cmdline, spool) || over(&stat) || !ours(pid, look) {
        return Told::Not;
    }
    unsure("its command line is empty or cut short".into())
}

/// Whether `cmdline`, no wrapper's of `spool` as it reads, may be the front of one's: a process in its exec or on
/// its way out reads as an empty one, or as less than it has. A wrapper's own begins `theseusd job-wrapper --spool`.
fn may_be_cut(cmdline: &[u8], spool: &Spool) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let ended = cmdline.last() == Some(&0);
    let args: Vec<&[u8]> = cmdline
        .strip_suffix(&[0])
        .unwrap_or(cmdline)
        .split(|&b| b == 0)
        .collect();
    let mode = job::WRAPPER_MODE.as_bytes();
    match args[..] {
        [name] => b"theseusd".starts_with(name),
        [_, front] if !ended => mode.starts_with(front),
        [_, m, ref own @ ..] if m == mode => {
            let whole = own.contains(&b"--".as_slice());
            match own.windows(2).position(|w| w[0] == b"--spool") {
                // Its value, unless the cut is in it.
                Some(at) if ended || at + 2 < own.len() => {
                    own[at + 1] == spool.dir().as_os_str().as_bytes()
                }
                _ => !whole,
            }
        }
        _ => false,
    }
}

/// Whether a `/proc/<pid>/stat` is that of a process that runs no more, or of a kernel thread, whose command line
/// is empty for good.
fn over(stat: &[u8]) -> bool {
    const PF_KTHREAD: u64 = 0x0020_0000;
    let text = String::from_utf8_lossy(stat);
    let f: Vec<&str> = text
        .rfind(')')
        .map(|at| text[at + 1..].split_whitespace().collect())
        .unwrap_or_default();
    let kernels = || f.get(6).and_then(|f| f.parse::<u64>().ok());
    matches!(f.first(), Some(&("Z" | "X"))) || kernels().is_some_and(|f| f & PF_KTHREAD != 0)
}

/// Whether `pid` runs as this user, as a wrapper does; so it is taken when that cannot be told.
fn ours(pid: u32, look: Look) -> bool {
    // SAFETY: geteuid cannot fail.
    let me = unsafe { libc::geteuid() }.to_string();
    match look(pid, "status") {
        Read::Gone | Read::Others => false,
        Read::Failed(_) => true,
        Read::Bytes(b) => String::from_utf8_lossy(&b)
            .lines()
            .find_map(|l| l.strip_prefix("Uid:"))
            .is_none_or(|ids| ids.split_whitespace().any(|id| id == me)),
    }
}

/// How often a process that could not be told is looked at again, and how long apart: an exec's window lasted
/// up to 84 ms on a starved machine (`job::holder`).
const LOOKS: u32 = 10;
const APART: Duration = Duration::from_millis(20);

/// Every job wrapper of `spool` that runs and started no later than `since`, and why there may be more, when a
/// look failed.
fn survey(spool: &Spool, since: u64, look: Look) -> (Vec<Live>, Option<String>) {
    let mut out: Vec<Live> = Vec::new();
    let failed = |e| format!("the jobs of before the last restart could not be looked for: {e}");
    let mut why = None;
    let mut see = |pid: u32| {
        let mut left = LOOKS;
        loop {
            match told(pid, spool, since, look) {
                Told::Not => return None,
                Told::Wrapper(w) => return Some(w),
                Told::Unsure(_) if left > 0 => std::thread::sleep(APART),
                Told::Unsure(e) => {
                    why.get_or_insert(e);
                    return None;
                }
            }
            left -= 1;
        }
    };
    let pids = std::fs::read_dir("/proc").and_then(|d| {
        d.map(|e| Ok(e?.file_name().to_str().and_then(|n| n.parse::<u32>().ok())))
            .collect::<std::io::Result<Vec<_>>>()
    });
    let pids = match pids {
        Ok(pids) => pids,
        Err(e) => return (out, Some(failed(e))),
    };
    out.extend(pids.into_iter().flatten().filter_map(&mut see));
    // Those the spool's own records name, a wrapper that lingers among them: one whose command line spells the
    // spool another way is found by its job.
    let named = match spool.named() {
        Ok(named) => named,
        Err(e) => return (out, why.or(Some(failed(e)))),
    };
    for (job, pid) in named {
        if out.iter().any(|w| w.proc.pid == pid) {
            continue;
        }
        let (Read::Bytes(stat), Read::Bytes(cmdline)) = (look(pid, "stat"), look(pid, "cmdline"))
        else {
            // Gone, or not to be told, which the look above has said.
            continue;
        };
        let start = start_in(&stat).filter(|s| *s <= since);
        if let (Some(start), true) = (
            start,
            job::job_in_cmdline(&cmdline) == job::WrapperIdentity::Job(job),
        ) {
            let proc = tree::Proc { pid, start };
            out.push(Live { proc, cmdline });
        }
    }
    (out, why)
}

/// Whether the wrapper `proc` is seen to have exited: by its pidfd, or, where the host gave none, by a `/proc`
/// that has no such process or one that started at another time. A look that fails says it has not.
fn seen_to_exit(proc: tree::Proc, exit: Option<&OwnedFd>, look: Look) -> bool {
    match (exit, look(proc.pid, "stat")) {
        (Some(fd), _) => tree::exited(fd),
        (None, Read::Gone) => true,
        (None, Read::Bytes(stat)) => {
            start_in(&stat).is_some_and(|s| s != proc.start || over(&stat))
        }
        (None, Read::Others | Read::Failed(_)) => false,
    }
}

impl Watch {
    /// `now` is what was found; with it, every one found before that was not seen to exit since.
    fn keep(&self, now: Vec<Before>, look: Look) -> Vec<Before> {
        let mut known = self.0.lock().unwrap();
        for b in now {
            match known.held.get_mut(&b.proc) {
                Some((last, _)) => *last = b,
                None => {
                    let exit = tree::pidfd_of(b.proc);
                    known.held.insert(b.proc, (b, exit));
                }
            }
        }
        known
            .held
            .retain(|p, (_, exit)| !seen_to_exit(*p, exit.as_ref(), look));
        known.held.values().map(|(b, _)| b.clone()).collect()
    }

    /// Those known, before a look: as not read, until it reads them.
    fn unread(&self) {
        for (b, _) in self.0.lock().unwrap().held.values_mut() {
            b.stage = Stage::Stays(Alone::Unread);
        }
    }

    fn asked(&self, p: &tree::Proc) -> bool {
        self.0.lock().unwrap().asked.contains(p)
    }
}

/// Every job wrapper of this daemon's spool that runs and started before `since`, when the runtime was built:
/// jobs a restart left running (an exec onto a new image included, which keeps the pid), each with the view of
/// the agent the build that started it gave it, or none (review r2's B1); one found by an earlier look among
/// them until it is seen to exit. An error when a look failed.
pub(super) fn found(
    core: &crate::Core,
    since: Option<u64>,
    watch: &Watch,
) -> Result<Vec<Before>, String> {
    let Some(spool) = core.tools.spool.as_ref() else {
        return Ok(Vec::new());
    };
    let since = since
        .ok_or("when this daemon started could not be read, so no job of before can be told")?;
    // A clock that cannot be read ends nobody's time, and hides nobody.
    let now = super::now_ticks().unwrap_or(since);
    let (live, failed) = survey(spool, since, &proc_read::read);
    watch.unread();
    let live = live
        .into_iter()
        .map(|w| wrapper(core, spool, w, now, watch))
        .collect();
    let held = watch.keep(live, &proc_read::read);
    match failed {
        // The jobs known say more to the owner than a look that failed beside them; either refuses.
        Some(e) if held.is_empty() => Err(e),
        _ => Ok(held),
    }
}

/// The start in a `/proc/<pid>/stat`, as [`super::started`] reads it.
fn start_in(stat: &[u8]) -> Option<u64> {
    let text = String::from_utf8_lossy(stat);
    text.get(text.rfind(')')? + 1..)?
        .split_whitespace()
        .nth(19)?
        .parse()
        .ok()
}

/// The wrapper `w` of `spool`, as it stands at `now`.
fn wrapper(core: &crate::Core, spool: &Spool, w: Live, now: u64, watch: &Watch) -> Before {
    let Live { proc, cmdline } = w;
    let job = own_arg(&cmdline, "--correlation-id").filter(|j| is_job_id(j));
    // SAFETY: sysconf has no preconditions.
    let hz = u64::try_from(unsafe { libc::sysconf(libc::_SC_CLK_TCK) })
        .unwrap_or(100)
        .max(1);
    let ran_ms = now.saturating_sub(proc.start).saturating_mul(1000) / hz;
    let at_ms = theseus_protocol::now_unix_ms().saturating_sub(ran_ms);
    let limit = own_arg(&cmdline, "--deadline-ms").and_then(|v| v.parse::<u64>().ok());
    let is = |f: &dyn Fn(&str) -> bool| job.as_deref().is_some_and(f);
    let reported = is(&|j| reported(core, j, proc.pid));
    let lingers = is(&|j| lingers(spool, j, proc.pid));
    let stage = if !reported && !lingers && is(&|j| spool.read_pid(j) == Some(proc.pid)) {
        Stage::Runs
    } else if limit.is_some_and(|l| ran_ms <= l) {
        Stage::Left
    } else if !(reported && lingers && limit.is_some()) {
        Stage::Stays(Alone::Unproven)
    } else if watch.asked(&proc) {
        Stage::Stays(Alone::Asked)
    } else if !asked_for_its_own(&cmdline) {
        Stage::Stays(Alone::View)
    } else if let Err(why) = own_view::all_below(proc.pid) {
        tracing::info!(
            job = job.as_deref(),
            why,
            "signing: a job of before is left alone"
        );
        Stage::Stays(Alone::View)
    } else if !job::catches_sigterm(proc.pid) {
        Stage::Stays(Alone::Deaf)
    } else {
        Stage::Over
    };
    Before {
        proc,
        job: job.unwrap_or_else(|| "?".into()),
        stage,
        at_ms,
        limit_ms: limit.map(|l| at_ms.saturating_add(l)),
    }
}

/// Whether the wrapper's command line asks for a runtime directory of its job's own.
fn asked_for_its_own(cmdline: &[u8]) -> bool {
    own_arg(cmdline, "--mask")
        .and_then(|m| serde_json::from_str::<theseus_kernel::mask::MaskSpec>(&m).ok())
        .is_some_and(|m| m.private.contains(&own_view::runtime_dir()))
}

/// Whether the record holds a report of job `job` that names the wrapper `pid` and how its command exited. A
/// report of any other end (its limit, a stop, a spawn that failed) names no exit; one of an earlier step of a call
/// is not in the record, and a later step's names another wrapper. It is what its writer said (the module's note).
fn reported(core: &crate::Core, job: &str, pid: u32) -> bool {
    let kind = theseus_store::kinds::COMPLETION;
    let record = core.store.inner().latest_by_key(kind, job);
    record
        .ok()
        .flatten()
        .and_then(|r| r.decode::<Completion>().ok())
        .filter(|c| c.outcome != Outcome::Unknown && c.producer == format!("wrapper:{pid}"))
        .and_then(|c| c.detail)
        .is_some_and(|d| d["exit_code"].is_i64() || d["signal"].is_i64())
}

/// Whether the spool says its command has ended: the wrapper `pid` lingers, and has no pid file.
fn lingers(spool: &Spool, job: &str, pid: u32) -> bool {
    let gone = |e: std::io::Error| e.kind() == std::io::ErrorKind::NotFound;
    spool.read_lingering(job) == Some(pid)
        && std::fs::symlink_metadata(spool.dir().join("pids").join(job)).is_err_and(gone)
}

/// How long a wrapper asked has to end what is left and go: what a cancel gives it.
const WAIT: Duration = job::STOP_GRACE.saturating_add(job::ANSWER_WAIT);

/// Ask the wrapper `b` to stop what is left of its job, once: its pidfd, or none when nothing was sent.
fn ask(b: &Before, watch: &Watch) -> Option<OwnedFd> {
    let same = job::holder(b.proc.pid, &b.job) == job::Holder::Wrapper;
    let fd = same.then(|| tree::signal_through_pidfd(b.proc, libc::SIGTERM))??;
    watch.0.lock().unwrap().asked.insert(b.proc);
    Some(fd)
}

/// The jobs of before that hold the preset ([`found`]), once those whose time is over have been asked to end
/// and given the time to. Empty: the daemon may preset. One that was found and not seen to go is in it,
/// whatever a later look finds.
pub(super) async fn clear(
    core: &crate::Core,
    since: Option<u64>,
    watch: &Watch,
) -> Result<Vec<Before>, String> {
    let look = || theseus_store::blocking(|| found(core, since, watch));
    let (over, mut hold): (Vec<Before>, Vec<Before>) =
        look()?.into_iter().partition(|b| b.stage == Stage::Over);
    if over.is_empty() {
        return Ok(hold);
    }
    let over: Vec<(Before, Option<OwnedFd>)> = theseus_store::blocking(|| {
        let asked_now = |b: Before| {
            let fd = ask(&b, watch);
            (b, fd)
        };
        over.into_iter().map(asked_now).collect()
    });
    let goes = |fd: &Option<OwnedFd>| fd.as_ref().is_some_and(tree::exited);
    let until = Instant::now() + WAIT;
    while over.iter().any(|(_, fd)| fd.is_some() && !goes(fd)) && Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let (gone, stay): (Vec<_>, Vec<_>) = over.into_iter().partition(|(_, fd)| goes(fd));
    theseus_store::blocking(|| gone.iter().for_each(|(b, _)| say(core, b)));
    hold.extend(stay.into_iter().map(|(b, _)| Before {
        stage: Stage::Stays(Alone::Asked),
        ..b
    }));
    match hold.is_empty() {
        // One the first look missed is still seen.
        true => look(),
        false => Ok(hold),
    }
}

/// What was ended, in its session's record.
fn say(core: &crate::Core, b: &Before) {
    if let Ok(Some(a)) = core.kernel.action(&b.job) {
        core.session_rec(&a.session_id)
            .record(&crate::fact::driver::JobsLeft {
                job: &b.job,
                by: "the signing key's unlock",
                approved_by: None,
            });
    }
}

#[cfg(test)]
#[path = "tests_before.rs"]
mod tests;
