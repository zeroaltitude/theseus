//! The branch builder (theseus-pw1q.8; seams S1, S4, S6): the tool
//! `self.propose_change { item, issue, why }`, which Theseus calls in a
//! session whose principal is `"self"` to change its own source on a branch
//! nobody else uses (and in one where the owner asked for the change: [`super::owner_work`]), and `self.branches`, the list of what it built.
//!
//! The tool is registered only while `[self] mode = "act"`; with the mode
//! off there is no tool. It runs in a `"self"`-principal session, or for the
//! owner's own ask (any other is refused, and nothing is written), and asks [`super::gate`]
//! before it starts and between its phases. Two calls make one attempt:
//!
//! 1. The first call for an item opens its tree ([`super::tree::open`]) and
//!    hands it over: the result names the tree, whose directory joins the
//!    workspace roots while `[self]` builds (`toolrun/guarded.rs`), so the
//!    existing file tools edit it by absolute path.
//! 2. The next call commits what the tree holds (the item's id in the
//!    subject), runs main's gate on it through the door, on the machine, bare
//!    and watched (issues 96 and 99: `super::launch`), writes the frozen
//!    report at `<state>/self/reports/<branch with / as ->.md` (what, why,
//!    the numbers, the verdict, the cost; it ends `<!-- REPORT COMPLETE -->`
//!    and is never written again), and closes the tree of a green branch.
//!    The branch stays in `[self] repo`: nothing pushes it (issue 53); the
//!    join reads it there, and only the join publishes, on the owner's yes.
//!    A red one keeps its tree for another attempt, on a new branch.
//!
//! Every attempt ends with one `self.branch.built` row, red or green, and a
//! halt between phases ends it there, its row naming the phase it stopped
//! before. Nothing here holds a branch for what it touches (issue 111): its
//! gate judges no keel range, and the join names every protected thing on the
//! owner's one card. It never merges: self-join does, after an independent
//! review, unless the model that hands the change in decides against one
//! ([`super::review_choice`]).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

use serde::Deserialize;
use serde_json::{json, Value};
use theseus_protocol::rsi::{SelfBranch, SelfBranchesParams, SelfBranchesResult};
use theseus_tools::{Backend, Plan, Retry, Tool, ToolClass, ToolCtx};

use super::rerun;
use super::review_choice::{self, Choice};
use super::tree::{self, GateRun, Place, Tree, Verdict};
use super::what_why::{self, Lines};
use super::Gate;
use crate::fact::rsi_pr::SelfBranchBuilt;
use crate::rpc::Core;
use crate::toolrun::TurnCtx;

pub const PROPOSE: &str = "self.propose_change";
pub const NAMES: [&str; 1] = [PROPOSE];
/// The principal a self step's session runs as (seam S1).
pub const PRINCIPAL: &str = "self";
/// What a call cut by a restart answers when it runs again: the attempt
/// may have run, so nothing is done twice.
pub const INTERRUPTED: &str = "A restart cut this self step short, so it may have run part of \
     the way: call self.propose_change again with the item to see where its tree stands.";
/// How a frozen report ends.
pub const COMPLETE: &str = "<!-- REPORT COMPLETE -->";
/// The time a self build's call gets for its phases other than the gate: the commit, a fixer's turn and the
/// second gate's start after a red, the report (issue 108; the ledger's 30 days to 2026-12-12: a median of about
/// 21 minutes a call, at most about 99).
pub const DEADLINE_MARGIN: std::time::Duration = std::time::Duration::from_secs(3600);
/// `self.propose_change`'s deadline: [`tree::GATE_SILENCE`], [`DEADLINE_MARGIN`], and a wait for its turns to compile.
pub const DEADLINE: std::time::Duration = tree::GATE_SILENCE
    .saturating_add(DEADLINE_MARGIN)
    .saturating_add(super::turns::LONGEST);

/// What the tool reaches the core through, attached once the core is built,
/// and where the self trees live.
#[derive(Default)]
pub struct Board {
    pub(super) core: OnceLock<Weak<Core>>,
    pub(super) state: PathBuf,
    /// The root task of a self session's tree, once found (`own_tree`).
    pub(super) roots: Mutex<std::collections::HashMap<String, String>>,
    /// The scratch of each review that is running, by its session (`own_removals`).
    pub(super) reviews: Mutex<std::collections::HashMap<String, PathBuf>>,
    /// The tests each running review must answer for, as its form names them, and whether it must for the card's two
    /// lines (`verdict_form`).
    pub(super) owed: Mutex<std::collections::HashMap<String, (Vec<String>, bool)>>,
    /// Added to every git call and the gate's (a test's hermetic git).
    env: Mutex<Vec<(std::ffi::OsString, std::ffi::OsString)>>,
    /// A test's fixer and main (`fixing`); none in a daemon, which uses its own.
    fix: Mutex<Option<fixing::GateSeams>>,
    /// Each session's role, once read (`super::roles`): none for a session the loop did not open
    /// for one job.
    roles: Mutex<std::collections::HashMap<String, Option<super::roles::Role>>>,
    /// The branches whose fix runs now in this process: a fix row with no end is cut short only
    /// when its branch is not here (`fixing::resumed`).
    live_fixes: Mutex<std::collections::HashSet<String>>,
    /// A test's switch (`set_role_ceilings_off`); never set in a daemon.
    role_ceilings_off: std::sync::atomic::AtomicBool,
    /// A test's switch (`set_index_unread`): the fix rows read as a ledger index still being
    /// built reads; never set in a daemon.
    index_unread: std::sync::atomic::AtomicBool,
    /// A test's switch (`set_resets_fail`): how many resets of a self tree after a fix fail;
    /// never set in a daemon.
    resets_fail: std::sync::atomic::AtomicUsize,
    /// A test's place runs its stand-in gate as a plain child unless it asks for the daemon's
    /// launcher (`set_launched`); a daemon's never does (`Place::launcher`).
    #[cfg(test)]
    launched: std::sync::atomic::AtomicBool,
    /// A test's switch (`set_prechecked`): its places' branches are checked before the gate.
    #[cfg(test)]
    prechecked: std::sync::atomic::AtomicBool,
    /// The lock on the self loop's trees, once this daemon holds it (issue 41, `trees_lock`): taken at the first
    /// place asked for, and asked again while another daemon holds it.
    trees_owner: Mutex<Option<super::trees_lock::TreesOwner>>,
    /// Whether this daemon has said, once, that another holds the trees.
    trees_told: std::sync::atomic::AtomicBool,
    /// The watch over the loop's runs (issue 99): each run's row, and the owner told at once of
    /// what he approves.
    pub(crate) watch: Arc<super::watch::Watch>,
    /// Who compiles on this machine, and who waits to (issue 171).
    pub(crate) turns: Arc<super::turns::Turns>,
}

impl Board {
    pub fn new(state: PathBuf) -> Self {
        Self {
            state,
            ..Self::default()
        }
    }

    /// The core, once attached (theseus-cudar: what a card and the
    /// evidence tool read the record through).
    pub(crate) fn core(&self) -> Option<Arc<Core>> {
        self.core.get().and_then(Weak::upgrade)
    }

    /// The state dir the self trees, reports and gates live under.
    pub(crate) fn state_dir(&self) -> &Path {
        &self.state
    }

    /// Record `role` for `session` (`super::roles`) in the store and in memory, after its session opened: a test's
    /// way. The loop's own producers write a role in the frame that opens its session.
    #[cfg(test)]
    pub(crate) fn set_role(&self, session: &str, role: super::roles::Role) -> anyhow::Result<()> {
        if let Some(core) = self.core() {
            core.store.append(&[role.record(session)?])?;
        }
        self.remember_role(session, role);
        Ok(())
    }

    /// Keep `role` as `session`'s in memory, over anything kept: its record is already in the store (written in
    /// the frame that opened the session, or by [`Self::set_role`]).
    pub(crate) fn remember_role(&self, session: &str, role: super::roles::Role) {
        self.roles
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(session.to_string(), Some(role));
    }

    /// `session`'s role as [`Self::role_in`] reads it, a role that cannot be read as none: for tests.
    #[cfg(test)]
    pub(crate) fn role(&self, session: &str) -> Option<super::roles::Role> {
        let core = self.core()?;
        self.role_in(&core.store, session).ok().flatten()
    }

    /// `session`'s role, the one reader of it (its scope, its tools, the builder's verb and the review):
    /// what memory holds, else its own record in `store`, else, for a fork with no record of its own (one
    /// made before forks were given one), its source's, through every fork between; none when there is
    /// none, kept once read. An error, kept nowhere, when a record or a fork's origin cannot be read: a
    /// failed read is never "no role", and a builder's role is never inferred from none.
    pub(crate) fn role_in(
        &self,
        store: &crate::store::Store,
        session: &str,
    ) -> anyhow::Result<Option<super::roles::Role>> {
        if let Some(r) = self
            .roles
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(session)
        {
            return Ok(*r);
        }
        let read = super::roles::effective(store, session)?;
        #[cfg(test)]
        tests_role_race::between();
        // What is kept stays small: the sessions with no role are forgotten past a bound (each is
        // read again from the store if it asks again).
        let mut kept = self.roles.lock().unwrap_or_else(PoisonError::into_inner);
        if kept.len() >= ROLES_KEPT {
            kept.retain(|_, r| r.is_some());
        }
        // A role kept while this read was out (`set_role`, `remember_role`) is newer than it: it stays, and is
        // the answer.
        Ok(*kept.entry(session.to_string()).or_insert(read))
    }

    /// `branch`'s fix runs now in this process, until what this returns is dropped.
    pub(crate) fn live_fix(&self, branch: &str) -> LiveFix<'_> {
        self.live_fixes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(branch.to_string());
        LiveFix(self, branch.to_string())
    }

    /// Whether `branch`'s fix runs now in this process.
    pub(crate) fn fix_is_live(&self, branch: &str) -> bool {
        self.live_fixes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(branch)
    }

    /// A test's switch: a role's session is offered what any self session is, so that
    /// `self.propose_change`'s own refusal is shown to hold without the role's ceiling.
    #[cfg(test)]
    pub(crate) fn set_role_ceilings_off(&self) {
        self.role_ceilings_off
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// Whether a role's session has its role's ceiling (always, but in a test that switched it off).
    pub(crate) fn role_ceilings(&self) -> bool {
        !self
            .role_ceilings_off
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// A test's switch: the fix rows read as unreadable, as while the ledger's index is built.
    #[cfg(test)]
    pub(crate) fn set_index_unread(&self) {
        self.index_unread
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// A test's switch: the next `n` resets of a tree after a fix that did not hold fail.
    #[cfg(test)]
    pub(crate) fn set_resets_fail(&self, n: usize) {
        self.resets_fail
            .store(n, std::sync::atomic::Ordering::Relaxed);
    }

    /// Whether this reset fails (a test's switch; never in a daemon): one of the `n` is used.
    pub(crate) fn reset_fails(&self) -> bool {
        use std::sync::atomic::Ordering::Relaxed;
        self.resets_fail
            .fetch_update(Relaxed, Relaxed, |n| n.checked_sub(1))
            .is_ok()
    }

    /// Whether the fix rows are read as unreadable (a test's switch; never in a daemon).
    pub(crate) fn index_unread(&self) -> bool {
        self.index_unread.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// How many sessions' roles this process keeps.
    #[cfg(test)]
    pub(crate) fn roles_kept(&self) -> usize {
        self.roles
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    /// What this process remembers of the roles, gone: as after a restart.
    #[cfg(test)]
    pub(crate) fn forget_roles(&self) {
        self.roles
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    pub fn attach(&self, core: &Arc<Core>) {
        let _ = self.core.set(Arc::downgrade(core));
        self.watch.attach(core);
    }

    #[cfg(test)]
    pub fn set_env(&self, env: Vec<(std::ffi::OsString, std::ffi::OsString)>) {
        *self.env.lock().unwrap_or_else(PoisonError::into_inner) = env;
    }

    /// Whether a place's branch is checked before its gate (`precheck`): a daemon's place, which
    /// launches; in a test, only where the test asks (`set_prechecked`).
    pub(super) fn precheck_on(&self, place: &Place) -> bool {
        #[cfg(test)]
        let on = self.prechecked.load(std::sync::atomic::Ordering::Relaxed);
        #[cfg(not(test))]
        let on = place.launcher.is_some() && self.core.get().is_some();
        let _ = place;
        on
    }

    #[cfg(test)]
    pub fn set_prechecked(&self) {
        self.prechecked
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    #[cfg(test)]
    pub fn set_launched(&self) {
        self.launched
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// The launcher of a self build: on the machine, bare, its runs watched by the board's watch
    /// (issue 99). A test's place has none unless it asks.
    fn launcher(&self) -> Option<super::launch::Launcher> {
        #[cfg(test)]
        if !self.launched.load(std::sync::atomic::Ordering::Relaxed) {
            return None;
        }
        // Only an attached board's places launch (a daemon's).
        self.core.get()?.upgrade()?;
        let launcher = super::launch::Launcher::new().watched(self.watch.clone());
        Some(launcher.in_turn(self.turns.clone()))
    }

    pub(crate) fn place(&self, repo: &str) -> Place {
        Place {
            repo: crate::config::expand(repo),
            state: self.state.clone(),
            env: self
                .env
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone(),
            launcher: self.launcher(),
            notify: self.notify(),
            stop: None,
            owner: self.trees_owner(),
        }
    }

    /// The lock on the trees, taken now if this daemon does not hold it yet; none while another daemon holds it
    /// (said once: this daemon then opens no phase tree and sweeps none).
    fn trees_owner(&self) -> Option<super::trees_lock::TreesOwner> {
        let mut held = self
            .trees_owner
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if held.is_none() {
            match super::trees_lock::take(&self.state.join("self")) {
                Ok(o) => *held = Some(o),
                Err(why) => {
                    if !self
                        .trees_told
                        .swap(true, std::sync::atomic::Ordering::Relaxed)
                    {
                        tracing::warn!(%why, "self: {why}: this daemon opens no phase tree and sweeps none");
                    }
                }
            }
        }
        held.clone()
    }

    /// The gate's inform notices go to the operator's DM through the core's
    /// outbox, quietly (a badge and the digest, never a ping); the halt's
    /// notice alone is its own kind, which pings (theseus-6s7ll).
    fn notify(&self) -> Option<tree::Notify> {
        let core = self.core.get()?.clone();
        let stage = move |halt: bool, text: String| {
            let Some(core) = core.upgrade() else { return };
            let sent = (|| -> anyhow::Result<()> {
                let (post, frame) = core
                    .outbox
                    .stage_to_operator(None, notice_body(halt, text))?;
                core.store.append(&frame)?;
                core.outbox.posted(&post);
                Ok(())
            })();
            if let Err(e) = sent {
                tracing::warn!(error = %format!("{e:#}"), "self build: the notice was not posted");
            }
        };
        let halt = stage.clone();
        Some(
            tree::Notify::new(move |text| stage(false, text))
                .with_halt(move |text| halt(true, text)),
        )
    }
}

/// The body of a self build's notice: quiet and an announcement (the loop's own news, asking
/// nothing; issue 100), or for the halt a `self_halt` post that pings in the DM.
pub(super) fn notice_body(halt: bool, text: String) -> serde_json::Value {
    match halt {
        true => json!({"kind": "self_halt", "text": text}),
        false => json!({"kind": "notice", "text": text, "quiet": true,
                        crate::outbox::ANNOUNCE_KEY: true}),
    }
}

/// How many sessions' roles `Board::role` keeps before it forgets those with none.
const ROLES_KEPT: usize = 4_096;

/// A fix that runs now (`Board::live_fix`): its branch is no longer live once this is dropped.
pub(crate) struct LiveFix<'a>(&'a Board, String);

impl Drop for LiveFix<'_> {
    fn drop(&mut self) {
        self.0
            .live_fixes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.1);
    }
}

/// Where the self trees live, which join the workspace roots while
/// `[self] mode = "act"` and a repo is set: what the file tools edit.
pub fn trees_root(cfg: &crate::Config, state: &Path) -> Option<PathBuf> {
    let s = &cfg.self_improve;
    (s.mode == theseus_protocol::rsi::SelfMode::Act && s.repo.is_some())
        .then(|| state.join("self").join("trees"))
}

/// Register `self.propose_change`, only while `[self] mode = "act"`.
pub fn register(cfg: &crate::Config, r: &mut theseus_tools::Registry) {
    if cfg.self_improve.mode == theseus_protocol::rsi::SelfMode::Act {
        r.register(Arc::new(ProposeChange));
    }
}

/// `self.propose_change`.
pub struct ProposeChange;

impl Tool for ProposeChange {
    fn name(&self) -> &str {
        PROPOSE
    }

    fn description(&self) -> &str {
        "Change Theseus's own source on a branch of its own. The first call for an item opens a \
         git worktree off origin/main, outside every other tree, and names its directory: edit \
         it there with the file tools, by absolute path. The next call for the item commits what \
         the tree holds, runs main's gate on it, writes a frozen report, and keeps the branch on \
         this machine (nothing is pushed before the owner's yes at the join); a red gate keeps \
         the tree for another attempt. The \
         gate's verdict is the result, never this call's words. What the change touches is \
         named on the owner's one card at the join, never held here. Nothing here merges. The \
         kill switch stops it between phases. Outside the self loop, it is for a change the owner asked for, in his own \
         private conversation or a task it started: build and commit in a worktree of your own, then one call with \
         `commit` (and, in a conversation, `asked`) does the rest, and every new try is a new commit and call."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "item": {"type": "string", "description": "The backlog item's id: the tree's name, and in every commit's subject."},
                "issue": {"type": "string", "description": "The issue it answers."},
                "why": {"type": "string", "description": "What the change does and why, in a sentence or two: the commit's subject and the report's why."},
                "what_changes": {"type": "string", "description": "With the call that builds: the first line of the owner's card. What changes for the owner, in one or two plain sentences (240 characters at most), with no path, id or name from the code. A second model checks that it is true of the diff."},
                "why_it_matters": {"type": "string", "description": "With `what_changes`: the second line of his card. The impact the change will have for him, in the same plain words and length."},
                "review": review_choice::schema(),
                "commit": {"type": "string", "description": "Outside the self loop: the commit or branch of the self repository that holds the change. `item` is then a task's id: this task's own, the owner's, or a backlog item's."},
                "asked": {"type": "string", "description": "In a conversation: the owner's own message there that asks for this change, quoted exactly."}
            },
            "required": ["item", "issue", "why"],
            "additionalProperties": false
        })
    }

    fn class(&self) -> ToolClass {
        ToolClass::Run
    }

    fn backend(&self) -> Backend {
        Backend::Harness
    }

    fn retry(&self) -> Retry {
        Retry::NonRepeatable
    }

    /// When the heartbeat may call a self build overdue (issue 108): its gate is stopped after
    /// [`tree::GATE_SILENCE`] with no output, and the rest of its phases get [`DEADLINE_MARGIN`]. It only stamps the
    /// action, so a build that is still working is not marked `overdue_no_evidence` at the in-process default of
    /// 120 s; a harness call is never cut short by it. It is a threshold, not a hard bound: a gate that keeps
    /// printing may run longer, and is then marked unknown and settled by its late completion, as before. A call
    /// that never returns is still marked unknown once this passes; one cut by the daemon's death is marked at the
    /// first tick after the restart (`aws::hands::overdue::Evidence::in_process`), whatever its deadline.
    fn deadline(&self) -> Option<std::time::Duration> {
        Some(DEADLINE)
    }

    fn plan(&self, input: &Value, _ctx: &ToolCtx) -> Result<Plan, String> {
        let i = input_of(input)?;
        Ok(Plan {
            summary: format!("self branch for {} ({})", i.item, i.issue),
            ..Default::default()
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    item: String,
    issue: String,
    why: String,
    #[serde(default)]
    commit: Option<String>,
    #[serde(default)]
    asked: Option<String>,
    #[serde(default)]
    what_changes: Option<String>,
    #[serde(default)]
    why_it_matters: Option<String>,
    /// Whether a second model reads the change; left out, one does.
    #[serde(default)]
    review: Option<review_choice::Given>,
}

impl Input {
    /// The two lines the owner's card opens with (`what_why`), if they were given.
    fn lines(&self) -> Result<Option<Lines>, String> {
        Lines::read(self.what_changes.as_deref(), self.why_it_matters.as_deref())
    }
}

#[cfg(test)]
#[path = "tests_pr/gated.rs"]
mod tests_gated;
#[cfg(test)]
#[path = "tests_pr/legacy_fork.rs"]
mod tests_legacy_fork;

/// A seam between a role's read and its keeping, for a test that puts a write there.
#[cfg(test)]
pub(crate) mod tests_role_race {
    use std::cell::RefCell;

    thread_local! {
        static BETWEEN: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
    }

    /// Run what was set, once, between the read and the keeping.
    pub(crate) fn between() {
        if let Some(f) = BETWEEN.with(|b| b.borrow_mut().take()) {
            f();
        }
    }

    /// What the next read on this thread runs between its read and its keeping.
    pub(crate) fn set(f: impl FnOnce() + 'static) {
        BETWEEN.with(|b| *b.borrow_mut() = Some(Box::new(f)));
    }
}

#[path = "pr_fix.rs"]
mod fixing;
pub use fixing::GateSeams;

fn input_of(v: &Value) -> Result<Input, String> {
    let i: Input = serde_json::from_value(v.clone()).map_err(|e| format!("invalid input: {e}"))?;
    if i.item.trim().is_empty() || i.why.trim().is_empty() {
        return Err("item and why must not be empty".into());
    }
    i.lines().map_err(|e| format!("Not run: {e}."))?;
    if let Some(r) = &i.review {
        r.check().map_err(|e| format!("Not run: {e}."))?;
    }
    Ok(i)
}

/// The phases, as a stopped row names the one it stopped before.
const COMMIT: &str = "commit";
const GATE: &str = "gate";
const PUSH: &str = "push";

/// One attempt's state, as its row and report say it.
struct Attempt<'a> {
    i: &'a Input,
    tree: Tree,
    head: Option<String>,
    gate: Option<GateRun>,
    report: Option<String>,
    pushed: Option<String>,
    stopped_at: Option<&'static str>,
    verdict: &'static str,
    diff: (u64, u64, u64),
    /// The suite's failures that were run once more and passed (`rerun`).
    reran: Vec<String>,
    /// The suite's failures that fail the same way on the unmodified base (`base_red`), when the gate's red was read
    /// against it.
    base: Option<super::base_red::Split>,
    /// A fix at the gate, when one was tried (issue 36, `fixing`).
    fix: Option<fixing::Note>,
    /// Why the daemon's git would not run in the tree (`tree_git`), when that stopped it.
    refused: Option<String>,
    /// The owner's word for it, when it is built outside the loop (`owner_work`).
    asked: Option<super::owner_work::Asked>,
    /// What its card and its report open with, scrubbed; none from a caller that gave none.
    lines: Option<Lines>,
    /// What was handed in, when it is not this attempt's own commit (`owner_work`).
    handed: Option<String>,
    /// Whether a second model is to read it, once the model has said (`review_choice`).
    choice: Option<Choice>,
}

impl Attempt<'_> {
    /// Whether it goes to the owner's card with no second model's reading. A fixer's commit since the choice ends it.
    fn unread(&self) -> bool {
        let skips = |c: &Choice| self.head.as_deref().is_some_and(|h| c.skips(h, &[]));
        self.choice.as_ref().is_some_and(skips)
    }

    /// Where a green branch is, and who reads it next.
    fn waits_here(&self) -> String {
        format!(
            "The branch stays on this machine: nothing of it is pushed until the owner reads it and says yes at the \
             join. {}",
            self.who_reads()
        )
    }

    /// Who reads it next, in words for the model that handed it in.
    fn who_reads(&self) -> &'static str {
        let none = |c: &Choice| c.decision == review_choice::Decision::NoReview;
        match (self.unread(), self.choice.as_ref().is_some_and(none)) {
            (true, _) => "No second model will read it, as you decided, and the owner's card says so with your reason. ",
            (_, true) => "You decided for no review, but a fixer changed it since, so a second model reads it first. ",
            _ => "A second model reads it first. ",
        }
    }

    /// Where the change is worked on after an attempt that did not end green.
    fn next(&self) -> &'static str {
        match self.asked {
            Some(_) => "This attempt's tree is closed: fix it in your own worktree, commit, and call again.",
            None => "The tree stays open for another attempt.",
        }
    }
}

/// Run `self.propose_change` for the call of `tc`. An error is the result
/// the model reads.
pub async fn propose(
    board: &Board,
    tc: &TurnCtx<'_>,
    input: &Value,
    correlation_id: &str,
) -> Result<(String, Value), String> {
    // A session the loop opened as a fixer, an approver or a reviewer builds nothing, whatever it
    // was offered (issue 36, round 2: `super::roles`).
    let i = fixing::builder_input(board, tc.session_id, input)?;
    let core = board
        .core
        .get()
        .and_then(Weak::upgrade)
        .ok_or("the core is not attached")?;
    let principal = crate::task_graph::principal_of(tc.kernel, tc.execution_id);
    if principal != PRINCIPAL {
        return for_owner(&core, board, tc, &i, correlation_id).await;
    }
    if i.commit.is_some() || i.asked.is_some() {
        return Err("Not run: `commit` and `asked` are for a change the owner asked for, outside the self loop.".into());
    }
    // An item whose tries ran out builds no more until the owner's retry (issue 6).
    if let Ok(Some(t)) = crate::task_graph::get(&core.store, &i.item) {
        if super::backlog::attempts::capped(&t) {
            return Err(format!(
                "Not run: {} has used all its tries, so Theseus stopped building it. It waits \
                 for the owner's `{}`.",
                i.item,
                theseus_protocol::rsi::retry_command(&i.item)
            ));
        }
    }
    // Off: no tool at all; halted, before a tree is open: nothing begins.
    let halted_now = stopped(&core);
    let Some(repo) = core.cfg.self_improve.repo.clone() else {
        return Err("Not run: [self] repo is unset, so there are no self branches.".into());
    };
    // A self build's code (its gate, its tests, its build) runs on the machine under the self
    // build's mask, which covers the sealed sets with the rest of the floor, so it builds whether
    // or not one is set (issue 96: nothing asks first whether L1 can run; a mask that cannot be
    // made is a build that does not start, and says why).
    let mut place = board.place(&repo);
    place.stop = Some(stop_of_call(&core, tc.execution_id, correlation_id));
    let (p, item) = (place.clone(), i.item.clone());
    let found = blocking(move || Ok(tree::find(&p, &item))).await?;
    let Some(t) = found else {
        if let Some(why) = halted_now {
            return Err(format!("Not run: {why}."));
        }
        let (p, item) = (place.clone(), i.item.clone());
        let now = theseus_protocol::now_unix_ms();
        let t = blocking(move || tree::open(&p, &item, now)).await?;
        return Ok((
            format!(
                "Tree open for {} at {} on branch {}, off origin/main, with its own build tree. \
                 Edit it there with the file tools, by absolute path; then call {PROPOSE} \
                 again with item {:?} to commit, gate, report and push, and with `what_changes` and \
                 `why_it_matters`, the two plain lines the owner's card opens with.",
                i.item,
                t.dir.display(),
                t.branch,
                i.item
            ),
            json!({"tree": t.dir, "branch": t.branch, "target": t.target, "phase": "open"}),
        ));
    };
    // A branch that has its report is done: another attempt is a new branch; one whose fix a
    // restart cut short is put back to before the fix first (issue 36, round 2).
    let (t, cut) = fixing::prepared(&core, board, &place, t, i.item.trim()).await?;
    let mut a = Attempt {
        i: &i,
        tree: t,
        head: None,
        gate: None,
        report: None,
        pushed: None,
        stopped_at: None,
        verdict: "halted",
        diff: (0, 0, 0),
        reran: vec![],
        base: None,
        fix: cut,
        refused: None,
        asked: None,
        lines: scrubbed_lines(&core, &i)?,
        handed: None,
        choice: None,
    };
    run(&core, board, &place, tc, &mut a).await
}

/// What the card and the report of the change open with, with no secret in it.
fn scrubbed_lines(core: &Core, i: &Input) -> Result<Option<Lines>, String> {
    let lines = i.lines()?;
    Ok(lines.map(|l| l.scrubbed(&core.tools.scrubber)))
}

/// The attempt, and its one row.
async fn run(
    core: &Arc<Core>,
    board: &Board,
    place: &Place,
    tc: &TurnCtx<'_>,
    a: &mut Attempt<'_>,
) -> Result<(String, Value), String> {
    let said = attempt(core, board, place, tc, a).await;
    super::infra::watch(
        core,
        place,
        &a.tree.branch,
        super::infra::of_attempt(a.verdict, a.gate.as_ref()),
        a.gate.as_ref().and_then(|g| g.exit),
    );
    built(tc, a);
    said
}

/// A change the owner asked for (`super::owner_work`): one call brings the session's commit onto fresh main in a tree
/// of the loop's and makes the attempt a self build makes. The tree is closed however it ends, so it holds no build slot.
async fn for_owner(
    core: &Arc<Core>,
    board: &Board,
    tc: &TurnCtx<'_>,
    i: &Input,
    correlation_id: &str,
) -> Result<(String, Value), String> {
    use super::owner_work;
    let asked = owner_work::may(tc, i.asked.as_deref())?;
    let Some(from) = i.commit.clone() else {
        return Err("Not run: `commit` must name the commit that holds the change: build it in a worktree of your own, \
             off origin/main, and commit there."
            .into());
    };
    if let Some(why) = stopped(core) {
        return Err(format!("Not run: {why}."));
    }
    let Some(repo) = core.cfg.self_improve.repo.clone() else {
        return Err("Not run: [self] repo is unset, so there are no self branches.".into());
    };
    let mut place = board.place(&repo);
    place.stop = Some(stop_of_call(core, tc.execution_id, correlation_id));
    let p = place.clone();
    let head = blocking(move || owner_work::commit_of(&p, &from))
        .await
        .map_err(|e| format!("Not run: {e}"))?;
    let item = i.item.trim().to_string();
    let _one = owner_work::Attempting::at(&item)?;
    owner_work::take(core, tc.session_id, &item, &asked)?;
    let (p, now) = (place.clone(), theseus_protocol::now_unix_ms());
    let from = head.clone();
    let tree = blocking(move || owner_work::tree_of(&p, &item, &from, now))
        .await
        .map_err(|e| format!("Not run: {e}"))?;
    let mut a = Attempt {
        i,
        tree,
        head: None,
        gate: None,
        report: None,
        pushed: None,
        stopped_at: None,
        verdict: "halted",
        diff: (0, 0, 0),
        reran: vec![],
        base: None,
        fix: None,
        refused: None,
        asked: Some(asked),
        lines: scrubbed_lines(core, i)?,
        handed: Some(head),
        choice: None,
    };
    let said = run(core, board, &place, tc, &mut a).await;
    // A green attempt closed it already.
    let (p, t) = (place, a.tree);
    let closed = blocking(move || match t.dir.exists() {
        true => tree::close(&p, &t),
        false => Ok(()),
    })
    .await;
    if let Err(e) = closed {
        tracing::warn!(error = %e, "self.propose_change: the tree of an owner's change was not closed");
    }
    said
}

/// A tree the daemon's git would not run in (`tree_git`): the attempt stops before its commit,
/// and its row says why. Any other error is returned as it was.
fn refused(a: &mut Attempt<'_>, e: String) -> String {
    if e.contains(super::tree_git::TAMPERED) || e.contains(super::tree_git::NESTED) {
        a.stopped_at = Some(COMMIT);
        a.refused = Some(e.clone());
    }
    e
}

/// Why a self step may not run now; none when it may.
fn stopped(core: &Core) -> Option<String> {
    match super::gate(&core.self_ctx()) {
        Gate::Allowed => None,
        Gate::Off => Some("[self] mode is \"off\"".into()),
        Gate::Halted { why, .. } => Some(format!("self-improvement is halted ({why})")),
    }
}

/// The stop check of a self build's wait for may-build: the kill switch (the
/// same one asked between phases) or a `/stop` of this call's execution.
pub(super) fn stop_of(core: &Arc<Core>, execution_id: &str) -> tree::Stop {
    let (core, exec) = (Arc::downgrade(core), execution_id.to_string());
    tree::Stop::new(move || {
        let core = core.upgrade()?;
        stopped(&core).or_else(|| {
            let e = core.kernel.execution(&exec).ok()??;
            e.stopped.map(|s| format!("stopped by {}", s.by))
        })
    })
}

/// [`stop_of`], and a stop of the call itself: one that goes on behind its turn is stopped by its action alone, since no
/// turn of the execution need run then.
fn stop_of_call(core: &Arc<Core>, execution_id: &str, correlation_id: &str) -> tree::Stop {
    let (of_turn, call) = (stop_of(core, execution_id), correlation_id.to_string());
    let core = Arc::downgrade(core);
    tree::Stop::new(move || {
        of_turn.check().or_else(|| {
            let a = core.upgrade()?.kernel.action(&call).ok()??;
            a.cancel?;
            Some(a.resolution.unwrap_or_else(|| "stopped".into()))
        })
    })
}

/// The attempt's phases after the tree is open: commit, gate, report, push.
async fn attempt(
    core: &Arc<Core>,
    board: &Board,
    place: &Place,
    tc: &TurnCtx<'_>,
    a: &mut Attempt<'_>,
) -> Result<(String, Value), String> {
    // The stop check reaches the wait through one line of wiring in
    // `propose` (`place.stop = Some(stop_of(..))`), and both halves of the
    // mechanism are tested apart from it. This is the seam: the place handed
    // on to `tree::gate` below, and from there to the wait, must carry the
    // check (theseus-rexxp join fix).
    #[cfg(test)]
    assert!(
        place.stop.is_some(),
        "propose hands the gate a place with no stop check: the owner's stop \
         would end no wait"
    );
    if let Some(why) = stopped(core) {
        return halted(a, COMMIT, &why);
    }
    let (p, t, subject) = (place.clone(), a.tree.clone(), subject(a.i));
    // The model's words, with no line that reads as a fix commit's trailer (`fix::neutralised`).
    let body = super::join::fix::neutralised(&format!(
        "{}\n\nIssue: {}\nItem: {}\n\nCo-Authored-By: Theseus (self) <noreply@anthropic.com>",
        a.i.why.trim(),
        a.i.issue.trim(),
        a.i.item.trim()
    ));
    let (head, commits, diff) = blocking(move || committed(&p, &t, &subject, body))
        .await
        .map_err(|e| refused(a, e))?;
    if commits.is_empty() {
        a.verdict = "empty";
        return Err(format!(
            "Nothing to build: the tree at {} holds no change against origin/main. Edit it \
             first.",
            a.tree.dir.display()
        ));
    }
    a.head = head.or_else(|| commits.first().map(|c| c.0.clone()));
    a.diff = diff;
    if let Some(why) = stopped(core) {
        return halted(a, GATE, &why);
    }
    if let Some(back) = prechecked(core, board, place, tc, a).await {
        return back;
    }
    // The check may have waited long for its turn.
    if let Some(why) = place.stop.as_ref().and_then(tree::Stop::check) {
        return halted(a, GATE, &why);
    }
    // The gate, and a red in the change's own work once to a fixer (issue 36).
    let (run, commits) = match fixing::gated(core, board, place, tc, a, commits).await {
        Ok(r) => r,
        Err(out) => return out,
    };
    a.verdict = run.verdict.name();
    a.gate = Some(run.clone());
    a.report = Some(write_report(core, place, tc, a, &commits).map_err(|e| format!("{e:#}"))?);
    told(core, tc, a, &run);
    if let Some(b) = &a.base {
        for row in b.rows(a.i.item.trim(), &a.tree.branch, "gate") {
            tc.record(&row);
        }
    }
    match run.verdict {
        Verdict::Red if run.aborted() => {
            return Ok(said(
                a,
                &format!(
                    "The check kept aborting, so this attempt is red and uses one try. Something \
                     wrote in your tree while its check ran: the tail names what moved. {}",
                    a.next()
                ),
            ))
        }
        // A branch's gate judges no keel range (`tree::KeelRange::Empty`, issue 111): a stop there is its
        // door's (main's gate failed on a tree that changes `gate.sh`), red like any other.
        Verdict::Keel | Verdict::Red => return Ok(said(a, a.next())),
        Verdict::Green => {}
    }
    if let Some(why) = stopped(core) {
        return halted(a, PUSH, &why);
    }
    // The branch is never pushed from here (issue 53): it stays in `[self] repo`, where the join reads it. Main's
    // scrub of what would leave runs where the push was, so the builder hears of a hit now; the join runs it again
    // before it asks the owner.
    let mut after = a.waits_here();
    if core.cfg.self_improve.remote.is_some() {
        let (p, t, b) = (place.clone(), a.tree.clone(), a.tree.branch.clone());
        let scrubber = core.tools.scrubber.clone();
        let cleared =
            blocking(move || Ok(tree::cleared(&p, &t, &b, &|s| scrubber.scrub(s).1))).await?;
        if let Err(e) = cleared {
            a.stopped_at = Some(PUSH);
            after = format!("It may not leave this machine: {e}. ");
        }
    }
    // The item's other sessions are ended before the tree goes; this one is making the call.
    if let Err(e) = core
        .end_item_sessions(a.i.item.trim(), Some(tc.session_id))
        .await
    {
        tracing::warn!(error = %format!("{e:#}"), "self.propose_change: other sessions were not ended");
    }
    let (p, t) = (place.clone(), a.tree.clone());
    let closed = blocking(move || tree::close(&p, &t)).await;
    if closed.is_ok() {
        // What the build made beside its tree (`orig-<slug>`) goes aside with it (issue 89).
        core.set_aside_carried_now(place, a.i.item.trim(), "built a green branch");
    }
    after.push_str(match closed {
        Ok(()) => "The tree and its build tree are closed; the branch stays.",
        Err(_) => "The tree could not be closed.",
    });
    Ok(said(a, &after))
}

/// Whether a second model is to read the change, as the model that hands it in says (`review_choice`). An error is what it
/// has to do first, before a gate is spent; the tree stays as after any other.
async fn chosen(
    core: &Arc<Core>,
    place: &Place,
    tc: &TurnCtx<'_>,
    a: &mut Attempt<'_>,
) -> Result<(), String> {
    let (Some(given), Some(head)) = (a.i.review.clone(), a.head.clone()) else {
        return Ok(());
    };
    let of = review_choice::Made {
        handed: a.handed.clone().unwrap_or_else(|| head.clone()),
        head,
        by: tc.target.map(|t| t.model.clone()).unwrap_or_default(),
        session: tc.session_id.to_string(),
    };
    let (c, p) = (core.clone(), place.clone());
    let taken = blocking(move || Ok(review_choice::take(&c, &p, &given, of))).await?;
    a.choice = Some(taken.map_err(|why| {
        a.verdict = "undecided";
        format!("Not run: {why}\n{}", a.next())
    })?);
    Ok(())
}

/// What sends the change back before its gate: a choice of a review that is not whole (`chosen`), and the gate's cheap reds
/// (fmt, the test build, clippy) sent back to the builder before the gate
/// (build 263: `precheck`), as the attempt's answer; none when the branch goes to its gate, which
/// is unchanged.
async fn prechecked(
    core: &Arc<Core>,
    board: &Board,
    place: &Place,
    tc: &TurnCtx<'_>,
    a: &mut Attempt<'_>,
) -> Option<Result<(String, Value), String>> {
    if let Err(why) = chosen(core, place, tc, a).await {
        return Some(Err(why));
    }
    if !board.precheck_on(place) {
        return None;
    }
    let (item, branch) = (a.i.item.trim(), a.tree.branch.clone());
    let back =
        super::precheck::before_gate(&core.tools, tc, (item, &branch), &a.tree.dir, place).await?;
    a.verdict = "prechecked";
    let meta = json!({"tree": a.tree.dir, "branch": branch, "phase": "prechecked"});
    Some(Ok((back, meta)))
}

/// What the attempt's commit leaves: its head (none when nothing was left to commit), the
/// branch's commits, and its size.
type Committed = (Option<String>, Vec<(String, String)>, (u64, u64, u64));

/// The attempt's commit, formatted first so the gate's formatting phase never fails an attempt.
fn committed(p: &Place, t: &Tree, subject: &str, body: String) -> anyhow::Result<Committed> {
    let body = match super::tree_fmt::format_tree(p, t).line() {
        Some(line) => format!("{body}\n{line}"),
        None => body,
    };
    let head = tree::commit(p, t, subject, &body)?;
    Ok((head, tree::commits(p, t)?, tree::diffstat(p, t)?))
}

/// The commit's subject: the change's first line, then the item.
fn subject(i: &Input) -> String {
    let why = i.why.trim();
    let first = why.lines().next().unwrap_or("").trim_end();
    let cuts = crate::scrub::Cuts::live();
    let (first, _) = crate::scrub::safe::head_with(&cuts, first, 64);
    // The trimmed end is checked again on the whole text, until it rests: a
    // known value may end in a period, or run past the first line.
    let mut at = first.len();
    loop {
        let end = cuts.before(why, why[..at].trim_end_matches('.').len());
        if end == at {
            break;
        }
        at = end;
    }
    format!("self: {} ({})", &why[..at], i.item.trim())
}

/// [`subject`] of an input with `item` and `why`, for the core's tests.
#[cfg(test)]
pub(crate) fn subject_for_tests(item: &str, why: &str) -> String {
    subject(&Input {
        item: item.into(),
        issue: String::new(),
        why: why.into(),
        commit: None,
        asked: None,
        what_changes: None,
        why_it_matters: None,
        review: None,
    })
}

/// What the attempt does with the gate's outcome: go on with the run, or end
/// with the way out. A stop is a value of its own, `Gated::Stopped`, so no
/// error layer on the way out of the gate can turn a stopped build into a
/// failed one (theseus-tsfkm); the compiler holds this arm.
fn gate_ran(
    a: &mut Attempt<'_>,
    gated: anyhow::Result<tree::Gated>,
) -> Result<GateRun, Result<(String, Value), String>> {
    match gated {
        Ok(tree::Gated::Ran(run)) => Ok(run),
        Ok(tree::Gated::Stopped(why)) => Err(halted(a, GATE, &why)),
        Err(e) => {
            a.verdict = "failed";
            Err(Err(format!("The gate did not run: {e:#}")))
        }
    }
}

/// The gate's verdict on the tree, read as a verdict (`rerun`): a check that aborted is run again,
/// up to [`rerun::ABORT_RERUNS`] more times, and one that kept aborting says so in its own tail; a
/// red suite's failures (at most [`rerun::MAX_RERUN`]) are run again alone, and when they all pass it
/// is green over a recorded flake, with the tests named in the report and the row (issue 112).
async fn judged(
    a: &mut Attempt<'_>,
    place: &Place,
) -> Result<GateRun, Result<(String, Value), String>> {
    a.base = None;
    let mut run = gate_ran(a, tree::gate(place, &a.tree).await)?;
    let mut again = 0;
    while run.aborted() && again < rerun::ABORT_RERUNS {
        again += 1;
        run = gate_ran(a, tree::gate(place, &a.tree).await)?;
    }
    if run.aborted() {
        run.tail = format!(
            "gate: the check kept aborting ({} runs, each stopped because its tree moved): it \
             judged nothing about the code\n{}",
            again + 1,
            run.tail
        );
    } else if rerun::too_many(&run) {
        run.tail = format!(
            "gate: more than {} tests failed: red, with no run alone and no base-red look\n{}",
            rerun::MAX_RERUN,
            run.tail
        );
    } else if let Some(tests) = rerun::second_look(place, &a.tree, &run).await {
        a.reran = tests.iter().map(rerun::Failed::name).collect();
        run.verdict = Verdict::Green;
        run.tail = format!(
            "gate: green over a recorded flake: the suite's only failures passed when run again \
             alone: {}\n{}",
            a.reran.join(", "),
            run.tail
        );
    } else if let Some(split) = super::base_red::look(place, &a.tree, &run, None).await {
        // Main's red, told from the branch's (issue 80): run on the unmodified base in this view, in the same words.
        run.tail = format!("{}\n{}", split.said(), run.tail);
        if split.green_over_known() {
            run.verdict = Verdict::Green;
        }
        a.base = Some(split);
    }
    // A look that his stop ended while it waited for its turn (issue 171) said nothing: the suite's red is no verdict then.
    let looked = rerun::failed_in_suite(&run).filter(|_| !rerun::too_many(&run));
    let stop = looked.and(place.stop.as_ref());
    match stop.and_then(tree::Stop::check) {
        Some(why) => Err(halted(a, GATE, &why)),
        None => Ok(run),
    }
}

/// A halt between phases: the row says where.
fn halted(a: &mut Attempt<'_>, before: &'static str, why: &str) -> Result<(String, Value), String> {
    a.verdict = "halted";
    a.stopped_at = Some(before);
    Err(format!(
        "Stopped before the {before}: {why}. {}",
        match a.asked {
            Some(_) => a.next().to_string(),
            None => format!("The tree stays at {}.", a.tree.dir.display()),
        }
    ))
}

/// The phase the gate failed in, as its own last lines name it
/// (`gate: FAILED in <phase>`); `None` where it named none, as a green gate
/// does.
pub(crate) fn failed_phase(tail: &str) -> Option<String> {
    tail.lines()
        .rev()
        .find_map(|l| l.trim().strip_prefix("gate: FAILED in "))
        .map(|p| p.trim().to_string())
}

/// Every surface the owner looks at hears how the build ended (theseus-1eemp).
/// Until this, the loop pushed and posted only on green: 126 self reports since
/// 2026-10-20, none of them green, and the only thing ever said of them was the
/// backlog's line that work had started. Three places, none of them new:
///
/// - **where the item reports** - its own thread when its task has one, the
///   operator's DM when it has none - at once: the verdict, the phase it
///   failed in and the frozen report to read;
/// - **the item's task record**, so the forum post that stands for this build
///   carries the gate's verdict as evidence, and not only "its build's turn
///   ended with no green branch" hours later, when the session ends
///   (`rsi::pipeline::pipeline_ended`);
/// - **the night's or the morning's note**, through the fold the starts
///   already go through (`backlog::folded`), so the owner reads the end beside
///   the start and no note goes out on its own account.
///
/// A failure in any one of them is logged, never raised: the gate's verdict
/// stands whatever the telling did.
fn told(core: &Core, tc: &TurnCtx<'_>, a: &Attempt<'_>, run: &GateRun) {
    let task = crate::task_graph::get(&core.store, &a.i.item).unwrap_or_else(|e| {
        tracing::warn!(error = %format!("{e:#}"), "self-pr: the item's task was not read");
        None
    });
    let e = crate::rsi::backlog::Ended {
        item: a.i.item.clone(),
        title: task
            .as_ref()
            .map_or_else(|| a.i.item.clone(), |t| t.title.clone()),
        verdict: run.verdict.name().to_string(),
        phase: if run.aborted() {
            Some("a check that kept aborting".into())
        } else {
            failed_phase(&run.tail)
        },
        report: a.report.clone(),
    };
    // A red notice already went out for this item tonight: this one is only in the note.
    let quiet = task
        .as_ref()
        .is_some_and(crate::rsi::backlog::attempts::red_tonight);
    let fixed = a.fix.as_ref().map(|f| f.words.as_str());
    let capped = told_on_task(core, task, &e, run, fixed, tc.session_id);
    told_where_it_reports(core, tc, &e, run, (quiet, a.next(), a.lines.as_ref()));
    if let Some(text) = capped {
        core.stage_self_digest(&text);
    }
    core.folded_add_ended(&e);
}

/// Where the item reports, the moment its gate ends: **its own thread** when
/// its task has one (`Outbox::target`), so the words land under the post the
/// owner already has open for it, and **the operator's DM** when it has none -
/// which on the live daemon is every self build.
///
/// A self item's session is in none of the three ways `Outbox::try_target`
/// resolves one - no place runs on it, no task record names it, no thread
/// shows at it - so the early return this opened with was taken every time:
/// **`self_build_red` appears 0 times in the owner's store**, index and WAL
/// both, across 126 self builds since 2026-10-20. The owner, 2026-11-10 08:35:
/// *"theseus said it started work on something, but there were no new task
/// records in the forum or in the task thread"*. The note and the task record
/// were the other two surfaces and both reached him; this is the third.
///
/// The operator's lane is where the rest of the self loop already speaks
/// (`backlog::start::stage_self_digest`, and `keel`'s card below), and this
/// takes it on the same terms: guarded by the same `owner_dm_bound`, so a
/// headless daemon says nothing, as before. **It binds no session to a
/// place**, so the build stays the `Cli`-kind turn it is, with its own tool
/// budget and its own ledger bucket, and nothing else that reads
/// `Outbox::target` changes meaning. `Outbox::refuse_unbound` exempts
/// `OPERATOR_TARGET` by name, so the post is never refused out from under the
/// loop. When a self item does get a post of its own, this `match` is the one
/// thing that changes.
fn told_where_it_reports(
    core: &Core,
    tc: &TurnCtx<'_>,
    e: &crate::rsi::backlog::Ended,
    run: &GateRun,
    (quiet, next, lines): (bool, &str, Option<&Lines>),
) {
    if quiet && run.verdict == Verdict::Red {
        return;
    }
    let target = core.outbox.target(tc.session_id);
    if target.is_none() && !core.runner.place_rule.owner_dm_bound() {
        return;
    }
    let text =
        format!(
        "{}{} (exit {}, {} s). {}",
        lines.map(|l| format!("{}\n\n", l.text())).unwrap_or_default(),
        e.line(),
        run.exit.map_or_else(|| "none".into(), |c| c.to_string()),
        run.secs,
        match run.verdict {
            Verdict::Green =>
                "It stays on this machine; the join asks the owner before anything is published.",
            Verdict::Keel | Verdict::Red => next,
        }
    );
    let kind = match run.verdict {
        Verdict::Green => "self_build",
        _ => "self_build_red",
    };
    let staged = (|| -> anyhow::Result<()> {
        let body = json!({"kind": kind, "item": e.item, "verdict": e.verdict, "text": text});
        let (post, frame) = match &target {
            Some(t) => core.outbox.stage(tc.session_id, tc.execution_id, t, body)?,
            None => core.outbox.stage_to_operator(Some(tc.session_id), body)?,
        };
        core.store.append(&frame)?;
        core.outbox.posted(&post);
        Ok(())
    })();
    if let Err(err) = staged {
        tracing::warn!(error = %format!("{err:#}"), "self-pr: where the item reports was not told");
    }
}

/// The item's task record: the gate's verdict as evidence, at the moment it is
/// known. The state is left alone - a red build's item is still in progress,
/// and the pipeline closes it when its turn ends - so this adds the record the
/// forum shows and takes nothing away.
fn told_on_task(
    core: &Core,
    _task: Option<theseus_protocol::tasks::TaskRecord>,
    e: &crate::rsi::backlog::Ended,
    run: &GateRun,
    fixed: Option<&str>,
    session: &str,
) -> Option<String> {
    // Never publish the snapshot taken before the owner could drop or retry it.
    let _one = core
        .rsi
        .backlog
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let mut t = match crate::task_graph::get(&core.store, &e.item) {
        Ok(task) => task?,
        Err(err) => {
            tracing::warn!(error = %format!("{err:#}"), "self-pr: the item's task was not reread");
            return None;
        }
    };
    let owners = super::owner_work::taken(&t);
    if t.state != theseus_protocol::tasks::TaskState::InProgress
        || !owners
            && t.evidence
                .iter()
                .rev()
                .find_map(|e| e.identity.strip_prefix("session:"))
                .is_some_and(|started| started != session)
    {
        return None;
    }
    let now = theseus_protocol::now_unix_ms();
    let unjudged = super::infra::of_attempt(&e.verdict, Some(run))
        == Some(super::infra::Outcome::Infrastructure);
    t.version += 1;
    t.updated_at_ms = now;
    let kept_aborting = run.aborted().then_some("its check kept aborting; ");
    t.evidence.push(theseus_protocol::tasks::TaskEvidence {
        node: None,
        identity: format!("gate:{}", e.verdict),
        note: Some(format!(
            "{}{} (exit {}, {} s){}",
            kept_aborting.unwrap_or_default(),
            e.line(),
            run.exit.map_or_else(|| "none".into(), |c| c.to_string()),
            run.secs,
            fixed.map(|f| format!("; {f}")).unwrap_or_default()
        )),
        by: "self-pr".into(),
        at_ms: now,
    });
    // A gate that never judged the code (it could not run, a command it needs is missing, it ran
    // for no time at all: `infra::of_attempt`) says nothing about the item, so it is no try
    // (`backlog::attempts`): its evidence is followed by one that says so.
    if unjudged {
        t.evidence.push(theseus_protocol::tasks::TaskEvidence {
            node: None,
            identity: crate::rsi::backlog::attempts::UNJUDGED.into(),
            note: Some("the gate did not judge the code, so it is no try".into()),
            by: "self-pr".into(),
            at_ms: now,
        });
    }
    // The try that reaches the cap marks the item and is the one notice for it.
    // The cap is the loop's bound on itself, never on what the owner asked for.
    let capped = (run.verdict == Verdict::Red && !unjudged && !owners)
        .then(|| core.cap_check(&mut t, now))
        .flatten();
    let written = crate::task_graph::record(&t).and_then(|r| core.store.append(&[r]));
    if let Err(err) = written {
        tracing::warn!(error = %format!("{err:#}"), "self-pr: the item's task record was not written");
        return None;
    }
    capped
}

/// The result the model reads: the gate's verdict and where to look.
fn said(a: &Attempt<'_>, after: &str) -> (String, Value) {
    let g = a.gate.as_ref();
    let fixed = a
        .fix
        .as_ref()
        .map(|f| format!("A fix was tried at the gate: {}. ", f.words))
        .unwrap_or_default();
    let text = format!(
        "{}: the gate is {} (exit {}, {} s); report {}. {fixed}{after}",
        a.tree.branch,
        a.verdict,
        g.and_then(|g| g.exit)
            .map_or_else(|| "none".to_string(), |e| e.to_string()),
        g.map_or(0, |g| g.secs),
        a.report.as_deref().unwrap_or("none"),
    );
    let meta = json!({
        "branch": a.tree.branch, "head": a.head, "gate": a.verdict,
        "report": a.report, "log": g.map(|g| g.log.clone()), "pushed": a.pushed,
        "tail": g.filter(|g| g.verdict != Verdict::Green).map(|g| g.tail.clone()),
    });
    (text, meta)
}

/// Every attempt's one row.
fn built(tc: &TurnCtx<'_>, a: &Attempt<'_>) {
    // No commit to gate, or sent back before its gate (`precheck`, its own row; `chosen`): no attempt.
    if matches!(a.verdict, "empty" | "prechecked" | "undecided") {
        return;
    }
    let g = a.gate.as_ref();
    tc.record(&SelfBranchBuilt {
        item: &a.i.item,
        issue: &a.i.issue,
        branch: &a.tree.branch,
        head: a.head.as_deref(),
        gate: a.verdict,
        report: a.report.as_deref(),
        cost_usd: cost_usd(tc),
        stopped_at: a.stopped_at,
        why: &a.i.why,
        lines: a.lines.as_ref(),
        numbers: {
            let mut n = built_numbers(g, a.diff, a.pushed.is_some());
            if !a.reran.is_empty() {
                n["reran"] = json!(a.reran);
            }
            if let Some(b) = &a.base {
                n["base_red"] = json!(b.names());
            }
            if g.is_some_and(GateRun::aborted) {
                n["kept_aborting"] = json!(true);
            }
            if let Some(why) = &a.refused {
                n["refused"] = json!(why);
            }
            if let Some(o) = &a.asked {
                n["owner_asked"] = json!(o.node);
                // As it is now: the conversation may be on another model by the review.
                n["builder_model"] = json!(tc.target.map(|t| &t.model));
            }
            if let Some(c) = &a.choice {
                n["review"] = json!(c);
            }
            n
        },
    });
}

/// A `self.branch.built` row's numbers. `infra::of_row` reads `exit`,
/// `gate_secs` and `unrunnable` back out of them by these key names.
pub(super) fn built_numbers(g: Option<&GateRun>, diff: (u64, u64, u64), pushed: bool) -> Value {
    json!({
        "gate_secs": g.map(|g| g.secs), "exit": g.and_then(|g| g.exit),
        "unrunnable": g.is_some_and(|g| g.unrunnable),
        "files": diff.0, "added": diff.1, "removed": diff.2,
        "pushed": pushed,
    })
}

/// The self session's model spend so far.
fn cost_usd(tc: &TurnCtx<'_>) -> f64 {
    tc.kernel
        .execution(tc.execution_id)
        .ok()
        .flatten()
        .map_or(0.0, |e| e.budget.spent_micros as f64 / 1_000_000.0)
}

fn report_path(p: &Place, branch: &str) -> PathBuf {
    p.reports().join(format!("{}.md", branch.replace('/', "-")))
}

/// The frozen report (seam S4): written once, read-only, scrubbed.
fn write_report(
    core: &Core,
    place: &Place,
    tc: &TurnCtx<'_>,
    a: &Attempt<'_>,
    commits: &[(String, String)],
) -> anyhow::Result<String> {
    let g = a
        .gate
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("no gate run"))?;
    let path = report_path(place, &a.tree.branch);
    if path.exists() {
        anyhow::bail!("{} is frozen already", path.display());
    }
    let commits: String = commits
        .iter()
        .map(|(h, s)| format!("- `{}` {s}\n", &h[..h.len().min(12)]))
        .collect();
    let remote = core.cfg.self_improve.remote.as_deref().map_or_else(
        || "unset: the branch stays local".to_string(),
        |r| {
            format!(
                "{r}; the branch is not pushed: the join publishes main there on the owner's yes"
            )
        },
    );
    let text = format!(
        "# Self branch {branch}\n\n{opening}\n\n\
         - Item: {item}\n- Issue: {issue}\n- Branch: {branch}\n- Head: {head}\n{asked}{review}\
         - Gate: {verdict}\n- Exit: {exit}\n- Gate seconds: {secs}\n\
         - Judged by: main's scripts/gate.sh, blob {blob}, run through the door\n\
         - Gate log: {log}\n- Change: {files} files, +{added} -{removed}\n\
         - Cost: ${cost:.4} (the self session's model spend so far)\n- Remote: {remote}\n\n\
         ## What and why\n\n{why}\n\n## Commits\n\n{commits}\n\
         {fix}## The gate's last lines\n\n```text\n{tail}\n```\n\n{COMPLETE}\n",
        branch = a.tree.branch,
        opening = match a.unread() {
            true => what_why::report_opening_unread(a.lines.as_ref()),
            false => what_why::report_opening(a.lines.as_ref()),
        },
        review = a.choice.as_ref().map(Choice::report).unwrap_or_default(),
        item = a.i.item.trim(),
        asked = a
            .asked
            .as_ref()
            .map(|o| format!("- Asked by: the owner, in his message {}\n", o.node))
            .unwrap_or_default(),
        issue = a.i.issue.trim(),
        head = a.head.as_deref().unwrap_or("none"),
        verdict = g.verdict.name(),
        exit = g.exit.map_or_else(|| "none".into(), |e| e.to_string()),
        secs = g.secs,
        blob = g.blob,
        log = g.log.display(),
        files = a.diff.0,
        added = a.diff.1,
        removed = a.diff.2,
        cost = cost_usd(tc),
        why = a.i.why.trim(),
        fix = a
            .fix
            .as_ref()
            .map(fixing::Note::section)
            .unwrap_or_default(),
        tail = g.tail,
    );
    let (text, _) = core.tools.scrubber.scrub(&text);
    std::fs::create_dir_all(place.reports())?;
    let tmp = path.with_extension("md.tmp");
    std::fs::write(&tmp, text)?;
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o444))?;
    std::fs::rename(&tmp, &path)?;
    Ok(path.display().to_string())
}

/// Blocking work (git) on the blocking pool; an error is the model's words.
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| format!("the self step's work stopped: {e}"))?
        .map_err(|e| format!("{e:#}"))
}

/// A report's `- <key>: <value>` line.
fn report_field(text: &str, key: &str) -> Option<String> {
    let p = format!("- {key}: ");
    text.lines()
        .find_map(|l| l.strip_prefix(&p))
        .map(|v| v.trim().to_string())
}

impl Core {
    /// `self.branches`: the repo's `self/*` branches, each with its open
    /// tree, its frozen report and the gate's verdict there.
    pub fn self_branches(&self, _p: &SelfBranchesParams) -> anyhow::Result<SelfBranchesResult> {
        let s = &self.cfg.self_improve;
        let mut out = SelfBranchesResult {
            repo: s.repo.clone(),
            remote: s.remote.clone(),
            branches: Vec::new(),
            state: self.self_state(),
        };
        let Some(repo) = &s.repo else {
            return Ok(out);
        };
        let place = self.tools.self_pr.place(repo);
        let mut trees = std::collections::BTreeMap::new();
        for e in std::fs::read_dir(place.trees())
            .into_iter()
            .flatten()
            .flatten()
        {
            if e.path().join(".git").exists() {
                if let Ok(b) = place.git_ok(&e.path(), &["rev-parse", "--abbrev-ref", "HEAD"]) {
                    trees.insert(b, e.path().display().to_string());
                }
            }
        }
        for (branch, head) in tree::branches(&place)? {
            let report = report_path(&place, &branch);
            let text = std::fs::read_to_string(&report).ok();
            out.branches.push(SelfBranch {
                item: text.as_deref().and_then(|t| report_field(t, "Item")),
                gate: text.as_deref().and_then(|t| report_field(t, "Gate")),
                report: text.is_some().then(|| report.display().to_string()),
                tree: trees.get(&branch).cloned(),
                head: Some(head),
                branch,
            });
        }
        Ok(out)
    }
}

#[cfg(test)]
mod task_write_tests {
    use super::*;
    #[test]
    fn gate_evidence_keeps_a_newer_owner_state_and_evidence() {
        use theseus_protocol::tasks::{TaskRecord, TaskState};
        let dir = tempfile::tempdir().unwrap();
        let store = crate::store::Store::open(dir.path()).unwrap();
        let mut cfg = crate::Config::example();
        cfg.server.state_dir = dir.path().display().to_string();
        let core = Core::build(crate::rpc::Parts::for_tests(
            cfg,
            std::sync::Arc::new(crate::provider::FakeProvider::default()),
            store,
        ))
        .unwrap();
        let old = TaskRecord {
            id: "self-test".into(),
            state: TaskState::InProgress,
            version: 1,
            ..Default::default()
        };
        let mut dropped = old.clone();
        dropped.version += 1;
        dropped.state = TaskState::Abandoned;
        dropped
            .evidence
            .push(theseus_protocol::tasks::TaskEvidence {
                identity: "owner:drop".into(),
                ..Default::default()
            });
        core.store
            .append(&[crate::task_graph::record(&dropped).unwrap()])
            .unwrap();
        let ended = crate::rsi::backlog::Ended {
            item: old.id.clone(),
            title: "test".into(),
            verdict: "red".into(),
            phase: None,
            report: None,
        };
        let run = GateRun {
            verdict: Verdict::Red,
            exit: Some(1),
            blob: String::new(),
            log: PathBuf::new(),
            secs: 1,
            tail: String::new(),
            unrunnable: false,
        };
        told_on_task(&core, Some(old), &ended, &run, None, "old-build");
        let now = crate::task_graph::get(&core.store, &ended.item)
            .unwrap()
            .unwrap();
        assert_eq!(now.state, TaskState::Abandoned);
        assert!(now.evidence.iter().any(|e| e.identity == "owner:drop"));
    }
}
