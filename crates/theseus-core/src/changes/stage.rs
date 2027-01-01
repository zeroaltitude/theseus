//! The stage of a change, from what was found of it: pure, so each rule is a test (`tests_stage.rs`). The order of the
//! rules is the table of `docs/design/change-stages.md`: the first that holds is the stage.

use theseus_kernel::{ExecState, Wake};
use theseus_protocol::work::changes::{ChangeStage as Stage, ChangeWaits as Waits};

/// A question of git's, answered: where yes, since when, if that is known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Held {
    Yes(Option<u64>),
    No,
    /// It cannot be told, and why.
    Unknown(String),
}

/// A session that worked on the change.
#[derive(Debug, Clone)]
pub struct Worker {
    pub session: String,
    /// A task ends; a conversation does not, and its state says nothing of one branch.
    pub task: bool,
    pub state: ExecState,
    pub wake: Option<Wake>,
    /// What it waits for, by name: the task its wake or its open dependency names.
    pub waits_for: Option<String>,
    pub started_ms: u64,
    pub ended_ms: Option<u64>,
}

/// A check task of the change's work.
#[derive(Debug, Clone)]
pub struct Review {
    pub at_ms: u64,
    /// When it ended with a report.
    pub ended_ms: Option<u64>,
    /// What its form said, where it owed one.
    pub passed: Option<bool>,
    pub title: String,
}

/// A job of its sessions that runs now, and builds or tests.
#[derive(Debug, Clone, Copy)]
pub struct Running {
    pub build: bool,
    /// Every crate's tests.
    pub whole: bool,
    pub since_ms: u64,
}

/// A branch of several changes, which this one was merged into and which is not on main.
#[derive(Debug, Clone, Copy)]
pub struct Bundle {
    pub since_ms: u64,
    /// The other changes in it.
    pub others: usize,
    pub running: Option<Running>,
}

/// How far its landing came, by the landing's own book.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Landing {
    /// On its way to main, and why it stands still, where it does.
    Pushing(Option<String>),
    Stopped(String),
}

/// What was found of one change.
#[derive(Debug, Clone)]
pub struct Found {
    pub workers: Vec<Worker>,
    pub reviews: Vec<Review>,
    pub running: Option<Running>,
    /// When its own commits were made, oldest first.
    pub commits: Vec<u64>,
    pub live: Held,
    pub main: Held,
    /// An install of a commit that contains it, since when.
    pub installing: Option<Option<u64>>,
    pub landing: Option<Landing>,
    pub bundle: Option<Bundle>,
}

/// Where a change is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placed {
    pub stage: Stage,
    pub since_ms: Option<u64>,
    pub waits: Option<(Waits, String)>,
    pub round: Option<u32>,
    pub note: Option<String>,
}

impl Placed {
    pub fn at(stage: Stage, since_ms: Option<u64>) -> Self {
        Self {
            stage,
            since_ms,
            waits: None,
            round: None,
            note: None,
        }
    }

    pub fn waits(self, on: Waits, said: impl Into<String>) -> Self {
        Self {
            waits: Some((on, said.into())),
            ..self
        }
    }

    pub fn note(self, note: impl Into<String>) -> Self {
        Self {
            note: Some(note.into()),
            ..self
        }
    }

    fn round(self, round: Option<u32>) -> Self {
        Self { round, ..self }
    }
}

/// Where its commit is, once it left its branch: running, being installed, or on main.
pub fn landed(live: &Held, installing: Option<Option<u64>>, main: &Held) -> Option<Placed> {
    if let Held::Yes(since) = live {
        return Some(Placed::at(Stage::Live, *since));
    }
    if let Some(since) = installing {
        return Some(Placed::at(Stage::Installing, since).waits(Waits::Install, "its install"));
    }
    let Held::Yes(since) = main else { return None };
    let p = Placed::at(Stage::Merged, *since).waits(Waits::Install, "an install");
    Some(match live {
        Held::Unknown(why) => p.note(format!("Whether it is live is not known: {why}.")),
        _ => p,
    })
}

/// On its way to main.
pub fn merging(why: Option<&str>) -> Placed {
    let p = Placed::at(Stage::Merging, None);
    match why {
        Some(why) => p.note(format!("It waits: {why}.")),
        None => p,
    }
}

/// In a bundle: what runs on the bundle is what happens to the change.
fn bundled(b: &Bundle) -> Placed {
    let with = match b.others {
        0 => "It is the first in its bundle.".to_string(),
        1 => "In a bundle with 1 other change.".to_string(),
        n => format!("In a bundle with {n} other changes."),
    };
    let p = match b.running {
        Some(j) if j.whole => {
            Placed::at(Stage::FullTest, Some(j.since_ms)).waits(Waits::Build, "the full suite")
        }
        Some(j) => Placed::at(Stage::Integrating, Some(b.since_ms)).waits(
            Waits::Build,
            match j.build {
                true => "the bundle's build",
                false => "the bundle's tests",
            },
        ),
        None => Placed::at(Stage::Integrating, Some(b.since_ms))
            .waits(Waits::Landing, "its bundle to land"),
    };
    p.note(with)
}

/// What an open task waits on, as its execution says.
fn waiting(w: &Worker) -> Option<(Waits, String)> {
    let named = || w.waits_for.clone().map(|t| (Waits::Change, t));
    match (w.state, &w.wake) {
        (ExecState::Blocked, _) => Some((Waits::Owner, "the owner".into())),
        (ExecState::Waiting, Some(Wake::Confirm { .. } | Wake::Budget { .. } | Wake::Input)) => {
            Some((Waits::Owner, "the owner".into()))
        }
        (ExecState::Waiting, Some(Wake::Execution { .. })) => {
            named().or_else(|| Some((Waits::Change, "another task".into())))
        }
        (ExecState::Waiting, Some(Wake::DueAt { .. })) => {
            named().or_else(|| Some((Waits::Time, "a time it set".into())))
        }
        _ => None,
    }
}

/// The stage; none for what is no change: no commit of its own, and nobody at work.
pub fn place(f: &Found) -> Option<Placed> {
    let committed = f.commits.last().copied();
    if committed.is_some() {
        if let (Some(Landing::Pushing(why)), false) = (&f.landing, matches!(f.live, Held::Yes(_))) {
            return Some(merging(why.as_deref()));
        }
        if let Some(p) = landed(&f.live, f.installing, &f.main) {
            return Some(p);
        }
        if let Some(b) = &f.bundle {
            return Some(bundled(b));
        }
    }
    // The reviews that ended with a report, and what came after the last of them.
    let ended: Vec<(&Review, u64)> = f
        .reviews
        .iter()
        .filter_map(|r| Some((r, r.ended_ms?)))
        .collect();
    let last = ended.iter().max_by_key(|(_, at)| *at).copied();
    let rounds = (!ended.is_empty()).then_some(ended.len() as u32);
    let after = |at: u64| last.is_some_and(|(_, over)| at > over);
    let found_fault = last.is_some_and(|(r, _)| r.passed == Some(false));
    let open = f
        .workers
        .iter()
        .filter(|w| w.task && !w.state.is_terminal())
        .max_by_key(|w| w.started_ms);
    let began_after = open.is_some_and(|w| after(w.started_ms));
    let fixing = found_fault || began_after || committed.is_some_and(after);

    if let Some(j) = f.running {
        let (stage, said) = match j.build {
            true => (Stage::Building, "a build"),
            false => (Stage::Testing, "a test run"),
        };
        let p = Placed::at(stage, Some(j.since_ms)).waits(Waits::Build, said);
        return Some(p.round(rounds.filter(|_| fixing)));
    }
    if let Some(r) = f
        .reviews
        .iter()
        .filter(|r| r.ended_ms.is_none())
        .max_by_key(|r| r.at_ms)
    {
        return Some(
            Placed::at(Stage::InReview, Some(r.at_ms))
                .waits(Waits::Review, r.title.clone())
                .round(Some(ended.len() as u32 + 1)),
        );
    }
    if let Some(w) = open {
        let mut p = match (fixing, last) {
            (true, Some((_, over))) => {
                Placed::at(Stage::Fixing, Some(over.max(w.started_ms))).round(rounds)
            }
            _ => Placed::at(Stage::Working, Some(w.started_ms)),
        };
        p.waits = waiting(w);
        return Some(p);
    }
    settled(f, &ended, committed?)
}

/// Nobody is at work on it: how its last task and its last review left it. `ended`: its reviews that ended, and when.
fn settled(f: &Found, ended: &[(&Review, u64)], committed: u64) -> Option<Placed> {
    let last = ended.iter().max_by_key(|(_, at)| *at).copied();
    let over = f
        .workers
        .iter()
        .filter(|w| w.task)
        .max_by_key(|w| w.ended_ms);
    let over_ms = over.and_then(|w| w.ended_ms);
    // A commit after the end is somebody else's going on with it. A reflog's clock counts whole seconds.
    let went_on = over_ms.is_some_and(|at| committed > at + 1_000);
    if let Some(w) = over.filter(|_| !went_on) {
        let left = |stage, why: &str| Some(Placed::at(stage, w.ended_ms).note(why));
        match w.state {
            ExecState::Failed => return left(Stage::Failed, "Its task failed."),
            ExecState::Cancelled => return left(Stage::Stopped, "Its task was stopped."),
            ExecState::BudgetExhausted => {
                return left(Stage::Stopped, "Its task's budget ran out.")
            }
            _ => {}
        }
    }
    if let Some(Landing::Stopped(why)) = &f.landing {
        return Some(
            Placed::at(Stage::Stopped, Some(committed.max(over_ms.unwrap_or(0))))
                .note(format!("Its landing stopped: {why}")),
        );
    }
    let since = Some(committed.max(over_ms.unwrap_or(0)));
    let ready = |p: Placed| p.waits(Waits::Landing, "somebody to land it");
    let place = match last {
        Some((r, over)) => match (r.passed, committed > over) {
            (_, true) => ready(Placed::at(Stage::Ready, since)).note(format!(
                "Changed after review {}, and not reviewed again.",
                ended.len()
            )),
            (Some(true), false) => ready(Placed::at(Stage::Ready, since.max(Some(over)))),
            (Some(false), false) => Placed::at(Stage::Fixing, Some(over))
                .round(Some(ended.len() as u32))
                .waits(Waits::Change, "somebody to fix what the review found"),
            (None, false) => Placed::at(Stage::NotKnown, Some(over)).note(format!(
                "Review {} ended, and what it found is not on record.",
                ended.len()
            )),
        },
        None if over.is_some() && !went_on => ready(Placed::at(Stage::Ready, since)),
        None => Placed::at(Stage::NotKnown, Some(committed)).note(
            "A conversation committed to it, and nothing on record says whether it is finished.",
        ),
    };
    // Main could not be asked: it may be there already.
    Some(match (&f.main, &place.note) {
        (Held::Unknown(why), None) => {
            place.note(format!("Whether it is merged is not known: {why}."))
        }
        _ => place,
    })
}
