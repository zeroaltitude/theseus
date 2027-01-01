//! **The stages of a task** (issue 167): the owner's three families, *working*, *waiting* and *ended*, and nothing outside
//! them. One type ([`Stage`]), one answer ([`Why`]: which stage, what the line says, whether it asks him, and what moves
//! it), one table of steps ([`STEPS`]).
//!
//! The daemon works the answer out from what is stored (`theseus_core::project::stage`) and sends it with each task
//! ([`TaskStage`]); every surface shows that. Nothing here is stored: a record keeps `tasks::TaskState`, whose names stay
//! what they are and are no words that he reads.
//!
//! `docs/design/task-stages.md` is written from here (the test at the end), so that it cannot say another thing.

use serde::{Deserialize, Serialize};

use crate::plan::DROP;
use crate::tasks::TaskState;

/// What a stage promises.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Family {
    /// It goes on until it has ended.
    Working,
    /// Something named ends the wait.
    Waiting,
    /// Nothing more happens, unless it is opened again.
    Ended,
}

/// How a task stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    InProgress,
    /// Its run stands in the queue: Theseus takes it as soon as a place is free.
    Ready,
    /// It needs an answer, a yes or another task, and says which.
    Blocked,
    Scheduled,
    /// The owner holds it: he alone pauses, and he alone resumes.
    Paused,
    /// The owner's own to do.
    WithYou,
    Done,
    Failed,
    WontDo,
}

impl Stage {
    pub const ALL: [Stage; 9] = [
        Stage::InProgress,
        Stage::Ready,
        Stage::Blocked,
        Stage::Scheduled,
        Stage::Paused,
        Stage::WithYou,
        Stage::Done,
        Stage::Failed,
        Stage::WontDo,
    ];

    pub fn family(self) -> Family {
        match self {
            Stage::InProgress | Stage::Ready => Family::Working,
            Stage::Blocked | Stage::Scheduled | Stage::Paused | Stage::WithYou => Family::Waiting,
            Stage::Done | Stage::Failed | Stage::WontDo => Family::Ended,
        }
    }

    pub fn has_ended(self) -> bool {
        self.family() == Family::Ended
    }

    /// The word he reads, the same everywhere.
    pub fn word(self) -> &'static str {
        match self {
            Stage::InProgress => "In progress",
            Stage::Ready => "Ready",
            Stage::Blocked => "Blocked",
            Stage::Scheduled => "Scheduled",
            Stage::Paused => "Paused",
            Stage::WithYou => "Yours",
            Stage::Done => "Done",
            Stage::Failed => "Failed",
            Stage::WontDo => DROP.name,
        }
    }

    /// How a stored state that has ended reads; none for one that has not.
    pub fn ended(s: TaskState) -> Option<Stage> {
        match s {
            TaskState::Done => Some(Stage::Done),
            TaskState::Failed => Some(Stage::Failed),
            TaskState::Abandoned => Some(Stage::WontDo),
            _ => None,
        }
    }
}

/// The word on a task's pill, wherever a page lists it. What is at work says how far it is where the record does
/// (`theseus_core::work_phase`): the first five, for work that changes code; where it says no more, `Working`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum Pill {
    Coding,
    Testing,
    InReview,
    Landing,
    Live,
    /// It has ended, and no landing took it in (`theseus_core::unlanded`): no question to him, and not done either.
    NotLanded,
    Working,
    #[default]
    NotStarted,
    WaitingForYou,
    /// What for stands beside it: another task, or a time.
    WaitsFor,
    Paused,
    Stuck,
    Done,
    WontDo,
}

impl Pill {
    pub const ALL: [Pill; 14] = [
        Pill::Coding,
        Pill::Testing,
        Pill::InReview,
        Pill::Landing,
        Pill::Live,
        Pill::NotLanded,
        Pill::Working,
        Pill::NotStarted,
        Pill::WaitingForYou,
        Pill::WaitsFor,
        Pill::Paused,
        Pill::Stuck,
        Pill::Done,
        Pill::WontDo,
    ];

    pub fn word(self) -> &'static str {
        match self {
            Pill::Coding => "Coding",
            Pill::Testing => "Testing",
            Pill::InReview => "In review",
            Pill::Landing => "Landing",
            Pill::Live => "Live",
            Pill::NotLanded => "Not landed",
            Pill::Working => "Working",
            Pill::NotStarted => "Not started",
            Pill::WaitingForYou => "Waiting for you",
            Pill::WaitsFor => "Waits for",
            Pill::Paused => "Paused",
            Pill::Stuck => "Stuck",
            Pill::Done => "Done",
            Pill::WontDo => DROP.name,
        }
    }
}

/// Whose a task is to do (`TaskRecord::owner`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ToDo {
    /// Nobody said: a record's `agent`, which every record had before.
    #[default]
    Unsaid,
    His,
    Theseus,
}

/// `owner` of a task that is the owner's own to do.
pub const HIS: &str = "owner";
/// `owner` of a task that Theseus does.
pub const THESEUS: &str = "theseus";

impl ToDo {
    /// `owner`, as a call says it: `owner` or `theseus`.
    pub fn named(s: &str) -> Option<ToDo> {
        match s.trim().to_ascii_lowercase().as_str() {
            HIS | "me" => Some(ToDo::His),
            THESEUS => Some(ToDo::Theseus),
            _ => None,
        }
    }

    pub fn of(owner: &str) -> ToDo {
        match owner {
            THESEUS => ToDo::Theseus,
            "agent" | "" => ToDo::Unsaid,
            // His own mark, or a person's name.
            _ => ToDo::His,
        }
    }
}

/// How the run stands that works on a task, or would.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunAt {
    /// It asks the owner for something, or waits for a word of his.
    Asks,
    /// He holds it: since when, in words.
    Paused(String),
    Works,
    /// It has never begun: the next free place is its.
    Queued,
    /// It sleeps until then, in words.
    Asleep(String),
}

/// What a task waits for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waits {
    pub title: String,
    /// Why it will never be done, in words: it failed, it won't be done, it is gone, it waits for this one too.
    pub dead: Option<String>,
}

/// What Theseus's last run at a task left, where the task has not ended with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Left {
    /// It named what only the owner can give.
    Needs(String),
    /// It ended, and did not say how the task stands.
    Unsaid,
    /// He stopped it.
    Stopped,
}

/// What is read of one task. The words in it (a title, a time) are the daemon's to make: it knows the clock and the names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StageFacts {
    pub state: TaskState,
    /// Why it failed, or since when he holds it, in words.
    pub why: String,
    /// A change to it waits for his yes.
    pub change_waits: bool,
    /// The most pressing run at work under it.
    pub run: Option<RunAt>,
    /// A conversation holds it: its name, empty where it has none.
    pub held: Option<String>,
    /// He gave it to a running task or a panel, which goes on: who, in words.
    pub given: Option<String>,
    /// The first thing it waits for that is not done.
    pub waits: Option<Waits>,
    pub left: Option<Left>,
    pub whose: ToDo,
    /// Theseus's, and it must ask before it starts: the question (`asks_first`).
    pub first: Option<String>,
    /// It is on a conversation's own list: that one's name; and whether nobody has touched it for a day.
    pub own: Option<(String, bool)>,
    /// Theseus wrote it down, and nobody said whose it is: then it is Theseus's own.
    pub noted: bool,
    /// Its date, in words, and whether it has passed: when it can begin, where that is said and still to come; else when it is
    /// due.
    pub due: Option<(String, bool)>,
    /// It is in a project of which Theseus takes the next task by itself, and may be taken: the project's title, and whether
    /// there is budget left for it.
    pub turn: Option<(String, bool)>,
}

/// Why a task stands as it does: a line of the table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    Ended(Stage, String),
    Paused(String),
    RunWorks,
    Held(String),
    /// He gave it to a running task or a panel.
    With(String),
    /// On a conversation's own list, while that is at it.
    OwnList(String),
    Queued,
    /// Theseus's, and nothing holds it: its run opens now.
    Starting,
    /// Its project has Theseus take the next task by itself, and its turn comes.
    Turn(String),
    /// The same, and what the project may spend is spent: the project says so, once, and not each of its tasks.
    Spent(String),
    RunAsks,
    /// A change to it waits for his yes, on a card of its own.
    ChangeWaits,
    /// An old record is marked as blocked, or as waiting for him.
    Marked,
    WaitsFor(String),
    DeadWait(String, String),
    Needs(String),
    Stopped,
    Back,
    AsksFirst(String),
    /// He wrote it down, and nobody said whose it is to do: that is told beside it, and is nothing that waits for him.
    Unsaid,
    /// Theseus wrote it down for itself, and nobody has begun it.
    Noted,
    Asleep(String),
    Dated(String),
    DatePassed(String),
    His,
}

/// What moves a task on from where it stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mover {
    /// He does, and he is asked: it stands under what waits for him.
    HeIsAsked,
    /// He does, in his own time.
    He,
    /// The kernel, when a place is free.
    Queue,
    /// Theseus's engine, at once.
    Engine,
    /// Theseus's engine, when those before it in its project are done with.
    Turn,
    RunEnds,
    /// What it waits for ends.
    OtherEnds,
    Clock,
}

impl Mover {
    #[cfg(test)]
    fn words(self) -> &'static str {
        match self {
            Mover::HeIsAsked => "his answer: he is asked, under what waits for him",
            Mover::He => "he does",
            Mover::Queue => "a place is free",
            Mover::Engine => "Theseus opens its run, at once",
            Mover::Turn => "Theseus takes it, when those before it are done",
            Mover::RunEnds => "the run asks, sleeps or ends",
            Mover::OtherEnds => "that task ends",
            Mover::Clock => "the clock",
        }
    }
}

fn quoted(t: &str) -> String {
    format!("\u{201c}{t}\u{201d}")
}

impl Why {
    /// **The rule**: the first that holds.
    pub fn of(f: &StageFacts) -> Why {
        if let Some(s) = Stage::ended(f.state) {
            return Why::Ended(s, f.why.clone());
        }
        if f.state == TaskState::Suspended {
            return Why::Paused(f.why.clone());
        }
        match &f.run {
            Some(RunAt::Asks) => return Why::RunAsks,
            Some(RunAt::Paused(since)) => return Why::Paused(since.clone()),
            Some(RunAt::Works) => return Why::RunWorks,
            Some(RunAt::Queued) => return Why::Queued,
            Some(RunAt::Asleep(until)) => return Why::Asleep(until.clone()),
            None => {}
        }
        match f.state {
            _ if f.change_waits => return Why::ChangeWaits,
            // An old record's mark, with no question behind it.
            TaskState::Proposed | TaskState::WaitingHuman | TaskState::Blocked => {
                return Why::Marked
            }
            _ => {}
        }
        if let Some(by) = f.given.as_ref().filter(|_| f.whose != ToDo::Theseus) {
            return Why::With(by.clone());
        }
        if let Some(by) = &f.held {
            return Why::Held(by.clone());
        }
        if let Some(w) = &f.waits {
            return match &w.dead {
                Some(how) => Why::DeadWait(w.title.clone(), how.clone()),
                None => Why::WaitsFor(w.title.clone()),
            };
        }
        let dated = |f: &StageFacts| match &f.due {
            Some((at, false)) => Some(Why::Dated(at.clone())),
            _ => None,
        };
        // What its project has Theseus take asks nobody whose it is.
        let turn = |f: &StageFacts| match &f.turn {
            Some((of, true)) => Some(Why::Turn(of.clone())),
            Some((of, false)) => Some(Why::Spent(of.clone())),
            None => None,
        };
        match (&f.left, f.whose) {
            (Some(Left::Needs(what)), ToDo::Theseus) => Why::Needs(what.clone()),
            (Some(Left::Stopped), ToDo::Theseus) => Why::Stopped,
            (Some(Left::Unsaid), ToDo::Theseus) => Why::Back,
            (None, ToDo::Theseus) => match &f.first {
                Some(asks) => Why::AsksFirst(asks.clone()),
                None => (dated(f).or_else(|| turn(f))).unwrap_or(Why::Starting),
            },
            (_, ToDo::His) => match &f.due {
                Some((at, true)) => Why::DatePassed(at.clone()),
                _ => dated(f).unwrap_or(Why::His),
            },
            (_, ToDo::Unsaid) => match &f.own {
                Some((of, false)) => Why::OwnList(of.clone()),
                _ if f.noted => dated(f).or_else(|| turn(f)).unwrap_or(Why::Noted),
                Some((_, true)) => Why::Unsaid,
                // He is reminded then, and asked if it is still open.
                None => dated(f).or_else(|| turn(f)).unwrap_or(Why::Unsaid),
            },
        }
    }

    pub fn stage(&self) -> Stage {
        match self {
            Why::Ended(s, _) => *s,
            Why::Paused(_) => Stage::Paused,
            Why::RunWorks | Why::Held(_) | Why::With(_) | Why::OwnList(_) => Stage::InProgress,
            Why::Queued | Why::Starting | Why::Turn(_) => Stage::Ready,
            Why::RunAsks
            | Why::ChangeWaits
            | Why::Marked
            | Why::WaitsFor(_)
            | Why::DeadWait(..)
            | Why::Needs(_)
            | Why::Stopped
            | Why::Back
            | Why::AsksFirst(_)
            | Why::Spent(_)
            | Why::Noted => Stage::Blocked,
            Why::Asleep(_) | Why::Dated(_) => Stage::Scheduled,
            Why::DatePassed(_) | Why::His | Why::Unsaid => Stage::WithYou,
        }
    }

    /// What moves it on: every stage that has not ended has something, and a failure waits for his word on it.
    pub fn mover(&self) -> Option<Mover> {
        Some(match self {
            Why::Ended(Stage::Failed, _) => Mover::HeIsAsked,
            Why::Ended(..) => return None,
            Why::RunAsks
            | Why::ChangeWaits
            | Why::Marked
            | Why::DeadWait(..)
            | Why::Needs(_)
            | Why::Stopped
            | Why::Back
            | Why::AsksFirst(_) => Mover::HeIsAsked,
            Why::Paused(_)
            | Why::DatePassed(_)
            | Why::His
            | Why::Spent(_)
            | Why::Unsaid
            | Why::Noted => Mover::He,
            Why::Turn(_) => Mover::Turn,
            Why::Queued => Mover::Queue,
            Why::Starting => Mover::Engine,
            Why::RunWorks | Why::With(_) => Mover::RunEnds,
            Why::WaitsFor(_) => Mover::OtherEnds,
            // A claim has a lease; a list is left after a day; a date comes.
            Why::Held(_) | Why::OwnList(_) | Why::Asleep(_) | Why::Dated(_) => Mover::Clock,
        })
    }

    /// Whether it stands under what waits for him.
    pub fn asks(&self) -> bool {
        self.mover() == Some(Mover::HeIsAsked)
    }

    /// The word on its pill, before what the record says of a run at work.
    pub fn pill(&self) -> Pill {
        match self {
            Why::Ended(Stage::Done, _) => Pill::Done,
            Why::Ended(Stage::WontDo, _) => Pill::WontDo,
            Why::Ended(..) | Why::Marked | Why::Stopped | Why::Spent(_) => Pill::Stuck,
            Why::Paused(_) => Pill::Paused,
            Why::RunWorks | Why::Held(_) | Why::With(_) | Why::OwnList(_) => Pill::Working,
            Why::WaitsFor(_) | Why::Asleep(_) | Why::Dated(_) => Pill::WaitsFor,
            Why::RunAsks
            | Why::ChangeWaits
            | Why::DeadWait(..)
            | Why::Needs(_)
            | Why::Back
            | Why::AsksFirst(_) => Pill::WaitingForYou,
            Why::Queued
            | Why::Starting
            | Why::Turn(_)
            | Why::Unsaid
            | Why::Noted
            | Why::His
            | Why::DatePassed(_) => Pill::NotStarted,
        }
    }

    /// What stands beside its word: why, with whom, until when.
    pub fn beside(&self) -> String {
        match self {
            Why::Paused(since) if !since.is_empty() => format!("since {since}"),
            Why::Ended(_, why) | Why::Paused(why) => why.clone(),
            Why::RunWorks | Why::Noted => String::new(),
            Why::His => "yours".into(),
            Why::Held(by) if by.is_empty() => String::new(),
            Why::Held(by) => format!("in {}", quoted(by)),
            Why::With(who) => format!("with {who}"),
            Why::OwnList(of) if of.is_empty() => "on a conversation's list".into(),
            Why::OwnList(of) => format!("on the list of {}", quoted(of)),
            Why::Queued => "it starts as soon as a place is free".into(),
            Why::Starting => "it starts now".into(),
            Why::Turn(of) => format!("Theseus takes it in its turn in {}", quoted(of)),
            Why::Spent(of) => format!("the budget of {} is used up", quoted(of)),
            Why::RunAsks => "it asks you something".into(),
            Why::ChangeWaits => "a change to it waits for your yes".into(),
            Why::Marked => "it is marked so, and nobody works on it".into(),
            Why::WaitsFor(title) => quoted(title),
            Why::DeadWait(title, how) => format!("{} {how}. Go on without it?", quoted(title)),
            Why::Needs(what) => format!("it needs {what}"),
            Why::Stopped => "Its run was stopped. Go on with it?".into(),
            Why::Back => "Theseus is back: is it done?".into(),
            Why::AsksFirst(asks) => asks.clone(),
            Why::Unsaid => "Yours to do, or Theseus's?".into(),
            Why::Asleep(at) | Why::Dated(at) => at.clone(),
            Why::DatePassed(at) => format!("yours since {at}"),
        }
    }

    /// What its line says, whole, where there is no pill (a chat, a terminal).
    pub fn line(&self) -> String {
        let (word, said) = (self.stage().word(), self.beside());
        match self {
            Why::Noted => Pill::NotStarted.word().into(),
            Why::His => word.into(),
            Why::DatePassed(at) => format!("{word} since {at}"),
            _ if said.is_empty() => word.into(),
            Why::Paused(_) => format!("{word} {said}"),
            Why::WaitsFor(_) => format!("{word} by {said}"),
            Why::Stopped
            | Why::Back
            | Why::AsksFirst(_)
            | Why::Unsaid
            | Why::Asleep(_)
            | Why::Dated(_) => said,
            Why::Held(_)
            | Why::With(_)
            | Why::OwnList(_)
            | Why::Queued
            | Why::Starting
            | Why::Turn(_) => format!("{word}, {said}"),
            _ => format!("{word}: {said}"),
        }
    }

    /// The first buttons.
    pub fn offers(&self) -> Vec<StageOffer> {
        use StageOffer as O;
        match self {
            Why::Ended(Stage::Failed, _) => vec![O::Start, O::Mine, O::Drop],
            Why::Ended(..) => vec![],
            Why::Paused(_) => vec![O::Resume, O::Done, O::Drop],
            // Its run is stopped first, where it is shown.
            Why::RunWorks | Why::RunAsks | Why::Queued | Why::Asleep(_) => vec![O::Pause],
            // To take it back is to do it himself, or to have Theseus do it.
            Why::With(_) => vec![O::Mine, O::Start, O::Done, O::Drop],
            Why::Back => vec![O::Done, O::Start, O::Mine, O::Pause, O::Drop],
            // It waits for his answer, which a pause would lose.
            Why::ChangeWaits | Why::Marked => vec![O::Start, O::Mine, O::Done, O::Drop],
            Why::His | Why::DatePassed(_) => {
                vec![O::Done, O::Start, O::Look, O::Remind, O::Pause, O::Drop]
            }
            Why::Unsaid => vec![
                O::Start,
                O::Look,
                O::Mine,
                O::Remind,
                O::Done,
                O::Pause,
                O::Drop,
            ],
            _ => vec![O::Start, O::Mine, O::Done, O::Pause, O::Drop],
        }
    }

    pub fn view(&self) -> TaskStage {
        TaskStage {
            stage: self.stage(),
            pill: self.pill(),
            beside: self.beside(),
            line: self.line(),
            asks: self.asks(),
            unsaid: *self == Why::Unsaid,
            run: None,
            without: None,
            helps: None,
            offers: self.offers(),
            reason: None,
        }
    }
}

/// What he can answer where a task stands, in the order it is offered; what is always there (its words, its place) is not
/// in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum StageOffer {
    /// Have Theseus do it.
    Start,
    /// Have Theseus look into it: it only reads.
    Look,
    /// I'll do it.
    Mine,
    /// Remind me: when is asked.
    Remind,
    Done,
    Pause,
    Resume,
    Drop,
}

impl StageOffer {
    pub const ALL: [StageOffer; 8] = [
        StageOffer::Start,
        StageOffer::Look,
        StageOffer::Mine,
        StageOffer::Remind,
        StageOffer::Done,
        StageOffer::Pause,
        StageOffer::Resume,
        StageOffer::Drop,
    ];

    /// What its button says, the same everywhere.
    pub fn word(self) -> &'static str {
        match self {
            StageOffer::Start => "Have Theseus do it",
            StageOffer::Look => "Look into it",
            StageOffer::Mine => "I'll do it",
            StageOffer::Remind => "Remind me",
            StageOffer::Done => "Done",
            StageOffer::Pause => "Pause",
            StageOffer::Resume => "Resume",
            StageOffer::Drop => DROP.act,
        }
    }
}

/// How a task stands, as the daemon says it of each: every list, page and board shows this and works nothing out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct TaskStage {
    pub stage: Stage,
    /// The word on its pill, and what stands beside that.
    #[serde(default)]
    pub pill: Pill,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub beside: String,
    /// Its line, whole: `Ready, 2nd in line`, `Blocked by “Chart the moorings”`.
    pub line: String,
    /// It stands under what waits for him.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub asks: bool,
    /// Nobody said whose it is: such tasks are asked about together.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unsaid: bool,
    /// The run it is about: the one at work, or the one that came back (its session).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub run: Option<String>,
    /// What it waits for in vain, by its id: to have Theseus do it is to go on without that one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub without: Option<String>,
    /// What Theseus does about it beside that: reminds him, looks into it, or only keeps it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub helps: Option<String>,
    /// The first buttons; none where no press of his would hold.
    #[serde(default)]
    pub offers: Vec<StageOffer>,
    /// Why it waits for him and what is suggested (`needs_reason`), where it does: the daemon sends it once, beside what
    /// else needs him (`tasks::TaskListResult::needs`).
    #[serde(skip)]
    #[cfg_attr(test, ts(skip))]
    pub reason: Option<crate::needs_reason::NeedsReason>,
}

/// A thing at work now.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct AtWork {
    /// Its session's id; a landing that a conversation called for has its own.
    pub id: String,
    pub session: String,
    pub pill: Pill,
    /// A landing's: what it changes, why it stands still where it does, and since when it is under way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub beside: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub since_ms: Option<u64>,
    /// Of what is not landed, and what his press for it is his word for: the commit, whether something read for it may be trying to
    /// steer Theseus or could not be judged, and the guarded files it changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub commit: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(test, ts(as = "Option<bool>", optional))]
    pub steered: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(as = "Option<Vec<String>>", optional))]
    pub guarded: Vec<String>,
}

impl TaskStage {
    /// How it stands, and what Theseus does about it: `Yours · Theseus reminds you Sat 26 Dec, 09:00`.
    pub fn said(&self) -> String {
        match &self.helps {
            Some(h) => format!("{} · {h}", self.line),
            None => self.line.clone(),
        }
    }
}

// ---------------------------------------------------------------- the steps

/// Whose act a step is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Who {
    /// By his own hand.
    Owner,
    /// Theseus, or an agent, for him: he is told, with Undo.
    Theseus,
    /// Theseus's engine (`project/drive.rs`), a run's end among what it settles.
    Engine,
}

/// A step from one stage to another: what fires it, and who may, where it is somebody's act.
#[derive(Debug)]
pub struct Step {
    /// Empty: it is new.
    pub from: &'static [Stage],
    pub to: &'static [Stage],
    pub by: &'static str,
    /// Empty: nobody's act (a clock, the queue, a run at work).
    pub who: &'static [Who],
}

const BOTH: &[Who] = &[Who::Owner, Who::Theseus];
const HIS_ALONE: &[Who] = &[Who::Owner];
const THESEUS_ALONE: &[Who] = &[Who::Theseus];
const ENGINE: &[Who] = &[Who::Engine];
const NOBODY: &[Who] = &[];
/// Every stage that has not ended.
const OPEN: &[Stage] = &[
    Stage::InProgress,
    Stage::Ready,
    Stage::Blocked,
    Stage::Scheduled,
    Stage::Paused,
    Stage::WithYou,
];
/// The same, but for what he holds: that he alone lets go.
const UNPAUSED: &[Stage] = &[
    Stage::InProgress,
    Stage::Ready,
    Stage::Blocked,
    Stage::Scheduled,
    Stage::WithYou,
];
const ENDS: &[Stage] = &[Stage::Done, Stage::Failed, Stage::WontDo];

/// **Every step there is.** What is not here is refused by the one place that writes (`project::acts::write`).
pub const STEPS: &[Step] = &[
    Step {
        from: &[],
        to: &[Stage::Ready, Stage::WithYou, Stage::Scheduled, Stage::Blocked],
        by: "it is written down: Theseus's; his; with a date; asked about first, or waiting for another",
        who: BOTH,
    },
    Step {
        from: &[],
        to: &[Stage::InProgress],
        by: "a conversation notes a step on its own list",
        who: THESEUS_ALONE,
    },
    Step {
        from: &[
            Stage::Blocked,
            Stage::WithYou,
            Stage::Scheduled,
            Stage::InProgress,
        ],
        to: &[Stage::Ready],
        by: "\u{201c}Have Theseus do it\u{201d}, or his answer",
        who: BOTH,
    },
    Step {
        from: &[Stage::Blocked, Stage::Scheduled],
        to: &[Stage::Ready],
        by: "what it waited for is done, its time has come, or its project gives it to Theseus in its turn",
        who: ENGINE,
    },
    Step {
        from: &[Stage::Ready],
        to: &[Stage::InProgress],
        by: "a place is free",
        who: NOBODY,
    },
    Step {
        from: &[Stage::Blocked],
        to: &[Stage::WithYou, Stage::Scheduled],
        by: "what it waited for is done, and it is his, or has a date",
        who: NOBODY,
    },
    Step {
        from: &[
            Stage::Blocked,
            Stage::WithYou,
            Stage::Scheduled,
            Stage::Ready,
        ],
        to: &[Stage::InProgress],
        by: "a conversation takes it and holds it",
        who: THESEUS_ALONE,
    },
    Step {
        from: UNPAUSED,
        to: &[Stage::InProgress],
        by: "he gives it to a running task or a panel",
        who: BOTH,
    },
    Step {
        from: &[Stage::Ready],
        to: &[Stage::Blocked],
        by: "it must ask first after all",
        who: ENGINE,
    },
    Step {
        from: &[Stage::InProgress],
        to: &[Stage::Ready, Stage::Scheduled, Stage::Blocked],
        by: "its run waits its turn again, sleeps until a time, or asks; or the conversation left the step",
        who: NOBODY,
    },
    Step {
        from: &[Stage::Blocked, Stage::Scheduled],
        to: &[Stage::InProgress],
        by: "its run goes on: he answered, or the time has come",
        who: NOBODY,
    },
    Step {
        from: &[Stage::InProgress],
        to: &[Stage::Done, Stage::Ready, Stage::Blocked, Stage::Failed],
        by: "its run ended: done, with what shows it; tried again; asked about; or failed, when no try is left",
        who: ENGINE,
    },
    Step {
        from: &[Stage::Scheduled],
        to: &[Stage::WithYou, Stage::Blocked],
        by: "its time has come: he is reminded, and asked where nobody said whose it is",
        who: NOBODY,
    },
    Step {
        from: UNPAUSED,
        to: &[Stage::WithYou, Stage::Scheduled, Stage::Blocked],
        by: "\u{201c}I'll do it\u{201d}; it is given a date; it waits for another now; it is edited or moved",
        who: BOTH,
    },
    Step {
        from: UNPAUSED,
        to: &[Stage::Paused],
        by: "he pauses it",
        who: HIS_ALONE,
    },
    Step {
        from: &[Stage::Paused],
        to: UNPAUSED,
        by: "he resumes it: it stands as it stood",
        who: HIS_ALONE,
    },
    Step {
        from: OPEN,
        to: &[Stage::Done, Stage::WontDo],
        by: "it is said to be so, or what it is part of ends that way",
        who: BOTH,
    },
    Step {
        from: &[Stage::Failed],
        to: &[Stage::WontDo],
        by: "he leaves it",
        who: BOTH,
    },
    Step {
        from: ENDS,
        to: &[Stage::Ready, Stage::WithYou, Stage::Scheduled, Stage::Blocked],
        by: "it is opened again or tried again, or its end is taken back",
        who: BOTH,
    },
    Step {
        from: ENDS,
        to: &[Stage::Paused],
        by: "its end is taken back, and it was paused",
        who: HIS_ALONE,
    },
];

/// Whether `who` may take a task from `from` (none: it is new) to `to`. Staying is no step.
pub fn may_step(from: Option<Stage>, to: Stage, who: Who) -> bool {
    from == Some(to)
        || STEPS.iter().any(|s| {
            let starts = match from {
                None => s.from.is_empty(),
                Some(f) => s.from.contains(&f),
            };
            starts && s.to.contains(&to) && s.who.contains(&who)
        })
}

#[cfg(test)]
#[path = "tests_stage.rs"]
mod tests;
