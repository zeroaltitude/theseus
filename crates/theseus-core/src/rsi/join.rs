//! The self-join (theseus-pw1q.9; the owner's decision of 2026-10-09: a
//! self-join is a notice after, not a yes before). What stands in for the
//! owner's yes is an independent review on another model with a planted
//! revert, the join lock, one gate on the merge, a plain signed merge, the
//! install and a notice that carries the one-click revert. The hard keel
//! still stops at the owner's card. Nothing reaches the remote without the
//! owner's yes (issue 53): the builder's branch and a fix at review stay on
//! this machine. After it the change goes to GitHub as one commit made for
//! sending, a branch and a pull request, and main moves by that road alone
//! (issue 172; [`contribute`], where a contributor's fix goes the same way
//! from a fork).
//!
//! [`Core::self_join_pass`] runs from the tender ([`tender`], only with
//! `[self] mode = "act"`), and asks [`super::gate`] before it starts and
//! before every phase, stopping on anything but `Allowed` with a
//! `self.join.stopped` row that names the phase. For each green
//! `self.branch.built` row (seam S4), oldest first:
//!
//! 0. **Main's move** ([`moved`], issue 20): a branch not yet reviewed whose dry run on main's
//!    tip conflicts is not reviewed. It goes back to its builder with main merged into a
//!    working copy of it, and none of that is a try.
//! 1. **The review**, once per branch, head and reviewer model. The
//!    reviewer's model must differ from the builder's (the builder's
//!    session's last target): the same model, an unknown builder or an
//!    unknown profile is `refused`, with its reason. The planted revert
//!    ([`planted`], code, not the reviewer) runs first: unproved is a
//!    reject, and no reviewer is paid; a change to test files alone has no
//!    fix to undo, and is read. Then the check turn ([`review`]).
//!    The model that hands a change in may decide that it needs none
//!    ([`unreviewed`], [`super::review_choice`]): then only the turn is left out.
//!    One `self.review.verdict` row; on a reject the branch stays and the
//!    item goes back to the backlog (`proposed`, the reasons in its
//!    evidence) in the row's frame.
//! 2. **The owner's yes** ([`contribute`], [`contribute::ours`]): what the change would be in public is made and
//!    checked for anything of his own (before the review already), every protected thing it touches is named
//!    ([`keel`]), and one card asks for all of it. The pass parks (a `self.join.stopped` row, phase `publish`, not
//!    held) until he answers. While it waits it is this pass's join: no later branch joins before it, and the pass
//!    goes on reviewing. A yes is that card's alone. A no holds the head (`numbers.held`) until his own `theseus
//!    self retry` (`self.join.reopened`). No answer waits, across passes and restarts. After the yes its branch and
//!    its pull request go up.
//! 3. **The join**, one a pass, under the lock ([`lock`]): fetch, the dry
//!    run on the remote's main (`merge-tree`), a plain `--no-ff` merge of that commit in a
//!    tree, main's count folded into it ([`stats`], issue 45; a failed count
//!    goes on uncounted, unless its tree cannot be shown put back),
//!    main's gate on it through the door with the benches, the
//!    signature (no `user.signingkey` in `[self] repo`: the owner's card, and
//!    nothing is pushed), the push of main, never forced; main moved before
//!    the push redoes the dry run, the merge and the gate, at most
//!    [`TRIES`] times. A dry run that conflicts with main returns the item to
//!    the backlog with a notice, as step 0 does (where the working copy cannot
//!    be made, its tree is closed and the next build cuts a fresh branch from
//!    the new main), and drops it at the third conflict. The
//!    lock is released with its `done:` line. One `self.joined` row. The pull request
//!    is told how it ended and the branch goes ([`contribute::offer`]).
//! 4. **The install** ([`install`]), only with `[self] install = true`: the
//!    build and the restart go to a transient `systemd-run --user` unit, and
//!    the new daemon writes `self.installed` and the notice
//!    ([`Core::self_installed_after_serving`]).
//!
//! The builder's branch is read from `[self] repo` itself, never from the remote; the
//! base is `[self] remote`'s main (`origin` when unset), and main is pushed
//! there after the owner's yes.

mod contains;
pub mod contribute;
mod dead;
pub mod dependencies;
pub(crate) mod fix;
pub mod git;
pub mod guard;
pub mod handed;
pub mod install;
pub(crate) mod joining;
pub mod keel;
pub mod layout;
pub mod lock;
pub(crate) mod moved;
pub mod planted;
mod proof_check;
pub(crate) mod red;
pub mod review;
mod reviewing;
pub mod root_install;
pub mod scratch;
mod stats;
mod stats_tree;
pub(crate) mod stopped_planted;
pub(crate) mod takes;
mod tender;
#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
mod tests_answered;
#[cfg(test)]
mod tests_base_red;
#[cfg(test)]
mod tests_contains;
#[cfg(test)]
mod tests_dead;
#[cfg(test)]
mod tests_dependencies;
#[cfg(test)]
mod tests_install_truth;
#[cfg(test)]
mod tests_installing;
#[cfg(test)]
mod tests_moved;
#[cfg(test)]
pub(crate) mod tests_notify;
#[cfg(test)]
mod tests_owner_asked;
#[cfg(test)]
mod tests_planted;
#[cfg(test)]
mod tests_planted_killed;
#[cfg(test)]
mod tests_planted_real;
#[cfg(test)]
mod tests_planted_script;
#[cfg(test)]
mod tests_proof_kind;
#[cfg(test)]
mod tests_protected;
#[cfg(test)]
pub(crate) mod tests_publish;
#[cfg(test)]
mod tests_reap;
#[cfg(test)]
mod tests_red;
#[cfg(test)]
pub(crate) mod tests_retry;
#[cfg(test)]
mod tests_safe_cut;
#[cfg(test)]
mod tests_scratch;
#[cfg(test)]
mod tests_second_look;
#[cfg(test)]
mod tests_stats;
#[cfg(test)]
mod tests_stats_contain;
#[cfg(test)]
mod tests_unreviewable;
#[cfg(test)]
mod tests_unreviewed;
#[cfg(test)]
mod tests_what_why;
pub(crate) mod unreviewable;
pub(crate) mod unreviewed;
pub(crate) mod verify;
pub mod words;

use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use serde_json::{json, Value};
use theseus_store::pages::ledger_kind;
use theseus_store::{kinds, Page};

use self::planted::Tests;
use self::review::Reviewer;
pub(in crate::rsi) use self::reviewing::builder_model as built_on;
/// The count's `--range` run, as a join runs it (issue 45): public for the real-jail test.
pub use self::stats::range as count_range;
use super::review_choice::Choice;
use super::tree::Place;
use super::Gate;
use crate::fact::rsi_join::SelfJoinStopped;
use crate::ledger::LedgerRow;
use crate::rpc::Core;

/// How many times a join redoes its dry run, merge and gate when main moves.
pub const TRIES: u32 = 3;

/// A test's hook, called with a phase's name.
pub type PhaseHook = Arc<dyn Fn(&str) + Send + Sync>;

/// A test's hook, called with the join tree's path once the count is folded into the merge.
pub type FoldHook = Arc<dyn Fn(&std::path::Path) + Send + Sync>;

/// What the pass reaches outside the core: the reviewer, the test runner,
/// the lock's pace, the install, and a test's hooks.
#[derive(Clone)]
pub struct Seams {
    pub reviewer: Arc<dyn Reviewer>,
    pub tests: Arc<dyn Tests>,
    pub installer: Arc<dyn install::Installer>,
    /// Fixes what a review asked to repair, and has the builder's model approve it (issue 36).
    pub fixer: Arc<dyn fix::Fixer>,
    /// Reads what was said on a pull request (issue 160).
    pub talk: Arc<dyn contribute::talk::Reader>,
    /// Reads what others offer to the project (issue 180).
    pub takes: Arc<dyn takes::reader::Reader>,
    /// Makes a case up for a report (issue 180).
    pub teller: Arc<dyn contribute::report::Teller>,
    pub lock_wait: Duration,
    pub lock_every: Duration,
    /// Called with each phase's name before its gate is asked.
    pub on_phase: Option<PhaseHook>,
    /// Called with the try's number before each push of main.
    pub before_push: Option<Arc<dyn Fn(u32) + Send + Sync>>,
    /// How long main's counter may run in a join's merge, its two runs together, before it is stopped (issue 45).
    pub stats_limit: Duration,
    /// Called with the join tree's path once the count is folded into the merge, before the fold is checked: a
    /// test's way to break it.
    pub after_fold: Option<FoldHook>,
}

impl Default for Seams {
    fn default() -> Self {
        Self {
            reviewer: Arc::new(review::CheckTurn),
            tests: Arc::new(planted::Cargo),
            installer: Arc::new(install::Systemd),
            fixer: Arc::new(fix::turns::Turns),
            talk: Arc::new(contribute::talk::ReadTurn),
            takes: Arc::new(takes::reader::Turn),
            teller: Arc::new(contribute::report::TellTurn),
            lock_wait: Duration::from_secs(2 * 3600),
            lock_every: Duration::from_secs(30),
            on_phase: None,
            before_push: None,
            stats_limit: Duration::from_secs(120),
            after_fold: None,
        }
    }
}

/// What one pass did.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Pass {
    /// What the gate said at the start.
    pub gate: String,
    /// `(branch, verdict)` for each review written.
    pub reviewed: Vec<(String, String)>,
    /// `(branch, merge)` for each join.
    pub joined: Vec<(String, String)>,
    /// `(branch, phase)` for each stop.
    pub stopped: Vec<(String, String)>,
    /// `(branch, head)` of the join that waits for the owner's answer to its card, or for GitHub (`contribute`).
    pub parked: Vec<(String, String)>,
}

impl Pass {
    /// Whether it changed anything that another pass would see. One that waits, for the owner's answer or for GitHub, did
    /// not: what it waits for wakes the pipeline itself (issue 173).
    pub fn moved(&self) -> bool {
        !self.reviewed.is_empty() || !self.joined.is_empty()
    }
}

/// A green branch, as its `self.branch.built` row says it.
#[derive(Debug, Clone, Default)]
struct Built {
    item: String,
    branch: String,
    head: String,
    report: Option<String>,
    cost_usd: f64,
    why: String,
    /// What its card opens with, when its builder wrote it (`what_why`).
    lines: Option<super::what_why::Lines>,
    session: Option<String>,
    /// The model that built it, where its row says so (a session outside the loop may change model since).
    model: Option<String>,
    at_ms: u64,
    /// This head is a fix's, made at review and approved (issue 36): what the fresh review is
    /// told of it. A second `fix` at it is a reject.
    fixed: Option<String>,
    /// Whether a second model reads it, as the model that handed it in decided; none where it said nothing.
    choice: Option<Choice>,
}

/// An `accept` row with no `asked` is from before the review recorded the model that answered: it
/// was written from the setting while the turn could run elsewhere (the three reviews of 2026-11-14
/// and 15 said Fable and ran on Opus), so it is no proof its head was reviewed by another model than
/// the builder's. Such a row is not seen, and its head is reviewed again under the rule that checks
/// the model that answered. A row that is not an accept is as it was: a reject or a refusal keeps
/// its head from being asked again, and it never joined anything. Every accept written since says
/// what it was asked, because it can only be written for a review that had a target. The same goes for one from before a
/// review answered for each test the change removes or changes (issue 174), or whose answers cannot be read.
pub(crate) fn unproven_accept(row: &Value) -> bool {
    let answers =
        || serde_json::from_value::<Vec<crate::fact::rsi_join::TestSaid>>(row["tests"].clone());
    row["verdict"] == "accept"
        && (row["asked"].as_str().unwrap_or_default().is_empty() || answers().is_err())
}

/// A verdict written before: its branch, head, the model that answered, the one asked, and verdict.
struct Prior {
    branch: String,
    head: String,
    model: String,
    asked: String,
    verdict: String,
    /// What it said: for a `fix`, what to repair.
    reasons: Vec<String>,
}

/// What the ledger holds of the joins so far.
#[derive(Default)]
pub(in crate::rsi) struct Seen {
    built: Vec<Built>,
    verdicts: Vec<Prior>,
    joined: Vec<String>,
    /// What was joined as which merge, and what was taken back by which.
    merges: Vec<Merged>,
    /// `(branch, head)` of what a hand brought into main.
    by_hand: Vec<(String, String)>,
    /// The heads held for the owner, or sent back to be built again.
    held: Vec<Held>,
    /// `(branch, head)` the owner's retry lifted a hold from (`self.join.reopened`).
    reopened: Vec<(String, String)>,
    /// Each head's stops since its last verdict or retry, oldest first (`unreviewable`).
    stops: Vec<(String, String, unreviewable::Stop)>,
    /// The red gates on merges, and what was let in again since the last of them ended, and when (`red`).
    reds: Vec<red::Red>,
    again: Vec<(String, String, u64)>,
}

/// A change that is on main: its branch and its head, and the merge that brought it there. Of a revert, the name its book
/// entry has, the merge it takes back, and its own.
struct Merged {
    branch: String,
    head: String,
    merge: String,
}

impl Merged {
    /// What the row of `kind` says was brought into main, if it does.
    fn of(kind: &str, d: &Value) -> Option<Self> {
        match kind {
            "self.joined" => Some(Self {
                branch: s(d, "branch"),
                head: s(d, "head"),
                merge: s(d, "merge"),
            }),
            "self.reverted" | "self.vetoed" => Some(Self {
                branch: contribute::undoing(&s(d, "merge")),
                head: s(d, "merge"),
                merge: s(d, "revert"),
            }),
            _ => None,
        }
    }

    fn is(&self, branch: &str, head: &str) -> bool {
        self.branch == branch && self.head == head
    }
}

/// A head that no pass joins again, unless his retry lifts it.
struct Held {
    branch: String,
    head: String,
    phase: String,
    /// It conflicted with main, and its item is built again.
    conflict: bool,
    /// Its merge was red, and it is tried again by itself (`red`).
    again: bool,
}

impl Held {
    fn is(&self, branch: &str, head: &str) -> bool {
        self.branch == branch && self.head == head
    }
}

/// A commit's first twelve characters.
pub fn short(c: &str) -> &str {
    &c[..c.len().min(12)]
}

/// The rows that name a commit this loop built to install: a join's merge, and a line in use (issue 160).
pub(crate) const BUILT: [&str; 2] = ["self.joined", "self.contributed"];

/// The rows of `kinds` oldest first; none while the index's shape is built.
pub(crate) fn rows_of(
    store: &crate::store::Store,
    names: &[&str],
) -> Result<Option<Vec<LedgerRow>>> {
    let tags: Vec<String> = names.iter().map(|n| ledger_kind(n)).collect();
    let mut out = Vec::new();
    let mut before = None;
    loop {
        let page = Page {
            kind: kinds::LEDGER,
            tags: tags.clone(),
            after: None,
            before,
            since_ms: None,
            until_ms: None,
            limit: 256,
        };
        let Some(got) = store.ledger_page(&page)? else {
            return Ok(None);
        };
        for r in got.records.iter().rev() {
            if let Ok(row) = r.decode::<LedgerRow>() {
                out.push(row);
            }
        }
        match (got.more, got.first) {
            (true, Some(first)) => before = Some(first),
            _ => break,
        }
    }
    out.reverse();
    Ok(Some(out))
}

fn s(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().to_string()
}

/// The rows that say what became of the engine's branches.
const SEEN: &[&str] = &[
    "self.branch.built",
    "self.review.verdict",
    "self.joined",
    "self.contributed",
    "self.join.stopped",
    "self.join.reopened",
    "self.fix.verdict",
    "self.reverted",
    "self.vetoed",
];

pub(in crate::rsi) fn seen_in(store: &crate::store::Store) -> Result<Option<Seen>> {
    let Some(rows) = rows_of(store, SEEN)? else {
        return Ok(None);
    };
    let mut out = Seen::default();
    for r in rows {
        let d = &r.data;
        let head = (s(d, "branch"), s(d, "head"));
        out.merges.extend(Merged::of(&r.kind, d));
        out.reds_of(&r.kind, d, r.at_unix_ms);
        match r.kind.as_str() {
            "self.join.stopped" => out.stops.push((
                head.0.clone(),
                head.1.clone(),
                unreviewable::stop_of(&s(d, "phase"), &d["numbers"], r.at_unix_ms),
            )),
            "self.review.verdict" | "self.join.reopened" => {
                out.stops.retain(|(b, h, _)| (b, h) != (&head.0, &head.1));
            }
            _ => {}
        }
        match r.kind.as_str() {
            "self.branch.built" if d["gate"] == "green" && d["head"].is_string() => {
                out.built.push(Built {
                    item: s(d, "item"),
                    branch: s(d, "branch"),
                    head: s(d, "head"),
                    report: d["report"].as_str().map(str::to_string),
                    cost_usd: d["cost_usd"].as_f64().unwrap_or(0.0),
                    why: s(d, "why"),
                    lines: super::what_why::Lines::of(d),
                    session: r.session_id.clone(),
                    model: d["numbers"]["builder_model"].as_str().map(str::to_string),
                    at_ms: r.at_unix_ms,
                    fixed: None,
                    choice: Choice::of_row(d),
                });
            }
            // A fix made at review and accepted by the builder's model is the branch's new
            // head: its proof step and a fresh review come next (issue 36).
            "self.fix.verdict" if fix::accepted_at_review(d) => {
                if let Some(b) = out.built.iter().rev().find(|b| b.branch == s(d, "branch")) {
                    let mut b = b.clone();
                    b.head = s(d, "head");
                    b.at_ms = r.at_unix_ms;
                    b.fixed = Some(fix::told(d));
                    out.built.push(b);
                }
            }
            "self.review.verdict" if unproven_accept(d) => {}
            "self.review.verdict" => out.verdicts.push(Prior {
                branch: s(d, "branch"),
                head: s(d, "head"),
                model: s(d, "model"),
                asked: s(d, "asked"),
                verdict: s(d, "verdict"),
                reasons: d["reasons"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect(),
            }),
            "self.joined" => out.joined.push(s(d, "branch")),
            // Sent, used here, both or neither (issue 160): nothing more is asked of it.
            "self.contributed" if d["done"] == true => out.joined.push(s(d, "branch")),
            // A head already on main, closed as joined by hand on the owner's retry
            // (`joining`): done, so it is not joined, reviewed or held again.
            "self.join.stopped" if d["numbers"]["by_hand"] == true => {
                out.joined.push(s(d, "branch"));
                out.by_hand.push((s(d, "branch"), s(d, "head")));
            }
            // A head held at the keel, with no key or red on its merge waits
            // for the owner: never tried again. A conflict with main is held
            // the same (this head is never joined) but the item is built
            // again from the new main (theseus-o1h3f.6).
            // A hold at the join's own keel check (its `classes`) held a head before the owner was ever
            // asked; since issue 111 the keel holds nothing there, and the head is asked on its card
            // like any other.
            "self.join.stopped"
                if d["numbers"]["held"] == true
                    && !(d["phase"] == "keel" && d["numbers"].get("classes").is_some()) =>
            {
                out.held.push(Held {
                    branch: s(d, "branch"),
                    head: s(d, "head"),
                    phase: s(d, "phase"),
                    conflict: d["numbers"]["conflict"] == true,
                    again: red::tried_again(&s(d, "phase"), &d["numbers"]),
                });
            }
            // The owner's retry lifts the hold as if it had never been made: the head is a
            // branch with its review, and the pass runs every check of the join on it. A stop
            // after this row holds it again.
            "self.join.reopened" => {
                let key = (s(d, "branch"), s(d, "head"));
                out.held.retain(|h| !h.is(&key.0, &key.1));
                out.reopened.push(key);
            }
            _ => {}
        }
    }
    Ok(Some(out))
}

/// Why a self step may not run now; none when it may.
pub(crate) fn refused(core: &Core) -> Option<String> {
    match super::gate(&core.self_ctx()) {
        Gate::Allowed => None,
        Gate::Off => Some("[self] mode is \"off\"".into()),
        Gate::Halted { why, .. } => Some(format!("self-improvement is halted ({why})")),
    }
}

/// The remote the join fetches and pushes: `[self] remote`, else `origin`.
pub fn remote_of(cfg: &crate::Config) -> String {
    cfg.self_improve
        .remote
        .clone()
        .unwrap_or_else(|| "origin".into())
}

/// The join lock's directory.
pub fn lock_dir(cfg: &crate::Config) -> std::path::PathBuf {
    cfg.self_improve.join_lock.as_deref().map_or_else(
        || cfg.state_dir().join("self").join("join.lock"),
        crate::config::expand,
    )
}

/// Whether this pass parked `b`'s join on the owner's card.
fn pass_parked(pass: &Pass, b: &Built) -> bool {
    pass.parked.last() == Some(&(b.branch.clone(), b.head.clone()))
}

/// Blocking work on the blocking pool.
pub(crate) async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(f).await?
}

/// A verdict, as its row says it.
struct Said {
    reviewer: String,
    /// The model that answered; for a refusal before any turn, the one it would have run on.
    model: String,
    /// The model the review was asked to run on.
    asked: String,
    verdict: &'static str,
    planted: &'static str,
    /// How the reviewer checked a build-broke proof (`proof_check`), else none.
    checked: Option<&'static str>,
    /// What it said of each test the change removes or changes.
    tests: Vec<crate::fact::rsi_join::TestSaid>,
    /// What it said of the two lines the card opens with.
    lines: Option<super::what_why::Said>,
    reasons: Vec<String>,
    cost_usd: f64,
}

/// One branch's join, as it goes.
struct Run<'a> {
    core: &'a Arc<Core>,
    seams: &'a Seams,
    place: Place,
    b: Built,
    /// The owner lifted a hold from this head: a head found on main is then closed as joined by
    /// hand (`joining`); nothing else about its run differs.
    reopened: bool,
    /// This head's stops since its last verdict or retry, oldest first (`unreviewable`).
    earlier: Vec<unreviewable::Stop>,
    /// How often main's gate was red on its merge, since his last word on it (`red`).
    reds: usize,
    /// What a review that answered `fix` asked to repair (`fix::at_review`).
    asked: Vec<String>,
    /// How main's gate on the merge judges the keel: the owner's press on a card that named
    /// protected things, once he gave it for this head (issue 111).
    keel: super::tree::KeelRange,
    /// The commit made for sending that this review was given whole (`contribute`, issue 160).
    public: Option<String>,
    /// No second model read this head, or is going to (`unreviewed`): what is sent of it says so.
    unread: bool,
    /// The change as it is on GitHub, once he said yes to it (`contribute::ours`).
    put: Option<contribute::ours::Put>,
    /// A builder's finished branch, which is merged here in place of a change of the loop's (`handed`).
    handed: Option<handed::Landing>,
    /// Why this run was held, once it was.
    held: Option<String>,
    pass: &'a mut Pass,
}

impl<'a> Run<'a> {
    /// The run of `b`, with what the ledger holds of its head.
    fn of(
        core: &'a Arc<Core>,
        seams: &'a Seams,
        place: &Place,
        b: &Built,
        seen: &Seen,
        pass: &'a mut Pass,
    ) -> Self {
        Self {
            core,
            seams,
            place: place.clone(),
            b: b.clone(),
            reopened: seen.reopened.contains(&(b.branch.clone(), b.head.clone())),
            earlier: seen
                .stops
                .iter()
                .filter(|(sb, sh, _)| (sb, sh) == (&b.branch, &b.head))
                .map(|(_, _, st)| st.clone())
                .collect(),
            reds: (seen.reds.iter())
                .filter(|r| (&r.branch, &r.head) == (&b.branch, &b.head))
                .count(),
            asked: vec![],
            keel: super::tree::KeelRange::Main,
            public: None,
            unread: false,
            put: None,
            handed: None,
            held: None,
            pass,
        }
    }
}

impl Run<'_> {
    /// Before a phase: the test's hook, then the gate. A refusal writes the
    /// stop's row and says so.
    fn phase(&mut self, name: &str) -> bool {
        // The phase before this one closed what it opened (`guard`).
        guard::assert_closed(&self.place, &format!("before the {name} phase"), false);
        if let Some(f) = &self.seams.on_phase {
            f(name);
        }
        match refused(self.core) {
            None => true,
            Some(why) => {
                self.stop(name, &why, Value::Null);
                false
            }
        }
    }

    fn stop(&mut self, phase: &str, why: &str, numbers: Value) {
        self.core.rec(None).record(&SelfJoinStopped {
            branch: self.b.branch.clone(),
            head: self.b.head.clone(),
            phase: phase.into(),
            why: why.into(),
            numbers,
        });
        self.pass
            .stopped
            .push((self.b.branch.clone(), phase.into()));
    }

    /// A stop that holds the head for the owner (`numbers.held`): the next
    /// pass skips it. A halt and the lock are tried again; so are the planted
    /// revert's and the review's stops, until the same one has repeated enough
    /// times to be held (`stopped_planted`, `stopped_review`).
    fn hold(&mut self, phase: &str, why: &str, numbers: Value) {
        let mut n = match numbers {
            Value::Object(m) => Value::Object(m),
            _ => json!({}),
        };
        n["held"] = json!(true);
        self.held = Some(why.to_string());
        self.stop(phase, why, n);
    }

    /// The owner's card, to the DM alone.
    fn card(&self, text: String) {
        let card = (|| -> Result<()> {
            let (post, frame) = self
                .core
                .outbox
                .stage_to_operator(None, json!({"kind": "self_join", "text": text}))?;
            self.core.store.append(&frame)?;
            self.core.outbox.posted(&post);
            Ok(())
        })();
        if let Err(e) = card {
            tracing::warn!(error = %format!("{e:#}"), "self-join: the owner's card was not posted");
        }
    }
}

impl Core {
    /// One pass of the self-join: the module's doc.
    pub async fn self_join_pass(self: &Arc<Self>, seams: &Seams) -> Result<Pass> {
        // One pass at a time, the join tender's and the pipeline's
        // (theseus-pw1q.16): never two reviews of one head, never two joins.
        let _one = self.rsi.pipeline.joins.lock().await;
        let mut pass = Pass::default();
        let g = super::gate(&self.self_ctx());
        pass.gate = g.name().into();
        let held = || self.kernel.held_since().is_some();
        if g != Gate::Allowed || held() || self.contribute_first(seams).await? {
            return Ok(pass);
        }
        let Some(repo) = self.cfg.self_improve.repo.clone() else {
            return Ok(pass);
        };
        let store = self.store.clone();
        let Some(seen) = blocking(move || seen_in(&store)).await? else {
            return Ok(pass);
        };
        let place = self.tools.self_pr.place(&repo);
        self.contribute_retire_old()?;
        self.contribute_tidy(&seen, &place).await?;
        let left = self.contribute_uninstalled(&seen.merges)?;
        let model = self
            .runner
            .resolve_target(
                &self.live_profile().0,
                self.cfg.self_improve.reviewer_profile.as_deref(),
                None,
                None,
            )
            .map(|t| t.model)
            .unwrap_or_default();
        for (branch, head, merge) in left {
            let is = |b: &&Built| b.branch == branch && b.head == head;
            if let Some(b) = seen.built.iter().rfind(is) {
                let mut run = Run::of(self, seams, &place, b, &seen, &mut pass);
                run.installs_left(&merge, &remote_of(&self.cfg)).await?;
            }
        }
        // What a builder handed in goes first.
        let mut joined_one = self.handed_first(seams, &place, &seen, &mut pass).await;
        let book = contribute::book::Book::read(&self.store)?;
        // What goes on a pull request that is open comes before what is new: a new one may wait for a place among those.
        let mut built: Vec<&Built> = seen.built.iter().collect();
        built.sort_by_key(|b| book.goes_on(&b.item, &b.head).is_none());
        for b in built {
            if held() {
                break;
            }
            // What was said on its pull request comes first, and holds no other back.
            let said = (book.find(&b.branch, &b.head)).is_some_and(|c| c.joins() && c.talks());
            if said
                || seen.joined.contains(&b.branch)
                || seen.held.iter().any(|h| h.is(&b.branch, &b.head))
            {
                continue;
            }
            let theirs = |v: &&Prior| v.branch == b.branch && v.head == b.head;
            let mine = seen
                .verdicts
                .iter()
                .filter(theirs)
                // The newest: a change accepted once may be sent back after, for what it holds (`contribute`).
                .rfind(|v| {
                    v.model == model
                        || v.asked == model
                        || unreviewed::goes_on(&v.verdict)
                        || v.verdict == "reject"
                        || v.verdict == "fix"
                });
            let mut run = Run::of(self, seams, &place, b, &seen, &mut pass);
            let (verdict, asked) = match mine {
                Some(v) => run.said_before(v),
                None => {
                    // Before its review is spent: a change main has moved under goes back to
                    // its builder (`moved`).
                    if run.moved_under(&remote_of(&self.cfg)).await? {
                        continue;
                    }
                    // A review that keeps failing for a reason that clears waits longer each time.
                    if unreviewable::waiting(&run.earlier, theseus_protocol::now_unix_ms()) {
                        continue;
                    }
                    match run.review().await? {
                        Some(v) => (v, run.asked_fix()),
                        None => break,
                    }
                }
            };
            // A review that asked for a fix: the fix runs, once (issue 36; `fix`).
            if verdict == "fix" {
                if !run.fix_at_review(&asked).await? {
                    break;
                }
                continue;
            }
            if !unreviewed::goes_on(&verdict) || joined_one {
                continue;
            }
            joined_one = true;
            if !run.contribute(&remote_of(&self.cfg)).await? {
                // Waiting for the owner's yes is no reason to stop reviewing the rest; no later
                // branch joins before it (one join a pass, oldest first).
                if pass_parked(run.pass, b) {
                    continue;
                }
                break;
            }
        }
        // What ended in this pass is told on GitHub now; what GitHub does not answer to, at the next one.
        let store = self.store.clone();
        if let Some(seen) = blocking(move || seen_in(&store)).await? {
            self.contribute_tidy(&seen, &place).await?;
        }
        guard::assert_closed(&place, "at the end of the pass", true);
        Ok(pass)
    }
}
