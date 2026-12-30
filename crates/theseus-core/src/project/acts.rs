//! What the owner plans, changed: the one rule, and the one place it is asked (issue 157, step 2).
//!
//! **The act is done, whoever may do it at all; what was not done by the owner's own hand he is told, and can take back.**
//! ([`write`])
//!
//! - What an act is about is *his* (`planned::whose`): what he plans (a project, a milestone, or a task whose way up reaches
//!   a project or the Inbox), and what a conversation of his noted for itself (*loose*), which stands in his Inbox too. A
//!   run, a run's own steps, what an agent noted for itself and the self loop's list are not.
//! - An act ([`theseus_protocol::plan::PlanAct`]) is worked out on a copy of the records ([`Desk`]), and only the result
//!   is judged ([`Desk::check`]), so no act needs rules of its own about circles, depth or parts left behind.
//! - Every act leaves what gives it back ([`Undoing`]), and all the acts of one turn of a model's leave one: a press takes
//!   the turn back. What another hand did is also a line of the list he is told from (`plan.changes`), in the same frame:
//!   there is no way to write the change and not the line.
//! - A turn he did not begin closes no project and drops no more than a few tasks: that is asked first ([`HELD`]).
//! - A loose task that is moved or reopened, or that a person edits or gives a part, is *taken up*: planned from then on,
//!   with an entry in its history, which also keeps its place in its conversation's checklist (`task_graph::plan`). One that
//!   is only ended, or that a conversation's turn rewords, is not.
//!
//! Pure but for the store's reads: the caller holds the `plan` lock ([`LOCK`]) and writes the frame. `rpc/plan.rs` is
//! the owner's surfaces' caller, `project/asked.rs` the model's tools'. No other code writes a record that is his
//! (`tests_plan_doors`), except who works on it: a claim, and that it has begun.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;
use serde_json::json;
use theseus_protocol::plan::{
    self as wire, OpenGoes, PlanAct, PlanChange, PlanEnds, PlanMore, PlanName, PlanPatch, Takes,
    INBOX, INBOX_NAME,
};
use theseus_protocol::plan_more::MorePatch;
use theseus_protocol::projects::ProjectEnd;
use theseus_protocol::stage::{self, may_step, Left, Stage, ToDo, Who};
use theseus_protocol::tasks::{TaskEvidence, TaskKind, TaskOrigin, TaskRecord, TaskState};
use theseus_store::NewRecord;

use super::doing::{self, Doing, Verdict};
use super::kept::{
    changes, changes_record, ended, marks, meta, undo_name, undoing, Marks, Side, UndoOne, Undoing,
    HIS, MARKS, UNDO,
};
use super::more::Order;
use super::next;
use super::planned::{
    by_id, of_a_run, planned, planned_under, taken_up, TAKEN_NOTE, TAKEN_PART, TAKEN_UP,
};
use crate::fact::task_graph::{self as facts, Change};
use crate::store::Store;
use crate::task_graph::{self as graph, steps, NewTask};

mod beside;
pub mod help;

pub use beside::{came_back, take_next};

/// The lock every change of what is planned is made under (`Store::lock_task`), before any task's own.
pub const LOCK: &str = "plan";
/// The deepest a task lies under its project.
const DEPTH: usize = 8;
const MAX_ACCEPT: usize = 20;
const MAX_LINE: usize = 400;
const MAX_TEXT: usize = 8000;

/// The most tasks a turn he did not begin may drop.
const HELD: usize = 3;

// ---------------------------------------------------------------- whose hand

/// Whose hand an act is.
#[derive(Debug, Clone, Default)]
pub struct Hand {
    /// Who, as a history says it.
    pub by: String,
    /// The owner's own, in person (`places::owner_in_person_of`).
    pub his: bool,
    /// The turn it is an act of, and its session: a model's.
    pub turn: Option<(String, String)>,
    /// His own message began that turn, in a private conversation: he is there, and is told there.
    pub there: bool,
    /// That turn holds outside text: what it asks for may be another's wish.
    pub outside: bool,
    /// He pressed it in his direct messages, and is told there.
    pub dm: bool,
    /// Theseus's engine, which works in what a run left.
    pub engine: bool,
}

impl Hand {
    /// Whose step it is in the table of steps.
    fn who(&self) -> Who {
        match (self.his, self.engine) {
            (true, _) => Who::Owner,
            (_, true) => Who::Engine,
            _ => Who::Theseus,
        }
    }

    /// Whether what this hand has Theseus do is the owner's own word: his press, or his message in this turn.
    fn is_his_word(&self) -> bool {
        self.his || (self.there && !self.outside)
    }

    /// Whose words an act's words are, for the marks of whose they are.
    fn words(&self) -> String {
        match (&self.turn, self.his) {
            (_, true) => HIS.into(),
            (Some((session, _)), _) => session.clone(),
            (None, _) => self.by.clone(),
        }
    }
}

// ---------------------------------------------------------------- the act

/// How a task stands on the records given, by what is kept of it.
pub type StageOf<'a> = dyn Fn(&[TaskRecord], &TaskRecord, Option<&Doing>) -> Option<Stage> + 'a;

/// What `write` reads beside the records.
pub struct World<'a> {
    pub store: &'a Store,
    pub now_ms: u64,
    /// A date's words to unix ms.
    pub when: &'a dyn Fn(&str) -> Result<u64, String>,
    /// How a reminder stands, by its id (`remind::pending`).
    pub pending: &'a dyn Fn(&str) -> Option<(u64, bool)>,
    /// Whether an execution still runs or waits.
    pub alive: &'a dyn Fn(&str) -> bool,
    /// What a task of Theseus's gets for all its tries where nobody names a budget (`drive::BUDGET`), in micros.
    pub budget_micros: u64,
    /// What looking into a task may cost, in micros (`look::budget`).
    pub look_micros: u64,
    /// `[tasks] start = "auto"`: what his own words ask for may begin without a press.
    pub auto: bool,
    /// The most milestones a project is made with.
    pub max_milestones: usize,
    /// The running task or panel that a name says, for a task he gives to it (`given::Look::taker`); or why there is none.
    pub taker: &'a dyn Fn(&str) -> Result<theseus_protocol::plan_more::Given, String>,
    /// The self loop's own list, which no act touches.
    pub apart: Option<String>,
    /// How a task stands, given what is kept of it when it is Theseus's; none where nobody can say (a test's).
    pub stage: &'a StageOf<'a>,
    /// Whether the message with this id is with him (`kept::changes`).
    pub reached: &'a dyn Fn(&str) -> bool,
    /// What new ids are made from: the call's own id, so that a call made again finds what it made.
    pub key: String,
    /// Where a new task's record says it began, and whether a model worded it.
    pub origin: TaskOrigin,
}

/// How an act was asked, beside the act.
#[derive(Debug, Default, Clone)]
pub struct Asked {
    /// Versions as the asker saw them.
    pub versions: BTreeMap<String, u64>,
    /// What shows that a task is done, each as the tool was given it: it goes into the task's history as it is.
    pub evidence: Vec<TaskEvidence>,
    /// The execution that asks, and until when a claim it holds is good from now: its own act renews it.
    pub renews: Option<(String, u64)>,
    /// The task a split is of: its version is used up by it, though nothing of its plan changes.
    pub touches: Option<String>,
    /// Where what a tool makes says it began, when it says more than the call does.
    pub origin: Option<TaskOrigin>,
    /// What it adds is what he said, word for word, and he meant it (build 297's capture): as if he had written it himself.
    pub his_words: bool,
    /// How many pieces its words were put together from.
    pub pieces: usize,
    /// What the run of a task says of it, in place of an act.
    pub verdict: Option<(String, Verdict)>,
    /// His own message, added whole to a run of his (`task_graph::words`): the one act on a run there is.
    pub his_message: Option<HisMessage>,
}

/// A message of the owner's that is added, word for word, to the run of his it is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HisMessage {
    pub task: String,
    /// The message's node.
    pub said: String,
    /// What it does to the task, as the judgment of it says.
    pub kind: graph::words::Kind,
}

/// An act that will not do, in words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum No {
    /// It names nothing there is, or asks what cannot be.
    Words(String),
    /// What it is about has changed since it was looked at.
    Stale(String),
    /// Only he answers.
    NotHis(String),
}

impl No {
    pub fn words(&self) -> &str {
        match self {
            No::Words(s) | No::Stale(s) | No::NotHis(s) => s,
        }
    }
}

impl From<String> for No {
    fn from(s: String) -> Self {
        No::Words(s)
    }
}

fn no<T>(s: impl Into<String>) -> Result<T, No> {
    Err(No::Words(s.into()))
}

fn broken(e: impl std::fmt::Display) -> No {
    No::Words(format!("what is planned could not be read: {e:#}"))
}

/// What an act came to: the frame's parts, and what is said of it.
#[derive(Debug, Default)]
pub struct Written {
    pub said: String,
    /// Each record that changed or was made, the version it had, and the verb its row takes.
    pub changed: Vec<(&'static str, TaskRecord, Option<u64>)>,
    /// What a record's row says beside what every row does, by its id.
    more: BTreeMap<String, serde_json::Value>,
    /// What the same call made before: it is there, and was not made again.
    pub there: Option<TaskRecord>,
    pub metas: Vec<NewRecord>,
    /// What was changed by another hand than his, with this act, when it was not his own; the last to be told of it is
    /// `told`'s.
    changes: Option<Vec<PlanChange>>,
    told: Option<String>,
    /// A message has told him of this turn before.
    pub told_before: bool,
    /// What an undo took back, that a message had told him of: the message is written over.
    pub taken_back: Option<PlanChange>,
    /// The reminders of the turn's that are a task's own now: they go once this is written.
    pub taken: Vec<super::heard::words::Wake>,
    /// A change whose question this answered, as it stands now: a message that asked it is written over.
    pub retold: Option<PlanChange>,
    now_ms: u64,
    pub undo: Option<String>,
    pub ends: Option<PlanEnds>,
    /// The act's name, for the rows, and how a close ended its project.
    pub act: &'static str,
    pub how: &'static str,
    /// The project a close ended, as it was.
    pub closed: Option<TaskRecord>,
    /// The reminders that stopped (told by the caller, which stops them).
    pub reminders: u32,
}

/// A change to announce once its frame is written: its verb, and what changed.
pub type Said = (&'static str, Change);

impl Written {
    /// What he is told of it, when it was not his own hand: all of its turn.
    pub fn told(&self) -> Option<&PlanChange> {
        let id = self.told.as_ref()?;
        self.changes.iter().flatten().find(|c| c.id == *id)
    }

    /// The message with the id `post` tells him.
    pub fn told_by(&mut self, post: &str) {
        let id = self.told.clone();
        let mut all = self.changes.iter_mut().flatten();
        if let Some(c) = all.find(|c| Some(&c.id) == id.as_ref()) {
            c.post = Some(post.to_string());
        }
    }

    /// The frame's records, and the changes to announce once it is written.
    pub fn frame(
        &self,
        rec: &crate::fact::Rec<'_>,
        session: &str,
        who: &serde_json::Value,
    ) -> Result<(Vec<NewRecord>, Vec<Said>)> {
        let mut out = Vec::new();
        let mut changes = Vec::new();
        let detail = |t: &TaskRecord| {
            let mut d = json!({"act": self.act, "fields": self.act});
            if let (Some(d), Some(m)) = (
                d.as_object_mut(),
                self.more.get(&t.id).and_then(|m| m.as_object()),
            ) {
                d.extend(m.clone());
            }
            if t.state.is_closed() {
                d["evidence"] = json!(t.evidence);
            }
            if let (Some(d), Some(w)) = (d.as_object_mut(), who.as_object()) {
                d.extend(w.clone());
            }
            if let Some(p) = &self.closed {
                d["with_project"] = json!(p.id);
                d["how"] = json!(self.how);
            }
            d
        };
        for (verb, t, from) in &self.changed {
            out.push(graph::record(t)?);
            changes.push((*verb, t, *from));
        }
        let mut said = Vec::new();
        for (verb, t, from) in changes {
            let c = Change {
                session_id: session.to_string(),
                task: t.clone(),
                from,
                detail: detail(t),
            };
            out.push(facts::row_of(rec, verb, &c)?);
            said.push((verb, c));
        }
        out.extend(self.metas.iter().cloned());
        if let Some(all) = &self.changes {
            out.push(changes_record(all.clone(), self.now_ms)?);
        }
        Ok((out, said))
    }
}

/// Act by act, on a copy of the records.
struct Desk<'w> {
    w: &'w World<'w>,
    hand: Hand,
    was: Vec<TaskRecord>,
    now: Vec<TaskRecord>,
    titles: BTreeMap<String, String>,
    marks: BTreeMap<String, Marks>,
    /// What is kept of the tasks that are Theseus's, where this changes it.
    doing: BTreeMap<String, Doing>,
    /// What was Theseus's already, and is given it again.
    again: Vec<String>,
    /// What tasks have beside their records, and his orders, where this changes them (`beside.rs`).
    more: BTreeMap<String, PlanMore>,
    orders: BTreeMap<String, Order>,
    /// The tasks he says yes to by this, as they are after it, for a project's next task (`kept::has_yes`).
    yes: BTreeSet<String>,
    /// Those that have no yes of his from now on.
    no_yes: BTreeSet<String>,
    /// It takes an act back: that says yes to nothing.
    undoes: bool,
    /// The tasks this puts in his order, and where, in words.
    placed: BTreeMap<String, String>,
    /// It is told by what comes of it: no line for him, and nothing to take back.
    quiet: bool,
    /// What Theseus does about a task (`help.rs`).
    helping: help::Helping,
    /// It pauses, or lets go on, by his own word: his step, though the hand is not (`check_step`).
    pauses: bool,
    asked: Asked,
    there: Option<TaskRecord>,
    made: usize,
    ends: Option<PlanEnds>,
}

/// What an undo gives back (`same`, each with what it was; none for one it takes away), what stays as it is since its project
/// has ended, or since something open is in it, and whether his orders go back; none where they were not changed.
struct GivenBack<'u> {
    same: BTreeMap<&'u str, Option<&'u Side>>,
    shut: BTreeSet<String>,
    stays: BTreeSet<String>,
    ordered: Option<bool>,
}

/// **The rule.** `acts` (one, or a split's several) by `hand`, on the records as `tasks` has them.
pub fn write(
    w: &World<'_>,
    tasks: Vec<TaskRecord>,
    acts: &[PlanAct],
    hand: &Hand,
    asked: &Asked,
) -> Result<Written, No> {
    let mut d = Desk::new(w, tasks, hand, asked);
    for (id, v) in &asked.versions {
        if by_id(&d.was, id).is_none_or(|t| t.version != *v) {
            return Err(stale());
        }
    }
    let acts: Vec<PlanAct> = acts
        .iter()
        .map(|a| d.resolved(a))
        .collect::<Result<_, _>>()?;
    let mut said = None;
    for a in &acts {
        said = d.act(a)?.or(said);
    }
    d.given_settled()?;
    d.check()?;
    d.done(said, &acts)
}

/// What a run of Theseus's leaves of its task, worked in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Settled {
    /// Said by the run itself, for when it has ended.
    Said(Verdict),
    /// It has ended, and what done means holds.
    Done(Vec<TaskEvidence>),
    /// It has ended: another try, for this reason.
    Again(String),
    /// It has ended, and no try is left.
    Failed(String),
    /// It has ended, and he is asked.
    Left(Left),
    /// No run was opened, for this reason: he is asked.
    NotOpened(String),
    /// It has ended, and the task had before it, or is his by now.
    Over,
}

/// What the last run left of `task`, in the task's history and in what is kept of it. A task that failed by it is told him,
/// with Undo, as another hand's act.
pub fn settle(
    w: &World<'_>,
    tasks: Vec<TaskRecord>,
    (task, how, spent): (&str, &Settled, u64),
    hand: &Hand,
) -> Result<Written, No> {
    let mut d = Desk::new(w, tasks, hand, &Asked::default());
    let mut kept = d.kept(task)?;
    kept.settled = !matches!(how, Settled::Said(_));
    kept.spent_micros = kept.spent_micros.saturating_add(spent);
    let pot = beside::spent_of(&d, &kept, spent)?;
    let mut shown = vec![];
    let entry = match how {
        Settled::Said(s) => {
            let done = |v: &Option<Verdict>| matches!(v, Some(Verdict::Done(_)));
            // What it did may not be done again: a second word does not take the first back.
            if done(&kept.said) && !done(&Some(s.clone())) {
                return no(
                    "this run said already that the task is done: say in its report what is not so",
                );
            }
            kept.said = Some(s.clone());
            match s {
                Verdict::Done(_) => Some(d.note("said to hold", None)),
                Verdict::Needs(what) => Some(d.note("needs", Some(what))),
                Verdict::Failed(why) => Some(d.note("did not hold", Some(why))),
            }
        }
        Settled::Again(why) | Settled::Failed(why) => {
            kept.wrong = Some(why.clone());
            Some(d.note("a try ended", Some(why)))
        }
        Settled::Left(left) => {
            kept.left = Some(left.clone());
            Some(d.note("its run ended", None))
        }
        Settled::NotOpened(why) => {
            kept.first = Some(format!("{} It could not start: {why}", doing::SHALL_IT));
            Some(d.note("not started", Some(why)))
        }
        Settled::Done(of) => {
            shown.clone_from(of);
            Some(d.note(ended(TaskState::Done), None))
        }
        Settled::Over => None,
    };
    d.doing.insert(task.into(), kept);
    let t = d.at(task)?;
    t.evidence.extend(shown);
    t.evidence.extend(entry);
    let to = match how {
        Settled::Failed(_) => Some(TaskState::Failed),
        Settled::Done(_) => Some(TaskState::Done),
        _ => None,
    };
    if let Some(to) = to {
        t.state = to;
        t.claim = None;
    }
    d.check()?;
    let mut out = d.done(None, &[])?;
    out.metas.extend(pot);
    Ok(out)
}

fn stale() -> No {
    No::Stale("It changed since you looked. Nothing changed.".into())
}

fn name_of(a: &PlanAct) -> &'static str {
    match a {
        PlanAct::New { .. } => "new",
        PlanAct::Add { .. } => "add",
        PlanAct::Edit { .. } => "edit",
        PlanAct::Done { .. } => "done",
        PlanAct::Drop { .. } => "drop",
        PlanAct::OwnSettle { .. } => "own_settle",
        PlanAct::Reopen { .. } => "reopen",
        PlanAct::Mine { .. } => "mine",
        PlanAct::Give { .. } => "give",
        PlanAct::Start { .. } => "start",
        PlanAct::Pause { .. } => "pause",
        PlanAct::Resume { .. } => "resume",
        PlanAct::Move { .. } => "move",
        PlanAct::Order { .. } => "order",
        PlanAct::Take { .. } => "take",
        PlanAct::Close { .. } => "close",
        PlanAct::Answer { .. } => "answer",
        PlanAct::Habit { .. } => "habit",
        PlanAct::Undo { .. } => "undo",
        PlanAct::Seen { .. } => "seen",
    }
}

fn one_line(raw: &str, what: &str) -> Result<String, No> {
    let t = raw.trim();
    if t.is_empty() || t.chars().count() > super::items::MAX_TITLE || t.contains('\n') {
        return no(format!(
            "{what} is one line of at most {} characters",
            super::items::MAX_TITLE
        ));
    }
    Ok(t.to_string())
}

fn lines(raw: &[String]) -> Result<Vec<String>, No> {
    let v: Vec<String> = raw
        .iter()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    if v.len() > MAX_ACCEPT || v.iter().any(|l| l.chars().count() > MAX_LINE) {
        return no(format!(
            "what done means is at most {MAX_ACCEPT} lines of {MAX_LINE} characters"
        ));
    }
    Ok(v)
}

/// Whether an act may write these as they are: of a size it takes, with nothing it would trim or drop.
pub(crate) fn fits(objective: Option<&str>, acceptance: Option<&[String]>) -> bool {
    objective.is_none_or(|o| text(o).is_ok_and(|t| t == o))
        && acceptance.is_none_or(|a| lines(a).is_ok_and(|l| l == a))
}

fn text(raw: &str) -> Result<String, No> {
    if raw.chars().count() > MAX_TEXT {
        return no(format!("what it is for is at most {MAX_TEXT} characters"));
    }
    Ok(raw.trim().to_string())
}

impl<'w> Desk<'w> {
    fn new(w: &'w World<'w>, tasks: Vec<TaskRecord>, hand: &Hand, asked: &Asked) -> Self {
        Desk {
            w,
            hand: hand.clone(),
            now: tasks.clone(),
            was: tasks,
            titles: BTreeMap::new(),
            marks: BTreeMap::new(),
            doing: BTreeMap::new(),
            again: Vec::new(),
            more: BTreeMap::new(),
            orders: BTreeMap::new(),
            yes: BTreeSet::new(),
            no_yes: BTreeSet::new(),
            undoes: false,
            placed: BTreeMap::new(),
            quiet: false,
            helping: help::Helping::default(),
            pauses: false,
            asked: asked.clone(),
            there: None,
            made: 0,
            ends: None,
        }
    }
}

impl Desk<'_> {
    // -------------------------------------------------- names

    fn at(&mut self, id: &str) -> Result<&mut TaskRecord, No> {
        self.now
            .iter_mut()
            .find(|t| t.id == id)
            .ok_or_else(|| No::Words(format!("no task is named `{id}`")))
    }

    fn get(&self, id: &str) -> Result<&TaskRecord, No> {
        by_id(&self.now, id).ok_or_else(|| No::Words(format!("no task is named `{id}`")))
    }

    fn id(&self, name: &str) -> Result<String, No> {
        let n = name.trim().trim_start_matches('…');
        Ok(graph::resolve(&self.now, n)?.id.clone())
    }

    /// A task's id, that an act may be about: no run, and nothing of the self loop's.
    fn task(&self, name: &str) -> Result<String, No> {
        let id = self.id(name)?;
        let t = self.get(&id)?;
        if self
            .asked
            .his_message
            .as_ref()
            .is_some_and(|h| h.task == id)
        {
            return Ok(id);
        }
        if t.session.is_some() {
            return no(format!(
                "{} is a run, not a task: it is stopped, resumed and cleared where it is shown",
                named(t)
            ));
        }
        if steps::own_step(t, &|id| by_id(&self.now, id)).is_some() {
            return no(format!("{} is a run's own step: the run ends it", named(t)));
        }
        if let Some(apart) = &self.w.apart {
            if graph::subtree(&self.now, apart).iter().any(|x| x.id == id) {
                return no(
                    "that is Theseus's own list for improving itself: `theseus self` manages it",
                );
            }
        }
        Ok(id)
    }

    fn project(&self, name: &str) -> Result<String, No> {
        match self.place(name)? {
            id if id != INBOX && super::is_project(self.get(&id)?) => Ok(id),
            _ => no(format!("`{name}` is no project")),
        }
    }

    /// Where something goes: the Inbox, or a project (by its title too), a milestone or a task.
    fn place(&self, name: &str) -> Result<String, No> {
        let n = name.trim();
        if n.eq_ignore_ascii_case(INBOX_NAME) || n == INBOX {
            return Ok(INBOX.into());
        }
        let first = match self.task(n) {
            Ok(id) => return Ok(id),
            Err(e) => e,
        };
        let want = n.to_lowercase();
        let mut found = self.now.iter().filter(|t| {
            super::is_project(t) && !t.state.is_closed() && t.title.trim().to_lowercase() == want
        });
        match (found.next(), found.next()) {
            (Some(p), None) => Ok(p.id.clone()),
            (Some(_), Some(_)) => no(format!(
                "more than one open project is titled {n:?}: name it by its id"
            )),
            _ => Err(first),
        }
    }

    fn tasks(&self, names: &[String]) -> Result<Vec<String>, No> {
        if names.is_empty() {
            return no("say which task");
        }
        let mut out: Vec<String> = Vec::new();
        for n in names {
            let id = self.task(n)?;
            if !out.contains(&id) {
                out.push(id);
            }
        }
        Ok(out)
    }

    /// The act with every name a whole id.
    fn resolved(&self, a: &PlanAct) -> Result<PlanAct, No> {
        let mut a = a.clone();
        match &mut a {
            // Its own request settles it (`Core::own_settled`), and nothing of the plan.
            PlanAct::OwnSettle { .. } => {
                return no(
                    "that is Theseus's own list for improving itself: `theseus self` manages it",
                )
            }
            PlanAct::New { .. }
            | PlanAct::Undo { .. }
            | PlanAct::Seen { .. }
            | PlanAct::Habit { .. } => {}
            PlanAct::Answer { task, .. } => *task = self.task(task)?,
            PlanAct::Add { to, waits_for, .. } => {
                *to = self.place(to)?;
                for d in waits_for {
                    *d = self.id(d)?;
                }
            }
            PlanAct::Edit { id, patch } => {
                *id = self.task(id)?;
                for d in patch.waits_for.iter_mut().flatten() {
                    *d = self.id(d)?;
                }
            }
            PlanAct::Done { ids, .. }
            | PlanAct::Reopen { ids }
            | PlanAct::Mine { ids }
            | PlanAct::Give { ids, .. }
            | PlanAct::Start { ids, .. }
            | PlanAct::Pause { ids }
            | PlanAct::Resume { ids } => *ids = self.tasks(ids)?,
            PlanAct::Drop { ids, with_parts } => {
                *ids = self.tasks(ids)?;
                if *with_parts {
                    for id in ids.clone() {
                        for t in graph::subtree(&self.now, &id) {
                            // A run's own steps are the run's.
                            if !of_a_run(&self.now, t)
                                && !t.state.is_closed()
                                && !ids.contains(&t.id)
                            {
                                ids.push(t.id.clone());
                            }
                        }
                    }
                    *with_parts = false;
                }
            }
            PlanAct::Move { ids, to } => {
                *ids = self.tasks(ids)?;
                *to = self.place(to)?;
            }
            PlanAct::Order { id, before, after } => {
                *id = self.task(id)?;
                for by in [before, after].into_iter().flatten() {
                    *by = self.task(by)?;
                }
            }
            PlanAct::Take { id, tasks, .. } => {
                *id = self.project(id)?;
                for t in tasks.iter_mut().flatten() {
                    *t = self.task(t)?;
                }
            }
            PlanAct::Close { id, .. } => *id = self.project(id)?,
        }
        Ok(a)
    }

    // -------------------------------------------------- the acts

    /// The act on the copy; its sentence, where what became of the records does not say it.
    fn act(&mut self, a: &PlanAct) -> Result<Option<String>, No> {
        match a {
            // Its own request settles it (`Core::own_settled`), and nothing of the plan.
            PlanAct::OwnSettle { .. } => {
                return no(
                    "that is Theseus's own list for improving itself: `theseus self` manages it",
                )
            }
            PlanAct::New { .. } => return self.new_project(a),
            PlanAct::Add { .. } => return self.add(a),
            PlanAct::Edit { id, patch } => self.edit(id, patch)?,
            PlanAct::Done { ids, note } => self.end(ids, TaskState::Done, note.as_deref())?,
            PlanAct::Drop { ids, .. } => self.end(ids, TaskState::Abandoned, None)?,
            PlanAct::Reopen { ids } => self.reopen(ids)?,
            PlanAct::Mine { ids } => self.mine(ids)?,
            PlanAct::Give { ids, to } => self.give(ids, to)?,
            PlanAct::Start { ids, .. } => {
                for id in ids {
                    self.start(id, a)?;
                }
            }
            PlanAct::Pause { ids } => self.pause(ids, true)?,
            PlanAct::Resume { ids } => self.pause(ids, false)?,
            PlanAct::Move { ids, to } => self.moved(ids, to)?,
            PlanAct::Order { id, before, after } => {
                self.ordered(id, (before.as_deref(), after.as_deref()))?;
            }
            PlanAct::Take { .. } => self.takes(a)?,
            PlanAct::Close { .. } => self.close(a)?,
            PlanAct::Answer { .. } => self.answer(a)?,
            PlanAct::Habit { kind, how, slot } => {
                return self.habit(kind, how, slot.as_deref()).map(Some)
            }
            PlanAct::Undo { id } => return self.undo(id).map(Some),
            PlanAct::Seen { .. } => return Ok(Some("Seen.".into())),
        }
        Ok(None)
    }

    fn note(&self, what: &str, note: Option<&str>) -> TaskEvidence {
        TaskEvidence {
            node: None,
            identity: what.to_string(),
            note: note
                .map(|n| crate::scrub::safe::head(n.trim(), MAX_LINE).0.to_string())
                .filter(|n| !n.is_empty()),
            by: self.hand.by.clone(),
            at_ms: self.w.now_ms,
        }
    }

    fn new_id(&mut self) -> String {
        self.made += 1;
        let base = graph::id_from(&self.w.key);
        match self.made {
            1 => base,
            n => format!("{base}{n:x}"),
        }
    }

    fn date(&self, words: Option<&str>) -> Result<Option<u64>, No> {
        match words.map(str::trim) {
            None | Some("" | "none") => Ok(None),
            Some(w) => Ok(Some((self.w.when)(w)?)),
        }
    }

    fn new_project(&mut self, a: &PlanAct) -> Result<Option<String>, No> {
        let PlanAct::New {
            title,
            objective,
            acceptance,
            due,
            milestones,
        } = a
        else {
            unreachable!("asked for New alone")
        };
        let title = one_line(title, "a project's title")?;
        let id = self.new_id();
        if let Some(t) = by_id(&self.now, &id) {
            self.there = Some(t.clone());
            return Ok(Some(format!("{} is made already.", wire::named(&[title]))));
        }
        if milestones.len() > self.w.max_milestones {
            return no(format!(
                "{} milestones is over the {} a project is made with ([projects] max_milestones)",
                milestones.len(),
                self.w.max_milestones
            ));
        }
        let mut dates = Vec::new();
        for m in milestones {
            one_line(&m.title, "a milestone's title")?;
            dates.push(self.date(m.due.as_deref())?);
        }
        let objective = objective.as_deref().map(text).transpose()?;
        let acceptance = lines(acceptance)?;
        let made = super::create::records(
            &super::create::NewProject {
                id,
                title: &title,
                objective: objective.as_deref(),
                acceptance: &acceptance,
                milestones,
                due_at_ms: self.date(due.as_deref())?,
                origin: self.w.origin.clone(),
                review: None,
            },
            &dates,
            self.w.now_ms,
        );
        self.now.extend(made);
        Ok(None)
    }

    fn add(&mut self, a: &PlanAct) -> Result<Option<String>, No> {
        let PlanAct::Add {
            to,
            title,
            objective,
            acceptance,
            due,
            milestone,
            waits_for,
            owner,
            budget_usd,
            more,
        } = a
        else {
            unreachable!("asked for Add alone")
        };
        let owner = owner.as_deref().map(whose_of).transpose()?;
        let title = one_line(title, "a task's title")?;
        let id = self.new_id();
        if let Some(t) = by_id(&self.now, &id) {
            self.there = Some(t.clone());
            return Ok(Some(format!("{} is there already.", wire::named(&[title]))));
        }
        if *milestone && (to == INBOX || !super::is_project(self.get(to)?)) {
            return no("a milestone goes under a project");
        }
        self.take_in_person(to)?;
        // Somebody's, or with a date, it is of his plan, and so is what it is part of.
        if (owner.is_some() || due.is_some() || !more.is_empty()) && !planned_under(&self.now, to) {
            return no("a task that is somebody's, or has a date, goes to `inbox`, a project or a task there");
        }
        let objective = match objective {
            Some(o) => text(o)?,
            None => title.clone(),
        };
        let mut t = NewTask {
            id,
            title: &title,
            objective,
            acceptance: lines(acceptance)?,
            parent: Some(to.clone()),
            deps: waits_for.clone(),
            session: None,
            origin: self.w.origin.clone(),
            state: TaskState::Accepted,
        }
        .build(self.w.now_ms);
        t.due_at_ms = self.date(due.as_deref())?;
        if *milestone {
            t.kind = TaskKind::Milestone;
        }
        match owner.filter(|_| !*milestone) {
            Some(ToDo::His) => t.owner = stage::HIS.into(),
            Some(ToDo::Theseus) => {
                t.owner = stage::THESEUS.into();
                self.doing
                    .insert(t.id.clone(), self.word(*budget_usd, None)?);
            }
            _ => {}
        }
        let id = t.id.clone();
        self.now.push(t);
        self.patch_more(&id, more)?;
        self.begins_in_time(&id)?;
        // He wrote it himself, or it is what he said, word for word.
        if self.hand.his || self.asked.his_words {
            self.says_yes([id.clone()]);
        }
        self.patch_help(&id, more, true)?;
        self.comes_into(&id)?;
        Ok(None)
    }

    // -------------------------------------------------- whose it is to do

    /// What is kept of a task that this hand has Theseus do: whether it is the owner's own word, and what he is asked
    /// where it is not.
    /// `had`: the budget it has already, which stays where nobody names another.
    fn word(&self, budget_usd: Option<f64>, had: Option<u64>) -> Result<Doing, No> {
        // Under a cent is nobody's meaning, and would read as none said.
        if budget_usd.is_some_and(|b| !(b.is_finite() && b >= 0.01)) {
            return no("a budget is at least one cent");
        }
        Ok(Doing {
            turn: self.hand.turn.as_ref().map(|(_, t)| t.clone()),
            at_ms: self.w.now_ms,
            pressed: self.hand.his,
            first: (!self.hand.is_his_word()).then(|| doing::SHALL_IT.to_string()),
            // Now, and not when it starts: it is what he is told.
            budget_micros: (budget_usd.map(theseus_kernel::usd_to_micros))
                .or(had)
                .or(Some(self.w.budget_micros)),
            asked_in: self.hand.turn.as_ref().map(|(s, _)| s.clone()),
            dm: self.hand.dm,
            settled: true,
            ..Doing::default()
        })
    }

    /// That no run of Theseus's works on `id`, or has just ended and is not worked in yet: until it is, the task stays what
    /// that run was told, and nobody else's.
    fn free_of_run(&self, id: &str) -> Result<(), No> {
        let t = self.get(id)?;
        if let Some(run) = self.at_work(t) {
            return no(works_on(run, t));
        }
        match self.kept(id)?.at_work() {
            Some(run) if ToDo::of(&t.owner) == ToDo::Theseus => no(format!(
                "Theseus's run (…{}) works on {}: stop it first (`theseus cancel {}`), or let it finish. Nothing changed.",
                crate::task::short(run),
                named(t),
                crate::task::short(run)
            )),
            _ => Ok(()),
        }
    }

    /// Whether `id` can never be done, for one that waits for it: it is gone, it ended otherwise, its run was cancelled, or it
    /// waits for `by` itself.
    fn dead_for(&self, id: &str, by: &str) -> bool {
        let Some(t) = by_id(&self.now, id) else {
            return true;
        };
        let over = |t: &TaskRecord| graph::execution_of(t).is_some_and(|e| !(self.w.alive)(&e));
        let ended = match t.state.is_closed() {
            true => t.state != TaskState::Done,
            false => t.session.is_some() && over(t),
        };
        ended || self.reaches(id, by)
    }

    /// Whether what `id` needs comes to `to`.
    fn reaches(&self, id: &str, to: &str) -> bool {
        let (mut seen, mut next) = (BTreeSet::new(), self.needs(id));
        while let Some(at) = next.pop() {
            if at == to {
                return true;
            }
            if seen.insert(at.clone()) {
                next.extend(self.needs(&at));
            }
        }
        false
    }

    fn needs(&self, id: &str) -> Vec<String> {
        let deps = by_id(&self.now, id).map(|t| t.deps.clone());
        (graph::children(&self.now, id).into_iter())
            .map(|c| c.id.clone())
            .chain(deps.unwrap_or_default())
            .collect()
    }

    /// What is kept of `id`, as this act has it so far.
    fn kept(&self, id: &str) -> Result<Doing, No> {
        if let Some(d) = self.doing.get(id) {
            return Ok(d.clone());
        }
        let d = doing::get(self.w.store, id).map_err(broken)?;
        // Theseus's by its record and with nothing kept: nobody's word is known.
        Ok(d.unwrap_or_else(|| Doing {
            first: Some(doing::SHALL_IT.into()),
            settled: true,
            ..Doing::default()
        }))
    }

    /// A task of Theseus's was changed, or opened again: unless that is his own word, or the task's own run, he is asked
    /// `first` before anything starts.
    fn asks(&mut self, id: &str, first: &str) -> Result<(), No> {
        if ToDo::of(&self.get(id)?.owner) != ToDo::Theseus {
            return Ok(());
        }
        let mut d = self.kept(id)?;
        let run = self.hand.turn.as_ref().map(|(s, _)| s.as_str());
        if d.at_work().is_some() && d.at_work() == run {
            return Ok(());
        }
        d.first = Some(first.into());
        self.doing.insert(id.into(), d);
        Ok(())
    }

    /// What a planned task waits for in vain is no other hand's to strike out: "Go on without it?" is asked of him.
    fn keeps_dead(&self, id: &str, p: &PlanPatch) -> Result<(), No> {
        let t = self.get(id)?;
        let asks = match ToDo::of(&t.owner) {
            ToDo::Theseus => true,
            // It may be given to Theseus next.
            ToDo::Unsaid | ToDo::His => planned_under(&self.now, id),
        };
        let Some(deps) = p.waits_for.as_ref().filter(|_| asks && !self.hand.his) else {
            return Ok(());
        };
        let gone = t
            .deps
            .iter()
            .find(|d| !deps.contains(d) && self.dead_for(d, id));
        let Some(gone) = gone else { return Ok(()) };
        let what = by_id(&self.now, gone).map_or("a task it waited for".into(), named);
        Err(No::NotHis(format!(
            "{} waits for {what}, which comes no more. Whether it goes on without that is the owner's answer, by his own \
             press: leave it in what it waits for, and tell him. Nothing changed.",
            named(t)
        )))
    }

    /// The one he was asked about is waited for no more, if it is waited for in vain.
    fn free(&mut self, id: &str, only: &str) -> Result<(), No> {
        let deps = self.get(id)?.deps.clone();
        let kept: Vec<String> = (deps.into_iter())
            .filter(|d| only != d.as_str() || !self.dead_for(d, id))
            .collect();
        self.at(id)?.deps = kept;
        Ok(())
    }

    /// A plain task that somebody is to do, open again if it had ended.
    /// `takes`: he takes it from whoever holds it.
    fn taken(&mut self, id: &str, entry: &str, takes: bool) -> Result<(), No> {
        let t = self.get(id)?;
        if t.kind != TaskKind::Item {
            return no("a task is somebody's to do; a milestone and a project are not");
        }
        self.free_of_run(id)?;
        if t.state == TaskState::Suspended && !self.hand.his {
            return Err(No::NotHis(format!(
                "{} is paused by the owner, and he alone lets it go on. Nothing changed.",
                named(t)
            )));
        }
        // A conversation that holds it works on it: two would do it twice.
        let own = self.hand.turn.as_ref().map(|(s, _)| s.as_str());
        let under = graph::subtree(&self.now, id).into_iter();
        let held = (under.filter(|x| !x.state.is_closed()))
            .filter_map(|x| x.claim_at(self.w.now_ms))
            .find(|c| Some(c.session.as_str()) != own);
        let held = held.filter(|c| !takes && !self.was_given(id, &c.session));
        if let Some(c) = held {
            return no(format!(
                "a conversation (…{}) works on {} and holds it until {}. Nothing changed.",
                c.session_short(),
                named(t),
                crate::wake::local(c.until_ms).hm()
            ));
        }
        let ended = t.state.is_closed();
        self.take_up(id)?;
        self.has_no_more(id)?;
        let entry = self.note(entry, None);
        let his = self.hand.his;
        let t = self.at(id)?;
        t.state = TaskState::Accepted;
        // Who hands it on lets it go.
        t.claim = None;
        // Whose it is answers whatever an old record waited for.
        if his {
            t.proposal = None;
        }
        t.evidence.push(entry);
        if ended {
            self.fall(&[id.to_string()])?;
        }
        Ok(())
    }

    fn mine(&mut self, ids: &[String]) -> Result<(), No> {
        for id in ids {
            self.taken(id, "the owner's to do", self.hand.his)?;
            self.at(id)?.owner = stage::HIS.into();
        }
        Ok(())
    }

    fn start(&mut self, id: &str, a: &PlanAct) -> Result<(), No> {
        let PlanAct::Start {
            ids,
            budget_usd,
            say,
            without,
        } = a
        else {
            unreachable!("asked for Start alone")
        };
        let had = self.kept(id)?;
        let again = ToDo::of(&self.get(id)?.owner) == ToDo::Theseus;
        self.taken(id, "Theseus's to do", false)?;
        // One that waits in vain is asked about by name, and only that answer lets it go.
        if let Some(without) = without.as_deref().filter(|_| self.hand.his) {
            if ids.len() > 1 {
                return no("what a task goes on without is answered for one task at a time");
            }
            self.free(id, without)?;
        }
        self.at(id)?.owner = stage::THESEUS.into();
        let mut d = self.word(*budget_usd, had.budget_micros.filter(|_| again))?;
        d.say = say
            .as_deref()
            .map(text)
            .transpose()?
            .filter(|s| !s.is_empty());
        // Asked again, it keeps its budget, and the next run knows what went wrong.
        if again {
            self.again.push(id.into());
            // Where he asked for it is where he hears of it, wherever he said yes.
            d.asked_in = d.asked_in.or(had.asked_in);
            d.dm |= had.dm;
            d.wrong = had.wrong;
            d.run = had.run;
        }
        self.doing.insert(id.into(), d);
        Ok(())
    }

    /// Held, or let go: by him alone.
    fn pause(&mut self, ids: &[String], on: bool) -> Result<(), No> {
        if !self.hand.is_his_word() {
            return Err(No::NotHis(
                "Only the owner pauses a task or lets it go on, by his own hand or in his own words. Nothing changed."
                    .into(),
            ));
        }
        self.pauses = true;
        for id in ids {
            self.open(id)?;
            if self.get(id)?.kind != TaskKind::Item {
                return no("a task is paused; a milestone and a project are not");
            }
            // A run that is not Theseus's own for this task is held where it is shown, not by its task.
            let bound = self.kept(id)?.at_work().map(str::to_string);
            let other = self.at_work(self.get(id)?).filter(|r| r.session != bound);
            if let Some(run) = other.filter(|_| on) {
                return no(format!(
                    "“{}” works on {}: pause or stop that run itself. Nothing changed.",
                    run.title,
                    named(self.get(id)?)
                ));
            }
            // An old record that waits for his answer would lose what it waits for.
            use TaskState::{Blocked, Proposed, WaitingHuman};
            if on && matches!(self.get(id)?.state, Blocked | Proposed | WaitingHuman) {
                return no(format!(
                    "{} waits for your answer: say whose it is, or that it is done, first",
                    named(self.get(id)?)
                ));
            }
            if let Some(g) = self.beside(id)?.given.filter(|_| on) {
                return no(format!(
                    "{} has {}: take it back first (say that you do it), or pause that run itself. Nothing changed.",
                    g.said(),
                    named(self.get(id)?)
                ));
            }
            if (self.get(id)?.state == TaskState::Suspended) == on {
                let is = if on { "paused already" } else { "not paused" };
                return no(format!("{} is {is}", named(self.get(id)?)));
            }
            self.take_up(id)?;
            let entry = self.note(if on { PAUSED } else { "resumed" }, None);
            let t = self.at(id)?;
            t.state = match on {
                true => TaskState::Suspended,
                false => TaskState::Accepted,
            };
            t.evidence.push(entry);
        }
        Ok(())
    }

    /// `in “Harbour survey › Drawings”`, `in the Inbox`.
    fn place_words(&self, parent: Option<&str>) -> String {
        match wire::place(&|id| by_id(&self.now, id), parent).as_str() {
            "Inbox" => "in the Inbox".into(),
            place => format!("in {}", wire::named(&[place.to_string()])),
        }
    }

    /// An act on a loose task: from now on it is planned, in the Inbox, and it says so.
    fn take_up(&mut self, id: &str) -> Result<(), No> {
        if id == INBOX || planned(&self.now, self.get(id)?) {
            return Ok(());
        }
        let what = match self.get(id)?.parent {
            None => TAKEN_UP,
            Some(_) => TAKEN_PART,
        };
        let entry = self.note(what, Some(TAKEN_NOTE));
        let t = self.at(id)?;
        // Whoever holds it, or a part of it, is at work on it still: that ends with its lease, or as he takes it.
        t.parent = Some(INBOX.into());
        if !taken_up(t) {
            t.evidence.push(entry);
        }
        Ok(())
    }

    /// `take_up`, where a person rewords a task or puts something under it. A turn of a conversation's that does leaves it
    /// where it stands: in the list of the conversation that noted it, whoever holds it, and in his Inbox.
    fn take_in_person(&mut self, id: &str) -> Result<(), No> {
        match self.hand.turn {
            Some(_) => Ok(()),
            None => self.take_up(id),
        }
    }

    fn open(&self, id: &str) -> Result<(), No> {
        let t = self.get(id)?;
        if t.state.is_closed() {
            return no(format!("{} is {} already", named(t), marked(t.state)));
        }
        Ok(())
    }

    fn edit(&mut self, id: &str, p: &PlanPatch) -> Result<(), No> {
        if p.is_empty() {
            return no("say what to change");
        }
        self.open(id)?;
        // How soon it goes among the others is no part of what was agreed; when it may begin is.
        let of_words = PlanPatch {
            more: MorePatch {
                priority: None,
                help: None,
                remind: None,
                ..p.more.clone()
            },
            ..p.clone()
        };
        // What a run of Theseus's works on stays what it was told: what comes of it is the answer to that. Its own run may
        // say what done means, once, where nobody has.
        if ToDo::of(&self.get(id)?.owner) == ToDo::Theseus && !of_words.is_empty() {
            let own = self.hand.turn.as_ref().map(|(s, _)| s.as_str());
            let its = self.kept(id)?.at_work().is_some_and(|run| Some(run) == own);
            let first = self.get(id)?.acceptance.is_empty()
                && *p
                    == PlanPatch {
                        acceptance: p.acceptance.clone(),
                        ..PlanPatch::default()
                    };
            match its {
                true if first => {}
                true => return no("a run writes only what done means of its own task, and only where nobody has said it"),
                false => self.free_of_run(id)?,
            }
        }
        self.take_in_person(id)?;
        // What a run of his gains with no card is his whole message, word for word.
        let words = match self.asked.his_message.is_some() {
            true => HIS.to_string(),
            false => self.hand.words(),
        };
        let due = p.due.as_deref().map(|d| self.date(Some(d))).transpose()?;
        self.keeps_dead(id, p)?;
        let title = (p.title.as_deref())
            .map(|t| one_line(t, "a title"))
            .transpose()?;
        let objective = p.objective.as_deref().map(text).transpose()?;
        let acceptance = p.acceptance.as_deref().map(lines).transpose()?;
        let answered = objective.is_some() || acceptance.is_some();
        let mut goal = marks(self.w.store, id).map_err(broken)?;
        let was = self.get(id)?.clone();
        let t = self.at(id)?;
        t.title = title.unwrap_or(was.title.clone());
        t.objective = objective.unwrap_or(was.objective.clone());
        t.acceptance = acceptance.unwrap_or(was.acceptance.clone());
        t.due_at_ms = due.unwrap_or(was.due_at_ms);
        t.deps = p.waits_for.clone().unwrap_or(was.deps.clone());
        // A change to its goal that waited for his answer, from before this rule: this is the answer.
        if answered {
            t.proposal = None;
        }
        // Words that are said again as they were stay whose they are.
        let now = t.clone();
        if now.title != was.title {
            self.titles.insert(id.into(), words.clone());
        }
        if now.objective != was.objective {
            goal.objective = Some(words.clone());
        }
        if now.acceptance != was.acceptance {
            goal.acceptance = Some(words);
        }
        if (&now.objective, &now.acceptance) != (&was.objective, &was.acceptance) {
            self.marks.insert(id.into(), goal);
        }
        self.patch_more(id, &p.more)?;
        self.begins_in_time(id)?;
        let rest = PlanPatch {
            more: MorePatch {
                help: None,
                remind: None,
                ..p.more.clone()
            },
            ..p.clone()
        };
        self.goes_with_date(id, p)?;
        self.patch_help(id, &p.more, rest.is_empty())?;
        self.dated(id, p)?;
        match self.hand.is_his_word() || of_words.is_empty() {
            true => Ok(()),
            false => self.asks(id, doing::CHANGED),
        }
    }

    fn end(&mut self, ids: &[String], to: TaskState, note: Option<&str>) -> Result<(), No> {
        for id in ids {
            // One that failed can still be left at that.
            let leaves = to == TaskState::Abandoned && self.get(id)?.state == TaskState::Failed;
            if !leaves {
                self.open(id)?;
            }
            if super::is_project(self.get(id)?) {
                return no("a project is ended with Close, which shows first what ends with it");
            }
            let entry = self.note(ended(to), note);
            let shown = self.asked.evidence.clone();
            let t = self.at(id)?;
            t.state = to;
            t.proposal = None;
            t.claim = None;
            // What was shown for it says that it is done, and who said so.
            match shown.is_empty() {
                true => t.evidence.push(entry),
                false => t.evidence.extend(shown),
            }
        }
        Ok(())
    }

    /// Whether everything above `t` is open: the Inbox always is, and so is the top.
    fn stands(&self, t: &TaskRecord) -> bool {
        let mut at = t;
        for _ in 0..64 {
            let Some(p) = at.parent.as_deref().filter(|p| *p != INBOX) else {
                return true;
            };
            match by_id(&self.now, p) {
                Some(up) if up.state.is_closed() => return false,
                Some(up) => at = up,
                None => return true,
            }
        }
        // A circle is no end: `check` refuses it.
        true
    }

    fn reopen(&mut self, ids: &[String]) -> Result<(), No> {
        for id in ids {
            let t = self.get(id)?;
            if !t.state.is_closed() {
                return no(format!("{} is open", named(t)));
            }
            if super::is_project(t) {
                return no("a project that is closed stays closed: make a new one, and reopen into the Inbox what is still to do");
            }
            let (stands, item) = (self.stands(t), t.kind == TaskKind::Item);
            if !stands && !item {
                return no(format!(
                    "{} is a milestone of a project that is closed",
                    named(t)
                ));
            }
            self.take_up(id)?;
            self.has_no_more(id)?;
            let entry = self.note("reopened", None);
            let t = self.at(id)?;
            t.state = TaskState::Accepted;
            t.evidence.push(entry);
            self.asks(id, doing::AGAIN)?;
        }
        // All of them are open first: a part stays in its whole, whichever was named first.
        self.fall(ids)?;
        Ok(())
    }

    fn moved(&mut self, ids: &[String], to: &str) -> Result<(), No> {
        for id in ids {
            self.open(id)?;
            if self.get(id)?.kind != TaskKind::Item {
                return no("a task is moved; a milestone and a project stay where they are");
            }
        }
        self.take_up(to)?;
        for id in ids {
            self.take_up(id)?;
            let was = self.get(id)?.parent.clone();
            self.goes_to(id, Some(to.to_string()))?;
            // One of several that is there already comes into nothing.
            if self.get(id)?.parent != was {
                self.comes_into(id)?;
            }
        }
        Ok(())
    }

    /// The act that `name` names, where it can be taken back.
    fn undoable(&self, name: &str) -> Result<Undoing, No> {
        let (id, seen) = undo_name(name);
        let u = (undoing(self.w.store, id).map_err(broken)?)
            .ok_or_else(|| No::Words("there is no such act to undo".into()))?;
        if u.done {
            return no("that is undone already");
        }
        if seen.is_some_and(|n| n != u.acts) {
            return Err(No::Stale(
                "More was changed in that turn since. Nothing was undone: look again.".into(),
            ));
        }
        Ok(u)
    }

    /// What an undo of `u` gives back. His order goes back with all of it, or stays; and what this put into it, or took out,
    /// stays with it.
    fn given_back<'u>(&self, u: &'u Undoing) -> Result<GivenBack<'u>, No> {
        let mut with_order = BTreeSet::new();
        let mut at_work = false;
        for e in &u.entries {
            at_work |=
                self.kept(&e.id)?.at_work().is_some() && self.get(&e.id)?.owner == stage::THESEUS;
        }
        loop {
            let mut same = self.as_left(u, &with_order)?;
            let shut = self.under_an_end(&mut same);
            let stays = self.still_holds(&same);
            let all = same.len() == u.entries.len() && stays.is_empty() && shut.is_empty();
            let ordered = self.orders_same(u, all && !at_work)?;
            let had = with_order.len();
            if ordered == Some(false) {
                let there = (same.iter()).filter(|(id, b)| b.is_some() && self.in_orders(u, id));
                with_order.extend(there.map(|(id, _)| id.to_string()));
            }
            if with_order.len() == had {
                return Ok(GivenBack {
                    same,
                    shut,
                    stays,
                    ordered,
                });
            }
        }
    }

    /// What `id` changed, given back task by task: one that somebody changed since stays as it is, and is named. A task
    /// that was taken up stays his, in the Inbox: what has been put under it since is his too, and would show in the
    /// list of the conversation it came from.
    fn undo(&mut self, name: &str) -> Result<String, No> {
        if !self.hand.his {
            return Err(No::NotHis(
                "Only the owner takes an act back, by his own hand. Nothing changed.".into(),
            ));
        }
        self.undoes = true;
        let u = self.undoable(name)?;
        let asks_again = self.assumed_back(&u)?;
        let entry = self.note("undone", None);
        let (mut back, mut gone, mut left, mut ids) = (vec![], vec![], vec![], vec![]);
        let (mut inbox, mut holds, mut over, mut apart) = (vec![], vec![], vec![], vec![]);
        let mut review = false;
        let GivenBack {
            same,
            shut,
            stays,
            ordered,
        } = self.given_back(&u)?;
        for e in &u.entries {
            let kept = match e.id.as_str() {
                id if stays.contains(id) => Some(&mut holds),
                id if shut.contains(id) => Some(&mut over),
                id if !same.contains_key(id) => Some(&mut left),
                // Theseus's run works on it: that comes first, and is worked in.
                id if self.kept(id)?.at_work().is_some()
                    && self.get(id)?.owner == stage::THESEUS =>
                {
                    Some(&mut left)
                }
                id if self.looked_into(id)? => Some(&mut left),
                _ if help::only_apart(e) => Some(&mut apart),
                _ => None,
            };
            if let Some(kept) = kept {
                kept.push(self.get(&e.id)?.title.clone());
                continue;
            }
            let (became, ended) = self.give_one_back(e, &entry)?;
            let title = self.get(&e.id)?.title.clone();
            match became {
                Given::Back => back.push(title),
                Given::Inbox => inbox.push(title),
                Given::Gone => gone.push(title),
            }
            review |= ended;
            ids.push(e.id.clone());
        }
        self.orders_back(&u, ordered, &ids)?;
        let kept = [
            ("Changed since, and left as it is", left),
            ("Kept, since something in it is still open", holds),
            ("Left as it is, since its project has ended", over),
            (help::APART_STAYS, apart),
        ];
        if ids.is_empty() && ordered != Some(true) {
            let mut none = undone("Nothing was undone.", kept);
            if ordered == Some(false) {
                none.push_str(" Your order was changed since.");
            }
            // What was assumed is not assumed again, also where the task itself has to stay.
            if let Some(again) = asks_again {
                self.helping.only_habit = true;
                return Ok(format!("{none} {again}"));
            }
            return Err(No::Stale(none));
        }
        let fell = self.fall(&ids)?;
        let now = [
            ("As before", back),
            ("As before, and kept in the Inbox", inbox),
            ("Not there any more", gone),
            ("In the Inbox, since what it was in has ended", fell),
        ];
        let mut said = undone("Undone.", now.into_iter().chain(kept));
        said.push_str(&self.beside_undone(&u, ordered, review));
        if let Some(again) = asks_again {
            said.push_str(&format!(" {again}"));
        }
        Ok(said)
    }

    /// What an undo says of his order, of a budget that does not come back, and of a review that has stopped.
    fn beside_undone(&self, u: &Undoing, ordered: Option<bool>, review: bool) -> String {
        let order = match ordered {
            Some(true) => " Your order is as before.",
            Some(false) => " Your order stays as it is now.",
            None => "",
        };
        let takes = match self.takes_no_more(u) {
            true => " Theseus takes no task of it by itself: that takes a new budget.",
            false => "",
        };
        let review = match review {
            true => " Its weekly review has stopped and does not come back.",
            false => "",
        };
        [order, takes, review, help::apart_undone(u)].concat()
    }

    /// One task of an undo as it was before; and whether its project's review ended for good.
    fn give_one_back(&mut self, e: &UndoOne, entry: &TaskEvidence) -> Result<(Given, bool), No> {
        // Taken up by it: it hung in no plan before, and does now.
        let hung = |s: &Side| (s.parent.as_deref()).is_some_and(|p| planned_under(&self.now, p));
        let loose = e.kind == TaskKind::Item
            && hung(&e.after)
            && (e.before.as_ref()).is_some_and(|b| !hung(b));
        let t = self.at(&e.id)?;
        let was_open = !t.state.is_closed();
        let became = match &e.before {
            Some(b) => {
                b.put_back(&e.after, t);
                if loose {
                    t.parent = Some(INBOX.into());
                }
                self.beside_back(&e.id, (b, &e.after), !was_open);
                if loose {
                    Given::Inbox
                } else {
                    Given::Back
                }
            }
            None => {
                t.state = TaskState::Abandoned;
                Given::Gone
            }
        };
        let t = self.at(&e.id)?;
        if t.state.is_closed() {
            t.claim = None;
        }
        // Its close ended the review for good.
        let review =
            super::is_project(t) && !was_open && !t.state.is_closed() && t.review.take().is_some();
        t.evidence.push(entry.clone());
        // Nothing starts because something was taken back.
        self.asks(&e.id, doing::AGAIN)?;
        Ok((became, review))
    }

    /// What is kept beside the record of `id`, as it was in `was`; `shut`: it had ended until now. No yes for a project's next
    /// task comes back with it, and a project that is open again takes none by itself: he says so again.
    fn beside_back(&mut self, id: &str, (was, after): (&Side, &Side), shut: bool) {
        if was.title_by != after.title_by {
            let by = was.title_by.clone().unwrap_or_default();
            self.titles.insert(id.into(), by);
        }
        let marks = Marks {
            yes: None,
            ..was.marks.clone()
        };
        self.marks.insert(id.into(), marks);
        let mut more = was.more.clone();
        // A budget that was taken away, or replaced, is not given again by taking something else back.
        let still = |t: &Takes| after.more.takes.as_ref().is_some_and(|now| now.id == t.id);
        more.takes = more.takes.filter(|t| !shut && still(t));
        // Nor is a reminder that a conversation set, which stands: the task goes on knowing of it.
        if help::newly_apart(Some(was), after) {
            more.help = after.more.help.clone();
        }
        // What a look found since is no part of what is taken back.
        more.found = (super::more::get(self.w.store, id).ok()).and_then(|m| m.found);
        if more != after.more {
            self.more.insert(id.into(), more);
        }
    }

    /// Of these open again, what was in something that has ended since goes to the Inbox, and what is in it goes with it; their
    /// names.
    fn fall(&mut self, ids: &[String]) -> Result<Vec<String>, No> {
        let mut fell = Vec::new();
        for id in ids {
            let t = self.get(id)?;
            let up = t.parent.as_deref().and_then(|p| by_id(&self.now, p));
            let out = up.is_some_and(|p| p.state.is_closed());
            if t.kind == TaskKind::Item && !t.state.is_closed() && out {
                fell.push(t.title.clone());
                self.at(id)?.parent = Some(INBOX.into());
            }
        }
        Ok(fell)
    }

    /// Takes out of `same` each milestone that would open under a project that stays closed: it has no other place.
    fn under_an_end(&self, same: &mut BTreeMap<&str, Option<&Side>>) -> BTreeSet<String> {
        let open = |id: &str| match same.get(id) {
            Some(b) => b.is_some_and(|b| !b.state.is_closed()),
            None => by_id(&self.now, id).is_some_and(|t| !t.state.is_closed()),
        };
        let shut: BTreeSet<String> = (same.keys().filter_map(|id| by_id(&self.now, id)))
            .filter(|t| t.kind == TaskKind::Milestone && t.state.is_closed() && open(&t.id))
            .filter(|t| t.parent.as_deref().is_some_and(|p| !open(p)))
            .map(|t| t.id.clone())
            .collect();
        same.retain(|id, _| !shut.contains(*id));
        shut
    }

    /// The tasks of `u` that are as it left them, each with what it was before; none for one it made. One whose old place is
    /// inside it by now is not: where it is, is what was done since.
    fn as_left<'u>(
        &self,
        u: &'u Undoing,
        without: &BTreeSet<String>,
    ) -> Result<BTreeMap<&'u str, Option<&'u Side>>, No> {
        let mut same = BTreeMap::new();
        for e in u.entries.iter().filter(|e| !without.contains(&e.id)) {
            let now = Side::read(self.w.store, self.get(&e.id)?).map_err(broken)?;
            if e.after.alike(&now) {
                same.insert(e.id.as_str(), e.before.as_ref());
            }
        }
        loop {
            let up = |id: &str| match same.get(id) {
                Some(Some(b)) => b.parent.as_deref(),
                _ => by_id(&self.now, id).and_then(|t| t.parent.as_deref()),
            };
            let round = |id: &str| {
                let above = std::iter::successors(up(id), |p| up(p)).take(64);
                above.into_iter().any(|p| p == id)
            };
            let moved = |id: &str| {
                let now = by_id(&self.now, id).and_then(|t| t.parent.as_deref());
                up(id) != now
            };
            let Some(id) = same.keys().find(|id| moved(id) && round(id)).copied() else {
                return Ok(same);
            };
            same.remove(id);
        }
    }

    /// Of the tasks an undo gives back (`same`, each with what it was; none for one it takes away), those it would end over
    /// something that stays open in them: they stay, and the rest is given back without them.
    fn still_holds(&self, same: &BTreeMap<&str, Option<&Side>>) -> BTreeSet<String> {
        let mut stays = BTreeSet::new();
        let ends = |id: &str| match same.get(id) {
            Some(Some(b)) => b.state.is_closed(),
            other => other.is_some(),
        };
        loop {
            let holds = |id: &str| {
                self.now.iter().filter(|t| t.session.is_none()).any(|t| {
                    let kept = stays.contains(&t.id);
                    let was = same.get(t.id.as_str()).filter(|_| !kept);
                    let parent = match was {
                        Some(Some(b)) => &b.parent,
                        _ => &t.parent,
                    };
                    let open = match was {
                        Some(_) => !ends(&t.id),
                        None => !t.state.is_closed(),
                    };
                    open && parent.as_deref() == Some(id)
                })
            };
            let open = |id: &str| self.get(id).is_ok_and(|t| !t.state.is_closed());
            let more: Vec<String> = (same.keys())
                .filter(|id| !stays.contains(**id) && open(id) && ends(id) && holds(id))
                .map(ToString::to_string)
                .collect();
            if more.is_empty() {
                return stays;
            }
            stays.extend(more);
        }
    }

    fn close(&mut self, a: &PlanAct) -> Result<(), No> {
        let PlanAct::Close {
            id,
            how,
            open,
            reason,
            seen,
        } = a
        else {
            unreachable!("asked for Close alone")
        };
        let p = self.get(id)?.clone();
        if p.state.is_closed() {
            return no(format!(
                "the project is {} already: there is nothing to close",
                p.state.as_str()
            ));
        }
        let ends = ends(&self.now, &p);
        if seen.as_ref().is_some_and(|s| *s != ends.seen) {
            return Err(No::Stale(
                "What is in it changed since you looked. Nothing changed: look again.".into(),
            ));
        }
        if *how == ProjectEnd::Done && !ends.tasks.is_empty() && open.is_none() {
            let titles: Vec<String> = ends.tasks.iter().map(|n| n.title.clone()).collect();
            return no(format!(
                "{} open in {}: {}. Say whether they go to the Inbox or {}; they are not done because the \
                 project is.",
                match titles.len() {
                    1 => "1 task is".to_string(),
                    n => format!("{n} tasks are"),
                },
                named(&p),
                wire::listed(&titles),
                wire::DROP.past
            ));
        }
        let tasks: Vec<String> = ends.tasks.iter().map(|n| n.id.clone()).collect();
        let entry = self.note(&format!("closed as {}", how.shown()), reason.as_deref());
        for id in &tasks {
            let whole = (self.get(id)?.parent.as_ref()).is_some_and(|p| tasks.contains(p));
            let t = self.at(id)?;
            match open {
                Some(OpenGoes::Inbox) if whole => {}
                Some(OpenGoes::Inbox) => t.parent = Some(INBOX.into()),
                _ => {
                    t.state = TaskState::Abandoned;
                    t.claim = None;
                    t.proposal = None;
                }
            }
        }
        for n in &ends.milestones {
            let t = self.at(&n.id)?;
            t.state = TaskState::Abandoned;
            t.claim = None;
            t.proposal = None;
        }
        let shown = self.asked.evidence.clone();
        let t = self.at(id)?;
        t.state = how.state();
        t.proposal = None;
        t.claim = None;
        t.evidence.extend(shown);
        t.evidence.push(entry);
        self.ends = Some(ends);
        Ok(())
    }

    // -------------------------------------------------- the result, judged

    fn changed(&self) -> Vec<&TaskRecord> {
        self.now
            .iter()
            .filter(|t| {
                by_id(&self.was, &t.id) != Some(*t)
                    || self.more.contains_key(&t.id)
                    || self.placed.contains_key(&t.id)
            })
            .collect()
    }

    /// That each step it takes a task through is one there is, for this hand (`stage::STEPS`).
    fn check_step(&self, t: &TaskRecord) -> Result<(), No> {
        if t.kind != TaskKind::Item || t.session.is_some() {
            return Ok(());
        }
        let stage = |all: &[TaskRecord], t: &TaskRecord, d: Option<&Doing>| {
            planned(all, t).then(|| (self.w.stage)(all, t, d)).flatten()
        };
        let stored = doing::get(self.w.store, &t.id).map_err(broken)?;
        let was = by_id(&self.was, &t.id);
        let from = was.and_then(|w| (self.w.stage)(&self.was, w, stored.as_ref()));
        let d = self.doing.get(&t.id).or(stored.as_ref());
        let Some(to) = stage(&self.now, t, d) else {
            return Ok(());
        };
        let ends = from.is_none() && to.has_ended();
        let who = match self.pauses {
            true => Who::Owner,
            false => self.hand.who(),
        };
        if ends || may_step(from, to, who) {
            return Ok(());
        }
        no(format!(
            "{} is {} and does not become {} that way. Nothing changed.",
            named(t),
            from.map_or("new".into(), |f| f.word().to_lowercase()),
            to.word().to_lowercase()
        ))
    }

    /// Whether the plan that came of it can stand.
    fn check(&self) -> Result<(), No> {
        for t in self.changed() {
            self.check_step(t)?;
            match t.state.is_closed() {
                true => self.check_ended(t)?,
                false => self.check_open(t)?,
            }
        }
        Ok(())
    }

    fn check_ended(&self, t: &TaskRecord) -> Result<(), No> {
        if by_id(&self.was, &t.id).is_some_and(|w| w.state.is_closed()) {
            return Ok(());
        }
        let parts: Vec<String> = graph::children(&self.now, &t.id)
            .into_iter()
            .filter(|c| c.session.is_none() && !c.state.is_closed())
            .map(|c| c.title.clone())
            .collect();
        if !parts.is_empty() {
            return no(format!(
                "{} has {} open: {}. Finish or move {}, or say that {} {} with it. Nothing changed.",
                named(t),
                match parts.len() {
                    1 => "1 part".to_string(),
                    n => format!("{n} parts"),
                },
                wire::listed(&parts),
                if parts.len() == 1 { "it" } else { "them" },
                if parts.len() == 1 { "it" } else { "they" },
                wire::DROP.past,
            ));
        }
        if let Some(run) = self.at_work(t) {
            return no(works_on(run, t));
        }
        Ok(())
    }

    /// A run that goes on under `t`, or holds it, but for the one that ends it itself. A conversation that holds it stops
    /// nothing: its claim ends here.
    fn at_work(&self, t: &TaskRecord) -> Option<&TaskRecord> {
        // Its own run may say how it stands, and is no reason against that.
        let own = self.hand.turn.as_ref().map(|(s, _)| s.as_str());
        let alive = |r: &TaskRecord| {
            r.session.as_deref() != own
                && graph::execution_of(r).is_some_and(|e| (self.w.alive)(&e))
        };
        let under = graph::subtree(&self.was, &t.id);
        if let Some(run) = under.iter().find(|r| r.session.is_some() && alive(r)) {
            return by_id(&self.now, &run.id);
        }
        let c = by_id(&self.was, &t.id)?.claim_at(self.w.now_ms)?;
        // He gave it to that one, and what he does with it since is his: its hold is no reason against that.
        if self.hand.is_his_word() && self.was_given(&t.id, &c.session) {
            return None;
        }
        if (self.hand.turn.as_ref()).is_some_and(|(session, _)| *session == c.session) {
            return None;
        }
        (self.now.iter()).find(|r| r.session.as_deref() == Some(&c.session) && alive(r))
    }

    fn check_open(&self, t: &TaskRecord) -> Result<(), No> {
        if t.session.is_some() {
            return Ok(());
        }
        // First: what comes round to itself reaches no project, and would look like nobody's.
        if self.circle(&t.id) {
            return no(format!(
                "{} would wait for itself: it cannot be part of, or wait for, what waits for it",
                named(t)
            ));
        }
        // Of what hangs in no plan, only where it was put is judged.
        let put = by_id(&self.was, &t.id).is_none_or(|w| w.parent != t.parent);
        if !put && !planned(&self.now, t) {
            return Ok(());
        }
        if let Some(p) = t.parent.as_deref().filter(|p| *p != INBOX) {
            let p = self.get(p)?;
            if p.state.is_closed() {
                return no(format!(
                    "{} is {}: nothing open goes under it",
                    named(p),
                    marked(p.state)
                ));
            }
            if t.kind == TaskKind::Milestone && !super::is_project(p) {
                return no("a milestone goes under a project");
            }
            if !self.stands(t) {
                return no(format!("what {} is in has ended", named(t)));
            }
        }
        let above = std::iter::successors(Some(t), |x| {
            x.parent.as_deref().and_then(|p| by_id(&self.now, p))
        })
        .take(64)
        .count();
        if above - 1 + self.height(&t.id, 0) > DEPTH {
            return no(format!("a plan is at most {DEPTH} deep"));
        }
        Ok(())
    }

    fn height(&self, id: &str, at: usize) -> usize {
        if at > 64 {
            return at;
        }
        graph::children(&self.now, id)
            .iter()
            .filter(|c| c.session.is_none())
            .map(|c| 1 + self.height(&c.id, at + 1))
            .max()
            .unwrap_or(0)
    }

    /// Whether `id` comes round to itself by what it needs: its open parts, and what it waits for.
    fn circle(&self, id: &str) -> bool {
        self.reaches(id, id)
    }

    // -------------------------------------------------- what is written

    /// A changed record on both sides of the act, with whose words it holds.
    fn sides(&self, t: &TaskRecord) -> Result<UndoOne> {
        let store = self.w.store;
        let before = (by_id(&self.was, &t.id))
            .map(|w| Side::read(store, w))
            .transpose()?;
        let mut after = Side::read(store, t)?;
        if let Some(by) = self.titles.get(&t.id) {
            after.title_by = Some(by.clone()).filter(|b| !b.is_empty());
        }
        if let Some(m) = self.more.get(&t.id) {
            after.more = m.clone();
        }
        let rev = after.marks.rev + u64::from(!self.helping.found);
        if let Some(m) = self.marks.get(&t.id) {
            after.marks = m.clone();
        }
        after.marks.rev = rev;
        self.yes_after(t, before.as_ref(), &mut after)?;
        Ok(UndoOne {
            id: t.id.clone(),
            kind: t.kind,
            before,
            after,
        })
    }

    /// His yes to a task that this act changes, for a project's next task (`kept::has_yes`): one he had said stays, to the
    /// task as he makes it, where he changes it by his own hand. Any other change leaves it a yes to what was. One that ended,
    /// or whose act he takes back, has none: he says it again.
    fn yes_after(&self, t: &TaskRecord, before: Option<&Side>, after: &mut Side) -> Result<()> {
        if self.undoes || self.no_yes.contains(&t.id) {
            after.marks.yes = None;
            return Ok(());
        }
        let was = by_id(&self.was, &t.id).filter(|_| before.is_some());
        let had = match was {
            Some(w) if self.hand.his && !w.state.is_closed() => {
                let place = next::place_of(w, &|id| by_id(&self.was, id));
                super::kept::has_yes(self.w.store, w, &place)?
            }
            _ => false,
        };
        let ended = was.is_some_and(|w| w.state.is_closed());
        if self.yes.contains(&t.id) || had {
            after.marks.yes = Some(self.yes_to(t, &after.more));
        } else if ended
            || after.state.is_closed()
            || after.marks.yes.as_ref() != Some(&self.yes_to(t, &after.more))
        {
            after.marks.yes = None;
        }
        Ok(())
    }

    /// What a yes to `t` as it is now is to.
    fn yes_to(&self, t: &TaskRecord, more: &PlanMore) -> String {
        let place = next::place_of(t, &|id| by_id(&self.now, id));
        super::kept::said_yes_to(t, more, &place)
    }

    fn said_of(&self, u: &Undoing) -> Vec<wire::PlanLine> {
        // Theseus's may cost, and says how much; a new one with a date says what comes then.
        let more = |id: &str, new: bool| {
            let Ok(t) = self.get(id) else {
                return String::new();
            };
            let whose = ToDo::of(&t.owner);
            let more = self.beside(id).ok().unwrap_or_default();
            // Theseus begins at its start, or, where it has none, on its date.
            let day =
                |ms: Option<u64>| (ms.filter(|_| new)).map(|d| super::stage::at(d, self.w.now_ms));
            let mut out = match whose {
                ToDo::Unsaid => String::new(),
                ToDo::Theseus => day(more.start_at_ms.or(t.due_at_ms))
                    .map_or(String::new(), |d| format!(" on {d}")),
                ToDo::His => {
                    let help = more.help.as_ref().filter(|_| new);
                    help::beside_new(help, t.due_at_ms.filter(|_| new), self.w.now_ms)
                }
            };
            let kept = self.kept(id).ok().filter(|_| whose == ToDo::Theseus);
            if let Some(b) = kept.and_then(|d| d.budget_micros) {
                out.push_str(&format!(", with a budget of {}", theseus_kernel::usd(b)));
            }
            out
        };
        let mut lines = u.lines(&|p| self.place_words(p), &more);
        let title = |id: &str| by_id(&self.now, id).map(|t| t.title.clone());
        lines.extend(beside::placed_lines(&u.placed, &title));
        // Said again to one that is Theseus's already: its words are the same, and it may start all the same.
        for id in &u.again {
            let said = (lines.iter())
                .any(|l| l.ids.contains(id) && l.what.contains(super::kept::THESEUS_DOES));
            let still = by_id(&self.now, id)
                .filter(|t| ToDo::of(&t.owner) == ToDo::Theseus && !t.state.is_closed());
            if let (false, Some(t)) = (said, still) {
                lines.push(wire::PlanLine {
                    what: format!("Theseus's to do, told again{}", more(id, false)),
                    ids: vec![id.clone()],
                    titles: vec![t.title.clone()],
                });
            }
        }
        lines
    }

    /// Each record that changed, at its next version, and what its row says.
    fn records(&self, out: &mut Written) {
        for t in self.changed() {
            let was = by_id(&self.was, &t.id);
            let mut t = t.clone();
            t.updated_at_ms = self.w.now_ms;
            t.version = was.map_or(1, |w| w.version + 1);
            self.renew(&mut t);
            let verb = match was {
                None => "created",
                Some(w) if t.state.is_closed() && !w.state.is_closed() => "closed",
                Some(_) => "updated",
            };
            let mut fields = was.map_or(vec![], |w| fields(w, &t));
            fields.extend(self.more.contains_key(&t.id).then_some("beside"));
            fields.extend(self.placed.contains_key(&t.id).then_some("order"));
            let added =
                t.evidence.len() - was.map_or(0, |w| w.evidence.len()).min(t.evidence.len());
            let mut more = json!({"added": added});
            if was.is_none() {
                more["pieces"] = json!(self.asked.pieces);
            }
            if !fields.is_empty() {
                more["fields"] = json!(fields.join(","));
            }
            out.more.insert(t.id.clone(), more);
            out.changed.push((verb, t, was.map(|w| w.version)));
        }
        // A split's own task: at its next version, and its holder's claim good for longer.
        let split = (self.asked.touches.as_deref())
            .filter(|id| {
                !out.changed.is_empty() && !out.changed.iter().any(|(_, t, _)| t.id == *id)
            })
            .and_then(|id| by_id(&self.now, id));
        if let Some(t) = split {
            let mut t = t.clone();
            let from = t.version;
            t.version += 1;
            t.updated_at_ms = self.w.now_ms;
            self.renew(&mut t);
            let kids: Vec<&str> = (out.changed.iter())
                .filter(|(verb, _, _)| *verb == "created")
                .map(|(_, k, _)| k.id.as_str())
                .collect();
            let more = json!({"children": kids.len(), "ids": kids});
            out.more.insert(t.id.clone(), more);
            out.changed.push(("split", t, Some(from)));
        }
    }

    /// The act, as one frame: the records, what gives it back, and what he is told of it.
    fn done(mut self, said: Option<String>, acts: &[PlanAct]) -> Result<Written, No> {
        let mut now = Undoing::default();
        for t in self.changed() {
            if !self.only_placed(t) {
                now.entries.push(self.sides(t).map_err(broken)?);
            }
        }
        self.orders_changed(&mut now)?;
        now.again.extend(self.again.iter().cloned());
        let (id, had, dropped) = self.turns_undo().map_err(broken)?;
        now.words_put_back(&had);
        let act = acts.first().map_or("", name_of);
        let lines = self.said_of(&now);
        let mut out = Written {
            said: said.unwrap_or_else(|| match lines.is_empty() {
                true => "It is so already: nothing changed.".into(),
                false => {
                    let said: Vec<String> = (lines.iter())
                        .map(|l| wire::said(&l.titles, &l.what))
                        .collect();
                    said.join(" ")
                }
            }),
            ends: self.ends.take(),
            act,
            now_ms: self.w.now_ms,
            there: self.there.take(),
            ..Default::default()
        };
        self.records(&mut out);
        self.reminders_owed(&mut out)?;
        for e in &now.entries {
            if e.before.as_ref().and_then(|b| b.title_by.as_ref()) != e.after.title_by.as_ref() {
                let by = e.after.title_by.clone().unwrap_or_default();
                let key = graph::title_by_key(&e.id);
                out.metas.push(meta(&key, &by).map_err(broken)?);
            }
            let key = format!("{MARKS}{}", e.id);
            out.metas.push(meta(&key, &e.after.marks).map_err(broken)?);
        }
        for (id, d) in &self.doing {
            out.metas.push(doing::record(id, d).map_err(broken)?);
        }
        self.beside_metas(&mut out, &now)?;
        self.help_metas(&mut out)?;
        if self.quiet {
            return Ok(out);
        }
        // What a run left that ended nothing is in the task's history, and is no act he takes back.
        if acts.is_empty()
            && !self.helping.notes
            && !now
                .lines(&|_| String::new(), &|_, _| String::new())
                .iter()
                .any(|l| !l.what.is_empty())
        {
            return Ok(out);
        }
        match acts.first() {
            Some(PlanAct::Undo { .. }) if self.helping.only_habit => return Ok(out),
            Some(PlanAct::Undo { id }) => {
                let id = undo_name(id).0;
                if let Some(mut u) = undoing(self.w.store, id).map_err(broken)? {
                    u.done = true;
                    out.metas
                        .push(meta(&format!("{UNDO}{id}"), &u).map_err(broken)?);
                }
                self.mark(&mut out, |c| c.id == id, |c| c.undone = true)?;
                let told = out.changes.iter().flatten().find(|c| c.id == id);
                out.taken_back = told.filter(|c| c.post.is_some()).cloned();
                return Ok(out);
            }
            Some(PlanAct::Seen { changes }) => {
                let as_seen = |c: &PlanChange| changes.get(&c.id) == Some(&c.acts);
                self.mark(&mut out, as_seen, |c| c.seen = true)?;
                return Ok(out);
            }
            Some(PlanAct::Close { id, how, .. }) => {
                out.how = how.word();
                out.closed = by_id(&self.was, id).cloned();
            }
            _ => {}
        }
        match now.entries.is_empty() && now.orders.is_empty() {
            false => {
                let whole = self.keep_undo(&mut out, (id, had, dropped), now)?;
                self.answers_told(&mut out, Some(&whole))?;
            }
            // Asked again: what gives back the first is what gives this back.
            true if out.there.is_some() && had.acts > 0 => out.undo = Some(id),
            true => {}
        }
        Ok(out)
    }

    /// A plain task's reminder follows its date and what is done about it, and whatever ends it, holds it or gives it to
    /// Theseus.
    fn reminders_owed(&self, out: &mut Written) -> Result<(), No> {
        let had_one =
            |t: &TaskRecord| by_id(&self.was, &t.id).is_some_and(|w| w.due_at_ms.is_some());
        let mut owed: BTreeMap<String, u64> = BTreeMap::new();
        for (_, t, _) in &out.changed {
            let dated = !t.kind.is_item() || t.due_at_ms.is_some() || had_one(t);
            if dated || self.reminds_anew(t)? {
                owed.insert(t.id.clone(), t.version);
            }
        }
        if !owed.is_empty() {
            let mut all = super::kept::owed(self.w.store).map_err(broken)?;
            all.extend(owed);
            out.metas
                .push(super::kept::owed_record(&all).map_err(broken)?);
        }
        Ok(())
    }

    /// The holder's own act renews its claim.
    fn renew(&self, t: &mut TaskRecord) {
        if let (Some(c), Some((by, ms))) = (&mut t.claim, &self.asked.renews) {
            if c.by == *by && c.holds_at(self.w.now_ms) {
                c.until_ms = self.w.now_ms + ms;
            }
        }
    }

    /// Lines of what he is told, marked.
    fn mark(
        &self,
        out: &mut Written,
        which: impl Fn(&PlanChange) -> bool,
        how: impl Fn(&mut PlanChange),
    ) -> Result<(), No> {
        let mut all = changes(self.w.store, self.w.reached).map_err(broken)?;
        if all.iter().any(&which) {
            all.iter_mut().filter(|c| which(c)).for_each(how);
            out.changes = Some(all);
        }
        Ok(())
    }

    /// The undo this act goes into: its id, what its turn did before it, and how many tasks the turn dropped in those he
    /// took back already. A turn has one, and one more after each time he took it back.
    fn turns_undo(&self) -> Result<(String, Undoing, usize)> {
        // An answer to what he was asked about a change goes into that change's own undo.
        if let Some(id) = &self.helping.folds {
            let had = undoing(self.w.store, id)?.unwrap_or_default();
            return Ok((id.clone(), had, 0));
        }
        let key = match &self.hand.turn {
            Some((_, turn)) => turn.as_str(),
            None => self.w.key.as_str(),
        };
        let base = undo_of(key);
        let (mut id, mut n, mut dropped) = (base.clone(), 1, 0);
        while let Some(had) = undoing(self.w.store, &id)? {
            if !had.done {
                return Ok((id, had, dropped));
            }
            dropped += had.dropped.len();
            n += 1;
            id = format!("{base}_{n}");
        }
        Ok((id, Undoing::default(), dropped))
    }

    /// What gives the act back, with what its turn did before it; and, when it was not his own hand, the turn's line.
    fn keep_undo(
        &self,
        out: &mut Written,
        (id, mut whole, dropped): (String, Undoing, usize),
        now: Undoing,
    ) -> Result<Undoing, No> {
        whole.take(now);
        if self.hand.turn.is_some() && !self.hand.there {
            let ends = |t: &(&str, TaskRecord, Option<u64>)| {
                super::is_project(&t.1) && t.1.state.is_closed()
            };
            if out.changed.iter().any(ends) || dropped + whole.dropped.len() > HELD {
                return no(format!(
                    "The owner did not begin this turn, and closing a project, or dropping more than {HELD} tasks, is \
                     asked first: tell him what you would end and why, and let him say. Nothing changed."
                ));
            }
        }
        out.metas
            .push(meta(&format!("{UNDO}{id}"), &whole).map_err(broken)?);
        out.undo = Some(id.clone());
        if self.hand.his || self.helping.folds.is_some() {
            return Ok(whole);
        }
        let mut all = changes(self.w.store, self.w.reached).map_err(broken)?;
        let at = (all.iter().position(|c| c.id == id)).unwrap_or_else(|| {
            all.push(PlanChange {
                id: id.clone(),
                by: self.hand.by.clone(),
                session: self.hand.turn.as_ref().map(|(s, _)| s.clone()),
                ..Default::default()
            });
            all.len() - 1
        });
        let c = &mut all[at];
        c.lines = self.said_of(&whole);
        c.acts = whole.acts;
        out.told_before = c.post.is_some();
        c.at_ms = self.w.now_ms;
        // It says more than the message, or he, has seen; or nothing any more, where the turn took it back itself.
        c.post = None;
        c.told = false;
        c.seen = c.lines.is_empty();
        out.told = Some(id);
        out.changes = Some(all);
        Ok(whole)
    }
}

/// What an undo made of a task: as before, as before but in the Inbox, or not there any more.
enum Given {
    Back,
    Inbox,
    Gone,
}

/// The fields of a task's words and dates that differ, for its row.
fn fields(was: &TaskRecord, now: &TaskRecord) -> Vec<&'static str> {
    [
        ("title", was.title != now.title),
        ("deps", was.deps != now.deps),
        ("due", was.due_at_ms != now.due_at_ms),
        ("objective", was.objective != now.objective),
        ("acceptance", was.acceptance != now.acceptance),
    ]
    .into_iter()
    .filter_map(|(f, changed)| changed.then_some(f))
    .collect()
}

/// What an undo came to: what became of each task, by its name.
fn undone(head: &str, groups: impl IntoIterator<Item = (&'static str, Vec<String>)>) -> String {
    let mut said = head.to_string();
    for (what, titles) in groups {
        if !titles.is_empty() {
            said.push_str(&format!(" {what}: {}.", wire::listed(&titles)));
        }
    }
    said
}

/// The undo of what `turn` changed, by its id.
pub(super) fn undo_of(turn: &str) -> String {
    format!("und_{}", tail(turn))
}

fn tail(key: &str) -> &str {
    key.split_once('_').map_or(key, |(_, t)| t)
}

fn works_on(run: &TaskRecord, t: &TaskRecord) -> String {
    format!(
        "“{}” works on {}: stop it first (`theseus cancel {}`), or let it finish. Nothing changed.",
        run.title,
        named(t),
        crate::task::short(run.session.as_deref().unwrap_or(&run.id))
    )
}

/// The entry in a task's history that says he paused it.
pub const PAUSED: &str = "paused";

/// `owner`, as a call says it.
fn whose_of(s: &str) -> Result<ToDo, No> {
    ToDo::named(s).ok_or_else(|| {
        No::Words(format!(
            "a task is `{}`'s to do or `{}`'s, not `{s}`'s",
            stage::HIS,
            stage::THESEUS
        ))
    })
}

/// How a task ended, after `it is`.
fn marked(s: TaskState) -> String {
    match s {
        TaskState::Abandoned => format!("marked {}", ended(s)),
        s => ended(s).to_string(),
    }
}

fn named(t: &TaskRecord) -> String {
    wire::named(std::slice::from_ref(&t.title))
}

/// What a close of `p` ends: its open planned records, by name, and the mark of that list. Runs are not in it: a close
/// waits for one that goes on, and leaves the others as they are. What reminders and which review stop is the caller's to
/// say, who can see them.
pub fn ends(tasks: &[TaskRecord], p: &TaskRecord) -> PlanEnds {
    use sha2::{Digest, Sha256};
    let mut e = PlanEnds {
        title: p.title.clone(),
        review: p.review.is_some(),
        ..Default::default()
    };
    let mut h = Sha256::new();
    h.update(format!("{}:{}", p.id, p.version));
    for t in graph::subtree(tasks, &p.id) {
        if t.id == p.id || t.state.is_closed() || !planned(tasks, t) {
            continue;
        }
        h.update(format!(
            ";{}:{}:{}:{}",
            t.id,
            t.title,
            t.parent.as_deref().unwrap_or(""),
            t.due_at_ms.unwrap_or(0)
        ));
        let n = PlanName {
            id: t.id.clone(),
            title: t.title.clone(),
        };
        match t.kind {
            TaskKind::Milestone => e.milestones.push(n),
            _ => e.tasks.push(n),
        }
    }
    e.seen = hex::encode(&h.finalize()[..8]);
    e
}

#[cfg(test)]
#[path = "tests_acts.rs"]
mod tests;
