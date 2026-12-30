//! A self branch's tree (theseus-pw1q.8; seam S6): where Theseus works on
//! its own source, apart from everything else. self-pr builds in it, and
//! self-join and auto-revert reuse it, so its API is four calls and the
//! paths they keep:
//!
//! - [`open`] makes a git worktree off the repo's `origin/main` at
//!   `<state>/self/trees/<slug>`, on a new branch `self/<date>-<slug>`, with
//!   its own build tree at `<state>/self/target/<slug>`. Never the owner's
//!   tree, never the spine's `target/`, never sccache's shared cache.
//! - [`gate`] runs main's copy of the gate on it, through the door
//!   (scripts/AGENTS.md, "The door"): the blob `origin/main:scripts/gate.sh`,
//!   copied out of the tree and run with `THESEUS_GATE_ROOT` naming it, so the
//!   tree's own `gate.sh` judges nothing first, however it was edited. Its
//!   log and verdict are kept under `<state>/self/gates/`. The run is at the
//!   background priority (`nice -n 19`, and `ionice -c 3` where there is
//!   one), as a lane's gate is, with `THESEUS_GATE_NO_BENCH=1`, its own
//!   `CARGO_TARGET_DIR`, no compiler wrapper, and none of the daemon's own
//!   `THESEUS_*` variables. When main has `scripts/may-build.sh`, the gate
//!   waits until it says yes (that script is main's, and runs at L0).
//!   **The gate runs the branch's code on the machine** (issue 96), bare
//!   (issue 99): a place made by a daemon carries a [`Launcher`], and the
//!   gate runs as the daemon's user with nothing between it and the machine,
//!   watched (`super::watch`). Main's frozen gate is checked against main's
//!   blob before every gate. A place with no launcher (a test's stand-in
//!   gate) runs a plain child.
//! - [`cleared`] says whether a branch may leave this machine at all: every
//!   line it adds and every commit message is read by the daemon's scrubber,
//!   which knows each value the vault holds and guesses at no shape, and by a
//!   `scripts/scrub.sh` when main has one (this repository's has none: its
//!   listed names are the gate's to find, `scripts/scrub-added.sh`, before a
//!   branch is green). What is sent, and what is checked of the person's own
//!   words, is `join::contribute`'s; nothing here pushes.
//! - [`close`] removes the worktree and its build tree (build caches are
//!   regenerable), and the builder's own build folder
//!   ([`super::builder_dir`]); the branch stays in the repo.
//!
//! Every git call is a child through `children::spawn`, blocking: callers on
//! the runtime run them on the blocking pool. The gate is a tokio child.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
#[cfg(test)]
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use theseus_kernel::children::{self, Kind};
use theseus_kernel::patience::{Cut, Patience};

use super::launch::{Job, Launcher};

/// Where self branches are built: the repo they are cut from, the state dir
/// their trees live under, and any environment every git call and the gate
/// add (a test's hermetic git; none in a daemon).
#[derive(Debug, Clone)]
pub struct Place {
    pub repo: PathBuf,
    pub state: PathBuf,
    pub env: Vec<(OsString, OsString)>,
    /// Where the branch's code runs (on the machine, under the self build's
    /// mask): always in a daemon, none in a test that stands in for the gate.
    pub launcher: Option<Launcher>,
    /// Where the gate's inform notices go (a wait for may-build that has
    /// lasted a window). None in a test's place: no notice, never an error.
    pub notify: Option<Notify>,
    /// Whether the owner's stop has landed, asked each minute of a wait for
    /// may-build (and before the first ask). None in a test's place and for
    /// every caller that has no stop to read: the wait is then as it always
    /// was, for as long as the rule says no.
    pub stop: Option<Stop>,
    /// The lock on the trees, when this daemon holds it (`trees_lock`): only then does it open a phase tree or
    /// sweep (issue 41).
    pub owner: Option<super::trees_lock::TreesOwner>,
}

/// A stop check: why the build must stop now (the kill switch's halt, the
/// session's execution stopped), or none. Read each minute of a wait for
/// may-build; it never bounds the wait by a clock.
#[derive(Clone)]
pub struct Stop(Arc<dyn Fn() -> Option<String> + Send + Sync>);

impl Stop {
    pub fn new(f: impl Fn() -> Option<String> + Send + Sync + 'static) -> Self {
        Self(Arc::new(f))
    }

    pub(super) fn check(&self) -> Option<String> {
        (self.0)()
    }
}

impl std::fmt::Debug for Stop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Stop")
    }
}

/// How main's gate on a tree ended: it ran, or the owner's stop landed while
/// it waited for may-build and it never started. A value of its own, not an
/// error: an error's type is recovered by a downcast, which any layer that
/// re-renders the error (`anyhow!("{e:#}")`, a `format!`) loses, and a stopped
/// build then reads as a failed one (theseus-tsfkm). Nothing reads a stop as a
/// verdict, and every caller has to say what a stop means to it.
#[derive(Debug)]
pub enum Gated {
    /// The gate ran, and this is what it said.
    Ran(GateRun),
    /// It did not run: the stop's reason.
    Stopped(String),
}

impl Gated {
    /// The run, for a caller with no halt of its own to make: a stop is its
    /// error, saying why.
    pub fn ran(self) -> Result<GateRun> {
        match self {
            Self::Ran(run) => Ok(run),
            Self::Stopped(why) => Err(anyhow!("stopped while waiting for may-build: {why}")),
        }
    }
}

/// How a wait for may-build ended.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Waited {
    /// The rule said yes.
    Yes,
    /// The stop check fired, with its reason: the build must not go on.
    Stopped(String),
}

/// A sink for one inform notice: its text in, a post to the operator out.
/// The daemon's is built from the core's outbox (`pr.rs`, `Board::place`).
#[derive(Clone)]
pub struct Notify(
    Arc<dyn Fn(String) + Send + Sync>,
    Option<Arc<dyn Fn(String) + Send + Sync>>,
);

impl Notify {
    pub fn new(f: impl Fn(String) + Send + Sync + 'static) -> Self {
        Self(Arc::new(f), None)
    }

    /// The sink for the halt notice alone: it pings and carries a Resume button
    /// (theseus-6s7ll). A sink with none sends the halt as it sends any notice.
    pub fn with_halt(mut self, f: impl Fn(String) + Send + Sync + 'static) -> Self {
        self.1 = Some(Arc::new(f));
        self
    }

    /// Send one inform notice, the quiet kind; the halt has `send_halt`.
    pub(crate) fn send(&self, text: String) {
        (self.0)(text);
    }

    /// Send the halt notice.
    pub(crate) fn send_halt(&self, text: String) {
        (self.1.as_ref().unwrap_or(&self.0))(text);
    }
}

impl std::fmt::Debug for Notify {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Notify")
    }
}

/// An open tree: its slug, its branch, where it is, and its build tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tree {
    pub slug: String,
    pub branch: String,
    pub dir: PathBuf,
    pub target: PathBuf,
}

/// The gate's verdict on a tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Green,
    Red,
    /// The keel guard failed it: it waits on the owner, never retried.
    Keel,
}

impl Verdict {
    pub fn name(self) -> &'static str {
        match self {
            Verdict::Green => "green",
            Verdict::Red => "red",
            Verdict::Keel => "keel",
        }
    }
}

/// One run of the gate: its verdict, its exit, the blob of main's gate that
/// judged, the log kept, its seconds, the log's last lines, and whether the
/// gate stopped at a phase it could not run (a tool it needs is not there), so
/// that it judged nothing about the code.
#[derive(Debug, Clone)]
pub struct GateRun {
    pub verdict: Verdict,
    pub exit: Option<i32>,
    pub blob: String,
    pub log: PathBuf,
    pub secs: u64,
    pub tail: String,
    pub unrunnable: bool,
}

impl GateRun {
    /// The gate stopped because its tree moved while it ran: no verdict on the code
    /// ([`GATE_ABORTED`]).
    pub fn aborted(&self) -> bool {
        self.exit == Some(GATE_ABORTED)
    }
}

/// How long a gate run may print nothing before it is stopped (theseus-x1zz8):
/// a cold build of the whole workspace at nice 19 beside busy neighbours took
/// about 22 minutes, and one that still prints is let run on, to 24 times
/// this (`theseus_kernel::patience`).
pub const GATE_SILENCE: Duration = Duration::from_secs(2 * 3600);
/// How often the operator is told that the gate is still waiting for main's
/// may-build rule to say yes. It is a notice interval, not a deadline: the
/// wait ends when the rule says yes, never on a clock (the owner, 2026-10-25
/// 13:58: "i want there to be precious few hard gates /anywhere/ in
/// theseus").
pub const MAY_BUILD_WAIT: Duration = Duration::from_secs(30 * 60);
const MAY_BUILD_EVERY: Duration = Duration::from_secs(60);
/// How long one evaluation of the may-build rule may take. A hard clock, and
/// deliberately so: the rule is a predicate polled in a loop, and the stop
/// check and the operator's notice both live in that loop, outside the run.
/// Bounding it on silence instead would let a rule script that prints - and
/// one that runs `git fetch` does print - hold the loop open for 24 times
/// this, and delay a stop aimed at the build by the same factor.
const RULE_LIMIT: Duration = Duration::from_secs(120);
/// What the gate exports for its whole run (`scripts/gate.sh`: "flipping it half way changes cargo's
/// unit hashes and builds a second complete set of artifacts"), so a second look at the suite
/// (`rerun_tests`) must carry it too, or it rebuilds every workspace crate beside the gate's build.
pub(super) const CARGO_INCREMENTAL: (&str, &str) = ("CARGO_INCREMENTAL", "0");

/// The variables a second look's job has beyond `sandbox::self_build_env`'s.
pub(super) fn rerun_env() -> Vec<(String, String)> {
    vec![(CARGO_INCREMENTAL.0.into(), CARGO_INCREMENTAL.1.into())]
}

/// Whether a gate's log says its suite ran the whole set (issue 96; review r2's B4): main's gate says so after the
/// suite, from nextest's own summary and from whether anything filtered the run (`gate: suite set: FULL`), and that
/// line is required; a run whose log anywhere says it was partial (`suite set: PARTIAL`), that a filter was active or
/// applied (`suite filters: ACTIVE`, nextest's `via profile` default-filter line), that the banner and nextest disagree
/// (`gate: MISMATCH`), or that a withheld set was excluded, is not. A log with none of it (a gate that stopped before
/// its suite, a stand-in) is no whole run.
pub fn suite_whole(log: &Path) -> bool {
    let text = std::fs::read_to_string(log).unwrap_or_default();
    let said = |p: &str| text.lines().any(|l| l.trim_start().starts_with(p));
    said("gate: suite set: FULL")
        && !said("gate: suite set: PARTIAL")
        && !said("gate: suite filters: ACTIVE")
        && !said("gate: MISMATCH")
        && !text
            .lines()
            .any(|l| l.contains("via profile.") && l.contains("default-filter"))
        && !text.contains("withheld set is EXCLUDING")
}

/// The exit status of a gate that aborted because its tree moved while it ran: no verdict on the
/// code, pass or fail (gate.sh's `tree_moved_status`; scripts/AGENTS.md, "A tree that moved
/// ABORTS the gate").
pub const GATE_ABORTED: i32 = 75;
/// How the gate says the keel stopped it (gate.sh's `phase` names).
const KEEL_FAILED: &[&str] = &["gate: FAILED in keel", "gate: FAILED in door"];
/// How the gate says a tool it needs is missing, so that a phase could not run
/// (gate.sh's `cockpit_modules`: no npm to install `cockpit/node_modules`). The
/// words are the gate's own and are matched whole; this is not a list of every
/// phase, and a phase that fails for another reason is the code's to answer for.
const TOOL_MISSING: &[&str] = &["and there is no npm to install it"];

/// Whether the gate said, in a line of its own (they begin `gate: `), that a
/// tool it needs is missing. A line of a test's output that quotes the words
/// does not count.
pub(super) fn could_not_run(text: &str) -> bool {
    text.lines()
        .filter(|l| l.starts_with("gate: "))
        .any(|l| TOOL_MISSING.iter().any(|m| l.contains(m)))
}

impl Place {
    /// The launcher for the branch's code. A place with none runs a stand-in
    /// as a plain child in this crate's own tests; anywhere else it is an
    /// error, so a self build never runs without the daemon's launcher and its watch.
    pub fn launcher(&self) -> Result<Option<&Launcher>> {
        match &self.launcher {
            Some(l) => Ok(Some(l)),
            None if cfg!(test) => Ok(None),
            None => {
                bail!("a self build runs through the daemon's launcher, and this place has none")
            }
        }
    }

    pub fn root(&self) -> PathBuf {
        self.state.join("self")
    }
    pub fn trees(&self) -> PathBuf {
        self.root().join("trees")
    }
    /// The loop's marks of the trees it opened through `join::git::detached`, one file a tree, by its name: beside
    /// the trees, never under them, since a directory there is a slot in use (issue 41).
    pub fn opened(&self) -> PathBuf {
        self.root().join("trees.opened")
    }
    /// Whether the trees directory, as it resolves, is inside the state directory: a root that leads out of it
    /// (a link) is not swept and opens no phase tree.
    pub fn trees_inside(&self) -> bool {
        let (Ok(trees), Ok(state)) = (
            std::fs::canonicalize(self.trees()),
            std::fs::canonicalize(&self.state),
        ) else {
            return false;
        };
        trees.starts_with(&state)
    }
    pub fn targets(&self) -> PathBuf {
        self.root().join("target")
    }
    /// Where each tree's gate finds the packages its lock files name
    /// ([`super::deps`]): beside the trees, never under them, since a directory there is a slot in use.
    pub fn packages(&self) -> PathBuf {
        self.root().join("packages")
    }
    /// Where each item's builder keeps its build output ([`super::builder_dir`]): beside the
    /// trees, never under them, since a directory there is a slot in use.
    pub fn builders(&self) -> PathBuf {
        super::builder_dir::root_in(&self.state)
    }
    pub fn gates(&self) -> PathBuf {
        self.root().join("gates")
    }
    pub fn reports(&self) -> PathBuf {
        self.root().join("reports")
    }

    /// `git -C <dir> <args>` ready to spawn, never prompting: the one way the daemon runs git.
    /// In a worktree its git directory is named and its `.git` checked, and the ways config
    /// runs a program are off (`tree_git`); a directory that is neither the repo nor a
    /// worktree of it gets no git.
    pub(crate) fn git_command(&self, dir: &Path, args: &[&str]) -> Result<Command> {
        let mut c = super::tree_git::command(&self.repo, dir, args)?;
        c.env("GIT_TERMINAL_PROMPT", "0")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (k, v) in &self.env {
            c.env(k, v);
        }
        Ok(c)
    }

    /// `git -C <dir> <args>`, as a child of the daemon's, never prompting.
    pub fn git(&self, dir: &Path, args: &[&str]) -> Result<Output> {
        let mut c = self.git_command(dir, args)?;
        // What this git writes in the clone is the daemon's, never a watched run's (issue 99).
        let own = super::watch::DaemonGit::before(&self.repo, args);
        let child = children::spawn(Kind::Owned, || c.spawn(), |c| Some(c.id()))
            .context("git could not start")?;
        let out = child.wait_with_output();
        if let Some(own) = own {
            own.done(out.as_ref().is_ok_and(|o| o.status.success()));
        }
        Ok(out?)
    }

    /// Who a self commit is by: the repo's `user.name` and `user.email`, which
    /// the switch-on sets so GitHub can show a self-join Verified. Each falls
    /// back to Theseus's own when the repo names none.
    pub fn identity(&self) -> (String, String) {
        let read = |key: &str, fallback: &str| {
            self.git_ok(&self.repo, &["config", "--get", key])
                .ok()
                .filter(|v| !v.trim().is_empty())
                .unwrap_or_else(|| fallback.to_string())
        };
        (
            read("user.name", "Theseus"),
            read("user.email", "theseus@localhost"),
        )
    }

    /// The key the repo's `user.signingkey` names, if any: the one key every
    /// commit of the self loop is signed with, the content commit
    /// ([`commit`]) and the merge ([`super::join::git::sign`]) alike. None
    /// when the repo names none, which is the owner's card at the join.
    pub fn signing_key(&self) -> Option<String> {
        self.git_ok(&self.repo, &["config", "--get", "user.signingkey"])
            .ok()
            .filter(|k| !k.trim().is_empty())
    }

    /// [`Place::identity`] as the `-c` pairs that put it on a git call; they
    /// beat the repo's config, which is why they carry the repo's own.
    pub fn ident_args(&self) -> Vec<String> {
        let (name, email) = self.identity();
        // An author's or a committer's own setting would go before the user's, and could be an address of another kind.
        ["user", "author", "committer"]
            .iter()
            .flat_map(|who| {
                [
                    "-c".to_string(),
                    format!("{who}.name={name}"),
                    "-c".to_string(),
                    format!("{who}.email={email}"),
                ]
            })
            .collect()
    }

    /// `git` that must succeed: its stdout, trimmed.
    pub fn git_ok(&self, dir: &Path, args: &[&str]) -> Result<String> {
        let o = self.git(dir, args)?;
        if !o.status.success() {
            bail!(
                "git {} failed: {}",
                args.join(" "),
                String::from_utf8_lossy(&o.stderr).trim()
            );
        }
        Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
    }

    /// Main's copy of `path` (a blob of `origin/main`), if main has one.
    fn main_blob(&self, path: &str) -> Option<String> {
        self.git_ok(
            &self.repo,
            &[
                "rev-parse",
                "-q",
                "--verify",
                &format!("origin/main:{path}"),
            ],
        )
        .ok()
        .filter(|b| !b.is_empty())
    }

    /// Main's copy of `path` written out of every tree, under
    /// `<state>/self/gates/<name>-<blob>.sh`; none when main has none.
    ///
    /// The copy is written **executable** (`0o700`), because the gate it
    /// freezes re-execs itself for its locked part — `scripts/gate.sh`'s
    /// `flock -o "$lock" "$self" --locked-part …` execs `$self` with no
    /// `bash` in front of it. Without the mode the frozen copy carries the
    /// daemon's umask (`0600` on the owner's), `flock` fails `EACCES`, and
    /// the gate reds in `lock wait` with its tests never run while the lock
    /// itself is free. `run_niced` runs this script as `bash <script>`, so
    /// nothing outside the locked part ever needed the bit and no self build
    /// reached it until the bench-binary check was fixed (theseus-1eemp).
    ///
    /// The mode is set on **every** call, not only when the copy is first
    /// frozen, so a copy left behind by a build from before this holds is
    /// repaired rather than returned as it is: a frozen blob is never
    /// rewritten, and nothing prunes this directory.
    fn main_script(&self, path: &str, name: &str) -> Result<Option<PathBuf>> {
        use std::os::unix::fs::PermissionsExt;
        let Some(blob) = self.main_blob(path) else {
            return Ok(None);
        };
        let out = self.gates().join(format!("{name}-{blob}.sh"));
        // Main's blob is read every time and the copy written again when it differs (issue 99): the
        // loop's runs are bare, so a run could have written the copy the next gate would run.
        std::fs::create_dir_all(self.gates())?;
        let o = self.git(&self.repo, &["cat-file", "blob", &blob])?;
        if !o.status.success() {
            bail!("main's {path} could not be read");
        }
        if std::fs::read(&out).ok().as_deref() != Some(o.stdout.as_slice()) {
            let tmp = out.with_extension("tmp");
            // A link left at the temporary name is removed, never written through.
            let _ = std::fs::remove_file(&tmp);
            std::fs::write(&tmp, &o.stdout)?;
            // Before the rename, so the script is never visible unexecutable.
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o700))?;
            std::fs::rename(&tmp, &out)?;
        }
        // On every call, not only a fresh freeze. The write above is skipped
        // for a blob that is already frozen, so a copy written by a build from
        // before that line still carries the daemon's umask — and nothing
        // prunes this directory, so it would be handed to `flock` as it is for
        // as long as main's blob is unchanged.
        std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o700))?;
        Ok(Some(out))
    }
}

/// An item's slug: lower case letters, digits and `-`, at most 40.
pub fn slug(item: &str) -> String {
    let mut s = String::new();
    for c in item.trim().chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_alphanumeric() {
            s.push(c);
        } else if !s.ends_with('-') && !s.is_empty() {
            s.push('-');
        }
    }
    // plain cut: a slug that names an item's tree and folders on disk, the same on every call
    let s: String = s.trim_end_matches('-').chars().take(40).collect();
    match s.trim_end_matches('-') {
        "" => "item".into(),
        t => t.into(),
    }
}

/// `YYYYMMDD`, UTC, of `ms`.
fn date(ms: u64) -> String {
    let (y, m, d) = crate::wake::civil_from_days((ms / 86_400_000) as i64);
    format!("{y:04}{m:02}{d:02}")
}

/// The tree open for `item`, if there is one.
pub fn find(p: &Place, item: &str) -> Option<Tree> {
    let slug = slug(item);
    let trees = std::fs::canonicalize(p.trees()).unwrap_or_else(|_| p.trees());
    let dir = trees.join(&slug);
    if !dir.join(".git").exists() {
        return None;
    }
    // From the repo's side, so a tree whose `.git` was changed is still found, and its next
    // step stops on it in so many words (`tree_git`); git itself for a ref store with no files.
    let branch = super::tree_git::branch_of(&p.repo, &dir)
        .or_else(|| p.git_ok(&dir, &["rev-parse", "--abbrev-ref", "HEAD"]).ok())?;
    Some(Tree {
        target: p.targets().join(&slug),
        slug,
        branch,
        dir,
    })
}

/// One open or close of a tree at a time in this process: two `git worktree
/// add`s at once race for the repo's locks, and the loser leaves a tree half
/// made (the self pipeline's builds start together, theseus-pw1q.16). The
/// branch has no upstream (`--no-track`), so an open writes no config.
///
/// It guards the worktree list (`.git/worktrees/`) and the branch names an
/// open picks, and nothing the fetch writes (`refs/remotes/origin/*`,
/// `FETCH_HEAD`, the object store, which git locks itself). So the fetch is
/// taken **outside** it ([`refresh_main`] runs before [`open`] locks it): a
/// slow remote never holds up a [`close`], and an open reads `origin/main`
/// once, after the fetch, whichever commit that is (theseus-6vlr4).
static REPO: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// [`REPO`], held: for a caller that reads the trees and must not see one half made (a
/// review's close, `join::scratch`).
pub(crate) fn repo_lock() -> std::sync::MutexGuard<'static, ()> {
    REPO.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The remote the door reads main from: the `origin/main` its refs name.
const DOOR_REMOTE: &str = "origin";

/// How long one fetch serves the cuts that follow it: a pass that opens
/// several trees (the backlog's night) fetches once, not once an item.
const FETCH_FRESH: Duration = Duration::from_secs(60);

/// When each repo's door last fetched, so a pass fetches once.
///
/// This lock guards only that list, and it is held across the fetch on
/// purpose: it makes the fetch single-flight, so the cuts of a pass that
/// start together wait for the one fetch and then all see it done, rather
/// than each fetching. The wait is bounded by [`super::join::git::FETCH_LIMIT`]. The
/// fetch cannot move out of it without a second marker (a fetch in flight)
/// that does the same job; a bounded wait on one fetch is the cheaper answer.
static FETCHED: std::sync::Mutex<Vec<(PathBuf, Instant)>> = std::sync::Mutex::new(Vec::new());

/// The bound on the door's fetch: [`super::join::git::FETCH_LIMIT`]; a test's place
/// shortens it with `THESEUS_SELF_FETCH_LIMIT_MS` in its own environment.
fn fetch_limit(p: &Place) -> Duration {
    let own = p
        .env
        .iter()
        .find(|(k, _)| k == "THESEUS_SELF_FETCH_LIMIT_MS")
        .and_then(|(_, v)| v.to_str()?.parse::<u64>().ok());
    match own {
        Some(ms) if cfg!(test) => Duration::from_millis(ms),
        _ => super::join::git::FETCH_LIMIT,
    }
}

/// Bring `origin/main` up to date before a tree is cut from it, so the
/// branch's base and the gate blob [`Place::main_script`] resolves are main's
/// now, not main as of the last green join (theseus-g5wxc). A failed fetch
/// (no network, a remote that is down) is an infrastructure fault and never
/// a reason to stop the build: the door goes on with the base it has, says
/// so (to the log and, through [`Place::notify`], to the owner), and tries
/// again at the next cut. The fetch is bounded ([`super::join::git::FETCH_LIMIT`]): a
/// remote that does not answer fails it like any other fault, with its
/// child killed and reaped, and the door goes on with the base it has. Called
/// without [`REPO`] held.
fn refresh_main(p: &Place, repo: &Path) {
    let mut seen = FETCHED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    seen.retain(|(_, at)| at.elapsed() < FETCH_FRESH);
    if seen.iter().any(|(r, _)| r == repo) {
        return;
    }
    match super::join::git::fetch_within(p, DOOR_REMOTE, fetch_limit(p)) {
        Ok(()) => seen.push((repo.to_path_buf(), Instant::now())),
        Err(e) => {
            tracing::warn!(
                repo = %repo.display(),
                "self door: fetch of {DOOR_REMOTE} failed, cutting from the base it has: {e:#}"
            );
            if let Some(n) = &p.notify {
                n.send(format!(
                    "The self door could not reach {DOOR_REMOTE}: this tree is cut from the base the \
                     repo already had, which may be behind main, and it will be judged by that base's \
                     gate script. The next cut tries again. ({e:#})"
                ));
            }
        }
    }
}

/// A new tree for `item` off the repo's `origin/main` (fetched first, once a
/// pass), on a new `self/<date>-<slug>` branch (with `-2`, `-3`… when the
/// name is taken).
pub fn open(p: &Place, item: &str, now_ms: u64) -> Result<Tree> {
    let repo = std::fs::canonicalize(&p.repo)
        .with_context(|| format!("[self] repo {} is not there", p.repo.display()))?;
    // Before [`REPO`], so a slow remote holds no close of another tree.
    refresh_main(p, &repo);
    let _one = REPO
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let slug = slug(item);
    let dir = p.trees().join(&slug);
    if dir.exists() {
        bail!("a tree for {item} is open already at {}", dir.display());
    }
    // A mark of the loop's own trees at this name (issue 41): a stale reservation is cleared, a made tree refuses.
    super::join::guard::item_meets(p, &slug)?;
    p.git_ok(&repo, &["rev-parse", "--verify", "origin/main^{commit}"])
        .context("[self] repo has no origin/main to branch from")?;
    std::fs::create_dir_all(p.trees())?;
    let trees = std::fs::canonicalize(p.trees())?;
    if trees.starts_with(&repo) {
        bail!("the trees ({}) are inside the repo itself", trees.display());
    }
    let base = format!("self/{}-{slug}", date(now_ms));
    let mut branch = base.clone();
    let mut n = 1;
    while p
        .git(
            &repo,
            &[
                "rev-parse",
                "-q",
                "--verify",
                &format!("refs/heads/{branch}"),
            ],
        )?
        .status
        .success()
    {
        n += 1;
        branch = format!("{base}-{n}");
    }
    let dir = trees.join(&slug);
    let d = dir.to_string_lossy().to_string();
    // An item starts with an empty build folder: what an earlier item of this name left in one is
    // never its own.
    super::builder_dir::remove(&p.state, &slug)?;
    p.git_ok(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "--no-track",
            "-b",
            &branch,
            &d,
            "origin/main",
        ],
    )?;
    let target = p.targets().join(&slug);
    std::fs::create_dir_all(&target)?;
    Ok(Tree {
        slug,
        branch,
        dir,
        target,
    })
}

/// The item's tree again, on its existing `branch` at `head` (a fix at review, issue 36: the
/// builder's tree was closed when its branch went green). The branch must still be at `head`, and
/// no tree may be open for the item; the same directory, build tree and build folder as [`open`]
/// makes, so the fixer in it has exactly a builder's confinement (`own_tree`).
pub fn reopen(p: &Place, item: &str, branch: &str, head: &str) -> Result<Tree> {
    let repo = std::fs::canonicalize(&p.repo)
        .with_context(|| format!("[self] repo {} is not there", p.repo.display()))?;
    let _one = REPO
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let slug = slug(item);
    if p.trees().join(&slug).exists() {
        bail!("a tree for {item} is open already");
    }
    super::join::guard::item_meets(p, &slug)?;
    let tip = p.git_ok(
        &repo,
        &[
            "rev-parse",
            "-q",
            "--verify",
            &format!("refs/heads/{branch}"),
        ],
    )?;
    if tip != head {
        bail!("{branch} is at {tip}, not at {head}");
    }
    std::fs::create_dir_all(p.trees())?;
    let dir = std::fs::canonicalize(p.trees())?.join(&slug);
    super::builder_dir::remove(&p.state, &slug)?;
    p.git_ok(
        &repo,
        &["worktree", "add", "-q", &dir.to_string_lossy(), branch],
    )?;
    let target = p.targets().join(&slug);
    std::fs::create_dir_all(&target)?;
    Ok(Tree {
        slug,
        branch: branch.to_string(),
        dir,
        target,
    })
}

/// Move the tree to `from`, a commit it already holds, on the branch it has (a branch whose fix did
/// not hold starts its next attempt from before the fix, issue 36). What is not committed goes.
pub fn reset_to(p: &Place, tree: &Tree, from: &str) -> Result<()> {
    p.git_ok(
        &tree.dir,
        &["checkout", "-q", "-f", "-B", &tree.branch, from],
    )?;
    p.git_ok(&tree.dir, &["clean", "-fdq"])?;
    Ok(())
}

/// Move the tree to a fresh branch for another attempt, from where it is.
pub fn next_branch(p: &Place, tree: &mut Tree) -> Result<()> {
    let b = next_name(p, &tree.dir, &tree.branch)?;
    p.git_ok(&tree.dir, &["checkout", "-q", "-b", &b])?;
    tree.branch = b;
    Ok(())
}

/// The first `<stem>-N` (N from 2) that names no branch of the repository `dir` is in, where
/// the stem is `branch` without its own `-N`.
pub(super) fn next_name(p: &Place, dir: &Path, branch: &str) -> Result<String> {
    let stem = match branch.rsplit_once('-') {
        Some((s, n)) if n.chars().all(|c| c.is_ascii_digit()) && s.contains('-') => s.to_string(),
        _ => branch.to_string(),
    };
    let mut n = 2;
    loop {
        let b = format!("{stem}-{n}");
        let taken = p
            .git(
                dir,
                &["rev-parse", "-q", "--verify", &format!("refs/heads/{b}")],
            )?
            .status
            .success();
        if !taken {
            return Ok(b);
        }
        n += 1;
    }
}

/// Commit everything the tree holds that is not committed, as the repo's
/// identity ([`Place::identity`]) and signed with the repo's key
/// ([`Place::signing_key`]), with
/// `subject` and `body`. Its head, or none when there was nothing to commit.
///
/// The key is the merge's own ([`super::join::git::sign`]) and the identity
/// goes on the call beside it, because the signature must match the key's
/// user ID. Unlike the merge, which is made unsigned and signed by an amend
/// after the gate, the content commit is signed where it is made: nothing
/// amends it later, and signing it at its making leaves its tree untouched,
/// so the gate still judges what the branch holds.
///
/// **It fails safe, not closed.** A repo that names no key still commits,
/// unsigned, as it always did; so does a repo whose key its gpg cannot use
/// (an agent that is not unlocked is the ordinary case). Either leaves a
/// warning. The loop must be able to build on such a machine: an unsigned
/// branch is held at the join's sign phase with the owner's card, which is a
/// stop the loop knows how to take, and `push_main` refuses it besides — a
/// build that cannot commit at all is a wedge with no card and no stop.
pub fn commit(p: &Place, tree: &Tree, subject: &str, body: &str) -> Result<Option<String>> {
    // `git add` runs `git status` in a repository the tree holds, by that repository's config.
    if let Some(at) = super::tree_git::nested_repo(&tree.dir) {
        bail!(
            "{} ({}), so Theseus commits nothing in it",
            super::tree_git::NESTED,
            at.display()
        );
    }
    p.git_ok(&tree.dir, &["add", "-A"])?;
    let clean = p
        .git(&tree.dir, &["diff", "--cached", "--quiet"])?
        .status
        .success();
    if clean {
        return Ok(None);
    }
    let msg = format!("{subject}\n\n{body}\n");
    let Some(key) = p.signing_key() else {
        tracing::warn!(
            branch = %tree.branch,
            "self commit: the repo names no user.signingkey, so this commit is unsigned"
        );
        return Ok(Some(commit_once(p, tree, &msg, None)?));
    };
    match commit_once(p, tree, &msg, Some(&key)) {
        Ok(head) => Ok(Some(head)),
        Err(e) => {
            tracing::warn!(
                branch = %tree.branch,
                "self commit: it could not be signed, so it is unsigned and the join's sign \
                 phase will hold the branch with the owner's card: {e:#}"
            );
            Ok(Some(commit_once(p, tree, &msg, None)?))
        }
    }
}

/// One commit of what the tree has staged, signed with `key` or unsigned.
/// A commit git refuses leaves the index as it was, so an unsigned one can
/// still be made after a signed one failed.
fn commit_once(p: &Place, tree: &Tree, msg: &str, key: Option<&str>) -> Result<String> {
    let ident = p.ident_args();
    let mut args: Vec<&str> = ident.iter().map(String::as_str).collect();
    let signingkey = key.map(|k| format!("user.signingkey={k}"));
    match &signingkey {
        Some(k) => args.extend(["-c", k.as_str()]),
        None => args.extend(["-c", "commit.gpgsign=false"]),
    }
    args.extend(["commit", "-q", "--no-verify"]);
    if key.is_some() {
        args.push("-S");
    }
    args.extend(["-m", msg]);
    p.git_ok(&tree.dir, &args)?;
    p.git_ok(&tree.dir, &["rev-parse", "HEAD"])
}

/// The commits the tree's branch holds past main, with their subjects.
pub fn commits(p: &Place, tree: &Tree) -> Result<Vec<(String, String)>> {
    let out = p.git_ok(&tree.dir, &["log", "--format=%H %s", "origin/main..HEAD"])?;
    Ok(out
        .lines()
        .filter_map(|l| l.split_once(' '))
        .map(|(h, s)| (h.to_string(), s.to_string()))
        .collect())
}

/// The branch's change against main: files, lines added and removed.
pub fn diffstat(p: &Place, tree: &Tree) -> Result<(u64, u64, u64)> {
    let out = p.git_ok(&tree.dir, &["diff", "--numstat", "origin/main...HEAD"])?;
    let (mut files, mut add, mut del) = (0, 0, 0);
    for l in out.lines() {
        let mut f = l.split_whitespace();
        files += 1;
        add += f.next().and_then(|n| n.parse::<u64>().ok()).unwrap_or(0);
        del += f.next().and_then(|n| n.parse::<u64>().ok()).unwrap_or(0);
    }
    Ok((files, add, del))
}

/// What a gate's keel phase judges (issue 111).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeelRange {
    /// A branch's own gate: its keel range is empty (`THESEUS_KEEL_BASE=HEAD`), so a keel finding
    /// stops nothing there. What a self change touches is judged once, at the join: main's guard over
    /// the whole branch, every finding on the owner's publish card, and main's gate on the merge.
    Empty,
    /// The gate as main's own script finds its range (a join's merge: `HEAD^1..HEAD`).
    Main,
    /// The join's gate on the merge of a head the owner pressed yes to in his DM, with a fresh code, on a card
    /// that named what it touches: `THESEUS_KEEL_PRESSED` names that head, and main's keel guard takes the press as
    /// the acknowledgement of each finding whose file the merge holds as that head had it. The door asks the guard
    /// once more by itself before main moves (`owner_proof::door`).
    Pressed(Pressed),
}

impl KeelRange {
    /// The variables main's gate reads for it.
    pub fn env(&self) -> Vec<(String, String)> {
        match self {
            KeelRange::Empty => vec![("THESEUS_KEEL_BASE".into(), "HEAD".into())],
            KeelRange::Main => Vec::new(),
            KeelRange::Pressed(p) => vec![(PRESSED_ENV.into(), p.commit().to_string())],
        }
    }
}

pub use crate::owner_proof::door::PRESSED_ENV;
use crate::owner_proof::press::Pressed;

/// Run main's gate on the tree (the door), at the background priority: a branch's own gate, whose
/// keel range is empty ([`KeelRange::Empty`]).
pub async fn gate(p: &Place, tree: &Tree) -> Result<Gated> {
    gate_with(p, tree, false, &KeelRange::Empty).await
}

/// Main's gate on the tree with the benches too (`THESEUS_GATE_NO_BENCH`
/// unset): the self-join's gate on the merge (theseus-pw1q.9).
pub async fn gate_with_benches(p: &Place, tree: &Tree) -> Result<Gated> {
    gate_with(p, tree, true, &KeelRange::Main).await
}

/// [`gate_with_benches`], judging the keel as `keel` says: the join's gate on a merge (issue 111).
pub async fn gate_merge(p: &Place, tree: &Tree, keel: &KeelRange) -> Result<Gated> {
    gate_with(p, tree, true, keel).await
}

/// The tests `expr` names, alone (one at a time), in the tree: what a red suite's failures get once more
/// (`rerun`). The gate's own way of running them (the launcher in a daemon, nice 19, the tree's own build
/// folder, which the gate's run left built), without its other phases. Its exit and its log,
/// kept beside the gate's. The tree stays for as long as it runs (`tree_lease`).
pub async fn rerun_tests(p: &Place, tree: &Tree, expr: &str) -> Result<(Option<i32>, PathBuf)> {
    rerun_tests_named(p, tree, expr, "rerun").await
}

/// [`rerun_tests`] with a name for the log (`<branch>-<name>.log`), so a second run in another tree of
/// the same branch (`base_red`, the unmodified base) keeps its own beside the first's.
pub(super) async fn rerun_tests_named(
    p: &Place,
    tree: &Tree,
    expr: &str,
    name: &str,
) -> Result<(Option<i32>, PathBuf)> {
    let _lease = super::tree_lease::Lease::take(&[&tree.dir, &tree.target])?;
    let packages = super::deps::provide(p, tree).await;
    if let super::deps::Provided::Refused { why, .. } = &packages {
        bail!("{why}");
    }
    std::fs::create_dir_all(p.gates())?;
    let log = p
        .gates()
        .join(format!("{}-{name}.log", tree.branch.replace('/', "-")));
    let command: Vec<OsString> = [
        "cargo",
        "nextest",
        "run",
        "--workspace",
        "--no-fail-fast",
        // Alone (issue 112): one test at a time, so a test that failed for the load of the others
        // beside it is told from one that fails on its own.
        "--test-threads",
        "1",
        "-E",
        expr,
    ]
    .map(OsString::from)
    .to_vec();
    let status = match p.launcher()? {
        Some(j) => {
            let mut argv: Vec<OsString> = vec!["nice".into(), "-n".into(), "19".into()];
            if on_path("ionice") {
                argv.extend(["ionice".into(), "-c".into(), "3".into()]);
            }
            argv.extend(command);
            let job = Job {
                kind: "tests",
                tree,
                argv,
                env: rerun_env(),
                log: &log,
                limit: GATE_SILENCE,
            };
            j.run(p, job)
                .await
                .map_err(|e| e.context("the tests did not run"))?
        }
        None => {
            run_niced_command(
                p,
                tree,
                &command,
                &log,
                Bound::Silence(GATE_SILENCE),
                true,
                &[],
            )
            .await?
        }
    };
    Ok((status, log))
}

async fn gate_with(p: &Place, tree: &Tree, benches: bool, keel: &KeelRange) -> Result<Gated> {
    // The tree stays for as long as the gate runs in it (`tree_lease`).
    let _lease = super::tree_lease::Lease::take(&[&tree.dir, &tree.target])?;
    let (pc, t) = (p.clone(), tree.clone());
    let (script, may) = tokio::task::spawn_blocking(move || -> Result<_> {
        let script = pc
            .main_script("scripts/gate.sh", "gate")?
            .context("main has no scripts/gate.sh")?;
        let may = pc.main_script("scripts/may-build.sh", "may-build")?;
        // The gate's benches and lanes find their binaries at target/.
        let link = t.dir.join("target");
        if std::fs::symlink_metadata(&link).is_err() {
            std::os::unix::fs::symlink(&t.target, &link)?;
        }
        Ok((script, may))
    })
    .await??;
    let blob = script
        .file_stem()
        .and_then(|s| s.to_str())
        .and_then(|s| s.strip_prefix("gate-"))
        .unwrap_or_default()
        .to_string();
    if let Some(may) = may {
        if let Waited::Stopped(why) = may_build(p, tree, &may).await? {
            return Ok(Gated::Stopped(why));
        }
    }
    std::fs::create_dir_all(p.gates())?;
    let log = p
        .gates()
        .join(format!("{}.log", tree.branch.replace('/', "-")));
    let t0 = Instant::now();
    // A branch whose lock files differ from main's has its packages fetched first, by
    // this code and from the registries (`deps`); one that may not be fetched is red
    // with the reason, and the gate never starts.
    let packages = super::deps::provide(p, tree).await;
    if let super::deps::Provided::Refused { why, infra } = &packages {
        std::fs::write(&log, format!("gate: {why}\n"))?;
        return Ok(Gated::Ran(GateRun {
            verdict: Verdict::Red,
            exit: Some(1),
            blob,
            log,
            secs: t0.elapsed().as_secs(),
            tail: format!("gate: {why}"),
            unrunnable: *infra,
        }));
    }
    let status = match p.launcher()? {
        Some(l) => launched(l, p, tree, &script, &log, benches, keel).await,
        None => {
            let command = ["bash".into(), script.as_os_str().to_owned()];
            let bound = Bound::Silence(GATE_SILENCE);
            run_niced_command(p, tree, &command, &log, bound, benches, &keel.env()).await
        }
    };
    // A gate whose run ended while the daemon's stop asked its own runs to end
    // is no verdict: the item is taken up again, never failed (issue 63).
    if theseus_kernel::own_runs::stopping() {
        return Ok(Gated::Stopped(
            "the daemon's stop ended the gate's run".to_string(),
        ));
    }
    // Nor is one that the owner's stop reached while it waited for its turn to compile (issue 171).
    if let (Err(_), Some(why)) = (&status, p.stop.as_ref().and_then(Stop::check)) {
        return Ok(Gated::Stopped(why));
    }
    let status = status?;
    let text = std::fs::read_to_string(&log).unwrap_or_default();
    let verdict = if status == Some(0) {
        Verdict::Green
    } else if KEEL_FAILED.iter().any(|k| text.contains(k)) {
        Verdict::Keel
    } else {
        Verdict::Red
    };
    let lines: Vec<&str> = text.lines().collect();
    let mut tail = lines[lines.len().saturating_sub(30)..].join("\n");
    if let Some(why) = crate::sandbox::supply_chain(&text).filter(|_| verdict != Verdict::Green) {
        tail = format!("{why}\n{tail}");
    }
    Ok(Gated::Ran(GateRun {
        verdict,
        exit: status,
        blob,
        log,
        secs: t0.elapsed().as_secs(),
        tail,
        unrunnable: verdict != Verdict::Green && could_not_run(&text),
    }))
}

/// Main's gate on the machine: the same command line as `run_niced`'s, under
/// the machine (bare, watched), with the variables the gate reads and no others.
async fn launched(
    launcher: &Launcher,
    p: &Place,
    tree: &Tree,
    script: &Path,
    log: &Path,
    benches: bool,
    keel: &KeelRange,
) -> Result<Option<i32>> {
    let mut argv: Vec<OsString> = vec!["nice".into(), "-n".into(), "19".into()];
    if on_path("ionice") {
        argv.extend(["ionice".into(), "-c".into(), "3".into()]);
    }
    argv.extend(["bash".into(), script.as_os_str().to_owned()]);
    let mut env = vec![(
        "THESEUS_GATE_ROOT".to_string(),
        tree.dir.to_string_lossy().into_owned(),
    )];
    if !benches {
        env.push(("THESEUS_GATE_NO_BENCH".into(), "1".into()));
    }
    env.extend(keel.env());
    let job = Job {
        kind: if benches { "merge gate" } else { "gate" },
        tree,
        argv,
        env,
        log,
        limit: GATE_SILENCE,
    };
    launcher
        .run(p, job)
        .await
        .map_err(|e| e.context("the gate did not run"))
}

/// What the wait for may-build measures time with: the real clock, or a
/// simulated one a test advances by its sleeps, so 90 minutes take no time.
#[derive(Clone)]
pub(super) enum Clock {
    Real(Instant),
    #[cfg(test)]
    Simulated(Arc<AtomicU64>),
}

impl Clock {
    /// A clock only its sleeps advance (a test's 90 minutes take no time).
    #[cfg(test)]
    pub(super) fn simulated() -> Self {
        Clock::Simulated(Arc::new(AtomicU64::new(0)))
    }

    fn elapsed(&self) -> Duration {
        match self {
            Clock::Real(t0) => t0.elapsed(),
            #[cfg(test)]
            Clock::Simulated(ms) => Duration::from_millis(ms.load(Ordering::SeqCst)),
        }
    }

    async fn sleep(&self, every: Duration) {
        match self {
            Clock::Real(_) => tokio::time::sleep(every).await,
            #[cfg(test)]
            Clock::Simulated(ms) => {
                ms.fetch_add(every.as_millis() as u64, Ordering::SeqCst);
                tokio::task::yield_now().await;
            }
        }
    }
}

/// Wait until main's may-build rule says yes, asking every minute and for as
/// long as it says no: its no is the machine busy (the owner gaming, trees
/// compiling, a disk low), and the right answer to that is to wait, never to
/// drop the item. Each [`MAY_BUILD_WAIT`] waited, one inform notice carries
/// the rule's last words. Nothing but the rule ends the wait except the
/// place's stop check, read each minute: it ends it as [`Waited::Stopped`].
async fn may_build(p: &Place, tree: &Tree, script: &Path) -> Result<Waited> {
    may_build_paced(
        p,
        tree,
        script,
        MAY_BUILD_EVERY,
        MAY_BUILD_WAIT,
        Clock::Real(Instant::now()),
    )
    .await
}

pub(super) async fn may_build_paced(
    p: &Place,
    tree: &Tree,
    script: &Path,
    every: Duration,
    notice_every: Duration,
    clock: Clock,
) -> Result<Waited> {
    std::fs::create_dir_all(p.gates())?;
    let log = p.gates().join("may-build.log");
    let mut told = 0u32;
    loop {
        if let Some(why) = p.stop.as_ref().and_then(Stop::check) {
            return Ok(Waited::Stopped(why));
        }
        // A hard clock, not silence: the stop check and the operator notice
        // both live outside this call (theseus-x1zz8 join review).
        if run_niced(p, tree, script, &log, Bound::Clock(RULE_LIMIT), false).await? == Some(0) {
            return Ok(Waited::Yes);
        }
        let waited = clock.elapsed();
        if waited >= notice_every * (told + 1) {
            told += 1;
            if let Some(n) = &p.notify {
                let reason = std::fs::read_to_string(&log).unwrap_or_default();
                let (n, text) = (n.clone(), wait_notice(&tree.slug, waited, &reason));
                // The sink writes a frame: the disk, not a runtime worker.
                let _ = tokio::task::spawn_blocking(move || n.send(text)).await;
            }
        }
        clock.sleep(every).await;
    }
}

/// The inform notice for a wait: the item, how long, and the rule's own last
/// line (cut to 200 characters), or a plain statement that it gave none.
fn wait_notice(slug: &str, waited: Duration, rule_log: &str) -> String {
    let reason = rule_log
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(|l| crate::scrub::safe::head(l, 200).0);
    let said = match reason {
        Some(r) => format!("main's may-build rule says: {r}"),
        None => "main's may-build rule gave no reason".to_string(),
    };
    waits_note(slug, waited, &said)
}

/// The inform notice that a run of the loop's waits for the machine: the item, how long, and what it waits for.
pub(super) fn waits_note(slug: &str, waited: Duration, said: &str) -> String {
    let text = crate::owner_note::note(
        crate::owner_note::Kind::Fyi,
        &format!("Theseus's change {} waits for the machine to be free", crate::owner_note::change_called(slug)),
        &format!(
            "Theseus wants to build this change of its own and has waited {} minutes. It builds by itself when there is room.",
            waited.as_secs() / 60
        ),
        "",
    );
    crate::owner_note::detailed(&text, &[said, &format!("branch {slug}")])
}

#[cfg(test)]
pub(crate) fn wait_notice_for_test(slug: &str, log: &str) -> String {
    wait_notice(slug, Duration::from_secs(1800), log)
}

/// The phase a gate log was last in, as a stop says it: its last `gate: `
/// line, or that the log has none yet. The stop of a test's stand-in and the
/// stop of a daemon's launcher say it the same way.
pub(super) fn phase_note(log: &Path) -> String {
    let last = std::fs::read_to_string(log).ok().and_then(|text| {
        text.lines()
            .rev()
            .find(|l| l.starts_with("gate: "))
            .map(|l| crate::scrub::safe::head(l, 200).0.to_string())
    });
    last.map_or_else(
        || "no `gate: ` line in its log yet".to_string(),
        |l| format!("`{l}`"),
    )
}

/// How a niced run is bounded (theseus-x1zz8, and its join review).
///
/// A build or a gate is bounded by `Silence`: it may take as long as it is
/// making noise, because a long quiet spell is the failure and the wall clock
/// says nothing about it. A **predicate** is bounded by `Clock`: the may-build
/// rule is polled in a loop whose stop check and operator notice both sit
/// outside this call, so a rule script that prints must not be able to hold
/// the loop open past its own interval. Silence there would turn a 120 s
/// window into a 48 minute one and delay a stop by the same factor.
pub(super) enum Bound {
    Silence(Duration),
    Clock(Duration),
}

impl Bound {
    fn limit(&self) -> Duration {
        match self {
            Self::Silence(d) | Self::Clock(d) => *d,
        }
    }
}

/// `bash <script>` in the tree at nice 19 (and the idle IO class where
/// `ionice` is), its output to `log`, stopped at its [`Bound`]. Its exit code.
pub(super) async fn run_niced(
    p: &Place,
    tree: &Tree,
    script: &Path,
    log: &Path,
    bound: Bound,
    benches: bool,
) -> Result<Option<i32>> {
    let command = ["bash".into(), script.as_os_str().to_owned()];
    run_niced_command(p, tree, &command, log, bound, benches, &[]).await
}

/// `command` in the tree, as [`run_niced`] runs a script.
async fn run_niced_command(
    p: &Place,
    tree: &Tree,
    command: &[OsString],
    log: &Path,
    bound: Bound,
    benches: bool,
    extra: &[(String, String)],
) -> Result<Option<i32>> {
    let limit = bound.limit();
    let out = std::fs::File::create(log)?;
    let err = out.try_clone()?;
    let mut argv: Vec<OsString> = vec!["nice".into(), "-n".into(), "19".into()];
    if on_path("ionice") {
        argv.extend(["ionice".into(), "-c".into(), "3".into()]);
    }
    argv.extend(command.iter().cloned());
    let mut c = tokio::process::Command::new(&argv[0]);
    c.args(&argv[1..])
        .current_dir(&tree.dir)
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(err)
        .process_group(0)
        .kill_on_drop(true);
    for (k, _) in std::env::vars_os() {
        if k.to_string_lossy().starts_with("THESEUS_") {
            c.env_remove(&k);
        }
    }
    if !benches {
        c.env("THESEUS_GATE_NO_BENCH", "1");
    }
    c.env(CARGO_INCREMENTAL.0, CARGO_INCREMENTAL.1);
    c.env("THESEUS_GATE_ROOT", &tree.dir)
        .env("CARGO_TARGET_DIR", &tree.target)
        .env("RUSTC_WRAPPER", "")
        .env("CARGO_BUILD_RUSTC_WRAPPER", "")
        .env("GIT_TERMINAL_PROMPT", "0");
    for (k, v) in extra {
        c.env(k, v);
    }
    for (k, v) in &p.env {
        c.env(k, v);
    }
    let mut child = children::spawn(Kind::Owned, || c.spawn(), |c| c.id())
        .context("the gate could not start")?;
    let pid = child.id();
    // The log's length is the gate's sign of life: the same bound as a
    // launched run's, `theseus_kernel::patience` (theseus-x1zz8). A predicate
    // keeps the hard clock instead, so its caller's loop stays responsive.
    let ms = u64::try_from(limit.as_millis()).unwrap_or(u64::MAX);
    let t0 = std::time::Instant::now();
    let mut patience = match bound {
        Bound::Clock(_) => Patience::clock(ms, t0),
        Bound::Silence(_) => {
            let sized = std::fs::File::open(log)?;
            Patience::silence(ms, t0, move || sized.metadata().map_or(0, |m| m.len()))
        }
    };
    loop {
        match tokio::time::timeout(patience.sleep(), child.wait()).await {
            Ok(s) => return Ok(s?.code()),
            Err(_) => {
                let Some(cut) = patience.check() else {
                    continue;
                };
                // Its whole group: the build's children too.
                if let Some(pid) = pid {
                    // SAFETY: a plain signal to the group this child leads.
                    unsafe { libc::killpg(pid as i32, libc::SIGKILL) };
                }
                let _ = child.wait().await;
                let phase = phase_note(log);
                let why = match cut {
                    Cut::Ceiling(_) => format!(
                        "was still printing at its ceiling, {} minutes,",
                        patience.ceiling_ms() / 60_000
                    ),
                    // A predicate's bound is the clock, so say the clock: it may
                    // have printed the whole way and still be past its window.
                    Cut::Clock => format!("ran for its whole {} s", limit.as_secs()),
                    Cut::Silent(_) => {
                        format!("printed nothing for {} minutes", limit.as_secs() / 60)
                    }
                };
                bail!("the gate {why} and was stopped; its log's last phase line: {phase}")
            }
        }
    }
}

fn on_path(prog: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|ps| std::env::split_paths(&ps).any(|d| d.join(prog).is_file()))
}

/// Why a push did not happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// The branch is not under `self/`, or not a valid name.
    NotSelf(String),
    /// The scrub found what must not leave: how many, and by what check.
    Scrub { hits: u32, by: String },
    /// git refused, with its words.
    Git(String),
    /// The branch changes an exam item or the exam crate's data
    /// (`rsi::exams::PROTECTED`, the proposer rule of theseus-pw1q.11).
    Exams(String),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::NotSelf(b) => write!(
                f,
                "{b} is not a self branch: a push goes only to refs/heads/self/*"
            ),
            Refused::Scrub { hits, by } => {
                write!(
                    f,
                    "the scrub found {hits} thing(s) that must not leave ({by})"
                )
            }
            Refused::Git(e) => write!(f, "git refused the push: {e}"),
            Refused::Exams(p) => write!(
                f,
                "{p} is an exam's: a self branch never changes the exams that judge it"
            ),
        }
    }
}

/// Whether `branch` is one of the loop's: `self/<name>`, a valid ref, no force.
pub fn is_self_branch(branch: &str) -> bool {
    let Some(rest) = branch.strip_prefix("self/") else {
        return false;
    };
    !rest.is_empty()
        && !branch.contains(['+', ':', ' ', '\\', '~', '^', '?', '*', '['])
        && !branch.contains("..")
        && !branch.ends_with('/')
        && !branch.ends_with(".lock")
}

/// Whether the tree's `branch` may leave this machine: a self branch, no exam's file, nothing
/// `scrub` counts in its commit messages and added lines, and a `scripts/scrub.sh` of main's passing, if it has one.
/// Its ref, `refs/heads/<branch>`.
pub fn cleared(
    p: &Place,
    tree: &Tree,
    branch: &str,
    scrub: &dyn Fn(&str) -> u32,
) -> Result<String, Refused> {
    let git = |e: anyhow::Error| Refused::Git(format!("{e:#}"));
    if !is_self_branch(branch) {
        return Err(Refused::NotSelf(branch.into()));
    }
    let r = format!("refs/heads/{branch}");
    if !p
        .git(&tree.dir, &["check-ref-format", &r])
        .map_err(git)?
        .status
        .success()
    {
        return Err(Refused::NotSelf(branch.into()));
    }
    let changed = p
        .git_ok(
            &tree.dir,
            &["diff", "--name-only", &format!("origin/main...{r}")],
        )
        .map_err(git)?;
    if let Some(f) = changed
        .lines()
        .find(|f| crate::rsi::exams::touches_exams(f))
    {
        return Err(Refused::Exams(f.into()));
    }
    let hits = scrub(&outgoing(p, tree, branch).map_err(git)?);
    if hits > 0 {
        return Err(Refused::Scrub {
            hits,
            by: "the daemon's scrubber".into(),
        });
    }
    if let Some(script) = p.main_script("scripts/scrub.sh", "scrub").map_err(git)? {
        let mut c = Command::new("bash");
        c.arg(&script)
            .arg(&tree.dir)
            .current_dir(&tree.dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let o = children::spawn(Kind::Owned, || c.spawn(), |c| Some(c.id()))
            .and_then(std::process::Child::wait_with_output)
            .map_err(|e| Refused::Git(format!("main's scrub.sh could not start: {e}")))?;
        if !o.status.success() {
            return Err(Refused::Scrub {
                hits: 1,
                by: "main's scripts/scrub.sh".into(),
            });
        }
    }
    Ok(r)
}

/// What a push of `branch` would send: every commit message, and every line
/// the branch adds against main.
fn outgoing(p: &Place, tree: &Tree, branch: &str) -> Result<String> {
    let b = format!("refs/heads/{branch}");
    let mut out = p.git_ok(
        &tree.dir,
        &["log", "--format=%B", &format!("origin/main..{b}")],
    )?;
    let diff = p.git_ok(
        &tree.dir,
        &["diff", "--no-color", "-U0", &format!("origin/main...{b}")],
    )?;
    // By the line feed alone: a carriage return may stand inside a secret.
    for l in diff.split('\n') {
        if let Some(added) = l.strip_prefix('+').filter(|_| !l.starts_with("+++")) {
            out.push('\n');
            out.push_str(added);
        }
    }
    Ok(out)
}

/// Remove `path` and all it holds, though a build made part of it read-only.
///
/// A build's code runs with write access to its build folder, and a directory it leaves without
/// the owner's write bit (cargo's own `chmod`s, a test that makes a fixture read-only, a script)
/// makes a plain `remove_dir_all` fail with `EACCES`. The loop's cleanups then failed on every
/// tick and the item's slot stayed taken. So a first plain removal is tried, and only when it is
/// refused is each directory under `path` made `0o700` and the removal made again. The owner's
/// word, 2026-11-15 17:39:14 (chat message 1571686049867112519): "Removals should be possible,
/// which seems like a small change."
///
/// **The walk cannot be steered out of `path`.** A command of the builder may still be running
/// while its folder is removed, and could swap a directory for a link between a check and a
/// `chmod` by path (the round-2 review made that happen 2 times in 2000). So no step names a
/// directory by path twice: each is opened once, `openat` with `O_NOFOLLOW` (a link is refused, never
/// followed) and `O_PATH`, and everything after (the `chmod`, the listing, the opening of its
/// children) goes through that open descriptor, which holds the inode that was opened whatever its
/// name becomes. The mode is a fixed `0o700`, never one the builder chose. The last removal
/// (`remove_dir_all`) does not follow links either.
pub(crate) fn remove_all(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(path) {
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {}
        done => return done,
    }
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::io::{AsRawFd, OwnedFd};
    let Ok(root) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return std::fs::remove_dir_all(path);
    };
    let mut stack: Vec<(Option<Arc<OwnedFd>>, std::ffi::CString)> = vec![(None, root)];
    while let Some((parent, name)) = stack.pop() {
        let at = parent.as_ref().map_or(libc::AT_FDCWD, |p| p.as_raw_fd());
        let Ok(fd) = open_dir_nofollow(at, &name) else {
            // A link where a directory was, or gone: not ours to chmod.
            continue;
        };
        let proc_path = format!("/proc/self/fd/{}", fd.as_raw_fd());
        let Ok(c_proc) = std::ffi::CString::new(proc_path.as_str()) else {
            continue;
        };
        // SAFETY: a plain syscall on a valid C string; the name is this process's own descriptor
        // for the directory just opened, so it reaches that inode and no other.
        if unsafe { libc::chmod(c_proc.as_ptr(), 0o700) } != 0 {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&proc_path) else {
            continue;
        };
        let fd = Arc::new(fd);
        for e in entries.flatten() {
            // The listing's own `d_type`: a link reports as a link, whatever it points at.
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                if let Ok(n) = std::ffi::CString::new(e.file_name().as_bytes()) {
                    stack.push((Some(fd.clone()), n));
                }
            }
        }
    }
    std::fs::remove_dir_all(path)
}

/// `name` under `dirfd` (or from the working directory, for an absolute name), opened as a
/// directory without following a link at its last component, and without needing to read or search
/// it (`O_PATH`): a link, a file or nothing there is an error.
pub(crate) fn open_dir_nofollow(
    dirfd: std::os::unix::io::RawFd,
    name: &std::ffi::CStr,
) -> std::io::Result<std::os::unix::io::OwnedFd> {
    use std::os::unix::io::FromRawFd;
    let flags = libc::O_PATH | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    // SAFETY: a plain syscall on a valid C string.
    let fd = unsafe { libc::openat(dirfd, name.as_ptr(), flags) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: `fd` is a descriptor this call just opened and nothing else owns.
    Ok(unsafe { std::os::unix::io::OwnedFd::from_raw_fd(fd) })
}

/// Remove the tree and its build tree; the branch stays in the repo.
pub fn close(p: &Place, tree: &Tree) -> Result<()> {
    close_with(p, tree, true, true)
}

/// Close a tree at a path an open has claimed and is still under way at (`join::git::detached`): the tree a previous
/// start left that the open is replacing, or the tree the open just made whose mark could not be rewritten. As
/// [`close`] does, except that the claim on the path stays: it is the open's, and the open alone ends it (issue 41,
/// rounds 4 and 5).
pub(crate) fn close_holding_claim(p: &Place, tree: &Tree) -> Result<()> {
    close_with(p, tree, true, false)
}

/// Remove the tree alone, leaving its build tree where it is: what an
/// install's tree needs (`join::install`), whose L0 half still reads
/// `release/` out of the build tree after the tree itself is gone.
pub fn close_keeping_target(p: &Place, tree: &Tree) -> Result<()> {
    close_with(p, tree, false, true)
}

fn close_with(p: &Place, tree: &Tree, target_too: bool, end_claim: bool) -> Result<()> {
    close_with_hook(p, tree, target_too, end_claim, || {})
}

fn close_with_hook(
    p: &Place,
    tree: &Tree,
    target_too: bool,
    end_claim: bool,
    after_check: impl FnOnce(),
) -> Result<()> {
    let _closing = super::tree_lease::Closing::take(&[&tree.dir, &tree.target])?;
    after_check();
    let _one = REPO
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let d = tree.dir.to_string_lossy().to_string();
    let link = tree.dir.join("target");
    if std::fs::symlink_metadata(&link).is_ok_and(|m| m.file_type().is_symlink()) {
        let _ = std::fs::remove_file(&link);
    }
    p.git_ok(&p.repo, &["worktree", "remove", "--force", &d])?;
    let _ = p.git(&p.repo, &["worktree", "prune"]);
    // The loop's mark of a tree it opened (`join::guard`), gone with the tree, and this daemon no longer has it
    // open; an item's tree has neither.
    let _ = std::fs::remove_file(p.opened().join(&tree.slug));
    if end_claim {
        super::join::guard::closed_here(&tree.dir);
    }
    if target_too && tree.target.starts_with(p.targets()) && tree.target.exists() {
        remove_all(&tree.target)?;
    }
    // The builder's own build folder goes with its tree, whichever way the tree is closed.
    super::builder_dir::remove(&p.state, &tree.slug)?;
    Ok(())
}

/// How many commits `branch` holds beyond `origin/main`, the base a tree is
/// cut from.
pub fn commits_beyond_base(p: &Place, branch: &str) -> Result<u64> {
    let range = format!("origin/main..refs/heads/{branch}");
    let n = p.git_ok(&p.repo, &["rev-list", "--count", &range])?;
    n.trim()
        .parse()
        .with_context(|| format!("git counted {n:?} commits"))
}

/// Delete a `self/*` branch that holds nothing of its own (the caller has
/// counted); never another.
pub fn delete_branch(p: &Place, branch: &str) -> Result<()> {
    if !is_self_branch(branch) {
        bail!("{branch} is no self branch");
    }
    p.git_ok(&p.repo, &["branch", "-D", branch]).map(|_| ())
}

/// The `self/*` branches the repo holds, with their heads, newest name first.
pub fn branches(p: &Place) -> Result<Vec<(String, String)>> {
    let out = p.git_ok(
        &p.repo,
        &[
            "for-each-ref",
            "--format=%(refname:short) %(objectname)",
            "refs/heads/self/",
        ],
    )?;
    let mut v: Vec<(String, String)> = out
        .lines()
        .filter_map(|l| l.split_once(' '))
        .map(|(b, h)| (b.to_string(), h.to_string()))
        .collect();
    v.sort_by(|a, b| b.0.cmp(&a.0));
    Ok(v)
}

#[cfg(test)]
mod closing_tests {
    #[test]
    fn a_close_claim_refuses_a_later_gate_lease() {
        let f = crate::rsi::tests_tree::fixture();
        let t = super::open(&f.place, "close-claim", 1_792_000_000_000).unwrap();
        super::close_with_hook(&f.place, &t, true, true, || {
            let _lease = crate::rsi::tree_lease::Lease::take(&[&t.dir, &t.target]);
            assert!(
                crate::rsi::tree_lease::held(&[&t.dir, &t.target]).is_none(),
                "a gate must not be admitted after the closer passed its check"
            );
        })
        .unwrap();
        assert!(!t.dir.exists());
    }
}
