//! A change to the owner's task in his own current words, without a card
//! (issue 44; the design's §7, "changing its objective", and the owner's
//! decision 6). The gate the build already has stays the one gate: the
//! objective and acceptance are the owner's layer, every edit is a version
//! under compare-and-set, and a model's change is a proposal that waits for
//! his yes on a card. This module says when the card is not needed,
//! and keeps the words behind each change.
//!
//! **His own newest message, added whole to the objective as it stands, needs no card**, whether it narrows the task, adds to
//! it or redirects it (issue 176, and the owner's word of 2026-12-28: a card that asks him to approve what he has just
//! typed asks nothing). The change is made, he is told, and it has Undo as every change of a task has (`project::acts`).
//! The conversation model asks for it through `task.update` with an empty patch and the change's kind; which message it
//! is, is the harness's to say, his newest ([`Records::said`]), and so is the text (`tools::in_his_words`): no word of it
//! is the model's. The kind is the model's own label and decides nothing. What decides is an independent typed judgment of
//! this exact message, `task_words.v2`'s, asked at the call's gate and kept for the message ([`judged_change`];
//! `judged.rs` says when it is asked): that it is a change to this very task. With the pack off or rolled back every
//! change keeps its card (`off`). The checks of [`decide`]:
//!
//! - the judgment names exactly this task, this version, and `restricts`, `adds` or `redirects`, at the pack's act band
//!   (anything else the judge says, another task among it, is `unsure`);
//! - the kind is one that `task.update` offers, and the call changes nothing beside the objective or acceptance;
//! - this is not a task's own session; the call names the whole id; the version it names is the newest, and his message is
//!   not older than it;
//! - the other live runs of the conversation are those that were there before Jev was asked, each at its version then
//!   (`judged::rivals`), here and again under the task's lock: one that changed, ended or began may be what he meant;
//! - nothing the turn admitted since the current exchange opened came from outside or from another person
//!   (`judged::outside_since`), and the session is not flagged steered. A page or a task's report from before his message
//!   does not count: it can sway the model's choice of task, and never the judgment. Where there is one, the judgment reads
//!   of the task only what it is for, which must be his own word (`judged::his_goal`), not the title or lines a model may
//!   have written after it; and his message must be surely no change to any other live run of the conversation
//!   (`judged::only_this`), or the judgment is kept as `unsure`;
//! - the message carries the owner's mark (`exchange::mark`), in person, and is of the current exchange of this very
//!   session;
//! - his message has not authorised a change already: its one-use receipt (`task.receipt.<node>`) is not spent, for this
//!   task or any other;
//! - the owner is alone here, as [`present_in_person`] says (a channel, an agent's process at the terminal, an unreadable
//!   mark: not alone);
//! - the objective stays as it was, word for word, and gains his whole message, never a part the model chose: words that
//!   are not his cannot ride an "ok" of his, and a part of his words cannot be taken out of what he said ("delete the old
//!   charts" from "don't delete the old charts"). The text is the one the harness builds of the record and the stored
//!   message ([`with_his`]), to the letter: no space, stop or joining mark may differ, whoever wrote the call;
//! - acceptance is what done means, and only a narrowing touches it with no card: one line more, his very message, where
//!   the kind and the judgment both say that it narrows;
//! - one message changes one of the two. A call that puts it in both asks: it would say one thing twice, and the judgment is
//!   of one change.
//!
//! The change's `task.updated` row names his message, never its text, and says the kind that the judgment gave; a
//! proposal that said its kind and fell to the card says why in its `task.change_proposed` row (`words`), so the cards are
//! counted. A pause is not offered by `task.update`: the owner's own `task.pause` is the durable one.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use theseus_memory::gate::Present;

use super::TaskRecord;
use crate::exchange::{Exchange, OwnerMark, OWNER};
use crate::toolrun::TurnCtx;

/// The shortest message of his that is added, in characters.
pub const QUOTE_MIN: usize = 3;

/// What a proposed change does to the owner's task, as the model declares it.
/// `pauses` and `resumes` are read, never offered: the tool's schema names
/// the other three, and a call that says either keeps its card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Narrows,
    Pauses,
    /// The undo of a pause.
    Resumes,
    Widens,
    Replaces,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Narrows => "narrows",
            Kind::Pauses => "pauses",
            Kind::Resumes => "resumes",
            Kind::Widens => "widens",
            Kind::Replaces => "replaces",
        }
    }
}

/// What an independent judge said one message of the owner's asks of one
/// task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    /// It narrows the task's objective: less, never more or other.
    Restricts,
    Pauses,
    Resumes,
    /// It adds to the task (the judge's `adds`).
    Widens,
    /// It corrects or changes what the task is to do (`redirects`).
    Replaces,
    /// The judge was shown less than the whole message or task: its answer
    /// cannot authorise the whole of either.
    Clipped,
    /// The judge could not tell, said that the message is no change to this
    /// task (another task, a question, someone else's words), or answered
    /// under its act band.
    Unsure,
}

impl Operation {
    /// The kind of change his message makes when it is added to the task's
    /// objective; none for what is no such change.
    pub(super) fn adds_as(self) -> Option<Kind> {
        match self {
            Operation::Restricts => Some(Kind::Narrows),
            Operation::Widens => Some(Kind::Widens),
            Operation::Replaces => Some(Kind::Replaces),
            Operation::Pauses | Operation::Resumes | Operation::Clipped | Operation::Unsure => None,
        }
    }
}

/// The typed judgment a change without a card needs: recorded for this exact
/// message, naming exactly one task, the version it read, and the operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JudgedChange {
    pub node: String,
    pub task: String,
    pub base_version: u64,
    pub operation: Operation,
}

/// The judgment kept for the message `node` (`task.judged.<node>`): the
/// judge's, asked of his message and the one task `addressed_task` names,
/// never the proposing model's own word. None when none was asked, or it
/// cannot be read: the card.
pub fn judged_change(store: &crate::store::Store, node: &str) -> Option<JudgedChange> {
    super::judged::judged(store, node)
        .ok()
        .flatten()
        .map(|j| j.change)
}

/// Why a change falls to the card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// The turn read no message of his (or one waits that it has not read), or the call says no kind.
    NoWords,
    /// No independent judgment is recorded for his message.
    NoJudgment,
    /// The judge read a clipped message or task.
    Clipped,
    /// The judgment names another task or another version, or does not say
    /// that the message is a change to this one.
    Misjudged,
    /// A pause or a resume; or a widening or a replacement that is more than his whole message after the objective.
    Kind(Kind),
    /// A task's own session.
    TaskSession,
    /// The call names the task by less than its whole id.
    NotOneTask,
    /// The version named is not the newest, or his words are older than it.
    Stale,
    /// Text from outside was read since his last message.
    Outside,
    /// No owner's mark for the message, or one that cannot be read.
    NotMarked,
    /// The mark says it was not the owner in person.
    NotHim,
    /// The message is not of this session's current exchange, or he has said more in it since.
    NotCurrent,
    /// The gate does not find the owner alone here.
    NotAlone,
    /// His message has authorised a change already (its receipt is spent),
    /// or the receipt cannot be read.
    Spent,
    /// Every check holds, but the judge that said so is off by now, or was
    /// when it was asked.
    Off,
    /// The change is not his message added, to the letter and in one place: it drops or rewrites some of the
    /// objective, or adds words that are not his.
    NotItsKind,
    /// The conversation's other live runs are not those that Jev was asked beside.
    OtherRuns,
}

impl Why {
    pub fn as_str(self) -> &'static str {
        match self {
            Why::NoWords => "no_words",
            Why::NoJudgment => "no_judgment",
            Why::Clipped => "clipped",
            Why::Misjudged => "misjudged",
            Why::Kind(Kind::Widens) => "widens",
            Why::Kind(Kind::Replaces) => "replaces",
            Why::Kind(_) => "kind",
            Why::TaskSession => "task_session",
            Why::NotOneTask => "not_one_task",
            Why::Stale => "stale",
            Why::Outside => "outside",
            Why::NotMarked => "not_marked",
            Why::NotHim => "not_him",
            Why::NotCurrent => "not_current",
            Why::NotAlone => "not_alone",
            Why::Spent => "spent",
            Why::Off => "off",
            Why::NotItsKind => "not_its_kind",
            Why::OtherRuns => "other_runs",
        }
    }
}

/// What a `task.update` call asks, as [`decide`] reads it.
#[derive(Debug, Clone, Default)]
pub struct Ask<'a> {
    /// The id as the call names it.
    pub named: &'a str,
    pub version: u64,
    pub said: Option<&'a str>,
    pub kind: Option<Kind>,
    pub objective: Option<&'a str>,
    pub acceptance: Option<&'a [String]>,
    /// It changes something beside the two (its title, its date).
    pub more: bool,
}

/// What [`decide`] reads beyond the call: each a read of a record, or the gate.
pub trait Evidence {
    /// The session the call runs in.
    fn session(&self) -> &str;
    /// A task's own session.
    fn is_task(&self) -> bool;
    /// The owner's mark of `node` (`exchange::mark`).
    fn mark(&self, node: &str) -> Result<Option<OwnerMark>>;
    /// The current exchange of the session (`exchange::exchange` of the turn).
    fn exchange(&self) -> Result<Option<Exchange>>;
    /// [`present_in_person`] for the message `mark` marks.
    fn present(&self, mark: &OwnerMark) -> Present;
    /// The newest message of a person in the session, when this turn read it and none waits to join the turn: the
    /// stored exchange holds one that joined only once the turn ends.
    fn newest(&self) -> Result<Option<String>>;
    /// The words of the message `node`.
    fn text(&self, node: &str) -> Result<Option<String>>;
    /// Text from outside was read since his last message.
    fn outside(&self) -> bool;
    /// The independent judgment recorded for the message `node`.
    fn judged(&self, node: &str) -> Option<JudgedChange>;
    /// The other live runs of the conversation are, now, those that were there before the judgment of `node` was asked,
    /// each as it was; `task` is the one it is about.
    fn same_others(&self, node: &str, task: &str) -> bool;
    /// The message `node` has authorised a change already, or its receipt
    /// cannot be read.
    fn spent(&self, node: &str) -> bool;
    /// The judgment of `node` was asked while its pack was on, and the ladder
    /// has it on now; false once it is rolled back or off.
    fn acting(&self, node: &str) -> bool;
}

/// What a message says, to tell whether it says anything: whitespace runs as one space, and the punctuation off its ends.
fn plain(s: &str) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    s.trim_matches(|c: char| c.is_whitespace() || ";,:.!-—–()\"'".contains(c))
        .to_string()
}

/// The one objective that his message `his` makes of `objective` with no card: all of it as it stands, `; `, and the
/// message as he wrote it. What the harness writes and what [`decide`] takes are both this. Only the white space after his
/// last word is left out, which no record of a task keeps.
pub(super) fn with_his(objective: &str, his: &str) -> String {
    let his = his.trim_end();
    match objective.trim().is_empty() {
        true => his.to_string(),
        false => format!("{objective}; {his}"),
    }
}

/// The one shape a change without a card has, to the letter: the objective that [`with_his`] builds, or the acceptance as it
/// stands with one line more, his very message; never both, nor anything beside. And of a size and form that an act on a
/// task writes as it is.
fn adds_his(rec: &TaskRecord, ask: &Ask<'_>, his: &str) -> bool {
    if ask.more || plain(his).chars().count() < QUOTE_MIN {
        return false;
    }
    let his_own = match (ask.objective, ask.acceptance) {
        (Some(new), None) => new == with_his(&rec.objective, his),
        (None, Some(new)) => {
            (new.split_last()).is_some_and(|(line, kept)| kept == rec.acceptance && line == his)
        }
        _ => false,
    };
    his_own && crate::project::acts::fits(ask.objective, ask.acceptance)
}

/// Whether `ask` applies to `rec` without a card, and what kind of change the
/// judgment says it is; why not otherwise. The call is the model's; every fact it rests on is read here, not taken from
/// it.
pub fn decide(ev: &dyn Evidence, rec: &TaskRecord, ask: &Ask<'_>) -> Result<Kind, Why> {
    let said = could(ev, rec, ask)?;
    // The meaning is never the proposing model's word: an independent
    // judgment of this very message must say it changes this very task.
    let Some(judged) = ev.judged(said) else {
        return Err(Why::NoJudgment);
    };
    if judged.operation == Operation::Clipped {
        return Err(Why::Clipped);
    }
    let of_this =
        judged.node == said && judged.task == rec.id && judged.base_version == rec.version;
    let Some(kind) = judged.operation.adds_as().filter(|_| of_this) else {
        return Err(Why::Misjudged);
    };
    if !ev.same_others(said, &rec.id) {
        return Err(Why::OtherRuns);
    }
    // What done means is his to say: only a narrowing adds to it here.
    match ask.acceptance.is_some() && kind != Kind::Narrows {
        true => Err(Why::Kind(kind)),
        false => Ok(kind),
    }
}

/// Every check but the judgment's: what is known before Jev is asked, so
/// that he is asked only of a change his answer can free of its card. The
/// message it is asked in.
pub fn could<'a>(ev: &dyn Evidence, rec: &TaskRecord, ask: &Ask<'a>) -> Result<&'a str, Why> {
    let (Some(said), Some(kind)) = (ask.said, ask.kind) else {
        return Err(Why::NoWords);
    };
    if matches!(kind, Kind::Pauses | Kind::Resumes)
        || (kind != Kind::Narrows && ask.acceptance.is_some())
    {
        return Err(Why::Kind(kind));
    }
    if ev.is_task() {
        return Err(Why::TaskSession);
    }
    if ask.named != rec.id {
        return Err(Why::NotOneTask);
    }
    if ask.version != rec.version {
        return Err(Why::Stale);
    }
    if ev.outside() {
        return Err(Why::Outside);
    }
    let mark = match ev.mark(said) {
        Ok(Some(m)) if m.node == said => m,
        _ => return Err(Why::NotMarked),
    };
    if !mark.in_person || mark.person().as_deref() != Some(OWNER) {
        return Err(Why::NotHim);
    }
    let current = match ev.exchange() {
        Ok(Some(ex)) => {
            ex.session_id == ev.session()
                && mark.ran_session == ev.session()
                && matches!(ev.newest(), Ok(Some(n)) if n == said)
        }
        _ => false,
    };
    if !current {
        return Err(Why::NotCurrent);
    }
    if mark.at_ms <= rec.updated_at_ms {
        return Err(Why::Stale);
    }
    if ev.spent(said) {
        return Err(Why::Spent);
    }
    if ev.present(&mark) != Present::OwnerAlone {
        return Err(Why::NotAlone);
    }
    let shaped = match ev.text(said) {
        Ok(Some(his)) => adds_his(rec, ask, &his),
        _ => false,
    };
    match (shaped, kind) {
        (true, _) => Ok(said),
        (false, Kind::Narrows) => Err(Why::NotItsKind),
        (false, _) => Err(Why::Kind(kind)),
    }
}

/// Whether `ask` applies now without a card: [`decide`], and its judge on,
/// when it was asked and now.
pub fn applies(ev: &dyn Evidence, rec: &TaskRecord, ask: &Ask<'_>) -> Result<Kind, Why> {
    let kind = decide(ev, rec, ask)?;
    match ask.said.is_some_and(|s| ev.acting(s)) {
        true => Ok(kind),
        false => Err(Why::Off),
    }
}

/// What the objective's rule reads of the owner's mark of one message.
pub trait OwnerMarks {
    /// Whether the owner typed `node` in person; none when no mark was
    /// written for it.
    fn in_person(&self, node: &str) -> Result<Option<bool>>;
}

impl OwnerMarks for crate::store::Store {
    fn in_person(&self, node: &str) -> Result<Option<bool>> {
        Ok(crate::exchange::mark(self, node)?.map(|m| m.in_person))
    }
}

/// Whether `target` is a surface where the owner can be alone: the terminal
/// and the web page (no target, or the ledger's `local…`), or a direct
/// conversation.
fn alone_surface(target: Option<&str>) -> bool {
    target.is_none_or(|t| t.starts_with("local") || t.starts_with("discord:dm:"))
}

/// Who is present for the message `node`, at `place` (today's reading),
/// arrived at `target` (before any thread routing), as the objective's rule
/// reads it ([`Why::NotAlone`]): the owner alone only where he typed it in
/// person, at a surface he can be alone at, in a place read as private. A
/// channel is never alone, whoever is in it; an agent's process at the
/// terminal is not alone; an unreadable mark is `Unknown`. This is authority
/// (the owner's own, in-person word), not privacy: it decides no context.
pub fn present_in_person(
    place: &theseus_memory::recall::Place,
    target: Option<&str>,
    node: &str,
    marks: &dyn OwnerMarks,
) -> Present {
    use theseus_memory::recall::Place;
    match place {
        Place::Unknown => return Present::Unknown,
        Place::Shared(_) => return Present::Shared,
        Place::Private => {}
    }
    if !alone_surface(target) {
        return Present::PrivateChannel;
    }
    match marks.in_person(node) {
        Ok(Some(true)) => Present::OwnerAlone,
        Ok(_) => Present::PrivateChannel,
        Err(e) => {
            tracing::warn!(node, error = %format!("{e:#}"),
                "the owner's mark cannot be read: he is not read as alone");
            Present::Unknown
        }
    }
}

/// [`Evidence`] for a turn's call: the store's records, [`present_in_person`].
pub struct Records<'a> {
    pub store: &'a crate::store::Store,
    pub kernel: &'a theseus_kernel::Kernel,
    /// The conversation's execution, whose runs are the others his words could be for.
    pub execution: &'a str,
    pub outbox: &'a crate::outbox::Outbox,
    pub session: &'a str,
    pub turn: &'a str,
    /// The class of the place the turn's words go to.
    pub class: crate::places::PlaceClass,
    pub task: bool,
    /// Something the turn admitted since his message came from outside or from another person
    /// (`judged::outside_since`), or the session is flagged steered.
    pub outside: bool,
    /// A message has come for the running turn, which has not read it yet.
    pub waiting: bool,
}

impl<'a> Records<'a> {
    /// The evidence of the call `tc` runs.
    pub fn of(tc: &'a TurnCtx<'a>) -> Self {
        let ex = crate::exchange::exchange(tc.store, tc.turn_id)
            .ok()
            .flatten();
        let outside =
            super::judged::outside_since(tc.store, tc.session_id, tc.turn_id, ex.as_ref());
        let steered = super::judged::steered(tc.store, tc.session_id) || super::judged::carried(tc);
        Self {
            store: tc.store,
            kernel: tc.kernel,
            execution: tc.execution_id,
            outbox: tc.outbox,
            session: tc.session_id,
            turn: tc.turn_id,
            class: tc.class,
            task: tc.task.is_some(),
            outside: outside || steered,
            waiting: (tc.steers.get(tc.session_id)).is_some_and(|s| s.pending()),
        }
    }

    /// The message a change of this turn is asked in: [`Evidence::newest`], none where it cannot be read.
    pub fn said(&self) -> Option<String> {
        self.newest().ok().flatten()
    }
}

impl Evidence for Records<'_> {
    fn session(&self) -> &str {
        self.session
    }

    fn is_task(&self) -> bool {
        self.task
    }

    fn mark(&self, node: &str) -> Result<Option<OwnerMark>> {
        crate::exchange::mark(self.store, node)
    }

    fn exchange(&self) -> Result<Option<Exchange>> {
        crate::exchange::exchange(self.store, self.turn)
    }

    fn present(&self, mark: &OwnerMark) -> Present {
        use theseus_memory::recall::Place;
        // Where the message arrived, before any thread routing: its own
        // session's target (none: the terminal or the web page).
        let Ok(target) = self.outbox.try_target(&mark.arrived_session) else {
            return Present::Unknown;
        };
        let place = match self.class {
            crate::places::PlaceClass::Private => Place::Private,
            crate::places::PlaceClass::Shared => {
                target.clone().map_or(Place::Unknown, Place::Shared)
            }
        };
        present_in_person(&place, target.as_deref(), &mark.node, self.store)
    }

    fn newest(&self) -> Result<Option<String>> {
        use crate::node::{Body, Origin};
        let said = |n: &crate::node::Node| {
            n.origin == Origin::Operator && matches!(n.body, Body::UserMessage { .. })
        };
        if self.waiting {
            return Ok(None);
        }
        let nodes = self.store.session_nodes(self.session)?;
        let newest = nodes.into_iter().rev().map(|(_, n)| n).find(said);
        Ok(newest
            .filter(|n| n.turn_id.as_deref() == Some(self.turn))
            .map(|n| n.id))
    }

    fn text(&self, node: &str) -> Result<Option<String>> {
        Ok(match self.store.get_node(node)? {
            Some((_, n)) if n.session_id == self.session => match n.body {
                crate::node::Body::UserMessage { text, .. } => Some(text),
                _ => None,
            },
            _ => None,
        })
    }

    fn outside(&self) -> bool {
        self.outside
    }

    fn judged(&self, node: &str) -> Option<JudgedChange> {
        judged_change(self.store, node)
    }

    fn same_others(&self, node: &str, task: &str) -> bool {
        let now = super::judged::rivals(self.store, self.kernel, self.execution, (node, task));
        let then = super::judged::kept_rivals(self.store, node);
        now.is_some() && now == then
    }

    fn spent(&self, node: &str) -> bool {
        !matches!(super::judged::receipt(self.store, node), Ok(None))
    }

    /// Asked while the pack was on, AND the ladder has it on now.
    fn acting(&self, node: &str) -> bool {
        matches!(super::judged::judged(self.store, node), Ok(Some(j))
            if j.acting && super::judged::acts_now(self.store, self.session, &j.pack))
    }
}

#[cfg(test)]
#[path = "tests_words.rs"]
mod tests;
