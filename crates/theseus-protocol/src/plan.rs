//! What the owner plans, changed (issue 157, step 2): one kind of act for every surface and every tool, `project.act`,
//! on the records a project is made of (`tasks::TaskRecord`). The daemon does it in one place
//! (`theseus_core::project::acts`), and what was not done by the owner's own hand it tells him, with Undo
//! ([`PlanChange`]).
//!
//! The sentences are here too, so the web, Discord and the terminal say an act in the same words.

use serde::{Deserialize, Serialize};

pub use crate::plan_more::{MorePatch, PlanLink, PlanMore, Priority, Takes};
use crate::projects::{MilestoneSpec, ProjectEnd};
use crate::tasks::TaskRecord;
use crate::work::shelf::Shelf;

/// The parent of a task that is in the owner's Inbox: no record has this id, so a reader that does not know it takes
/// the task to be in no project, which it is.
pub const INBOX: &str = "tsk_inbox";
/// How a call names it.
pub const INBOX_NAME: &str = "inbox";

/// The word for ending a task that is not done, as he reads it everywhere: on a button, in the sentence after it, over the
/// drawer. This line alone changes it (`protocol.gen/PlanWords.ts` is written from it); the wire's and the terminal's
/// `drop` stay what they are.
pub const DROP: DropWord = DropWord {
    act: "Won't do",
    past: "won't be done",
    state: "won't do",
    name: "Won't do",
};

/// [`DROP`]'s forms: the button, `“Paint the buoys” won't be done.`, the state in a line, and the drawer.
#[derive(Debug, Clone, Copy)]
pub struct DropWord {
    pub act: &'static str,
    pub past: &'static str,
    pub state: &'static str,
    pub name: &'static str,
}

/// What an edit changes: a field that is absent stays as it is.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub title: Option<String>,
    /// What it is for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub objective: Option<String>,
    /// What done means, a line each.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub acceptance: Option<Vec<String>>,
    /// Its date in `wake.at`'s words (`2026-11-03`, `fri 09:00`, `in 3d`), or `none`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub due: Option<String>,
    /// The tasks it waits for, replacing the list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub waits_for: Option<Vec<String>>,
    /// Its priority, start, notes and links.
    #[serde(flatten)]
    #[cfg_attr(test, ts(flatten))]
    pub more: MorePatch,
}

impl PlanPatch {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// Where a closing project's open tasks go.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpenGoes {
    /// To the Inbox, each with what hangs under it.
    Inbox,
    Drop,
}

/// How an item of the self loop's own list is settled (`PlanAct::OwnSettle`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum OwnEnd {
    Done,
    /// Won't do.
    Drop,
}

/// One act. A task or a project is named by its id or the end of it, and a project by its title too.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum PlanAct {
    /// A project. It never brings a weekly review: nothing here costs anything.
    New {
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        objective: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        acceptance: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        due: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        milestones: Vec<MilestoneSpec>,
    },
    /// A task in a project, under a milestone or under a task, or in the Inbox (`inbox`); or a milestone of a project.
    Add {
        to: String,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        objective: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        acceptance: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        due: Option<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        milestone: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        waits_for: Vec<String>,
        /// Whose it is to do: `owner` or `theseus`; left out, he is asked.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        owner: Option<String>,
        /// The budget of one that is Theseus's, in dollars, for all its tries.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        budget_usd: Option<f64>,
        /// Its priority, start, notes and links.
        #[serde(flatten)]
        #[cfg_attr(test, ts(flatten))]
        more: MorePatch,
    },
    Edit {
        id: String,
        patch: PlanPatch,
    },
    Done {
        ids: Vec<String>,
        /// What shows it, in a line.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        note: Option<String>,
    },
    Drop {
        ids: Vec<String>,
        /// With whatever is open under them now. Without it an open part refuses the act and is named.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        with_parts: bool,
    },
    /// Done or Won't do on one item of the self loop's own list, which no other act of the plan touches. It has no Undo.
    OwnSettle {
        id: String,
        how: OwnEnd,
        /// The version that the page showed him; without it, it is refused.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        version: Option<u64>,
        /// The page said, before the press, that there is no Undo; without that, it is refused.
        #[serde(default)]
        no_undo_shown: bool,
    },
    Reopen {
        ids: Vec<String>,
    },
    /// "I'll do it": his own to do from now on. What it waited for that will not be done is taken away.
    Mine {
        ids: Vec<String>,
    },
    /// To a running task or a panel, by its id, the end of it, or its title: it hears of it, and does it beside its own work.
    /// His own word alone. When that ends without having closed it, it is his again.
    Give {
        ids: Vec<String>,
        to: String,
    },
    /// "Have Theseus do it": Theseus's from now on. It is ready at once, unless Theseus must ask first or it waits for
    /// something; a task that failed is tried again.
    Start {
        ids: Vec<String>,
        /// The budget of each, in dollars; none is what a run of it gets.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        budget_usd: Option<f64>,
        /// A line of his to go with it: the answer to what it needed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        say: Option<String>,
        /// The task it waited for in vain, which he was asked about: it goes on without that one, and no other.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        without: Option<String>,
    },
    /// Held until he resumes it, with its run. By his own hand alone, both ways.
    Pause {
        ids: Vec<String>,
    },
    Resume {
        ids: Vec<String>,
    },
    Move {
        ids: Vec<String>,
        /// A project, a milestone, a task, or `inbox`.
        to: String,
    },
    /// Where a task stands in his own order: right before or right after another, in what that one is in, so that a drop
    /// between two lines is this one act. With neither, it leaves his order and goes by priority and date again.
    Order {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        before: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        after: Option<String>,
    },
    /// Theseus takes the next task of this project by itself, for `budget_usd` in all and `at_once` at a time (one where
    /// nothing is said). Without a budget it does so no more. By his own hand alone, both ways.
    Take {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        budget_usd: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        at_once: Option<u32>,
        /// The tasks a new budget is a yes to: those he was shown. Left out, all that are open there and nobody's.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        tasks: Option<Vec<String>>,
    },
    Close {
        id: String,
        #[serde(default)]
        how: ProjectEnd,
        /// Where its open tasks go. A project is not closed as done over open tasks until this says.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        open: Option<OpenGoes>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        reason: Option<String>,
        /// The `seen` of the list that was shown (`PlanEnds`): a close over another list is refused.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        seen: Option<String>,
    },
    /// He has seen what was changed (`PlanChange`): each by its id, with how many acts it had as he saw it. One that has
    /// more now is still news.
    Seen {
        changes: std::collections::BTreeMap<String, u32>,
    },
    /// His answer to the question about a new task (`PlanChange::asks`): once, and only while the task stands as it stood when
    /// he was asked.
    Answer {
        /// The change that asked, `und_…`.
        id: String,
        task: String,
        /// Which of its choices, from 0; none where he says it in his own words, with `how` and `when`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        choice: Option<u32>,
        /// `keep`, `remind`, `look` or `do`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        how: Option<String>,
        /// When he is to be reminded, in `wake.at`'s words.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        when: Option<String>,
    },
    /// What is assumed for a kind of thing (`help::Habit`): `keep`, `remind`, `look`, or `ask`, to be asked again.
    Habit {
        kind: String,
        how: String,
        /// For a reminder: the kind of time (`this_evening`, `weekend`, `hour_before`…).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        slot: Option<String>,
    },
    /// Give back what `id` changed: one act of his, or all that one turn of Theseus's did. A task that was changed again
    /// since stays as it is, and is named.
    Undo {
        /// `und_…`; with `:3` after it, as he was told of it with three acts: more by now refuses it.
        id: String,
    },
}

/// `project.act`.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanActParams {
    pub act: PlanAct,
    /// The version of each task as the asker saw it, by its whole id: one that has moved on refuses the act.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    #[cfg_attr(
        test,
        ts(as = "Option<std::collections::BTreeMap<String, u64>>", optional)
    )]
    pub versions: std::collections::BTreeMap<String, u64>,
    /// The asker's own id for this press: the same one twice makes one task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub key: Option<String>,
    /// Say what a close would end, or what a start would tell its run, and do nothing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub look: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub discord: Option<crate::DiscordOrigin>,
}

impl PlanActParams {
    pub fn of(act: PlanAct) -> Self {
        Self {
            act,
            versions: Default::default(),
            key: None,
            look: false,
            author: None,
            discord: None,
        }
    }
}

/// What an act came to.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlanActResult {
    /// The sentence every surface shows.
    pub said: String,
    /// The records it wrote, as they are now.
    #[serde(default)]
    pub changed: Vec<TaskRecord>,
    /// What gives it back (`undo`), for an act that can be.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub undo: Option<String>,
    /// For a close: what it ends, or ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub ends: Option<PlanEnds>,
    /// For an answer: the change that asked, as it stands now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub told: Option<PlanChange>,
    /// For a start that is only looked at (`look`): what the run will be told, whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub brief: Option<String>,
}

/// A task in a list that is shown before an act.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanName {
    pub id: String,
    pub title: String,
}

/// What a project's close ends, by name.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanEnds {
    pub title: String,
    /// Its open tasks, which go to the Inbox or are dropped.
    pub tasks: Vec<PlanName>,
    /// Open milestones: they are dropped.
    pub milestones: Vec<PlanName>,
    /// Its weekly review stops.
    pub review: bool,
    /// The reminders of its milestones' dates that stop.
    pub reminders: u32,
    /// What to send back as `seen`.
    pub seen: String,
}

/// What Theseus, or another agent, changed in one turn of what the owner plans: what he is told, and what gives it back.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanChange {
    /// `und_…`: what `undo` takes.
    pub id: String,
    /// `Theseus`, or an agent by its name.
    pub by: String,
    /// What came of it all, a line for each kind of change, as `said` words it.
    pub lines: Vec<PlanLine>,
    /// How many acts it has: a turn that goes on adds to it.
    pub acts: u32,
    /// The conversation it was done in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub session: Option<String>,
    /// When the last of it was done.
    pub at_ms: u64,
    /// The message that tells him where he was speaking, by its id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub post: Option<String>,
    /// That message is with him.
    #[serde(default)]
    pub told: bool,
    /// He has seen it in the list of what changed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub seen: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub undone: bool,
    /// What he is asked about the new ones of it, once; the last of it stays when it is answered.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asks: Vec<crate::help::PlanAsk>,
    /// Where its tasks are now, each place once: read with the list, and not kept.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<PlanPlace>,
}

/// Where a task is: the words, and what a press on them opens (the task or the milestone over it, its project, or
/// `tsk_inbox`).
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanPlace {
    pub id: String,
    pub words: String,
    /// Of a task that has ended: the drawer it lies in, as the daemon lists it. It stands in no list of that place any more,
    /// and is said to come from it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub drawer: Option<Shelf>,
}

/// The drawers of what has ended.
const ENDED: [Shelf; 4] = [Shelf::Done, Shelf::Failed, Shelf::Dismissed, Shelf::Dropped];

impl PlanPlace {
    /// Where `t`, which is listed on `shelf`, is, or was when it ended: the one thing every surface says it by. One that
    /// failed and asks for him still stands where it is.
    pub fn of<'a>(
        get: &dyn Fn(&str) -> Option<&'a TaskRecord>,
        t: &TaskRecord,
        shelf: Option<Shelf>,
    ) -> Self {
        let parent = t.parent.as_deref();
        Self {
            id: (parent.filter(|p| get(p).is_some())).map_or(INBOX.into(), Into::into),
            words: place(get, parent),
            drawer: shelf.filter(|s| ENDED.contains(s) && t.state.is_closed()),
        }
    }

    /// `Harbour survey › Drawings`, `Inbox`; of what has ended, `from Harbour survey`, `from the Inbox`.
    pub fn said(&self) -> String {
        match (self.drawer, self.words.strip_prefix("Inbox")) {
            (None, _) => self.words.clone(),
            (Some(_), Some(rest)) if rest.is_empty() || rest.starts_with(" \u{203a}") => {
                format!("from the Inbox{rest}")
            }
            (Some(_), _) => format!("from {}", self.words),
        }
    }
}

/// `“A” is done.`: what was done, and to which.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanLine {
    pub what: String,
    pub titles: Vec<String>,
    /// The tasks, by whole id, in the order of `titles`.
    pub ids: Vec<String>,
}

impl PlanChange {
    /// Whether he has still to be told.
    pub fn news(&self) -> bool {
        !(self.told || self.seen || self.undone)
    }

    /// What `undo` takes back of it as it is told here.
    pub fn undo(&self) -> String {
        format!("{}:{}", self.id, self.acts)
    }

    /// `“Chart the moorings” is done. 2 tasks are in “Harbour survey” now: “A”, “B”.`
    pub fn said(&self) -> String {
        let said: Vec<String> = self
            .lines
            .iter()
            .map(|l| said(&l.titles, &l.what))
            .collect();
        said.join(" ")
    }
}

/// `project.changes`: what was changed by another hand than the owner's.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChangesParams {
    /// Also what he was told as it was done, what he has seen, and what is undone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub all: bool,
    /// Of this conversation only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub session: Option<String>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChangesResult {
    /// The newest first.
    pub changes: Vec<PlanChange>,
}

/// The tasks and milestones of `records` that an act can name: no project, no run, no step a run keeps for itself, and
/// nothing under the records `apart` (the self loop's own list). In the order given.
pub fn tasks_of<'a>(records: &'a [TaskRecord], apart: &[String]) -> Vec<&'a TaskRecord> {
    let by: std::collections::HashMap<&str, &TaskRecord> =
        records.iter().map(|t| (t.id.as_str(), t)).collect();
    let outside = |t: &TaskRecord| {
        let mut at = Some(t);
        for _ in 0..64 {
            let Some(x) = at else { return true };
            if x.session.is_some() || apart.contains(&x.id) {
                return false;
            }
            at = x.parent.as_deref().and_then(|p| by.get(p)).copied();
        }
        false
    };
    records
        .iter()
        .filter(|t| t.kind != crate::tasks::TaskKind::Project && outside(t))
        .collect()
}

/// What a task is in, outermost first: its project, then the milestone or the task right over it. Empty: the Inbox.
pub fn chain<'a>(
    get: &dyn Fn(&str) -> Option<&'a TaskRecord>,
    parent: Option<&str>,
) -> Vec<&'a TaskRecord> {
    let over = parent.and_then(get);
    let mut at = over;
    for _ in 0..64 {
        match at {
            Some(t) if t.kind == crate::tasks::TaskKind::Project => break,
            Some(t) => at = t.parent.as_deref().and_then(get),
            None => break,
        }
    }
    let over = over.filter(|o| at.is_none_or(|p| p.id != o.id));
    at.into_iter().chain(over).collect()
}

/// **Where a task is, in words**, the same on every surface: `Harbour survey › Drawings`, `Inbox`, `Inbox › The bell`.
/// (`cockpit/src/lib/plans.ts`, `placeOf`, is the same for the pages; both are held to the same cases.)
pub fn place<'a>(get: &dyn Fn(&str) -> Option<&'a TaskRecord>, parent: Option<&str>) -> String {
    let of = chain(get, parent);
    let inbox = !of
        .first()
        .is_some_and(|t| t.kind == crate::tasks::TaskKind::Project);
    // One of his projects can be called that too.
    let names = of.iter().map(|t| match t.title.trim() {
        "Inbox" if t.kind == crate::tasks::TaskKind::Project => "Inbox (a project)",
        _ => t.title.as_str(),
    });
    let all: Vec<&str> = inbox.then_some("Inbox").into_iter().chain(names).collect();
    all.join(" \u{203a} ")
}

/// Whether a task is in a project, whatever that is called.
pub fn in_a_project(records: &[TaskRecord], t: &TaskRecord) -> bool {
    let get = |id: &str| records.iter().find(|r| r.id == id);
    (chain(&get, t.parent.as_deref()).first())
        .is_some_and(|p| p.kind == crate::tasks::TaskKind::Project)
}

/// What he plans, as a list shows it: the records, and the self loop's own list, which is not his plan.
#[derive(Debug, Clone, Default)]
pub struct Plans {
    pub records: Vec<TaskRecord>,
    pub apart: Vec<String>,
    /// Where each is listed (`work::shelf`, issue 166): a drawer's are not in the Inbox unless they are asked for, and
    /// what has none is told by its run.
    pub shelves: std::collections::BTreeMap<String, crate::work::shelf::Shelf>,
    /// How each stands.
    pub stages: std::collections::BTreeMap<String, crate::stage::TaskStage>,
    /// The budget "Have Theseus do it" gives where he says nothing else.
    pub start_usd: Option<f64>,
    /// What each has beside its record.
    pub more: std::collections::BTreeMap<String, PlanMore>,
    /// The open ones in the order of what comes next (`next::order`).
    pub next: Vec<String>,
    /// Those whose day is over.
    pub late: Vec<String>,
}

impl From<crate::TaskListResult> for Plans {
    fn from(l: crate::TaskListResult) -> Self {
        Self {
            records: l.records,
            apart: l.apart,
            shelves: l.shelves,
            stages: l.stages,
            start_usd: l.start_usd,
            more: l.more,
            next: l.next,
            late: l.late,
        }
    }
}

impl Plans {
    /// The open tasks and milestones, in no order. A step that a run wrote for itself is listed nowhere, so it has no shelf,
    /// and is none of them.
    pub fn open(&self) -> Vec<&TaskRecord> {
        let mut v = tasks_of(&self.records, &self.apart);
        v.retain(|t| !t.state.is_closed() && self.shelves.contains_key(&t.id));
        v
    }

    /// What is open, in no project and shown now, in the order of what comes next.
    pub fn inbox(&self) -> Vec<&TaskRecord> {
        let now = |t: &TaskRecord| self.shelves.get(&t.id).is_some_and(|s| s.is_now());
        let mut v = self.open();
        v.retain(|t| now(t) && !in_a_project(&self.records, t));
        // One that a daemon from before the order sends has none: the newest first, as it was.
        let at = |t: &TaskRecord| self.next.iter().position(|id| *id == t.id);
        v.sort_by_key(|t| {
            (
                at(t).unwrap_or(usize::MAX),
                std::cmp::Reverse(t.created_at_ms),
            )
        });
        v
    }

    /// Where `t` is, in words.
    pub fn place(&self, t: &TaskRecord) -> String {
        let get = |id: &str| self.records.iter().find(|r| r.id == id);
        place(&get, t.parent.as_deref())
    }

    /// The Inbox and the open projects, each with what a call names it by.
    pub fn projects(&self) -> Vec<(String, String)> {
        let open = (self.records.iter())
            .filter(|t| t.kind == crate::tasks::TaskKind::Project && !t.state.is_closed());
        std::iter::once(("Inbox".to_string(), INBOX_NAME.to_string()))
            .chain(open.map(|p| (p.title.clone(), p.id.clone())))
            .collect()
    }

    /// Where a task can go, each with what a call names it by: the Inbox, the open projects and their open milestones,
    /// then the open tasks.
    pub fn places(&self) -> Vec<(String, String)> {
        let kind = |k: crate::tasks::TaskKind| {
            (self.records.iter()).filter(move |t| t.kind == k && !t.state.is_closed())
        };
        let mut out = vec![("Inbox".to_string(), INBOX_NAME.to_string())];
        for p in kind(crate::tasks::TaskKind::Project) {
            out.push((p.title.clone(), p.id.clone()));
            for m in kind(crate::tasks::TaskKind::Milestone) {
                if m.parent.as_deref() == Some(p.id.as_str()) {
                    out.push((format!("{} › {}", p.title, m.title), m.id.clone()));
                }
            }
        }
        let tasks = self.open().into_iter().filter(|t| t.kind.is_item());
        out.extend(tasks.map(|t| (format!("{} · {}", t.title, self.place(t)), t.id.clone())));
        out
    }
}

/// `“Chart the moorings”`; of several, `3 tasks`, their names after.
pub fn named(titles: &[String]) -> String {
    match titles {
        [one] => format!("\u{201c}{one}\u{201d}"),
        many => format!("{} tasks", many.len()),
    }
}

/// The names of several, for the end of a sentence: at most five, the rest counted.
pub fn listed(titles: &[String]) -> String {
    const MOST: usize = 5;
    let mut out: Vec<String> = titles
        .iter()
        .take(MOST)
        .map(|t| format!("\u{201c}{t}\u{201d}"))
        .collect();
    if titles.len() > MOST {
        out.push(format!("{} more", titles.len() - MOST));
    }
    out.join(", ")
}

/// `“A” is done.`, `3 tasks won't be done: “A”, “B”, “C”.`
pub fn said(titles: &[String], what: &str) -> String {
    let is = match (what.starts_with(DROP.past), titles.len()) {
        (true, _) => "",
        (false, 1) => "is ",
        (false, _) => "are ",
    };
    match titles.len() {
        1 => format!("{} {is}{what}.", named(titles)),
        _ => format!("{} {is}{what}: {}.", named(titles), listed(titles)),
    }
}

/// What a close will do, for a question at a terminal or a card: a line each.
pub fn ends_lines(e: &PlanEnds, how: ProjectEnd, open: Option<OpenGoes>) -> Vec<String> {
    let names = |v: &[PlanName]| listed(&v.iter().map(|n| n.title.clone()).collect::<Vec<_>>());
    let mut out = Vec::new();
    if !e.tasks.is_empty() {
        let goes = match (open, how) {
            (Some(OpenGoes::Inbox), _) => "go to the Inbox".to_string(),
            (Some(OpenGoes::Drop), _) | (None, ProjectEnd::Dropped) => DROP.past.to_string(),
            (None, ProjectEnd::Done) => format!(
                "are open: say whether they go to the Inbox or {}",
                DROP.past
            ),
        };
        out.push(format!("Open tasks {goes}: {}", names(&e.tasks)));
    }
    if !e.milestones.is_empty() {
        out.push(format!("Milestones not reached: {}", names(&e.milestones)));
    }
    if e.review {
        out.push("Its weekly review stops".into());
    }
    if e.reminders > 0 {
        out.push(match e.reminders {
            1 => "1 reminder stops".into(),
            n => format!("{n} reminders stop"),
        });
    }
    if out.is_empty() {
        out.push("Nothing in it is open".into());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("T{i}")).collect()
    }

    /// One is named; several are counted, then named, and past five the rest are counted.
    #[test]
    fn a_sentence_names_what_it_is_about() {
        assert_eq!(said(&names(1), "done"), "“T0” is done.");
        assert_eq!(
            said(&names(2), DROP.past),
            "2 tasks won't be done: “T0”, “T1”."
        );
        assert!(said(&names(7), "done").ends_with("“T4”, 2 more."));
    }

    /// A turn's changes are one line: what was done, then to which.
    #[test]
    fn a_turns_changes_are_said_in_one_line() {
        let line = |what: &str, n: usize| PlanLine {
            what: what.into(),
            titles: names(n),
            ids: names(n),
        };
        let c = PlanChange {
            lines: vec![line("done", 1), line("in “Harbour” now", 2)],
            ..Default::default()
        };
        assert_eq!(
            c.said(),
            "“T0” is done. 2 tasks are in “Harbour” now: “T0”, “T1”."
        );
    }

    /// Where a task is: its project and what is right over it, or the Inbox; what lies between is left out.
    #[test]
    fn a_place_is_the_project_and_what_is_right_over_it() {
        use crate::tasks::TaskKind;
        let t = |id: &str, up: Option<&str>, kind| TaskRecord {
            id: id.into(),
            title: id.into(),
            parent: up.map(Into::into),
            kind,
            ..Default::default()
        };
        let all = [
            t("Harbour", None, TaskKind::Project),
            t("Drawings", Some("Harbour"), TaskKind::Milestone),
            t("Chart", Some("Drawings"), TaskKind::Item),
            t("Bell", Some(INBOX), TaskKind::Item),
        ];
        let get = |id: &str| all.iter().find(|t| t.id == id);
        for (parent, words) in [
            (Some("Harbour"), "Harbour"),
            (Some("Drawings"), "Harbour \u{203a} Drawings"),
            (Some("Chart"), "Harbour \u{203a} Chart"),
            (Some(INBOX), "Inbox"),
            (Some("Bell"), "Inbox \u{203a} Bell"),
            (None, "Inbox"),
        ] {
            assert_eq!(place(&get, parent), words, "{parent:?}");
        }
        // What has ended is in no list of its place any more: it comes from there, and lies in a drawer. A failure that asks
        // for him stands where it is, and what is an agent's lies in no drawer of what ended.
        use crate::tasks::TaskState::{Abandoned, Accepted, Done, Failed};
        for (parent, state, shelf, said, drawer) in [
            (Some(INBOX), Accepted, Shelf::Open, "Inbox", false),
            (Some(INBOX), Done, Shelf::Done, "from the Inbox", true),
            (None, Abandoned, Shelf::Dropped, "from the Inbox", true),
            (
                Some("Bell"),
                Done,
                Shelf::Done,
                "from the Inbox \u{203a} Bell",
                true,
            ),
            (
                Some("Chart"),
                Failed,
                Shelf::Dismissed,
                "from Harbour \u{203a} Chart",
                true,
            ),
            (Some(INBOX), Failed, Shelf::NeedsYou, "Inbox", false),
            (None, Done, Shelf::Agents, "Inbox", false),
        ] {
            let mut t = t("Rope", parent, TaskKind::Item);
            t.state = state;
            let p = PlanPlace::of(&get, &t, Some(shelf));
            let drawer = drawer.then_some(shelf);
            assert_eq!((p.said().as_str(), p.drawer), (said, drawer), "{parent:?}");
        }
    }

    /// An act on the wire: its name under `do`, what is not said left out.
    #[test]
    fn an_act_is_one_tagged_object() {
        let act = PlanAct::Move {
            ids: vec!["tsk_1".into()],
            to: INBOX_NAME.into(),
        };
        let v = serde_json::to_value(PlanActParams::of(act.clone())).unwrap();
        assert_eq!(
            v,
            serde_json::json!({"act": {"do": "move", "ids": ["tsk_1"], "to": "inbox"}})
        );
        assert_eq!(serde_json::from_value::<PlanActParams>(v).unwrap().act, act);
    }

    /// What a task has beside its record is said flat in an edit and an add, and what is not said is left out.
    #[test]
    fn what_is_beside_a_record_is_flat_on_the_wire() {
        let act = PlanAct::Edit {
            id: "tsk_1".into(),
            patch: PlanPatch {
                more: MorePatch {
                    priority: Some("first".into()),
                    ..Default::default()
                },
                ..Default::default()
            },
        };
        let v = serde_json::to_value(&act).unwrap();
        assert_eq!(
            v,
            serde_json::json!({"do": "edit", "id": "tsk_1", "patch": {"priority": "first"}})
        );
        assert_eq!(serde_json::from_value::<PlanAct>(v).unwrap(), act);
        let v = serde_json::json!({"do": "add", "to": "inbox", "title": "Buy milk", "start": "fri 09:00"});
        let PlanAct::Add { more, .. } = serde_json::from_value(v).unwrap() else {
            panic!("no add")
        };
        assert_eq!(more.start.as_deref(), Some("fri 09:00"));
        let v = serde_json::json!({"do": "order", "id": "tsk_1", "after": "tsk_2"});
        let PlanAct::Order { before, after, .. } = serde_json::from_value(v).unwrap() else {
            panic!("no order")
        };
        assert_eq!((before, after.as_deref()), (None, Some("tsk_2")));
    }

    /// What a close ends is said by name, and open tasks are never said to be done.
    #[test]
    fn a_close_says_where_open_tasks_go() {
        let n = |t: &str| PlanName {
            id: t.into(),
            title: t.into(),
        };
        let e = PlanEnds {
            title: "Harbour".into(),
            tasks: vec![n("A"), n("B")],
            milestones: vec![n("M")],
            review: true,
            reminders: 1,
            ..Default::default()
        };
        let l = ends_lines(&e, ProjectEnd::Done, Some(OpenGoes::Inbox));
        assert_eq!(l[0], "Open tasks go to the Inbox: “A”, “B”");
        assert_eq!(l[1], "Milestones not reached: “M”");
        assert_eq!(l[2..], ["Its weekly review stops", "1 reminder stops"]);
        assert!(ends_lines(&e, ProjectEnd::Done, None)[0].contains("say whether"));
        assert!(ends_lines(&e, ProjectEnd::Dropped, None)[0].contains("won't be done"));
        assert_eq!(
            ends_lines(&PlanEnds::default(), ProjectEnd::Done, None),
            ["Nothing in it is open"]
        );
    }
}
