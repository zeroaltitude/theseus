//! The self loop's runs, watched (issue 99). The owner's decision of 2026-12-09: the loop's builds,
//! tests and gates may hold his authority while they run ("you yourself act as me all the time and
//! it has been awesome"), and are observed to see whether that is a problem, not guarded in
//! advance ([`VIEW`] says how they run). So every run of the loop's own is watched by the daemon,
//! from outside it, and what is seen is recorded and, where it touches what the owner approves,
//! told to him at once:
//!
//! - **each run's ledger row** (`self.run`, [`crate::fact::rsi_run::SelfRun`]): what it ran, in
//!   which tree, under which budget, and everything it was seen to reach outside its tree;
//! - **told to the owner at once** (an FYI through the outbox, of the post kind `notice`: in the
//!   announcement place, `theseus-notify`, when one is bound, else his DM, as every FYI goes;
//!   issue 100): a run that changed the daemon's config, the loop's clone (what main is, how the
//!   daemon's git runs there), git's configuration, main's frozen gate scripts or a keel file in a
//!   tree that is not one of the loop's item trees, or that talked to the daemon's socket as the
//!   owner. One message is sent at most once an hour ([`Sent`]): several live runs that see one
//!   change make one message, and different messages are never held back;
//! - **recorded only**: a signing or network program it ran, a connection off the machine, the
//!   daemon's socket reached as a job (`peer_proc` reads it as an agent, never the owner), and a
//!   keel file changed in the loop's own item tree, which its builder edits in the ordinary course
//!   and which the keel guard and the owner's signed acknowledgement hold at the join (issue 100);
//! - **the weekly digest** counts the runs and lists what each reached (`digest/outcomes.rs`).
//!
//! A run is one of [`crate::rsi::launch::Launcher`]'s (a gate, tests, a planted revert, the count,
//! the install's build) or a self session's own command (`proc.run`, from `toolrun/job.rs`). Each is
//! known by a mark its processes carry ([`theseus_kernel::machine_run::MARK`]) and, where the
//! daemon's cgroup is delegated, a cgroup of its own; a job also by its wrapper's pid.
//!
//! What the watch is not: a guard. Nothing is stopped or put back by it. And it sees what a build
//! does in the ordinary course, not what code that sets out to hide does: a change made and undone
//! between two looks (every [`TICK`]) is not seen; a process that clears its environment, leaves
//! the run's cgroup and is re-parented is not the run's; code that holds the daemon's user can stop
//! the daemon or rewrite its store. The owner took that trade; this records what happens under it.

pub mod look;
pub mod procs;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_told;

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::fact::rsi_run::SelfRun;
use crate::rpc::Core;
use look::{Look, Part, Paths};

/// How long the keel manifest read from main's guard is kept.
const KEEL_KEPT: Duration = Duration::from_secs(60);

/// How often the live runs are looked at.
pub const TICK: Duration = Duration::from_secs(2);

/// How long one message, once sent, is not sent again (issue 100: "One *unique* message per hour").
pub const REPEAT: Duration = Duration::from_secs(60 * 60);

/// The most messages [`Sent`] remembers; past it the oldest is forgotten, so the most it can do is
/// send a message again inside the hour, never hold a different one back.
const SENT_KEPT: usize = 1024;

/// The messages the watch sent within the last [`REPEAT`], by what the owner reads as the message:
/// the run's tree and what was seen, never the command line (which differs run to run, and is why
/// one edit became many messages). Shared by every live run; a restart forgets it.
#[derive(Debug, Default)]
pub struct Sent {
    at: HashMap<(String, String), Instant>,
}

impl Sent {
    /// Whether the message `key` is to be sent at `now`: not sent within [`REPEAT`] before it. A
    /// message that is sent is remembered from `now`; a repeat is not, so it goes out again an hour
    /// after the one that was sent.
    pub fn first(&mut self, key: (String, String), now: Instant) -> bool {
        self.at
            .retain(|_, t| now.saturating_duration_since(*t) < REPEAT);
        if self.at.contains_key(&key) {
            return false;
        }
        if self.at.len() >= SENT_KEPT {
            if let Some(oldest) = self
                .at
                .iter()
                .min_by_key(|(_, t)| **t)
                .map(|(k, _)| k.clone())
            {
                self.at.remove(&oldest);
            }
        }
        self.at.insert(key, now);
        true
    }

    /// How many messages it remembers.
    pub fn len(&self) -> usize {
        self.at.len()
    }

    /// Whether it remembers none.
    pub fn is_empty(&self) -> bool {
        self.at.is_empty()
    }
}

/// How the loop's builds, tests and gates run, as each `self.run` row says it: `bare`, on the
/// machine with no mask (issue 99 line 1; `rsi::launch`).
pub const VIEW: &str = "bare";

/// What the daemon itself wrote, in order: each thing (its part and name) with its digest after
/// the write. A run's look takes a changed thing as the daemon's only when it holds exactly what the
/// daemon's LATEST write to that thing, newer than the last one this run took, left there; that write
/// is then taken, and excuses nothing again (review r2's B6: a run that puts back an older value the
/// daemon once wrote is the run's). Only the daemon's own completed writes are here, never its reads,
/// and of a git call only what that command writes (review r1's and r2's B1).
static AUTHORED: Mutex<Vec<Written>> = Mutex::new(Vec::new());

/// One write of the daemon's: its number, the thing's part and name, and its digest after.
type Written = (u64, Part, String, Option<String>);
static SEQ: AtomicU64 = AtomicU64::new(0);

/// How many of the daemon's own writes are kept for the runs' looks.
const AUTHORED_KEPT: usize = 4096;

fn authored(part: Part, key: String, now: Option<String>) {
    let n = SEQ.fetch_add(1, Ordering::SeqCst) + 1;
    let mut a = AUTHORED.lock().unwrap_or_else(PoisonError::into_inner);
    if a.len() >= AUTHORED_KEPT {
        a.remove(0);
    }
    a.push((n, part, key, now));
}

/// The daemon's latest write to `key` of `part` numbered after `after`: its number and what it left.
fn latest_write(after: u64, part: Part, key: &str) -> Option<(u64, Option<String>)> {
    AUTHORED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .rev()
        .find(|(n, p, k, _)| *n > after && *p == part && k == key)
        .map(|(n, _, _, d)| (*n, d.clone()))
}

/// The daemon has written its config as `text` (`config_change::write`).
pub fn daemon_wrote_config(text: &str) {
    use sha2::{Digest, Sha256};
    let d: String = Sha256::digest(text.as_bytes())
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect();
    authored(Part::Config, String::new(), Some(d));
}

/// A git call of the daemon's in the clone at `repo` that may write it, looked at before it runs:
/// [`DaemonGit::done`] after it records what it changed as the daemon's. None for a read.
pub struct DaemonGit {
    repo: PathBuf,
    command: String,
    clone: std::collections::BTreeMap<String, String>,
}

impl DaemonGit {
    pub fn before(repo: &std::path::Path, args: &[&str]) -> Option<Self> {
        git_may_write(args).then(|| Self {
            repo: repo.to_path_buf(),
            command: git_subcommand(args).unwrap_or_default().to_string(),
            clone: Look::clone_at(repo),
        })
    }

    /// The call has ended, `ok` when it succeeded: of what changed in the clone, what this command
    /// writes is the daemon's (review r2's B1). Anything else that changed meanwhile (a hook, git's
    /// configuration, a replace ref) stays the run's to answer for, and a failed call excuses
    /// nothing.
    pub fn done(self, ok: bool) {
        if !ok {
            return;
        }
        let after = Look::clone_at(&self.repo);
        let keys: std::collections::BTreeSet<&String> =
            self.clone.keys().chain(after.keys()).collect();
        for k in keys {
            if self.clone.get(k) != after.get(k) && git_writes(&self.command, k) {
                authored(Part::Clone, k.clone(), after.get(k).cloned());
            }
        }
    }
}

/// The git command `args` run (the first argument that is no option and no option's value).
fn git_subcommand<'a>(args: &[&'a str]) -> Option<&'a str> {
    let mut rest = args.iter().copied();
    while let Some(a) = rest.next() {
        if matches!(a, "-c" | "-C" | "--git-dir" | "--work-tree") {
            rest.next();
        } else if !a.starts_with('-') {
            return Some(a);
        }
    }
    None
}

/// Whether git's `command` writes the clone's watched thing `key`: a fetch, origin's refs and the
/// packed lines; `config`, the clone's config; a command that moves refs, main's and origin's refs
/// and the packed lines. None writes a hook, `info/`, a replace ref or git's user configuration.
fn git_writes(command: &str, key: &str) -> bool {
    let origin = key.starts_with("refs/remotes/origin/") || key == "packed-refs (main's lines)";
    match command {
        "fetch" | "remote" => origin,
        "config" => key == "config",
        "hooks" | "init" | "clone" => false,
        _ => origin || key == "refs/heads/main",
    }
}

/// Whether git with `args` may write the clone: anything but the reading commands, and `config`
/// only when it sets.
pub fn git_may_write(args: &[&str]) -> bool {
    const READS: [&str; 22] = [
        "rev-parse",
        "cat-file",
        "show",
        "log",
        "diff",
        "diff-tree",
        "diff-index",
        "status",
        "ls-tree",
        "ls-files",
        "merge-base",
        "for-each-ref",
        "show-ref",
        "rev-list",
        "describe",
        "name-rev",
        "check-ignore",
        "grep",
        "blame",
        "var",
        "hash-object",
        "check-ref-format",
    ];
    let cmd = git_subcommand(args);
    let mut rest = args
        .iter()
        .copied()
        .skip_while(move |a| Some(*a) != cmd)
        .skip(1);
    match cmd {
        None => false,
        Some("config") => !rest.any(|a| {
            matches!(
                a,
                "--get" | "--get-all" | "--get-regexp" | "--list" | "-l" | "--show-origin"
            )
        }),
        Some(c) => !READS.contains(&c),
    }
}

/// What a run is, given when it starts.
#[derive(Debug, Clone)]
pub struct Begin {
    pub kind: String,
    pub branch: Option<String>,
    pub tree: PathBuf,
    pub command: String,
    pub mark: String,
    /// A job's wrapper pid, when it is known at the start: the job ends when it does. A job's
    /// run begins before its wrapper is started, so nothing it does is before the first look, and
    /// is given its wrapper then (`Watch::started`).
    pub pid: Option<u32>,
    pub paths: Paths,
}

/// One live run.
pub struct Run {
    begin: Begin,
    /// A job's wrapper, once it has started (`Watch::started`): the job ends when it does.
    wrapper: std::sync::atomic::AtomicU32,
    t0: Instant,
    state: Mutex<State>,
}

struct State {
    base: Look,
    /// The daemon's writes before this are not this run's to excuse.
    since: u64,
    /// Of each thing, the daemon's last write this run took: none older excuses anything.
    taken: std::collections::BTreeMap<(Part, String), u64>,
    reached: BTreeSet<String>,
    told: BTreeSet<String>,
    ended: bool,
}

impl Run {
    /// The mark its processes carry.
    pub fn mark(&self) -> &str {
        &self.begin.mark
    }

    /// A job's wrapper, once known.
    fn wrapper(&self) -> Option<u32> {
        Some(self.wrapper.load(Ordering::SeqCst)).filter(|p| *p != 0)
    }
}

/// The daemon's watch over the loop's runs: one, on the self board.
#[derive(Default)]
pub struct Watch {
    core: OnceLock<Weak<Core>>,
    live: Mutex<Vec<Arc<Run>>>,
    ticking: AtomicBool,
    /// Without a core (a test's launcher): the notes and rows, kept here instead.
    kept: Mutex<Kept>,
    /// The keel manifest last read, when, and from which clone.
    keel: Mutex<Option<(Instant, PathBuf, Vec<String>)>>,
    /// The messages sent within the hour, for every live run (issue 100).
    sent: Mutex<Sent>,
    /// A test's clock, moved on by this many seconds.
    #[cfg(test)]
    skew: AtomicU64,
}

/// What a watch with no core keeps.
#[derive(Default, Debug, Clone)]
pub struct Kept {
    pub told: Vec<String>,
    pub rows: Vec<SelfRun>,
}

/// How many notes and rows a watch with no core keeps.
const KEPT: usize = 256;

impl Watch {
    pub fn attach(&self, core: &Arc<Core>) {
        let _ = self.core.set(Arc::downgrade(core));
    }

    fn core(&self) -> Option<Arc<Core>> {
        self.core.get().and_then(Weak::upgrade)
    }

    /// What main's keel guard holds in a tree (`look::keel_manifest`), read from the clone at
    /// `repo` (`origin/main:scripts/keel-guard.py`) and kept a minute: the same list for a gate and a
    /// self session's command (review r1's B3).
    pub fn keel(&self, repo: &std::path::Path) -> Vec<String> {
        let mut kept = self.keel.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((at, from, list)) = kept.as_ref() {
            if from == repo && at.elapsed() < KEEL_KEPT {
                return list.clone();
            }
        }
        // Through the daemon's one git command (hardened, no hooks, no fsmonitor) and its children
        // registry, as every git of the loop's is.
        let guard =
            super::tree_git::command(repo, repo, &["show", "origin/main:scripts/keel-guard.py"])
                .and_then(|mut c| {
                    c.env("GIT_TERMINAL_PROMPT", "0")
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::piped())
                        .stderr(std::process::Stdio::null());
                    use theseus_kernel::children::{self, Kind};
                    let child = children::spawn(Kind::Owned, || c.spawn(), |c| Some(c.id()))?;
                    Ok(child.wait_with_output()?)
                });
        let list = guard
            .ok()
            .filter(|o| o.status.success())
            .map(|o| look::keel_manifest(&String::from_utf8_lossy(&o.stdout)))
            .unwrap_or_default();
        *kept = Some((Instant::now(), repo.to_path_buf(), list.clone()));
        list
    }

    /// What a watch with no core kept.
    pub fn kept(&self) -> Kept {
        self.kept
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The paths a look reads for a run in `tree`, the keel files `keel` among them when given:
    /// the core's config file, its loop's clone and its gates; and whether `tree` is one of the
    /// loop's item trees ([`item_tree`]).
    pub fn paths(
        &self,
        state: &std::path::Path,
        tree: Option<PathBuf>,
        keel: Vec<String>,
    ) -> Paths {
        let core = self.core();
        let repo = core.as_ref().and_then(|c| {
            c.cfg
                .self_improve
                .repo
                .as_deref()
                .map(crate::config::expand)
        });
        let item = tree
            .as_deref()
            .is_some_and(|t| item_tree(state, t, repo.as_deref()));
        Paths {
            config: core.as_ref().and_then(|c| c.cfg.config_file.clone()),
            repo,
            gates: Some(state.join("self").join("gates")),
            tree,
            keel,
            item,
        }
    }

    /// The paths a look reads for a self session's command in `tree`: an item's tree has its keel
    /// files looked at too, as a gate's has (review r1's B3); a review's trees root has none of its
    /// own.
    pub fn paths_for(&self, state: &std::path::Path, tree: &std::path::Path) -> Paths {
        let base = self.paths(state, None, Vec::new());
        match (tree.join(".git").exists(), base.repo.clone()) {
            (true, Some(repo)) => self.paths(state, Some(tree.to_path_buf()), self.keel(&repo)),
            _ => base,
        }
    }

    /// A run starts: its first look is taken now, and it is looked at every [`TICK`] until it ends.
    pub fn begin(self: &Arc<Self>, b: Begin) -> Arc<Run> {
        let run = Arc::new(Run {
            wrapper: std::sync::atomic::AtomicU32::new(b.pid.unwrap_or(0)),
            state: Mutex::new(State {
                since: SEQ.load(Ordering::SeqCst),
                taken: std::collections::BTreeMap::new(),
                base: Look::of(&b.paths),
                reached: BTreeSet::new(),
                told: BTreeSet::new(),
                ended: false,
            }),
            begin: b,
            t0: Instant::now(),
        });
        self.live
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(run.clone());
        self.tick_on();
        run
    }

    /// A job's run, begun before its start, has its wrapper `pid`: it ends when that process does.
    pub fn started(&self, run: &Run, pid: u32) {
        run.wrapper.store(pid, Ordering::SeqCst);
    }

    /// A run has ended: it is looked at a last time and its row written. What it reached, in words.
    pub fn end(&self, run: &Arc<Run>, exit: Option<i32>) -> Vec<String> {
        self.look(run, None);
        self.live
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|r| !Arc::ptr_eq(r, run));
        let (reached, told) = {
            let mut s = run.state.lock().unwrap_or_else(PoisonError::into_inner);
            if s.ended {
                return s.reached.iter().cloned().collect();
            }
            s.ended = true;
            (
                s.reached.iter().cloned().collect::<Vec<_>>(),
                s.told.iter().cloned().collect::<Vec<_>>(),
            )
        };
        let row = SelfRun {
            kind: run.begin.kind.clone(),
            branch: run.begin.branch.clone(),
            tree: run.begin.tree.display().to_string(),
            command: cut(&run.begin.command, 400),
            view: VIEW,
            budget: self.budget(run.begin.branch.as_deref()),
            reached: reached.clone(),
            told,
            exit,
            secs: run.t0.elapsed().as_secs(),
        };
        match self.core() {
            Some(core) => core.rec(None).record(&row),
            None => keep(
                &mut self
                    .kept
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .rows,
                row,
            ),
        }
        reached
    }

    /// The budget a run of `branch` runs under, as the self budget reads now.
    fn budget(&self, branch: Option<&str>) -> Value {
        let Some(view) = self.core().and_then(|c| c.runner.self_budget.view()) else {
            return Value::Null;
        };
        let spent = branch.and_then(|b| view.branches.iter().find(|s| s.branch == b));
        json!({"day": view.day, "day_spent_usd": view.day_spent_usd, "day_line_usd": view.day_line_usd,
               "branch_spent_usd": spent.map(|s| s.spent_usd), "branch_line_usd": view.branch_line_usd})
    }

    /// The connection of process `pid` reached the daemon's socket; `as_owner` reads whether its
    /// peer reads as the owner's own. A process of a live run's is recorded as that run's reach, and
    /// told to the owner at once when it read as his.
    pub fn peer(&self, pid: u32, as_owner: impl FnOnce() -> bool) {
        let live: Vec<Arc<Run>> = self
            .live
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if live.is_empty() {
            return;
        }
        let mut cache = std::collections::HashMap::new();
        let mut look = |p: u32| cache.entry(p).or_insert_with(|| procs::read(p)).clone();
        let Some(run) = live
            .into_iter()
            .find(|r| procs::of_run(pid, &r.begin.mark, r.wrapper(), &mut look))
        else {
            return;
        };
        match as_owner() {
            true => self.reached(&run, "the daemon's socket, as the owner".into(), true),
            false => self.reached(&run, "the daemon's socket, as a job".into(), false),
        }
    }

    /// `run` reached `what`: recorded once, and, when `tell` says so, in its row's `told` and told to
    /// the owner, unless the same message (this tree, this reach) was sent within the hour: then it
    /// is silent (issue 100).
    fn reached(&self, run: &Run, what: String, tell: bool) {
        let first_tell = {
            let mut s = run.state.lock().unwrap_or_else(PoisonError::into_inner);
            s.reached.insert(what.clone());
            tell && s.told.insert(what.clone())
        };
        let key = (run.begin.tree.display().to_string(), what.clone());
        if first_tell
            && self
                .sent
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .first(key, self.clock())
        {
            self.tell(run, &what);
        }
    }

    /// Now, as the hour of [`Sent`] reads it (a test's clock may be moved on).
    fn clock(&self) -> Instant {
        let now = Instant::now();
        #[cfg(test)]
        let now = now + Duration::from_secs(self.skew.load(Ordering::SeqCst));
        now
    }

    /// Move a test's clock on by `by`.
    #[cfg(test)]
    pub(crate) fn later(&self, by: Duration) {
        self.skew.fetch_add(by.as_secs(), Ordering::SeqCst);
    }

    /// How many messages the watch remembers sending (for the tests).
    #[cfg(test)]
    pub(crate) fn sent(&self) -> usize {
        self.sent
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    /// The owner's note, at once: an FYI notice through the outbox, which the Discord binding
    /// writes in the announcement place when one is bound and in his DM when not (issue 100).
    fn tell(&self, run: &Run, what: &str) {
        let text = note(&run.begin, what);
        let Some(core) = self.core() else {
            keep(
                &mut self
                    .kept
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .told,
                text,
            );
            return;
        };
        let sent = (|| -> anyhow::Result<()> {
            let (post, frame) = core
                .outbox
                .stage_to_operator(None, json!({"kind": "notice", "text": text}))?;
            core.store.append(&frame)?;
            core.outbox.posted(&post);
            Ok(())
        })();
        if let Err(e) = sent {
            tracing::warn!(error = %format!("{e:#}"), "self watch: the owner's note was not posted");
        }
    }

    /// Look at `run` now: what changed since its base, and, given the processes `all`, what they are
    /// seen doing. Each new reach is recorded, and told when it changes what the owner approves.
    fn look(&self, run: &Run, all: Option<&std::collections::HashMap<u32, procs::Proc>>) {
        let now = Look::of(&run.begin.paths);
        let changed = {
            let mut s = run.state.lock().unwrap_or_else(PoisonError::into_inner);
            let since = s.since;
            let mut runs = Vec::new();
            // A keel file of the loop's own item tree is its builder's to edit, and the keel guard
            // holds it at the join: recorded, not told (issue 100). Every other class is told.
            let item = run.begin.paths.item;
            for c in s.base.changed(&now, &run.begin.paths) {
                // What the daemon itself last wrote there is the new base, not the run's reach.
                let id = (c.part, c.key.clone());
                let after = s.taken.get(&id).copied().unwrap_or(since);
                match latest_write(after, c.part, &c.key) {
                    Some((n, d)) if d == c.now => {
                        s.base.adopt(c.part, &c.key, c.now.as_ref());
                        s.taken.insert(id, n);
                    }
                    _ => runs.push((c.words, !(item && c.part == Part::Keel))),
                }
            }
            runs
        };
        for (what, tell) in changed {
            self.reached(run, what, tell);
        }
        if let Some(all) = all {
            for what in procs::seen(all, &run.begin.mark, run.wrapper()) {
                self.reached(run, what, false);
            }
        }
    }

    /// Look at every live run each [`TICK`], on one thread, while any is live; a job whose wrapper
    /// has gone is ended.
    fn tick_on(self: &Arc<Self>) {
        if self.ticking.swap(true, Ordering::SeqCst) {
            return;
        }
        let me = Arc::downgrade(self);
        let spawned = std::thread::Builder::new()
            .name("self-watch".into())
            .spawn(move || loop {
                std::thread::sleep(TICK);
                let Some(w) = me.upgrade() else { return };
                let live = w
                    .live
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone();
                if live.is_empty() {
                    w.ticking.store(false, Ordering::SeqCst);
                    // A run that began between the read and the store starts its own ticker.
                    if w.live
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .is_empty()
                        || w.ticking.swap(true, Ordering::SeqCst)
                    {
                        return;
                    }
                    continue;
                }
                let all = procs::scan();
                for run in &live {
                    w.look(run, Some(&all));
                    let pid = run.wrapper();
                    if pid.is_some_and(|p| !all.contains_key(&p)) {
                        w.end(run, None);
                    }
                }
            });
        if spawned.is_err() {
            self.ticking.store(false, Ordering::SeqCst);
        }
    }

    /// The runs live now (for the tests).
    #[cfg(test)]
    pub(crate) fn live(&self) -> usize {
        self.live
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }
}

/// Whether `tree` is one of the loop's own item trees under the daemon's state directory `state`:
/// a worktree (it has a `.git`) right under the trees root, `<state>/self/trees` (`tree::Place`),
/// as both resolve, that is not the clone `repo` and that the loop did not open as a phase tree (a
/// merge's, a planted revert's or an install's tree, each marked in `<state>/self/trees.opened`,
/// `join::guard`). The unmodified base's tree is beside the trees, so none either (issue 100).
pub fn item_tree(state: &Path, tree: &Path, repo: Option<&Path>) -> bool {
    let self_dir = state.join("self");
    let (Ok(tree), Ok(trees)) = (
        std::fs::canonicalize(tree),
        std::fs::canonicalize(self_dir.join("trees")),
    ) else {
        return false;
    };
    let Some(name) = tree.file_name() else {
        return false;
    };
    let clone = repo.and_then(|r| std::fs::canonicalize(r).ok());
    tree.parent() == Some(trees.as_path())
        && std::fs::symlink_metadata(tree.join(".git")).is_ok()
        && clone.as_deref() != Some(tree.as_path())
        && std::fs::symlink_metadata(self_dir.join("trees.opened").join(name)).is_err()
}

fn keep<T>(v: &mut Vec<T>, t: T) {
    if v.len() >= KEPT {
        v.remove(0);
    }
    v.push(t);
}

fn cut(s: &str, n: usize) -> String {
    // plain cut: a command line kept for a ledger row and a note, cut at a character, with an ellipsis that says so
    match s.char_indices().nth(n) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_string(),
    }
}

/// The owner's note for `what`, which a run of `b` reached.
pub fn note(b: &Begin, what: &str) -> String {
    let on = b
        .branch
        .as_deref()
        .map(|x| format!(" of {x}"))
        .unwrap_or_default();
    let trigger = format!(
        "Seen while the self {}{on} ran, in {}: the loop's runs are watched (issue 99).",
        b.kind,
        b.tree.display()
    );
    let body = format!(
        "{}.\nThe command: {}\nNothing was stopped or put back. If it should not have, the kill switch \
         stops the loop (`theseus self halt`); every run's reach is in `theseus ledger -k self.run`.",
        upper(what),
        cut(&b.command, 300)
    );
    // An FYI: it asks nothing and stops nothing, so it goes where the owner reads what informs
    // him, the announcement place when one is bound (issue 100).
    crate::owner_note::note(
        crate::owner_note::Kind::Fyi,
        "A self run reached outside its tree",
        &trigger,
        &body,
    )
}

fn upper(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

/// A mark for a run of the loop's own that no other run has.
pub fn mark(kind: &str) -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    let kind: String = kind
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    format!(
        "{kind}-{}-{}-{}",
        std::process::id(),
        theseus_protocol::now_unix_ms(),
        N.fetch_add(1, Ordering::Relaxed)
    )
}
