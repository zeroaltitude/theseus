//! Projects on the wire (theseus-n5ui2, the horizon row HZ10): long-term work
//! on the task graph. A project is a TASK record of kind `project` with
//! milestones (kind `milestone`, dated) and plan items under it; a session
//! attaches to one (`project.attach`) and its requests carry the project's
//! slice. These are the owner's verbs' params and results, and the progress a
//! list shows. The records themselves are `tasks::TaskRecord`'s. The last
//! types are the owner's grant of a repository's own instruction files
//! (theseus-wadu): `project.trust`, `project.untrust`, `project.trusted`.

use serde::{Deserialize, Serialize};

use crate::tasks::TaskRecord;

/// The weekly review's usual time, in the routine's schedule words
/// (the owner's decision D-H12: Monday morning), where one is asked for.
pub const DEFAULT_REVIEW: &str = "mon 08:00";

/// What a project has done, from its subtree: plan items (steps) and
/// milestones done of total, the next milestone due, how many are overdue.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectProgress {
    pub steps_done: u32,
    pub steps_total: u32,
    pub milestones_done: u32,
    pub milestones_total: u32,
    /// The soonest due date among the open milestones, unix ms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub next_due_ms: Option<u64>,
    /// Open milestones whose date has passed.
    pub overdue: u32,
}

impl ProjectProgress {
    /// `▰▰▰▱▱▱▱ 3/7`: the bar over `width` cells, milestones first (the
    /// project's own steps), else its steps; empty when it has neither.
    pub fn bar(&self, width: usize) -> String {
        let (done, total) = if self.milestones_total > 0 {
            (self.milestones_done, self.milestones_total)
        } else {
            (self.steps_done, self.steps_total)
        };
        let width = width.max(1);
        let filled = if total == 0 {
            0
        } else {
            (done as usize * width) / total as usize
        };
        format!(
            "{}{} {done}/{total}",
            "▰".repeat(filled.min(width)),
            "▱".repeat(width - filled.min(width))
        )
    }
}

/// What an attached conversation's request showed of its project: the slice's
/// digest, lines and size (`context.compiled`'s `project`, which `theseus why`
/// reads). Absent from a conversation with no project.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSliceSummary {
    pub project: String,
    /// The slice's text's digest.
    pub digest: String,
    pub lines: u32,
    /// Milestones and steps left out past the slice's bound.
    pub left_out: u32,
    /// Its size, estimated.
    pub tokens: u64,
}

/// One project as a list shows it.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectInfo {
    /// `tsk_…`.
    pub id: String,
    pub title: String,
    pub objective: String,
    #[serde(default)]
    pub acceptance: Vec<String>,
    /// The project task's state as it reads now (`accepted`, `done`, …).
    pub state: String,
    pub progress: ProjectProgress,
    /// The next open milestone's title and date.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub next_title: Option<String>,
    /// The weekly review's routine (`ses_…`), and its next run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub review: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub review_next_ms: Option<u64>,
    /// How many tasks were involved in it (`ProjectTask`), and how many of those are still going.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub tasks: u32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub tasks_running: u32,
    /// That Theseus takes its next task by itself, where he let it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub takes: Option<TakesInfo>,
    /// The task that comes next in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub next_task: Option<crate::plan::PlanName>,
}

/// How far a project's budget for what Theseus takes by itself has gone.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TakesInfo {
    pub budget_micros: u64,
    pub spent_micros: u64,
    /// Kept for the tasks it has taken and not ended.
    pub held_micros: u64,
    pub at_once: u32,
    pub running: u32,
    /// All of it in a line, the same on every surface.
    pub line: String,
}

impl TakesInfo {
    /// Too little for a task: under a dollar, or a quarter of a small budget.
    fn too_little(&self, micros: u64) -> bool {
        micros < 1_000_000.min(self.budget_micros / 4).max(1)
    }

    /// What is left for another task now: what is kept for those at work may come back.
    pub fn left_micros(&self) -> u64 {
        (self.budget_micros).saturating_sub(self.spent_micros.saturating_add(self.held_micros))
    }

    /// Whether another task may be taken now: a place and money for it are free.
    pub fn may_take(&self) -> bool {
        self.running < self.at_once && !self.too_little(self.left_micros())
    }

    /// Whether it is spent, but for less than a task needs, whatever comes back.
    pub fn used_up(&self) -> bool {
        self.too_little(self.budget_micros.saturating_sub(self.spent_micros))
    }

    /// `Theseus takes the next task by itself, 1 at a time: $3.20 of $20.00 spent, $5.00 kept for 1 at work`
    pub fn worded(mut self) -> Self {
        let usd = |m: u64| format!("${:.2}", m as f64 / 1e6);
        let mut line = format!(
            "Theseus takes the next task by itself, {} at a time: {} of {} spent",
            self.at_once,
            usd(self.spent_micros),
            usd(self.budget_micros)
        );
        if self.held_micros > 0 {
            line.push_str(&format!(
                ", {} kept for what it has taken",
                usd(self.held_micros)
            ));
        }
        if self.used_up() {
            line.push_str(". That budget is used up: it takes no more until you give it another");
        }
        self.line = line;
        self
    }
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// A task that was involved in a project, as `project.show` lists it. The list is read from the records and
/// never stored: a task is involved when it was started from a conversation attached to the project
/// (`TaskOrigin::project`), when its own record hangs under the project's, when it holds a claim on one of
/// the project's records, or when it is a run of the project's weekly review.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectTask {
    /// Its session's id (`ses_…`), which the task views take.
    pub task_id: String,
    /// The last six characters, how people name a task.
    pub short: String,
    pub title: String,
    /// Its execution's state: `running`, `waiting`, `complete`, `failed`, `cancelled`, …
    pub state: String,
    /// Whether it has ended.
    pub ended: bool,
    /// How it was involved: `started for it`, `under it`, `holds a step`, or `weekly review`.
    pub how: String,
    pub started_at_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub ended_at_ms: Option<u64>,
}

/// The newest this many involved tasks are listed with a project; the rest are counted.
pub const PROJECT_TASKS_LISTED: usize = 50;

/// A milestone to create: its title and its date (`when` words:
/// `2026-11-03`, `Fri 09:00`, `in 3d`).
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MilestoneSpec {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub due: Option<String>,
}

/// `project.create`: the owner's. The goal is the owner's layer: the
/// objective and acceptance given here are the owner's, and an agent's
/// edit of them waits for a yes.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProjectCreateParams {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub objective: Option<String>,
    #[serde(default)]
    pub acceptance: Vec<String>,
    #[serde(default)]
    pub milestones: Vec<MilestoneSpec>,
    /// When the whole of it is due.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub due: Option<String>,
    /// A weekly review's schedule, in a routine's words (`mon 08:00`). Absent or `none`: no review, which is the
    /// default (issue 157). It is written from the records and costs nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub review: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub discord: Option<crate::DiscordOrigin>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectCreateResult {
    pub project: ProjectInfo,
    /// The project and its milestones, as written.
    pub records: Vec<TaskRecord>,
    /// What takes it back (`project.act`'s undo).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub undo: Option<String>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProjectListParams {
    /// Closed projects too (default: open ones).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub all: bool,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProjectListResult {
    pub projects: Vec<ProjectInfo>,
}

/// `project.show`: one project by its id or the end of it.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProjectShowParams {
    pub id: String,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProjectShowResult {
    pub project: ProjectInfo,
    /// The project and everything under it, depth first.
    pub records: Vec<TaskRecord>,
    /// How each of its tasks stands, by id (`stage`).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub stages: std::collections::BTreeMap<String, crate::stage::TaskStage>,
    /// What each of them has beside its record (`plan_more`), where it has anything.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub more: std::collections::BTreeMap<String, crate::plan_more::PlanMore>,
    /// The open tasks of what he plans in the order of what comes next (`next::order`): a surface lists them by this.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub next: Vec<String>,
    /// Those of them whose day is over.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub late: Vec<String>,
    /// The tasks involved in it, those still going first and then the newest first, at most
    /// `PROJECT_TASKS_LISTED`; a closed project keeps its list.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<ProjectTask>,
    /// How many more were involved than are listed.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub tasks_more: u32,
}

/// `project.attach`: the conversation files its work under `project` from now on, and its requests carry the project's
/// slice. Without `project`, or with `none`, it detaches. The owner's own act, in person. `was` names what it replaces.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProjectAttachParams {
    pub session: String,
    /// One talk of it alone, by its turns, its first first (367): these are filed under `project` and the conversation stays
    /// where it is. What goes on from them is filed with them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(as = "Option<Vec<String>>", optional))]
    pub turns: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub project: Option<String>,
    /// The project it was under when the asker looked (its whole id), or `none`: a change over anything else is
    /// refused, and so is one that does not say (issue 157).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub was: Option<String>,
    /// Who asked, and from where, for the Discord binding: the core judges them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub discord: Option<crate::DiscordOrigin>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProjectAttachResult {
    pub session: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub project: Option<String>,
    /// The result in words, the same on every surface.
    #[serde(default)]
    pub said: String,
}

/// `project.attachments`: which project a conversation files its work under (issue 157). A read: it changes nothing.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProjectAttachmentsParams {
    /// One conversation or task: its id, the end of it, or a private conversation's title. Without it, the private
    /// conversations, the one used last first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub session: Option<String>,
}

/// The project a conversation is attached to, as it stands now.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachedProject {
    pub id: String,
    /// Empty when its record is gone.
    pub title: String,
    /// It has ended, or its record is gone: nothing new belongs under it, and the conversation can still detach.
    #[serde(default)]
    pub closed: bool,
}

/// One conversation, and what it files its work under.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Filed {
    pub session: String,
    /// What it is called: its label, its title, or the end of its id.
    pub title: String,
    /// Where it is spoken in, by the place's name.
    pub place: String,
    /// Others can read it: it can be detached and not attached.
    #[serde(default)]
    pub shared: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub project: Option<AttachedProject>,
    pub last_active_ms: u64,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProjectAttachmentsResult {
    pub conversations: Vec<Filed>,
    /// How many more there are than are listed.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub more: u32,
}

/// `session.project`'s notification: what a conversation files its work under changed. Ids alone.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionProjectChanged {
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub project: Option<String>,
    pub by: String,
}

/// What every surface says beside a change of a conversation's project.
pub const FUTURE_ONLY: &str =
    "Future work only. Tasks already started and weekly reviews stay as they are.";

/// How `was` and `project` say that there is none.
pub const NO_PROJECT: &str = "none";

impl AttachedProject {
    /// Its name in a sentence, with what became of it.
    pub fn said(&self) -> String {
        match (self.title.is_empty(), self.closed) {
            (true, _) => format!("a project that is gone ({})", self.id),
            (_, true) => format!("\u{201c}{}\u{201d} (closed)", self.title),
            _ => format!("\u{201c}{}\u{201d}", self.title),
        }
    }
}

impl Filed {
    /// `Project: X`, as each surface shows it.
    pub fn line(&self) -> String {
        match &self.project {
            Some(p) => format!("Project: {}", p.said()),
            None => "Project: none".into(),
        }
    }

    /// Its name and where it is spoken in, said once when they are the same.
    pub fn named(&self) -> String {
        match self.place == self.title {
            true => self.title.clone(),
            false => format!("{} · {}", self.title, self.place),
        }
    }

    /// The `was` of a change made by someone who saw this.
    pub fn seen(&self) -> String {
        (self.project.as_ref()).map_or_else(|| NO_PROJECT.into(), |p| p.id.clone())
    }
}

/// What a change came to, in the words every surface shows: `now` is the conversation after it, `was` the project it
/// was under.
pub fn attach_said(now: &Filed, was: Option<&AttachedProject>) -> String {
    let name = &now.title;
    let same = now.project.as_ref().map(|p| &p.id) == was.map(|p| &p.id);
    let head = match (&now.project, same) {
        (Some(p), true) => {
            return format!(
                "\u{201c}{name}\u{201d} files its work under {} already. Nothing changed.",
                p.said()
            )
        }
        (None, true) => {
            return format!("\u{201c}{name}\u{201d} is in no project already. Nothing changed.")
        }
        (Some(p), false) => format!(
            "\u{201c}{name}\u{201d} now files its work under {}.",
            p.said()
        ),
        (None, false) => format!("\u{201c}{name}\u{201d} is in no project now."),
    };
    let before = was.map_or(String::new(), |p| format!(" It was under {}.", p.said()));
    format!("{head}{before} {FUTURE_ONLY}")
}

/// `project.item.add`: a step on the project's own list. An item is a task
/// record of kind `item` under the project, the same thing the slice's "next
/// steps" and the progress counts read, so nothing is a second list.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProjectItemAddParams {
    /// The project, by id, an end of it, or its title.
    pub project: String,
    /// One line, at most 200 characters.
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub discord: Option<crate::DiscordOrigin>,
}

/// `project.item.close`: an item done, by its id or an end of it.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProjectItemCloseParams {
    pub item: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub discord: Option<crate::DiscordOrigin>,
}

/// `project.item.list`: the project's open items, or all with `all`.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProjectItemListParams {
    pub project: String,
    #[serde(default)]
    pub all: bool,
}

/// How the owner ends a project: as finished, or as given up. They are the end states the model's own close
/// writes (`done` and `abandoned`), so no state is new.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectEnd {
    #[default]
    Done,
    Dropped,
}

impl ProjectEnd {
    /// The record state it writes.
    pub fn state(self) -> crate::tasks::TaskState {
        match self {
            ProjectEnd::Done => crate::tasks::TaskState::Done,
            ProjectEnd::Dropped => crate::tasks::TaskState::Abandoned,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            ProjectEnd::Done => "done",
            ProjectEnd::Dropped => "dropped",
        }
    }

    /// As he reads it.
    pub fn shown(self) -> &'static str {
        match self {
            ProjectEnd::Done => "done",
            ProjectEnd::Dropped => crate::plan::DROP.state,
        }
    }
}

/// `project.close`: the owner's end of a project, by its id, an end of it, or its title. It ends the
/// project and its open items and milestones, and stops its weekly review and its reminders. It is
/// refused while a task carries one of them.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProjectCloseParams {
    pub project: String,
    #[serde(default)]
    pub how: ProjectEnd,
    /// Where its open tasks go: a project is not closed as done over open tasks until this says (issue 157).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub open: Option<crate::plan::OpenGoes>,
    /// The `seen` of the list that was shown before (`plan::PlanEnds`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub seen: Option<String>,
    /// One line on why, kept with the project's record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub discord: Option<crate::DiscordOrigin>,
}

/// What a close did: the project as it now reads, and what ended and what stopped with it.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectCloseResult {
    pub project: ProjectInfo,
    pub how: ProjectEnd,
    pub items_ended: u32,
    /// Open tasks that went to the Inbox.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub items_moved: u32,
    pub milestones_ended: u32,
    /// The weekly review's routine that was ended (`ses_…`), when the project had a live one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub review_stopped: Option<String>,
    /// It had one, and it could not be ended with it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub review_left: bool,
    /// Milestone reminders that were cancelled.
    pub reminders_cancelled: u32,
}

/// What is said when a project ended and its weekly review could not be.
pub const REVIEW_LEFT: &str =
    "Its weekly review could not be stopped now: it starts nothing for a project that is \
     closed, and is stopped when Theseus next starts.";

fn many(n: u32, one: &str, more: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { more })
}

/// What a close would end, counted from the project's records (`project.show`'s): its open items, its
/// open milestones, and how many of those milestones have a date, so a reminder.
pub fn close_counts(records: &[TaskRecord]) -> (u32, u32, u32) {
    use crate::tasks::TaskKind;
    let open = |k: TaskKind| {
        records
            .iter()
            .filter(move |t| t.kind == k && !t.state.is_closed())
    };
    (
        open(TaskKind::Item).count() as u32,
        open(TaskKind::Milestone).count() as u32,
        open(TaskKind::Milestone)
            .filter(|t| t.due_at_ms.is_some())
            .count() as u32,
    )
}

/// What a close is about to do, in one place so the terminal and the cockpit's sheet say the same words:
/// the project `title`, `how`, its open items, open milestones and dated ones, and whether a review runs.
pub fn close_card(
    title: &str,
    how: ProjectEnd,
    (items, milestones, dated): (u32, u32, u32),
    review: bool,
) -> String {
    let end = format!("Mark {}", how.shown());
    let mut stops = Vec::new();
    if review {
        stops.push("its weekly review".to_string());
    }
    if dated > 0 {
        stops.push(format!(
            "the reminders of {}",
            many(dated, "dated milestone", "dated milestones")
        ));
    }
    let stops = if stops.is_empty() {
        String::new()
    } else {
        format!(" and stop {}", stops.join(" and "))
    };
    format!(
        "{end} the project \"{title}\": end {} and {}{stops}",
        many(items, "open item", "open items"),
        many(milestones, "open milestone", "open milestones"),
    )
}

/// What a close says it did.
pub fn project_closed(r: &ProjectCloseResult) -> String {
    let mut out = format!(
        "Project {} marked {}: {} and {} ended",
        r.project.id.rsplit('_').next().unwrap_or(&r.project.id),
        r.how.shown(),
        many(r.items_ended, "item", "items"),
        many(r.milestones_ended, "milestone", "milestones"),
    );
    match (&r.review_stopped, r.reminders_cancelled) {
        (Some(_), 0) => out.push_str("; its weekly review was stopped"),
        (Some(_), n) => out.push_str(&format!(
            "; its weekly review and {} were stopped",
            many(n, "reminder", "reminders")
        )),
        (None, 0) => {}
        (None, n) => out.push_str(&format!("; {} stopped", many(n, "reminder", "reminders"))),
    }
    out.push('.');
    if r.review_left {
        out.push(' ');
        out.push_str(REVIEW_LEFT);
    }
    out
}

/// What the three answer: the project's title and id, the items (the list's,
/// or after an add or a close, the whole list as it now stands), and the one
/// that changed.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProjectItemsResult {
    pub project: String,
    pub title: String,
    pub items: Vec<TaskRecord>,
    /// The item an add made or a close ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub changed: Option<TaskRecord>,
}

/// What an item's add, close and list say, in one place so the CLI, a slash
/// command and a chat tool say the same words (issue 13).
pub fn item_added(project: &str, item: &str) -> String {
    format!("Added to *{project}*: {item}")
}

/// What a close says.
pub fn item_closed(item: &str) -> String {
    format!("Closed: {item}")
}

/// What a list says, a line an item with its short id; "No open items" when
/// there are none.
pub fn item_list(project: &str, items: &[TaskRecord]) -> String {
    if items.is_empty() {
        return format!("No open items in *{project}*");
    }
    let mut out = format!("Items in *{project}*:");
    for t in items {
        let mark = match t.state {
            crate::tasks::TaskState::Done => "✓",
            crate::tasks::TaskState::Abandoned => "✗",
            _ => "•",
        };
        let n = t.id.chars().count();
        let short: String = t.id.chars().skip(n.saturating_sub(6)).collect();
        out.push_str(&format!("\n{mark} {} ({short})", t.title));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a close says it will do, and what it did, in counts and kinds.
    #[test]
    fn a_close_says_what_ends_and_what_stops() {
        use crate::tasks::{TaskKind, TaskState};
        let rec = |kind, state, due: Option<u64>| TaskRecord {
            kind,
            state,
            due_at_ms: due,
            ..Default::default()
        };
        let records = [
            rec(TaskKind::Project, TaskState::Accepted, None),
            rec(TaskKind::Item, TaskState::Accepted, None),
            rec(TaskKind::Item, TaskState::Done, None),
            rec(TaskKind::Milestone, TaskState::Accepted, Some(5)),
            rec(TaskKind::Milestone, TaskState::Accepted, None),
        ];
        assert_eq!(close_counts(&records), (1, 2, 1));
        assert_eq!(
            close_card("Harbour", ProjectEnd::Dropped, (1, 2, 1), true),
            "Mark won't do the project \"Harbour\": end 1 open item and 2 open milestones and stop its \
             weekly review and the reminders of 1 dated milestone"
        );
        assert_eq!(
            close_card("Harbour", ProjectEnd::Done, (0, 0, 0), false),
            "Mark done the project \"Harbour\": end 0 open items and 0 open milestones"
        );
        let r = ProjectCloseResult {
            project: ProjectInfo {
                id: "tsk_00harbour".into(),
                ..Default::default()
            },
            how: ProjectEnd::Dropped,
            items_ended: 2,
            items_moved: 0,
            milestones_ended: 1,
            review_stopped: Some("ses_00review".into()),
            review_left: false,
            reminders_cancelled: 2,
        };
        assert_eq!(
            project_closed(&r),
            "Project 00harbour marked won't do: 2 items and 1 milestone ended; its weekly review and 2 \
             reminders were stopped."
        );
        let quiet = ProjectCloseResult {
            review_stopped: None,
            reminders_cancelled: 0,
            how: ProjectEnd::Done,
            ..r
        };
        assert_eq!(
            project_closed(&quiet),
            "Project 00harbour marked done: 2 items and 1 milestone ended."
        );
        assert_eq!(ProjectEnd::Done.state(), TaskState::Done);
        assert_eq!(ProjectEnd::Dropped.state(), TaskState::Abandoned);
    }

    /// The bar the list draws: filled cells by share, then done of total.
    #[test]
    fn the_bar_fills_by_milestones_then_steps() {
        let mut p = ProjectProgress {
            milestones_done: 3,
            milestones_total: 7,
            ..Default::default()
        };
        assert_eq!(p.bar(7), "▰▰▰▱▱▱▱ 3/7");
        p.milestones_total = 0;
        p.steps_done = 1;
        p.steps_total = 2;
        assert_eq!(p.bar(4), "▰▰▱▱ 1/2");
        assert_eq!(ProjectProgress::default().bar(3), "▱▱▱ 0/0");
    }
}

/// `project.trust` and `project.untrust`: the repository holding `path`, an
/// absolute path inside it. `author` and `discord` say who asks, as
/// `standing.revoke`'s do.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ProjectTrustParams {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub discord: Option<crate::DiscordOrigin>,
}

/// `project.trusted`: no params.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ProjectTrustedParams {}

/// One trusted repository: its id, canonical root, who granted it and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ProjectGrant {
    pub id: String,
    pub root: String,
    pub by: String,
    pub via: String,
    pub at_ms: u64,
}

/// `project.trusted`'s answer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ProjectTrustedResult {
    pub trusted: Vec<ProjectGrant>,
}
