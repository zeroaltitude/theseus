//! **Why a thing waits for the owner, and what Theseus suggests**: one answer in three short parts, for every kind of row
//! that can stand under "Needs you". What it is and what happened; why, from the record; what to do about it, with the
//! button that does it. The web console shows this and works nothing out. It quotes what runs and records said, so it is the
//! owner's page's alone: the daemon sends it only where `task.list` is asked for it.
//!
//! The rules are plain code over what the record holds: no model is asked, and a record that gives no reason is said to give
//! none. It is advice only: nothing here closes, retries or dismisses anything. No id, file name or code word stands in the
//! three parts ([`plainly`]), but for the change or pull request that once looked like a fix.
//!
//! **An observation, a recommendation and a permission are three things.** What was seen once is told as seen then, and not as
//! a fact of now. What a run says or asks for is told as its words, and is no advice of Theseus's. What is suggested is a
//! button that is there, and does what it says when it is pressed.

use serde::{Deserialize, Serialize};

use crate::stage::{Stage, Why};
use crate::tasks::{TaskEvidence, TaskKind, TaskRecord, TaskState};
use crate::work::{WorkKind, WorkState, WorkView};
use crate::ConfirmRequest;

/// How the note begins of an item that the self loop parked because something of the root's looked like a fix for it. The
/// pipeline writes these and the rules here read them. A judge compared words, and once: none of them says that it is a fix,
/// or how it stands now.
pub const ROOT_ON_MAIN: &str =
    "a change on main, in a version you do not run yet, looked like a fix for the same problem";
pub const ROOT_OPEN: &str = "an open pull request looked like a fix for the same problem";
pub const ROOT_DECLINED: &str =
    "a pull request that looked like a fix for the same problem had been closed without being merged";
/// The same three in records of before Dec 29, which said more than was known.
const ROOT_BEFORE: [&str; 3] = [
    "it is on main already, in a version you do not run yet",
    "a pull request for it is open",
    "a pull request for it was closed without being merged",
];

/// What the backlog says of an item that the self loop filed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Filed {
    /// It is set aside, by the rule that `self.retry` itself asks: it can be brought back.
    pub set_aside: bool,
    /// The backlog holds it, so that a Done and a Won't do can close it.
    pub held: bool,
    /// The loop found the fault itself: a Won't do on it is remembered, and the same fault is not filed again. An item that a
    /// person filed has a cause of its own, and can be filed again.
    pub mined: bool,
}

/// The button that does what is suggested.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum NeedsAct {
    /// `self.retry`: an item of the self loop's that was set aside is built after all.
    BringBack,
    /// `execution.dismiss`.
    Dismiss,
    /// `task.retry`.
    Retry,
    Start,
    Look,
    Done,
    Drop,
    /// Change its goal in his own words.
    Edit,
}

impl NeedsAct {
    /// What its button says.
    pub fn word(self) -> &'static str {
        use crate::stage::StageOffer as O;
        match self {
            NeedsAct::BringBack => "Bring it back",
            NeedsAct::Dismiss => "Dismiss",
            NeedsAct::Retry => "Retry",
            NeedsAct::Start => O::Start.word(),
            NeedsAct::Look => O::Look.word(),
            NeedsAct::Done => O::Done.word(),
            NeedsAct::Drop => O::Drop.word(),
            NeedsAct::Edit => "Edit",
        }
    }

    /// What pressing it does.
    pub fn does(self) -> &'static str {
        match self {
            NeedsAct::BringBack => "It goes back in the queue, and Theseus builds a fix for it.",
            NeedsAct::Dismiss => "It leaves this list. Its record and its transcript stay.",
            NeedsAct::Retry => "A new task starts from the same brief, with a budget of its own. You are asked once more first.",
            NeedsAct::Start => "It opens a sheet with the budget and room for a word of yours. Nothing starts until you press Start there.",
            NeedsAct::Look => "Theseus reads what it needs and tells you what it found. It changes nothing.",
            NeedsAct::Done => "It is closed as done. You can undo that.",
            NeedsAct::Drop => "It is closed and nobody works on it. You can undo that.",
            NeedsAct::Edit => "It opens the task's own words. Saving a new goal settles this.",
        }
    }

    /// The same for an item of the self loop's own list, whose Done and Won't do are the list's own and have no Undo.
    fn does_filed(self, f: Filed) -> &'static str {
        match self {
            NeedsAct::Drop if f.mined => "It is closed, and Theseus remembers that you do not want it: the same fault is not filed again. There is no Undo.",
            NeedsAct::Drop => "It is closed and nobody works on it. It can be filed again. There is no Undo.",
            NeedsAct::Done if f.mined => "It is closed as done. If the same fault is seen again, it can be filed again. There is no Undo.",
            NeedsAct::Done => "It is closed as done. It can be filed again. There is no Undo.",
            _ => self.does(),
        }
    }
}

/// A suggested button: which, its word, and what it does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct NeedsPress {
    pub act: NeedsAct,
    pub word: String,
    pub does: String,
}

/// Why a row waits for the owner, in three parts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct NeedsReason {
    /// What this is and what happened: `Parked by Theseus: a test that sometimes fails`.
    pub what: String,
    /// Why, from the record, in a sentence; that it gives no reason, where it gives none.
    pub why: String,
    /// What Theseus suggests, and why.
    pub suggest: String,
    /// The button for that; none where only he can choose, or where waiting is the advice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub press: Option<NeedsPress>,
    /// What else can be pressed that no list of answers beside it has: to bring back what was set aside.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<NeedsPress>,
    /// What the answers beside it do here, where that is not what they do to any other task: a Won't do that is remembered.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub answers: Vec<NeedsPress>,
    /// It is of the self loop's own list: its Done and Won't do are sent as `own_settle`, and not as a task's.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own: bool,
}

impl NeedsPress {
    fn of(act: NeedsAct) -> Self {
        NeedsPress {
            act,
            word: act.word().into(),
            does: act.does().into(),
        }
    }
}

impl NeedsReason {
    fn new(
        what: impl Into<String>,
        why: impl Into<String>,
        suggest: impl Into<String>,
        act: Option<NeedsAct>,
    ) -> Self {
        NeedsReason {
            what: what.into(),
            why: why.into(),
            suggest: suggest.into(),
            press: act.map(NeedsPress::of),
            also: Vec::new(),
            answers: Vec::new(),
            own: false,
        }
    }

    /// Its buttons, for an item that the self loop filed.
    fn filed(mut self, f: Filed) -> Self {
        for p in self.press.iter_mut().chain(&mut self.also) {
            p.does = p.act.does_filed(f).into();
        }
        let led = self.press.as_ref().map(|p| p.act);
        self.answers = [NeedsAct::Done, NeedsAct::Drop]
            .into_iter()
            .filter(|a| Some(*a) != led)
            .map(|act| NeedsPress {
                does: act.does_filed(f).into(),
                ..NeedsPress::of(act)
            })
            .collect();
        self.own = true;
        self
    }

    /// The button for `act` that the page draws for it, with what it does.
    pub fn press_of(&self, act: NeedsAct) -> Option<&NeedsPress> {
        (self.press.iter().chain(&self.also).chain(&self.answers)).find(|p| p.act == act)
    }

    /// Bringing it back is offered beside the suggestion.
    fn or_back(mut self) -> Self {
        self.also.push(NeedsPress::of(NeedsAct::BringBack));
        self
    }

    /// The same with another suggestion.
    pub fn suggesting(self, suggest: &str, act: Option<NeedsAct>) -> Self {
        Self::new(self.what, self.why, suggest, act)
    }

    /// The same with other words for why.
    pub fn because(mut self, why: &str) -> Self {
        self.why = why.into();
        self
    }
}

const NO_REASON: &str = "The record does not say why.";
/// What Theseus says of a run that it stopped for him.
pub const YOU_STOPPED: &str =
    "You stopped Theseus while it worked on this, so the work is not finished.";

/// Another's words, said to be theirs: `The run reported: "..."`. None where nothing readable is left of them.
fn said_by(who: &str, words: &str) -> Option<String> {
    let w = plainly(words)?;
    Some(format!(
        "{who}: \u{201c}{}\u{201d}",
        w.trim_end_matches('.')
    ))
}

/// How a run ended that still asks for him.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fell {
    Failed,
    Blocked,
    OutOfBudget,
}

impl Fell {
    /// From an execution's state, as `TaskInfo` and a view's report name it.
    pub fn named(s: &str) -> Option<Fell> {
        match s {
            "failed" => Some(Fell::Failed),
            "blocked" => Some(Fell::Blocked),
            "budget_exhausted" => Some(Fell::OutOfBudget),
            _ => None,
        }
    }
}

/// Whether the message names something that passes by itself. A guess from words, so a narrow one: what is refused, denied or
/// gone for good is none, whatever else the message says, and what is not known is not guessed.
fn passing(reason: &str) -> bool {
    let r = reason.to_lowercase();
    const LASTS: &[&str] = &[
        "forbid",
        "denied",
        "revoked",
        "permanent",
        "unauthori",
        "not allowed",
        "invalid",
        "credential",
        "expired",
        "budget",
    ];
    const PASSES: &[&str] = &[
        "timed out",
        "timeout",
        "overloaded",
        "rate limit",
        "connection reset",
        "connection closed",
        "connection lost",
        "daemon restarted",
        "temporarily unavailable",
        "service unavailable",
    ];
    !LASTS.iter().any(|w| r.contains(w)) && PASSES.iter().any(|w| r.contains(w))
}

/// A task's or a conversation's run, or a job, that ended badly. `reason` is what the record gives; `limit_usd` what it
/// might spend.
pub fn of_failure(
    kind: WorkKind,
    how: Fell,
    reason: Option<&str>,
    limit_usd: Option<f64>,
) -> NeedsReason {
    use NeedsAct::{Dismiss, Retry};
    let noun = match kind {
        WorkKind::Task => "task",
        WorkKind::Job => "job",
        _ => "conversation",
    };
    if how == Fell::OutOfBudget {
        return NeedsReason::new(
            format!("Out of budget: a {noun} stopped early"),
            match limit_usd.filter(|l| *l > 0.0) {
                Some(l) => format!("It reached its limit of ${l:.2} before it was finished."),
                None => "It reached its spending limit before it was finished.".into(),
            },
            "Note it and dismiss it. If you still want the work, ask for it with a larger limit: nothing here shows how much more it needs.",
            Some(Dismiss),
        );
    }
    let what = match (how, kind) {
        (Fell::Blocked, _) => format!("Blocked {noun}: it could not go on"),
        (_, WorkKind::Conversation) => "Failed turn in a conversation".into(),
        _ => format!("Failed {noun}"),
    };
    let said = reason.and_then(|r| said_by("The run reported", r));
    let quotes = said.is_some();
    let (suggest, act) = match (how, kind, quotes) {
        (_, WorkKind::Conversation, true) => {
            ("Read what it reported, then dismiss it. To go on, write in it again.", Some(Dismiss))
        }
        (_, _, false) => (
            "Look at the end of its transcript if you want to know more, then dismiss it.",
            Some(Dismiss),
        ),
        (Fell::Blocked, WorkKind::Task, _) => (
            "Check what it reported. If that is so and you still want the work, settle it first and then try it again; if not, dismiss it.",
            None,
        ),
        (Fell::Failed, WorkKind::Task, _) if passing(reason.unwrap_or_default()) => (
            "Try it again. The message reads like something that passes by itself, though nothing here proves it.",
            Some(Retry),
        ),
        _ => (
            "Read what it reported, then dismiss it. Nothing here shows whether another try would go better.",
            Some(Dismiss),
        ),
    };
    NeedsReason::new(what, said.unwrap_or_else(|| NO_REASON.into()), suggest, act)
}

/// What a title is about, where the title itself is no plain words.
fn about(title: &str) -> Option<&'static str> {
    title
        .starts_with("Flaky test")
        .then_some("a test that sometimes fails")
}

fn with_about(what: &str, title: &str, else_: Option<&str>) -> String {
    match about(title).or(else_) {
        Some(a) => format!("{what}: {a}"),
        None => what.to_string(),
    }
}

/// An item parked because something of the root's looked like a fix for it: what was seen then, and no more.
fn of_root(parked: String, note: &str, at: &str) -> NeedsReason {
    use NeedsAct::BringBack;
    let at = named_at(at);
    let is =
        |now: &str, before: usize| note.starts_with(now) || note.starts_with(ROOT_BEFORE[before]);
    if is(ROOT_ON_MAIN, 0) {
        return NeedsReason::new(
            parked,
            format!("When this was parked, a change on main{at} looked like a fix for the same problem. Nobody has checked that it is one."),
            "Look at that change. If it fixes this, choose Done. If it does not, bring this back.",
            None,
        )
        .or_back();
    }
    if is(ROOT_OPEN, 1) {
        return NeedsReason::new(
            parked,
            format!("When this was parked, an open pull request{at} looked like a fix for the same problem. It may have been merged or closed since."),
            "Look at how that pull request stands now. Leave this here while it is open; bring this back if it was closed, or is about something else.",
            None,
        )
        .or_back();
    }
    if is(ROOT_DECLINED, 2) {
        return NeedsReason::new(
            parked,
            format!("When this was parked, a pull request{at} that looked like a fix for the same problem had been closed without being merged. That does not say that no other fix is coming."),
            "Bring it back if the fault still bothers you: nothing seen then would fix it.",
            Some(BringBack),
        );
    }
    let said = said_by("The record says", note);
    NeedsReason::new(
        parked,
        said.unwrap_or_else(|| NO_REASON.into()),
        "Bring it back if you want it built all the same.",
        Some(BringBack),
    )
}

/// Which change or pull request it was: ` (commit 1a2b3c4d)`; nothing for an address that is neither.
fn named_at(at: &str) -> String {
    let digits = |n: &str| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit());
    if let Some((_, n)) = at.rsplit_once("/pull/").filter(|(_, n)| digits(n)) {
        return format!(" (number {n})");
    }
    match at.len() >= 7 && at.chars().all(|c| c.is_ascii_hexdigit()) {
        true => format!(" (commit {at})"),
        false => String::new(),
    }
}

/// An item that Theseus parked, or that waits for a person: what its evidence says, the newest first. `filed` is what the
/// backlog says of one that the self loop filed: no other record is read by the loop's marks, whatever it holds.
pub fn of_waiting(t: &TaskRecord, filed: Option<Filed>) -> NeedsReason {
    match filed {
        Some(f) if f.held => of_filed(t, f).filed(f),
        // Nothing here can close what the backlog has let go of, so nothing is offered.
        Some(_) => NeedsReason::new(
            "Waiting for you: something on Theseus's list for improving itself",
            noted(t).unwrap_or_else(|| NO_REASON.into()),
            "Ask Theseus about it in a conversation: nothing on this page can settle it.",
            None,
        ),
        None => of_other(t),
    }
}

/// What the record says since it was last tried: an older word of it is not why it waits now.
fn since(t: &TaskRecord) -> impl Iterator<Item = &TaskEvidence> {
    (t.evidence.iter().rev()).take_while(|e| e.identity != "retried:owner")
}

/// The newest note since then, said to be the record's.
fn noted(t: &TaskRecord) -> Option<String> {
    said_by("The record says", since(t).find_map(|e| e.note.as_deref())?)
}

fn of_filed(t: &TaskRecord, f: Filed) -> NeedsReason {
    // Only what the loop mined was found by it: the rest a person filed.
    let fault = Some(match f.mined {
        true => "a fault Theseus found in itself",
        false => "something on Theseus's list for improving itself",
    });
    let parked = with_about("Parked by Theseus", &t.title, fault);
    if f.set_aside {
        let of = |is: &dyn Fn(&str) -> bool| since(t).find(|e| is(&e.identity));
        // The address it was seen at follows, and the note says the same of it.
        let root = of(&|i| i.strip_prefix("at-root:").is_some_and(|at| !at.is_empty()));
        if let Some((e, note)) = root.and_then(|e| Some((e, e.note.as_deref()?))) {
            let at = e.identity.strip_prefix("at-root:").unwrap_or_default();
            return of_root(parked, note, at);
        }
        let aside = of(&|i| i == "set-aside:owner");
        // Its note is the owner's own words, or the loop's where he gave none.
        let said = aside
            .and_then(|e| e.note.as_deref())
            .filter(|n| *n != "set aside by the owner")
            .and_then(plainly);
        return NeedsReason::new(
            with_about("Set aside by you", &t.title, fault),
            match said {
                Some(w) => format!("You set it aside: {w}"),
                None => "You set it aside, and gave no reason.".into(),
            },
            "Bring it back when you want it fixed. Until then nothing is built, and it stays here.",
            Some(NeedsAct::BringBack),
        );
    }
    let mint = |i: &str| {
        i.strip_prefix("owner-card:the tool would need ")
            .map(str::to_string)
    };
    if let Some(needs) = since(t).find_map(|e| mint(&e.identity)) {
        let needs = match (needs.contains("network"), needs.contains("secret")) {
            (true, true) => "the network and a secret",
            (_, true) => "a secret",
            (true, _) => "the network",
            _ => "something it may not have",
        };
        return NeedsReason::new(
            "Parked by Theseus: a tool it wanted to make for itself",
            format!("The tool would need {needs}, and a tool Theseus makes for itself may never ask for that."),
            "Choose Won't do. Nothing can build it as it is; if you want such a tool, ask for it in a conversation.",
            Some(NeedsAct::Drop),
        );
    }
    if since(t).any(|e| e.identity.strip_prefix("parked:") == Some(t.id.as_str())) {
        return NeedsReason::new(
            parked,
            "Two fixes were built for it, and the review turned both down.",
            "Choose Won't do if you can live with the fault. Nothing here shows that a third try would end otherwise.",
            Some(NeedsAct::Drop),
        );
    }
    // The loop's own is no task that he can hand out.
    let (what, none) = match t.state {
        TaskState::Proposed => (
            "Proposed task: it waits for your yes",
            "Nobody has said yes to it yet.",
        ),
        _ => (
            "Waiting for you",
            "The record does not say what it waits for.",
        ),
    };
    let said = noted(t).filter(|_| t.state != TaskState::Proposed);
    NeedsReason::new(
        with_about(what, &t.title, fault),
        said.unwrap_or_else(|| none.into()),
        match f.mined {
            true => "Read its goal below. Choose Done if the fault is gone. Won't do closes it for good: the same fault is not filed again.",
            false => "Read its goal below, then close it as done or choose Won't do.",
        },
        None,
    )
}

fn of_other(t: &TaskRecord) -> NeedsReason {
    if t.kind == TaskKind::Project {
        return of_project();
    }
    if t.state == TaskState::Proposed {
        // Its state is the reason, and it is on the record.
        return NeedsReason::new(
            with_about("Proposed task: it waits for your yes", &t.title, None),
            "Nobody has said yes to it yet.",
            "Have Theseus do it if you want it. If not, choose Won't do.",
            Some(NeedsAct::Start),
        );
    }
    NeedsReason::new(
        with_about("Waiting for you", &t.title, None),
        noted(t).unwrap_or_else(|| "The record does not say what it waits for.".into()),
        "Read its goal below. If it is still wanted, have Theseus do it; if not, choose Won't do.",
        Some(NeedsAct::Start),
    )
}

/// A project that stands there for something in it.
pub fn of_project() -> NeedsReason {
    NeedsReason::new(
        "Project: something in it needs you",
        "A task in this project waits for your answer.",
        "Answer that task. The project itself needs nothing.",
        None,
    )
}

/// A change proposed to a task. `open`: its question can still be answered. `his`: the task is one he can edit and close.
pub fn of_change(abandon: bool, open: bool, his: bool) -> NeedsReason {
    let change = match abandon {
        true => "Theseus asked to drop this task",
        false => "Theseus asked to change what this task is for",
    };
    if open {
        return NeedsReason::new(
            match abandon {
                true => "Task change: may Theseus drop this task?",
                false => "Task change: may Theseus change its goal?",
            },
            format!("{change}, and may not do that without your yes."),
            match abandon {
                true => "Accept only if you no longer want the work. Decline leaves the task as it is.",
                false => "Compare the old words and the new, and accept only if the new ones say what you want. Decline leaves the task as it is.",
            },
            None,
        );
    }
    let why = format!("{change}, but the question has gone, so it can no longer be answered. The task is unchanged.");
    let what = "Task change: its question has gone";
    match (his, abandon) {
        (true, true) => NeedsReason::new(
            what,
            why,
            "Choose Won't do if you agree with dropping it. If not, say whose it is, and this is settled.",
            Some(NeedsAct::Drop),
        ),
        (true, false) => NeedsReason::new(
            what,
            why,
            "If you want the change, write the new goal yourself. That settles this.",
            Some(NeedsAct::Edit),
        ),
        (false, _) => NeedsReason::new(
            what,
            why,
            "Ask for the change again in the task's conversation, if you still want it.",
            None,
        ),
    }
}

/// A proposed change of a task's budget: from what to what, as the card has them.
fn of_new_budget(before: &str, after: &str) -> NeedsReason {
    NeedsReason::new(
        "Task change: may Theseus change its budget?",
        format!("Theseus asked to change this task's budget from {before} to {after}, and may not do that without your yes."),
        format!("Accept only if the work is worth up to {after} in all. Decline leaves the budget as it is."),
        None,
    )
}

/// A run at its spend limit: a raise to an exact figure where one is offered, else a reset of what it spent. `stops`: its
/// No ends the task.
fn of_budget(b: &crate::BudgetAsk, stops: bool) -> NeedsReason {
    let (spent, limit) = (b.spent_usd, b.limit_usd);
    let no = match stops {
        true => "Stop ends the task where it is.",
        false => "Decline ends nothing: it keeps waiting.",
    };
    match b.go_on_usd {
        Some(to) => NeedsReason::new(
            "Budget: it asks for a higher limit",
            format!("It has spent ${spent:.2} of its ${limit:.2} limit, and asks for a limit of ${to:.2}."),
            format!("Let it go on only if the work is worth up to ${to:.2} in all. {no}"),
            None,
        ),
        None => NeedsReason::new(
            "Budget: it reached its limit, and asks to start the count again",
            format!("It has spent ${spent:.2} of its ${limit:.2} limit. Its next step sets aside ${:.2}.", b.needed_usd),
            format!("Reset only if the work is worth up to ${limit:.2} more: the limit stays, and the count goes back to $0. {no}"),
            None,
        ),
    }
}

/// A question on a card. `ask`: Theseus asks him to choose, and nothing is held for a permission.
pub fn of_question(c: &ConfirmRequest, ask: bool) -> NeedsReason {
    if let Some(ch) = &c.change {
        return match ch.field.as_str() {
            "budget" => of_new_budget(&ch.before, &ch.after),
            f => of_change(f == "abandon", true, true),
        };
    }
    let plain = c.plain.as_ref();
    if let Some(b) = &c.budget {
        // Its No is a stop only where the card says so: elsewhere the run is left waiting.
        let stops = c.options.iter().any(|o| o.id == "stop");
        return of_budget(b, stops);
    }
    let said = plain
        .and_then(|p| [&p.why, &p.held].into_iter().find_map(|w| plainly(w)))
        .or_else(|| plainly(without_layer(&c.reason)));
    if ask {
        return NeedsReason::new(
            "Question: Theseus needs you to choose",
            said.unwrap_or_else(|| "The choice is yours, and it waits for it.".into()),
            "Pick an answer, or write your own. The work waits until you do.",
            None,
        );
    }
    NeedsReason::new(
        "Approval: Theseus wants to do something and may not without your yes",
        said.unwrap_or_else(|| NO_REASON.into()),
        "Read what it would do, and approve only if you expected it. Nothing is done until you answer; decline stops only this step.",
        None,
    )
}

/// A policy's reason without the number of the rule set it comes from (`layer 2: `), which says nothing to him.
fn without_layer(reason: &str) -> &str {
    match reason
        .strip_prefix("layer ")
        .and_then(|r| r.split_once(": "))
    {
        Some((n, rest)) if n.chars().all(|c| c.is_ascii_digit()) => rest,
        _ => reason,
    }
}

/// Any other thing on the board that needs him: a routine, a watch, a job, or a run that waits with no card to answer.
pub fn of_view(v: &WorkView) -> NeedsReason {
    let reason = (v.report.as_ref()).and_then(|r| r.reason.as_deref().or(r.first_line.as_deref()));
    let ended = v.report.as_ref().map(|r| r.outcome.as_str());
    let how = match v.state {
        WorkState::Failed => Some(ended.and_then(Fell::named).unwrap_or(Fell::Failed)),
        _ if v.question.is_none() => ended.and_then(Fell::named),
        _ => None,
    };
    if let (Some(how), WorkKind::Task | WorkKind::Conversation | WorkKind::Job) = (how, v.kind) {
        return of_failure(v.kind, how, reason, v.cost.as_ref().map(|c| c.limit_usd));
    }
    let said = reason.and_then(|r| said_by("The run reported", r));
    let why = said
        .or_else(|| plainly(&v.attention.label))
        .unwrap_or_else(|| NO_REASON.into());
    match v.kind {
        WorkKind::Routine => NeedsReason::new(
            "Routine: its last run did not finish",
            why,
            "Open that run and see what stopped it. The routine runs again at its next time by itself.",
            None,
        ),
        WorkKind::Watch => NeedsReason::new(
            "Watch: it needs you",
            why,
            "Open it and see what it found.",
            None,
        ),
        WorkKind::Task | WorkKind::Conversation => NeedsReason::new(
            "Waiting for you, with no card to answer",
            why,
            "Open its conversation and write to it: that is what it waits for.",
            None,
        ),
        _ => NeedsReason::new("Waiting for you", why, "Open it to see what it is about.", None),
    }
}

impl Why {
    /// Why a task that waits for him stands as it does, and what is suggested; none for one that asks him nothing. `title`
    /// is the task's own, and `mask` hides what is secret in a record's words: it is asked before any of them is changed or cut.
    pub fn reason(&self, title: &str, mask: &dyn Fn(&str) -> String) -> Option<NeedsReason> {
        if !self.asks() {
            return None;
        }
        let plainly = |t: &str| plainly(&mask(t));
        let said_by = |who: &str, t: &str| said_by(who, &mask(t));
        let quoted = |t: &str| match plainly(t) {
            Some(t) => format!("\u{201c}{}\u{201d}", t.trim_end_matches('.')),
            None => "a task".into(),
        };
        Some(match self {
            Why::Unsaid => NeedsReason::new(
                with_about("Unassigned to-do", title, None),
                "It was written down, and nobody said whether you or Theseus should do it.",
                "Let Theseus look into it first: that costs little, and shows what the work would take.",
                Some(NeedsAct::Look),
            ),
            Why::Stopped => NeedsReason::new(
                with_about("Stopped run", title, None),
                "Its run stopped before the task was settled. The record does not say more.",
                "Start it again if you still want it. If not, choose Won't do.",
                Some(NeedsAct::Start),
            ),
            Why::Back => NeedsReason::new(
                with_about("Finished run: is the task done?", title, None),
                "Theseus's run ended without saying whether the task is done.",
                "Read its report, and choose Done if it is. If not, have Theseus go on with it.",
                Some(NeedsAct::Done),
            ),
            // Its own request, and no advice of Theseus's: what is asked for may be wrong, or not his to give.
            Why::Needs(what) => {
                let r = |why: String| {
                    NeedsReason::new(
                        with_about("Blocked task: it asks you for something", title, None),
                        why,
                        "Check that request before you answer it: it is the task's own, and not Theseus's advice. If it is right, have Theseus go on, and write your answer in the sheet that opens. If not, choose Won't do.",
                        None,
                    )
                };
                match said_by("The task says it needs", what) {
                    Some(w) => r(w),
                    None => r(NO_REASON.into()),
                }
            }
            Why::DeadWait(on, how) => NeedsReason::new(
                with_about("Blocked task: what it waited for will not come", title, None),
                format!("It waited for {}, which {}.", quoted(on), how.trim_end_matches('.')),
                "Go on without that, if the task still makes sense. If it does not, choose Won't do.",
                Some(NeedsAct::Start),
            ),
            Why::AsksFirst(asks) => NeedsReason::new(
                with_about("Task for Theseus: it asks before it starts", title, None),
                plainly(asks).unwrap_or_else(|| NO_REASON.into()),
                "Say yes if you still want it. The budget is shown before anything starts.",
                Some(NeedsAct::Start),
            ),
            Why::RunAsks => NeedsReason::new(
                with_about("Running task: it asks you something", title, None),
                "Its run stopped to ask you, and goes on when you answer.",
                "Answer it in its conversation.",
                None,
            ),
            Why::Marked => NeedsReason::new(
                with_about("Blocked task", title, None),
                "It is marked as blocked, and nobody works on it. The record does not say what blocks it.",
                "Have Theseus do it if it is still wanted. If not, choose Won't do.",
                Some(NeedsAct::Start),
            ),
            Why::ChangeWaits => of_change(false, false, true),
            Why::Ended(Stage::Failed, why) => {
                let suggest = match passing(why) {
                    true => "Try it again. The message reads like something that passes by itself, though nothing here proves it.",
                    false => "Read why it failed. Try again only with what it lacked: the sheet has room for a word of yours. Otherwise choose Won't do.",
                };
                let said = said_by("The record of its last try says", why);
                NeedsReason::new(
                    with_about("Failed task", title, None),
                    said.unwrap_or_else(|| NO_REASON.into()),
                    suggest,
                    Some(NeedsAct::Start),
                )
            }
            _ => return None,
        })
    }
}

/// The most of a record's own words that a sentence here gives.
const WHY_MAX: usize = 220;

/// A record's own words as a plain sentence: the first line that says something, with what is no plain word (an id, a path,
/// a link, a name out of the code) named for what it is or left out. None where nothing readable is left.
///
/// A known secret must be masked before it comes here: a cut here falls between words and knows no values.
pub fn plainly(text: &str) -> Option<String> {
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| l.chars().any(char::is_alphabetic))?;
    let mut out = String::new();
    let mut last = String::new();
    let mut cut = false;
    for token in line.split_whitespace() {
        let word = word_of(token);
        // Two files in a row are one mention.
        if word.is_empty() || (word.starts_with("a ") && word == last) {
            continue;
        }
        if out.chars().count() + word.chars().count() + 1 > WHY_MAX {
            cut = true;
            break;
        }
        if !out.is_empty() && word.chars().any(char::is_alphanumeric) {
            out.push(' ');
        }
        out.push_str(&word);
        last = word;
    }
    let out = out
        .trim_matches(|c: char| c.is_whitespace() || ":;,-".contains(c))
        .to_string();
    if !out.chars().any(char::is_alphabetic) {
        return None;
    }
    let mut chars = out.chars();
    let first = chars.next()?;
    let mut out: String = first.to_uppercase().chain(chars).collect();
    if cut {
        out.push('\u{2026}');
    } else if !out.ends_with(['.', '!', '?', '\u{2026}']) {
        out.push('.');
    }
    Some(out)
}

/// One word of [`plainly`], with the marks around it.
fn word_of(token: &str) -> String {
    let token = token.replace(['`', '*'], "");
    let inner = |c: char| c.is_alphanumeric() || "/~$_-#.".contains(c);
    let start = token.find(inner).unwrap_or(token.len());
    let rest = &token[start..];
    let end = rest
        .rfind(|c: char| c.is_alphanumeric() || "/_$%".contains(c))
        .map_or(0, |i| {
            i + rest[i..].chars().next().map_or(1, char::len_utf8)
        });
    let (before, core, after) = (&token[..start], &rest[..end], &rest[end..]);
    let named = match core {
        "" => return token.clone(),
        c if is_link(c) => "a web page".to_string(),
        c if c.contains("::") || c.contains("->") => "a part of the code".into(),
        c if is_id(c) => return after.trim_matches(['(', ')', '[', ']', '"', '\'']).into(),
        c if is_file(c) => "a file".into(),
        c if is_dotted(c) => "a tool".into(),
        c if c.starts_with("--") => "an option".into(),
        c => c.trim_matches('_').replace('_', " "),
    };
    format!("{before}{named}{after}")
}

fn is_link(w: &str) -> bool {
    w.starts_with("http://") || w.starts_with("https://")
}

/// `tsk_01a2…`, or a commit's or a digest's hex.
fn is_id(w: &str) -> bool {
    let tail = |t: &str| t.len() >= 6 && t.chars().all(|c| c.is_ascii_alphanumeric());
    let digit = |t: &str| t.chars().any(|c| c.is_ascii_digit());
    let hex = w.len() >= 7 && w.chars().all(|c| c.is_ascii_hexdigit());
    let named =
        (w.split_once('_')).is_some_and(|(p, t)| (2..=6).contains(&p.len()) && tail(t) && digit(t));
    named || (hex && digit(w) && w.chars().any(|c| c.is_ascii_alphabetic()))
}

fn is_file(w: &str) -> bool {
    const ENDS: &[&str] = &[
        "rs", "ts", "tsx", "js", "py", "sh", "toml", "json", "jsonl", "md", "log", "lock", "yml",
        "yaml", "txt", "html", "css", "sock", "redb",
    ];
    let name = w.rsplit('/').next().unwrap_or(w);
    // `lib.rs:44` too.
    let name = name.split(':').next().unwrap_or(name);
    let ext = (name.rsplit_once('.')).is_some_and(|(n, e)| !n.is_empty() && ENDS.contains(&e));
    ext || w.starts_with('/') && w.len() > 1
        || w.starts_with("~/")
        || w.starts_with("./")
        || w.matches('/').count() >= 2
}

/// A tool's or a method's name: `proc.run`. An abbreviation, a number and a site's name are none.
fn is_dotted(w: &str) -> bool {
    const SITES: &[&str] = &["com", "org", "net", "io", "dev"];
    let parts: Vec<&str> = w.split('.').collect();
    let plain = |p: &&str| p.len() >= 2 && p.chars().all(|c| c.is_ascii_lowercase() || c == '_');
    parts.len() >= 2 && parts.iter().all(plain) && !parts.last().is_some_and(|l| SITES.contains(l))
}

#[cfg(test)]
#[path = "tests_needs_reason.rs"]
mod tests;
