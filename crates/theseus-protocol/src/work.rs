//! The work view (theseus-753z, the substrate design): one task model for
//! every surface. Conversations, tasks, plan steps, jobs, questions, and wakes
//! are each a `WorkView`, in one tree (`parent`, `root`), with the same four
//! attention levels and labels for every kind (`attention_of`), and a
//! question's answers worded once (`answer_options`). Types and pure
//! functions only, like `push.rs`: no clock, no I/O.
//!
//! The daemon's work board (a later row) fills these from frames. Until it
//! does, a reader builds a conversation's or a task's view from today's push
//! (`WorkView::from_execution`), so every surface can adopt the notification
//! policy (`crate::notices`) now. Code says `work`; every surface says
//! "tasks".

pub mod ask;
pub mod card;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub mod changes;
pub mod horizon;
pub mod kinds;
pub mod panel;
pub mod panel_show;
pub mod progress_line;
pub mod shelf;
pub mod undo;
pub mod waiting;

use crate::push::clip;
use crate::work::horizon::{ProjectView, RoutineView, Series, WatchView};
use crate::{usd, Attention, ExecutionView, Level, PendingConfirm, SessionKind, WaitingOn};

/// What a piece of work is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum WorkKind {
    /// A session the owner talks in: a root.
    Conversation,
    /// A task session, under the conversation or task that opened it.
    Task,
    /// A step of a task's plan.
    Step,
    /// A dispatched call that runs on its own (`proc.run`, a build).
    Job,
    /// A question for the owner.
    Question,
    /// A wake: a reminder or a sleeping task's due time.
    Wake,
    /// The daemon's own work, under the `system` root.
    System,
    /// A routine: a task on a schedule (theseus-nuhsz).
    Routine,
    /// A watch: a check on a timer until a condition holds.
    Watch,
    /// A project: a goal with steps and milestones.
    Project,
}

impl WorkKind {
    pub fn as_str(self) -> &'static str {
        match self {
            WorkKind::Conversation => "conversation",
            WorkKind::Task => "task",
            WorkKind::Step => "step",
            WorkKind::Job => "job",
            WorkKind::Question => "question",
            WorkKind::Wake => "wake",
            WorkKind::System => "system",
            WorkKind::Routine => "routine",
            WorkKind::Watch => "watch",
            WorkKind::Project => "project",
        }
    }
}

/// Where a piece of work stands. A newer daemon's state reads as `unknown`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum WorkState {
    Queued,
    Running,
    /// On its calls, a task, or a time.
    Waiting,
    /// On a question, or blocked.
    NeedsYou,
    /// A conversation between exchanges.
    Ready,
    Done,
    Failed,
    Cancelled,
    /// A question no one answered in time.
    Expired,
    #[serde(other)]
    Unknown,
}

impl WorkState {
    pub fn as_str(self) -> &'static str {
        match self {
            WorkState::Queued => "queued",
            WorkState::Running => "running",
            WorkState::Waiting => "waiting",
            WorkState::NeedsYou => "needs_you",
            WorkState::Ready => "ready",
            WorkState::Done => "done",
            WorkState::Failed => "failed",
            WorkState::Cancelled => "cancelled",
            WorkState::Expired => "expired",
            WorkState::Unknown => "unknown",
        }
    }

    /// Whether the work is under way: queued, running, or waiting on work.
    pub fn working(self) -> bool {
        matches!(
            self,
            WorkState::Queued | WorkState::Running | WorkState::Waiting
        )
    }

    /// Whether the work has ended.
    pub fn ended(self) -> bool {
        matches!(
            self,
            WorkState::Done | WorkState::Failed | WorkState::Cancelled | WorkState::Expired
        )
    }
}

/// Whether the owner can join a task (its session takes input): running, queued, waiting or blocked.
pub fn joinable(v: &WorkView) -> bool {
    matches!(
        v.state,
        WorkState::Running | WorkState::Queued | WorkState::Waiting | WorkState::NeedsYou
    )
}

/// The one line every surface prints when a message for an ended task goes to the mainline instead.
pub fn task_redirect_line(title: &str, short: &str, why: &str) -> String {
    format!("[Written to the task “{title}” (…{short}), and {why}] ")
}

/// One piece of work as every surface shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct WorkView {
    /// `exe_…` (a conversation, a task), `act_…` (a job, a question),
    /// `wak_…` (a wake), `tsk_…` (a step).
    pub id: String,
    pub kind: WorkKind,
    /// The WAL position of the frame this view comes from, and when it was
    /// committed: a client applies a view only if its position is greater
    /// than the last it applied for the same id (the position rule).
    pub position: u64,
    pub at_ms: u64,
    /// What it is under: the tree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub parent: Option<String>,
    /// The conversation at the top of its tree, or `system`.
    pub root: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub session_id: Option<String>,
    /// The session's or the task's title, a job's command (`cargo test -p
    /// core`), a wake's note, or the question. Empty while unknown.
    pub title: String,
    /// The place rule's name for where it lives: `cli`, `web`, `discord dm`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub place: Option<String>,
    pub state: WorkState,
    /// The state before this frame; absent for work first seen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub previous: Option<WorkState>,
    /// The same four levels and labels for every kind.
    pub attention: Attention,
    /// When it was opened, dispatched, asked, or set; 0 when the source does
    /// not say.
    pub started_at_ms: u64,
    pub state_since_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub ended_at_ms: Option<u64>,
    /// A conversation's or a task's doing now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub doing: Option<Doing>,
    /// Plan steps, and the model's last word.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub progress: Option<Progress>,
    /// A question's whole self; on an execution, its open one in brief.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub question: Option<Question>,
    /// Spend and limit since the last reset, and this turn's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub cost: Option<Cost>,
    /// A job: the usual time of the same program on this machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub eta: Option<Eta>,
    /// A task: what the finished tasks nearest to it cost and took
    /// (theseus-zz752), numbers only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub forecast: Option<crate::forecast::WorkForecast>,
    /// Its subtree, counted by level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub below: Option<Rollup>,
    /// A task a checkpoint moved off its base: the profile it runs on now
    /// (theseus-ypnxt.9). The progress line says `on sonnet`; a task on its
    /// base, and every other view, has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub moved_to: Option<String>,
    /// Why it was queued (`wake`, `report`, `task`, `input`), kept while it
    /// is queued.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub why: Option<String>,
    /// A task's ending: its report, so a terminal hears it at once rather
    /// than at the parent's next turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub report: Option<WorkReport>,
    /// The wake whose turn just ended: a client says `⏰ ops · the tide
    /// turns` even when the level did not change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub woke: Option<Woke>,
    /// A task: expected to run long (`task.create { expect }`, theseus-bh3t.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub expect: Option<crate::task_start::Expect>,
    /// The owner asked to hear when it is done ("tell me when it's done").
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flagged: bool,
    /// The owner dismissed its failure (`execution.dismiss`, theseus-7zgsm):
    /// the view keeps its `report` and asks for no one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dismissed: bool,
    /// A job: a turn has its result (the turn that ran it read it as its
    /// call's answer, or took it as a late result). A failed job whose
    /// result was read is that turn's to deal with, and asks for no one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub read: bool,
    /// The failed task this one retries (`task.retry`), by execution id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub retry_of: Option<String>,
    /// Where the task's forum post (else its Discord thread) is, as an address
    /// the owner can open (`https://discord.com/channels/<guild>/<post>`).
    /// Absent when no post or thread is known: a daemon with no Discord binding,
    /// a task in a place with no forum, or a row dropped after its day. A shared
    /// place is never given it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub forum_url: Option<String>,
    /// Why a wake exists: `remind`, `check`, `routine`, `watch`; for a task,
    /// `pursuit` when it pursues the owner's yes (issue 73).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub purpose: Option<String>,
    /// When it is next due: a reminder's time, a routine's next run, a
    /// watch's next check, a deferred task's start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub next_at_ms: Option<u64>,
    /// A repeating wake's or a routine's series.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub series: Option<Series>,
    /// Held by the owner: it does not fire until resumed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub paused: bool,
    /// A routine's schedule, last run, counts and month.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub routine: Option<RoutineView>,
    /// A watch's check, condition and last value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub watch: Option<WatchView>,
    /// A project's goal, tallies and next date.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub project: Option<ProjectView>,
    /// Where it is listed: now, or which drawer (issue 166). None: it is told inside something else, or the daemon is older.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub shelf: Option<shelf::Shelf>,
    /// A panel role's place in its panel (issue 156): what groups its rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub panel: Option<panel::PanelPart>,
    /// Who started it, when the daemon knows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub started: Option<card::Started>,
    /// A finished task, answered without opening it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub card: Option<card::TaskCard>,
    /// When the owner reviewed and cleared it (`list.clear`, issue 139): every list leaves it out until something
    /// happens in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub cleared_at_ms: Option<u64>,
}

impl WorkView {
    /// Whether it is a task in flight: it runs, or waits on its own calls and helpers. The one rule behind every count of
    /// running work (the bot's line, `/status`, the model's look): the daemon's shelf, which the Ops page draws by. A view
    /// with no shelf is an older daemon's, and is read by its state.
    pub fn in_flight(&self) -> bool {
        self.kind == WorkKind::Task
            && match self.shelf {
                Some(s) => s == shelf::Shelf::InFlight,
                None => self.state.working(),
            }
    }
}

/// What a conversation or a task is doing now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum DoingKind {
    Thinking,
    Tool,
    Job,
    Asking,
    WaitingOnTasks,
    Sleeping,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Doing {
    pub what: DoingKind,
    /// `turn 4`, `fs.write`, `waiting on 2 calls`.
    pub label: String,
    pub since_ms: u64,
    pub turn: u64,
    pub loop_index: u32,
    /// A running job's last output line (at most `LAST_LINE_CHARS`, scrubbed),
    /// sampled at most once a second and sent to private places alone
    /// (theseus-e1hu4).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub last_line: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Progress {
    pub steps_done: u32,
    pub steps_total: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub current: Option<String>,
    /// The model's last word.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub said: Option<String>,
    pub at_ms: u64,
}

impl Progress {
    /// The one wording every surface shows (theseus-xlias): the plan's count,
    /// then the model's own line: `step 4 of 5 · Running the tests again with the
    /// fix…`. A task with no plan shows its line alone, a plan with no line
    /// its count alone; none when it has neither.
    pub fn line(&self) -> Option<String> {
        let count = progress_line::step_words(self.steps_done, self.steps_total);
        let said = self.said.as_deref().filter(|s| !s.is_empty());
        match (count, said) {
            (Some(c), Some(s)) => Some(format!("{c} · {s}")),
            (Some(c), None) => Some(c),
            (None, Some(s)) => Some(s.to_string()),
            (None, None) => None,
        }
    }
}

/// What a question asks about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum QuestionKind {
    /// A tool call waits for the owner's approval.
    Approval,
    /// The session reached its spend limit.
    Budget,
    /// A layer-1 task change.
    Change,
    /// An extension asks.
    Extension,
    /// The model asks the owner, with its own options.
    Ask,
}

/// A reference to a piece of work, as a notice or a question names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct WorkRef {
    pub id: String,
    pub kind: WorkKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub session_id: Option<String>,
    /// Empty while unknown.
    #[serde(default)]
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Question {
    /// The correlation id an answer names.
    pub id: String,
    pub kind: QuestionKind,
    pub asked_by: WorkRef,
    /// `fs.write create projects/beta-summary.txt (40 B)`.
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional, type = "unknown"))]
    pub input: Option<Value>,
    pub options: Vec<AnswerOption>,
    /// What happens if no one answers: `declined`, `not run`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub on_expiry: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub expires_at_ms: Option<u64>,
    /// The floor asks: a path the call is given is Theseus's own state.
    pub floor: bool,
    /// This connection may answer it (the place rule).
    pub may_answer: bool,
    /// The tool that asks (`fs.write`, `budget.reset`), when one does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub tool: Option<String>,
    /// When it was asked; on an execution's brief, when the execution came
    /// to need you.
    #[serde(default)]
    pub asked_at_ms: u64,
    /// An `ask`'s own choices, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
    /// The asker marked it as needing the owner's second proof (issue 22).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub needs_proof: bool,
    /// And a proof given earlier never covers it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub needs_fresh_proof: bool,
}

impl Question {
    /// How people name it: `Beta summary's fs.write`.
    pub fn subject(&self, who: &str) -> String {
        match self.tool.as_deref() {
            Some(t) if !t.is_empty() => format!("{who}'s {t}"),
            _ => format!("{who}'s question"),
        }
    }
}

/// How an answer looks on a button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum Style {
    Primary,
    Plain,
    Danger,
}

/// One answer to a question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct AnswerOption {
    /// `approve`, `decline`, `reset`, `accept`, `ack`, or
    /// `choice:N`.
    pub id: String,
    pub label: String,
    pub style: Style,
    /// The answer takes a note in words.
    pub takes_note: bool,
    /// What it does, in a phrase.
    pub effect: String,
}

/// A subtree counted by level.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Rollup {
    pub needs_you: u32,
    pub working: u32,
    pub done: u32,
    pub failed: u32,
    pub total: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Eta {
    pub usual_ms: u64,
    pub runs: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Cost {
    pub spent_usd: f64,
    pub limit_usd: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub turn_usd: Option<f64>,
}

/// A task's report, on its ending view: `{"outcome": "failed", "reason":
/// "the provider refused the request (400)"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct WorkReport {
    /// `done`, `failed`, `cancelled`; a question's `approved`, `declined`.
    pub outcome: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub first_line: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub reason: Option<String>,
}

/// The wake whose turn just ended: its note and when it fired.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Woke {
    pub note: String,
    pub at_ms: u64,
    /// Why the wake existed (`remind`, `check`, `routine`, `watch`): the
    /// notification policy's rule 4 asks it (theseus-8ux6x). Absent from a
    /// daemon that does not say; the policy then guesses as it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub purpose: Option<String>,
}

fn option(id: &str, label: &str, style: Style, takes_note: bool, effect: &str) -> AnswerOption {
    AnswerOption {
        id: id.into(),
        label: label.into(),
        style,
        takes_note,
        effect: effect.into(),
    }
}

/// A budget question that a raise answers (`input.call.raise`): what a yes lets it spend, in dollars, and whether a task asks,
/// which a no ends. None for one that a reset to $0 answers.
pub fn raise_in(input: &serde_json::Value) -> Option<(f64, bool)> {
    let r = &input["call"]["raise"];
    let to = r["to_micros"].as_u64()?;
    Some((to as f64 / 1e6, r["task"].as_bool().unwrap_or(false)))
}

/// A question's answers, worded once for every surface: an approval gives
/// approve and decline with a note, and the floor marks approve as dangerous; a budget
/// question gives reset and decline, or go on and stop where no reset could help; a task change accept and decline; an
/// extension ack and decline; an `ask` its choices, then something else.
pub fn answer_options(q: &Question) -> Vec<AnswerOption> {
    let decline = |effect: &str| option("decline", "Decline", Style::Plain, true, effect);
    match q.kind {
        QuestionKind::Approval => {
            let style = if q.floor {
                Style::Danger
            } else {
                Style::Primary
            };
            let mut out = vec![option("approve", "Approve", style, false, "the call runs")];
            out.push(decline("the call does not run"));
            out
        }
        QuestionKind::Budget if q.input.as_ref().and_then(raise_in).is_some() => {
            let (to, task) = q.input.as_ref().and_then(raise_in).unwrap_or_default();
            let go = option(
                "go_on",
                "Go on",
                Style::Primary,
                false,
                &format!("it may spend up to {}, and the call runs", usd(to)),
            );
            let no = match task {
                true => option("stop", "Stop", Style::Danger, false, "the task ends"),
                false => decline("it keeps waiting"),
            };
            vec![go, no]
        }
        QuestionKind::Budget if q.input.as_ref().is_some_and(crate::answer::paused) => vec![
            // The same id, so `answer <id> reset` still says yes.
            option(
                "reset",
                "Go on",
                Style::Primary,
                false,
                "it resumes, its spend and limit as they are",
            ),
            decline("the session stays paused"),
        ],
        QuestionKind::Budget => vec![
            option(
                "reset",
                "Reset to $0",
                Style::Primary,
                false,
                "spend goes back to $0 and the call runs",
            ),
            decline("the session keeps waiting"),
        ],
        QuestionKind::Change => vec![
            option(
                "accept",
                "Accept",
                Style::Primary,
                false,
                "the task changes",
            ),
            decline("the task stays as it is"),
        ],
        // The Load card (theseus-pw1q.14): its question names what loads.
        QuestionKind::Extension => vec![
            option("ack", "Load", Style::Primary, false, "the extension loads"),
            option("decline", "Don't load", Style::Plain, true, "nothing loads"),
        ],
        QuestionKind::Ask => {
            let mut out: Vec<AnswerOption> = q
                .choices
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    option(
                        &format!("choice:{i}"),
                        c,
                        Style::Plain,
                        false,
                        "answers with it",
                    )
                })
                .collect();
            out.push(option(
                "choice:other",
                "Something else",
                Style::Plain,
                true,
                "answers in your words",
            ));
            out
        }
    }
}

/// What a piece of work needs from people: the same four levels and the same
/// label rules as `attention()`, for every kind. First match wins:
///
/// | # | When | Level | Label |
/// |---|---|---|---|
/// | 1 | a budget question | needs you | `budget: $10.02 of $10` |
/// | 2 | any other question | needs you | `confirm proc.run: run cargo test` |
/// | 3a | `failed` job whose result a turn read | idle | `failed` |
/// | 3 | `failed` | needs you | `failed: <reason>`; idle `failed: <reason> · dismissed` once dismissed (theseus-7zgsm) |
/// | 4 | `needs_you`, no question | needs you where it has an answer to press (`waiting::answers_on`), else idle | `blocked: <reason>`, `waiting on you` |
/// | 5 | `running` | working | its doing's label, `turn 4`, `running` |
/// | 6 | `queued` | working | `queued`, `queued · wake` |
/// | 7 | `waiting` | working | its doing's label, `waiting` |
/// | 8 | `ready` | ready | `ready` |
/// | 9 | `done`, `cancelled`, `expired` | idle | `complete`, `done`, `cancelled`, `expired` |
/// | 10 | a state this build doesn't know | working | `working` |
///
/// A failed task stays needs you until someone looks (rule 3). A failed job
/// does too, unless a turn has its result (rule 3a): a job's result goes to
/// the turn that ran it, as its `proc.run` or `job.wait` answer or as a late
/// result that turn took, and there the failure is that turn's to deal with.
/// The view keeps the word `failed`; only its level is that of a thing read
/// and over. A job nothing read (its turn ended or its session is gone, or
/// no turn was there) still asks. `since_ms` is the view's `state_since_ms`.
pub fn attention_of(v: &WorkView) -> Attention {
    let (level, label) = match work_level_and_label(v) {
        // Nothing needs him that he cannot answer (build 318).
        (Level::NeedsYou, label) if waiting::answers_on(v).is_empty() => (Level::Idle, label),
        said => said,
    };
    Attention {
        level,
        label,
        since_ms: v.state_since_ms,
    }
}

fn work_level_and_label(v: &WorkView) -> (Level, String) {
    if let Some(ended) = system_ended(v) {
        return ended;
    }
    let open = v.question.as_ref().filter(|_| !v.state.ended());
    if let Some(q) = open {
        if q.kind == QuestionKind::Budget {
            let (spent, limit) = v.cost.map_or((0.0, 0.0), |c| (c.spent_usd, c.limit_usd));
            return (
                Level::NeedsYou,
                format!("budget: {}", crate::spent_of(spent, limit)),
            );
        }
        let mut label = format!("confirm {}", question_words(q));
        if q.floor {
            label.push_str(" · floor");
        }
        return (Level::NeedsYou, label);
    }
    let reason = |word: &str| match v.report.as_ref().and_then(|r| r.reason.as_deref()) {
        Some(r) if !r.is_empty() => format!("{word}: {}", clip(r)),
        _ => word.to_string(),
    };
    if let Some(words) = v.sent_back() {
        return (Level::Idle, words.to_string());
    }
    // A failure the owner dismissed asks for no one (theseus-7zgsm).
    if v.dismissed && matches!(v.state, WorkState::Failed | WorkState::NeedsYou) {
        let word = match (v.state, v.report.as_ref().map(|r| r.outcome.as_str())) {
            (WorkState::Failed, _) => reason("failed"),
            (_, Some("budget_exhausted")) => "budget exhausted".into(),
            (_, Some(_)) => reason("blocked"),
            _ => "waiting on you".into(),
        };
        return (Level::Idle, format!("{word} · dismissed"));
    }
    let doing = || {
        v.doing
            .as_ref()
            .map(|d| d.label.clone())
            .filter(|l| !l.is_empty())
    };
    match v.state {
        WorkState::Failed if v.kind == WorkKind::Job && v.read => (Level::Idle, reason("failed")),
        WorkState::Failed => (Level::NeedsYou, reason("failed")),
        WorkState::NeedsYou => match v.report.as_ref().map(|r| r.outcome.as_str()) {
            Some("budget_exhausted") => (Level::NeedsYou, "budget exhausted".into()),
            Some("failed") => (Level::NeedsYou, reason("failed")),
            Some(_) => (Level::NeedsYou, reason("blocked")),
            // A held task that asks says what for (`ExecutionView::asks`).
            None => (
                Level::NeedsYou,
                match v.why.as_deref().filter(|_| v.paused) {
                    Some(q) => crate::push::asks_words(q),
                    None => "waiting on you".into(),
                },
            ),
        },
        WorkState::Running => (
            Level::Working,
            doing().unwrap_or_else(|| match v.kind {
                WorkKind::Conversation | WorkKind::Task => "turn 1".into(),
                _ => "running".into(),
            }),
        ),
        WorkState::Queued => (
            Level::Working,
            match v.why.as_deref() {
                Some(w) if !w.is_empty() && w != "input" => format!("queued · {w}"),
                _ => "queued".into(),
            },
        ),
        // Held: an owner-paused task, or a suspended record's step. Nothing
        // runs and nothing is asked of the owner until it is resumed, so it
        // is at rest (`Idle`), not work under way (theseus-g00vv).
        WorkState::Waiting if v.paused => (Level::Idle, "paused".into()),
        WorkState::Waiting => (Level::Working, doing().unwrap_or_else(|| "waiting".into())),
        WorkState::Ready => (Level::Ready, "ready".into()),
        WorkState::Done => (
            Level::Idle,
            match v.kind {
                WorkKind::Conversation | WorkKind::Task => "complete".into(),
                _ => "done".into(),
            },
        ),
        WorkState::Cancelled => (Level::Idle, "cancelled".into()),
        WorkState::Expired => (Level::Idle, "expired".into()),
        WorkState::Unknown => (Level::Working, "working".into()),
    }
}

/// A system job that ended (theseus-jn17m): a failure informs and never
/// needs the owner (rule 8 of the notification policy, not rule 3), so it is
/// at rest with its reason; a finish says what it did.
fn system_ended(v: &WorkView) -> Option<(Level, String)> {
    if v.kind != WorkKind::System || v.parent.is_none() {
        return None;
    }
    let report = v.report.as_ref();
    let said = |r: Option<&crate::work::WorkReport>| {
        r.and_then(|r| r.first_line.clone())
            .filter(|l| !l.is_empty())
    };
    match v.state {
        WorkState::Failed => {
            let why = report.and_then(|r| r.reason.as_deref()).unwrap_or("");
            let label = if why.is_empty() {
                "failed".to_string()
            } else {
                format!("failed: {}", clip(why))
            };
            Some((Level::Idle, label))
        }
        WorkState::Done => Some((
            Level::Idle,
            match said(report) {
                Some(l) => format!("done · {}", clip(&l)),
                None => "done".to_string(),
            },
        )),
        WorkState::Cancelled => Some((
            Level::Idle,
            match said(report) {
                Some(l) => format!("stopped · {}", clip(&l)),
                None => "stopped".to_string(),
            },
        )),
        _ => None,
    }
}

/// A question's words for a label: `proc.run: run cargo test`, its reason
/// cut as `attention()`'s is.
fn question_words(q: &Question) -> String {
    match q.tool.as_deref() {
        Some(t) if !t.is_empty() => match q.prompt.strip_prefix(t) {
            Some(rest) if rest.trim().is_empty() => t.to_string(),
            Some(rest) => format!("{t}: {}", clip(rest)),
            None => format!("{t}: {}", clip(&q.prompt)),
        },
        _ => clip(&q.prompt),
    }
}

/// An execution's state, as a work state. A wait says which: on input it is
/// ready (or waiting, with a job its turn left running), on its calls, a
/// task, or a time it waits, and on a question it needs you.
fn state_of(state: &str, waiting_on: Option<&WaitingOn>, outstanding: u32) -> WorkState {
    match state {
        "queued" => WorkState::Queued,
        "running" => WorkState::Running,
        "waiting" => match waiting_on {
            Some(WaitingOn::Input) if outstanding == 0 => WorkState::Ready,
            Some(WaitingOn::Confirm { .. } | WaitingOn::Budget { .. }) => WorkState::NeedsYou,
            _ => WorkState::Waiting,
        },
        "blocked" | "budget_exhausted" => WorkState::NeedsYou,
        "failed" => WorkState::Failed,
        "complete" => WorkState::Done,
        "cancelled" => WorkState::Cancelled,
        _ => WorkState::Unknown,
    }
}

impl WorkView {
    /// Held by the owner himself: what a surface calls `paused`, whatever question stood open when he held it. A pursuit that
    /// waits for his answer is held too (`paused`, so its Go on is a resume), with no question of its own in the view, and it
    /// is he who is waited for.
    pub fn at_rest(&self) -> bool {
        self.paused && (self.state != WorkState::NeedsYou || self.question.is_some())
    }

    /// The words of a review that did not pass, with its round. Such work is `failed` and dismissed from its end on: no
    /// surface shows it as done, and none asks him about it.
    pub fn sent_back(&self) -> Option<&str> {
        let reason = self.report.as_ref().and_then(|r| r.reason.as_deref());
        reason.filter(|r| self.state == WorkState::Failed && crate::sent_back(Some(r)))
    }

    /// A reference to this work, as a notice names it.
    pub fn work_ref(&self) -> WorkRef {
        WorkRef {
            id: self.id.clone(),
            kind: self.kind,
            session_id: self.session_id.clone(),
            title: self.title.clone(),
        }
    }

    /// A conversation's or a task's view from today's push, so readers adopt
    /// the notification policy before the work board exists. The view names
    /// sessions, not executions, for its tree: `parent` is the parent
    /// session, and `root` the parent session or its own. A pending question
    /// wins over every state but a failure, as `attention()`'s does. Its
    /// question is its budget question if one waits, else its first pending
    /// one, in brief, asked when it came to need you; its title stays empty
    /// until the view carries one, and `started_at_ms` is 0 (the push does
    /// not say).
    pub fn from_execution(x: &ExecutionView) -> WorkView {
        let kind = match x.kind {
            SessionKind::Conversation => WorkKind::Conversation,
            SessionKind::Task => WorkKind::Task,
        };
        let mut state = state_of(&x.state, x.waiting_on.as_ref(), x.outstanding);
        if x.asks.is_some() && state == WorkState::Waiting {
            state = WorkState::NeedsYou;
        }
        if !x.pending.is_empty() && state != WorkState::Failed {
            state = WorkState::NeedsYou;
        }
        let sent_back = x.state == "complete" && crate::sent_back(x.ended_reason.as_deref());
        if sent_back {
            state = WorkState::Failed;
        }
        let me = WorkRef {
            id: x.execution_id.clone(),
            kind,
            session_id: Some(x.session_id.clone()),
            title: String::new(),
        };
        let question = x
            .pending
            .iter()
            .find(|p| p.budget)
            .or(x.pending.first())
            .map(|p| brief(p, me.clone(), x.attention.since_ms));
        let cost = (x.spent_usd > 0.0 || x.limit_usd > 0.0).then_some(Cost {
            spent_usd: x.spent_usd,
            limit_usd: x.limit_usd,
            turn_usd: None,
        });
        let report = (sent_back
            || matches!(x.state.as_str(), "failed" | "blocked" | "budget_exhausted"))
        .then(|| WorkReport {
            outcome: x.state.clone(),
            first_line: None,
            reason: x.ended_reason.clone().filter(|r| !r.is_empty()),
        });
        WorkView {
            moved_to: None,
            id: x.execution_id.clone(),
            kind,
            position: x.position,
            at_ms: x.at_ms,
            parent: x.parent_session_id.clone(),
            root: x
                .parent_session_id
                .clone()
                .unwrap_or_else(|| x.session_id.clone()),
            session_id: Some(x.session_id.clone()),
            title: String::new(),
            place: None,
            state,
            previous: x.previous.as_deref().map(|p| state_of(p, None, 0)),
            attention: x.attention.clone(),
            started_at_ms: 0,
            state_since_ms: x.attention.since_ms,
            ended_at_ms: state.ended().then_some(x.at_ms),
            doing: doing(x, state),
            progress: None,
            question,
            cost,
            eta: None,
            forecast: None,
            below: None,
            why: x.asks.clone().or_else(|| x.why.clone()),
            report,
            woke: None,
            expect: None,
            flagged: false,
            dismissed: x.dismissed || sent_back,
            read: false,
            retry_of: x.retry_of.clone(),
            forum_url: None,
            purpose: None,
            next_at_ms: None,
            series: None,
            paused: x.asks.is_some(),
            routine: None,
            watch: None,
            project: None,
            panel: None,
            started: None,
            shelf: None,
            card: None,
            cleared_at_ms: x.cleared_at_ms,
        }
    }
}

/// What an execution is doing now, from its state and its wait.
fn doing(x: &ExecutionView, state: WorkState) -> Option<Doing> {
    let what = match (state, &x.waiting_on) {
        (WorkState::Running, _) => DoingKind::Thinking,
        (WorkState::NeedsYou, Some(WaitingOn::Confirm { .. } | WaitingOn::Budget { .. })) => {
            DoingKind::Asking
        }
        (WorkState::NeedsYou, _) if !x.pending.is_empty() => DoingKind::Asking,
        (WorkState::Waiting, Some(WaitingOn::Execution { .. })) => DoingKind::WaitingOnTasks,
        (WorkState::Waiting, Some(WaitingOn::DueAt { .. })) => DoingKind::Sleeping,
        (WorkState::Waiting, _) => DoingKind::Job,
        _ => return None,
    };
    Some(Doing {
        what,
        label: x.attention.label.clone(),
        since_ms: x.attention.since_ms,
        turn: x.turns,
        loop_index: 0,
        last_line: None,
    })
}

/// A pending question in brief.
fn brief(p: &PendingConfirm, asked_by: WorkRef, asked_at_ms: u64) -> Question {
    let kind = if p.budget {
        QuestionKind::Budget
    } else {
        QuestionKind::Approval
    };
    let prompt = match (p.reason.is_empty(), p.budget) {
        (true, true) => "its next call could pass what it may spend".into(),
        (true, false) => p.tool.clone(),
        (false, _) => format!("{} {}", p.tool, p.reason),
    };
    let mut q = Question {
        id: p.correlation_id.clone(),
        kind,
        asked_by,
        prompt,
        detail: None,
        input: None,
        options: Vec::new(),
        on_expiry: (p.expires_at_ms > 0).then(|| "not run".to_string()),
        expires_at_ms: (p.expires_at_ms > 0).then_some(p.expires_at_ms),
        floor: p.floor,
        may_answer: false,
        tool: Some(p.tool.clone()),
        asked_at_ms,
        choices: Vec::new(),
        needs_proof: false,
        needs_fresh_proof: false,
    };
    q.options = answer_options(&q);
    q
}

#[cfg(test)]
#[path = "tests_work.rs"]
mod tests;

#[cfg(test)]
#[path = "tests_work_join.rs"]
mod tests_join;
