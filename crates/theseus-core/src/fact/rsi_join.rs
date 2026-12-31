//! The self-join's facts (theseus-pw1q.9): `self.review.verdict`,
//! `self.joined`, `self.installed`, `self.join.stopped` and `self.join.reopened`. Each carries its
//! `SELF_ROWS` fields beside every `self.*` row's `what`, `why`, `numbers`
//! and `undo`, so `self.log` shows it as written.

use serde_json::{json, Value};
use theseus_protocol::LedgerKind;
use theseus_protocol::NarrativePart::Approval;

use super::rsi_install::Way;
use super::{Fact, Say};

/// An independent review's verdict on a branch at its head.
pub struct SelfReviewVerdict {
    pub item: String,
    pub branch: String,
    pub head: String,
    /// The profile and model that answered, `fable (claude-fable-5-2)`; for a refusal before any
    /// turn, the one the review would have run on.
    pub reviewer: String,
    /// The model that answered, from the turn's own result; for a refusal before any turn, the one
    /// the review would have run on.
    pub model: String,
    /// The model the review was asked to run on: a refusal is asked again on another. Differs from
    /// `model` when the turn ended up elsewhere. A row from before this field has none.
    pub asked: String,
    /// `accept`, `reject`, `fix`, `refused` (no independent review could run), or `not-reviewed` (`join::unreviewed`: the
    /// model that handed the change in decided so, and the checks by code let it go on).
    pub verdict: String,
    /// The planted revert's result: `failed` (a test failed without the fix: proved),
    /// `build-broke` (only the build failed without it: proved by a test that no longer compiles,
    /// which the reviewer is told to check), `test-only` (it changes test files alone, so there was
    /// nothing to undo and the reviewer is told to read it), `passed` (unproved), `no-tests`, `base-red`,
    /// `not-found`, `unbuilt`, or `not-run`.
    pub planted_revert: String,
    /// How the reviewer checked a `build-broke` proof: `reading` (it named a test and assertion
    /// from the diff, which is all a reviewer can do for now), or `running` (it broke the fix's
    /// behaviour in a copy and saw a test fail, which is recorded only once a reviewer can do that
    /// in the sandbox); a `test-only` change is checked by `reading`. Absent for any other proof, and for a reply that said neither.
    pub proof_check: Option<String>,
    /// What the reviewer said of each test the change removes or changes (issue 174). A row from before it has no such
    /// field (`join::unproven_accept`).
    pub tests: Vec<TestSaid>,
    /// What it said of the two lines the card opens with. Absent where the change has none, or it said nothing of them.
    /// Beside it, those lines as it read them: its word is of these alone, and of none written later for the same commit.
    pub lines: Option<(crate::rsi::what_why::Said, crate::rsi::what_why::Lines)>,
    pub reasons: Vec<String>,
    pub cost_usd: f64,
    /// The commit made for sending that the reviewer was given whole (issues 160 and 172). Absent where it could not be
    /// made ready, or its difference was too long to be given whole.
    pub public: Option<String>,
}

/// A reviewer's answer for one test (issue 174); of a change with no review, the answer of the model that handed it in.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TestSaid {
    /// The test, its file and what became of it: `` `a_name` in crates/x/src/y.rs, changed ``.
    pub test: String,
    /// What it held is still held, or need not be.
    pub right: bool,
    pub why: String,
}

impl Fact for SelfReviewVerdict {
    const KIND: Option<LedgerKind> = Some(LedgerKind::SelfReviewVerdict);

    fn row(&self) -> Value {
        let mut row = json!({"item": self.item, "branch": self.branch, "head": self.head,
               "reviewer": self.reviewer, "model": self.model, "asked": self.asked,
               "verdict": self.verdict,
               "planted_revert": self.planted_revert, "reasons": self.reasons,
               "what": format!("self branch {} reviewed: {} by {}", self.branch,
                   self.verdict, self.reviewer),
               "why": self.reasons.first(),
               "numbers": {"cost_usd": self.cost_usd, "reasons": self.reasons.len()},
               "undo": null});
        row["tests"] = json!(self.tests);
        if let Some(how) = &self.proof_check {
            row["proof_check"] = json!(how);
        }
        if let Some(commit) = &self.public {
            row["public"] = json!(commit);
        }
        if let Some((word, read)) = &self.lines {
            row["lines"] = json!(word);
            row["lines_read"] = json!(read);
        }
        row
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(
            Approval,
            format!(
                "Self review of {}: {} by {} (planted revert: {}).",
                self.branch, self.verdict, self.reviewer, self.planted_revert
            ),
        );
    }
}

/// The verdict of a change that had no review, by the choice of the model that handed it in (`join::unreviewed`): the same row,
/// which says so in its words and keeps the choice, with its reason, its own answers for the tests and the earlier review it
/// names.
pub struct SelfNotReviewed<'a> {
    pub verdict: &'a SelfReviewVerdict,
    pub choice: &'a crate::rsi::review_choice::Choice,
}

impl Fact for SelfNotReviewed<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::SelfReviewVerdict);

    fn row(&self) -> Value {
        let mut row = self.verdict.row();
        row["choice"] = json!(self.choice);
        row["what"] = json!(format!(
            "self branch {} was not reviewed: {} decided so",
            self.verdict.branch, self.choice.by
        ));
        row
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(
            Approval,
            format!(
                "No review of {}: {} decided so, because: {} (planted revert: {}).",
                self.verdict.branch, self.choice.by, self.choice.why, self.verdict.planted_revert
            ),
        );
    }
}

/// A self branch joined main.
pub struct SelfJoined {
    pub item: String,
    pub branch: String,
    pub head: String,
    pub merge: String,
    /// The gate's verdict on the merge (`green`) and the blob of main's gate.
    pub gate: String,
    pub cost_usd: f64,
    pub why: String,
    /// The tries (main moved), the gate's seconds, the diff's size.
    pub numbers: Value,
}

impl Fact for SelfJoined {
    const KIND: Option<LedgerKind> = Some(LedgerKind::SelfJoined);

    fn row(&self) -> Value {
        json!({"item": self.item, "branch": self.branch, "head": self.head,
               "merge": self.merge, "gate": self.gate, "cost_usd": self.cost_usd,
               "what": format!("self branch {} joined main as {}{}", self.branch,
                   short(&self.merge), ran_again(&self.numbers)),
               "why": self.why, "numbers": self.numbers,
               "undo": format!("theseus self revert {}", self.merge)})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(
            Approval,
            format!(
                "Self-join: {} joined main as {} (gate {}).",
                self.branch,
                short(&self.merge),
                self.gate
            ),
        );
    }
}

/// A joined build installed and running.
pub struct SelfInstalled {
    pub merge: String,
    pub binaries: Vec<String>,
    pub version: String,
    pub branch: String,
    /// What the build is: one a fix was taken out of has no way back of its own.
    pub way: Way,
}

impl Fact for SelfInstalled {
    const KIND: Option<LedgerKind> = Some(LedgerKind::SelfInstalled);

    fn row(&self) -> Value {
        let out = self.way == Way::Without;
        let of = if out { "without its copy of" } else { "from" };
        json!({"merge": self.merge, "binaries": self.binaries, "version": self.version,
               "branch": self.branch,
               "what": format!("installed {} ({}), {of} self branch {}", short(&self.merge),
                   self.version, self.branch),
               "why": null, "numbers": {"binaries": self.binaries.len()},
               "undo": (!out).then(|| format!("theseus self revert {}", self.merge))})
    }
}

/// A self-join stopped before a phase.
pub struct SelfJoinStopped {
    pub branch: String,
    pub head: String,
    /// The phase it stopped before: `review`, `planted`, `keel`, `lock`,
    /// `merge`, `gate`, `sign`, `push`, `install`.
    pub phase: String,
    pub why: String,
    /// A keel stop's classes, a red gate's log.
    pub numbers: Value,
}

impl Fact for SelfJoinStopped {
    const KIND: Option<LedgerKind> = Some(LedgerKind::SelfJoinStopped);

    fn row(&self) -> Value {
        json!({"branch": self.branch, "head": self.head, "phase": self.phase,
               "what": format!("self-join of {} stopped before the {}", self.branch, self.phase),
               "why": self.why, "numbers": self.numbers, "undo": null})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(
            Approval,
            format!(
                "Self-join of {} stopped before the {}: {}.",
                self.branch, self.phase, self.why
            ),
        );
    }
}

/// The owner's `self retry` on a change a join holds: the head is held no longer, so the next
/// pass runs the join on it again from its first check.
pub struct SelfJoinReopened {
    pub item: String,
    pub branch: String,
    pub head: String,
    /// Who said it: the owner's name for the act.
    pub by: String,
}

impl Fact for SelfJoinReopened {
    const KIND: Option<LedgerKind> = Some(LedgerKind::SelfJoinReopened);

    fn row(&self) -> Value {
        json!({"item": self.item, "branch": self.branch, "head": self.head, "by": self.by,
               "what": format!("self branch {} is to be checked by its join again", self.branch),
               "why": "the owner asked for it with `self retry`; nothing is remembered from the \
                       first run",
               "numbers": null, "undo": null})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(
            Approval,
            format!(
                "Self-join of {} will run again from its first check; asked for by {}.",
                self.branch, self.by
            ),
        );
    }
}

fn short(c: &str) -> &str {
    &c[..c.len().min(12)]
}

/// What a join says of the gate runs main's moves cost it: nothing when its gate ran once.
fn ran_again(numbers: &Value) -> String {
    match numbers["tries"].as_u64() {
        Some(n) if n > 1 => format!("; its gate ran {n} times: main moved under it"),
        _ => String::new(),
    }
}

/// A join's gate starts again because main moved under it before its push (issue 36, round 2):
/// the pipeline's view and `self log` say how often, as it happens.
pub struct SelfJoinAgain {
    pub item: String,
    pub branch: String,
    pub head: String,
    /// The gate runs so far, this one's before included.
    pub runs: u32,
}

impl Fact for SelfJoinAgain {
    const KIND: Option<LedgerKind> = Some(LedgerKind::SelfJoinAgain);

    fn row(&self) -> Value {
        json!({"item": self.item, "branch": self.branch, "head": self.head, "runs": self.runs,
               "what": format!("the join of self branch {} starts its gate again: main moved \
                   under it (its gate has run {} times)", self.branch, self.runs),
               "why": "main moved before the push, so the merge is made and gated again",
               "numbers": {"runs": self.runs}, "undo": null})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(
            Approval,
            format!(
                "Self-join of {}: main moved under it, so its gate runs again (run {}).",
                self.branch,
                self.runs + 1
            ),
        );
    }
}
