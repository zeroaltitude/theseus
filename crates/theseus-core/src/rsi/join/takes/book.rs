//! What was offered to the project and how far each is (issue 180): one record in the store's META, written before and after
//! each step, so that a stop between two goes on with the next one.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use theseus_store::{kinds, NewRecord};

use super::look::Facts;
use super::reader::Made;
use crate::store::Store;

/// The META record.
const BOOK: &str = "self.takes.book";

/// What somebody offered.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Pull,
    /// A report of a fault, with no fix.
    Report,
}

impl Kind {
    pub fn words(self) -> &'static str {
        match self {
            Self::Pull => "pull request",
            Self::Report => "report",
        }
    }

    pub fn pull(self) -> bool {
        self == Self::Pull
    }
}

/// How far a take is (`land`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Taking {
    /// The merge of it with main that its public gate runs on, and what that must be when it is signed.
    pub merge: Option<Merge>,
    /// How often one was made.
    pub tries: u32,
    /// The signed one, written before main is asked to move to it.
    pub signed: Option<String>,
}

/// A merge made for the public gate.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Merge {
    pub commit: String,
    pub tree: String,
    pub base: String,
    pub branch: String,
    /// When its branch was up at the root; none before, and then it is put up again.
    pub up_ms: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// To be read, or read and not yet put before him.
    #[default]
    Open,
    /// Its card waits: the question's id.
    Asked(String),
    /// He said yes to these words; with `close`, it is closed after them. `since` is when it was last touched before the first try,
    /// by GitHub's time: words of a try whose answer was lost are looked for from there on. Empty before one.
    Say {
        text: String,
        close: bool,
        since: String,
    },
    /// These words are there since `at`, and it is still to be closed. `tried` once GitHub was asked to: open after that, it may have been
    /// opened again, and the yes was for one close.
    Close {
        text: String,
        at: String,
        tried: bool,
    },
    /// He said yes to taking the pull request.
    Take(Taking),
    /// He said yes to taking the report into the backlog, as these words, on the question `asked`.
    File { says: String, asked: String },
    /// Not before then, unless it changes.
    Later(u64),
    /// Something was said there in his name `at` that time of GitHub's: it comes back once somebody else writes under it after that, or,
    /// where it was `closed`, once it is open again.
    Rests { at: String, closed: bool },
    /// It is on main, or in the backlog, as this.
    Done(String),
}

/// One offer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Theirs {
    pub kind: Kind,
    pub number: u64,
    pub url: String,
    pub title: String,
    pub by: String,
    /// The writer has nothing in the project yet.
    pub first: bool,
    /// The commit a pull request offers.
    pub head: String,
    /// All that is decided on, as one digest (`look::digest`): another once anything of it changed.
    pub seen: String,
    pub seen_ms: u64,
    pub touched: String,
    /// How its public checks stand, and what else code can say of it.
    pub facts: Option<Facts>,
    /// What a reader made of it as it was `seen`.
    pub made: Option<Made>,
    /// A reader was asked and came to no account of it.
    pub unread: bool,
    /// The day it was last read: once a day is enough for one.
    pub read_day: String,
    /// Why a take of this version came to nothing, and whether another try could come to something.
    pub refused: Option<(String, bool)>,
    /// When its public checks were last asked about.
    pub polled_ms: u64,
    /// The number of the card that is being asked about it (`Book::rounds`), written before it is asked and until it is answered.
    pub round: Option<u64>,
    /// The account that his last answer was given for.
    pub speaks: String,
    pub step: Step,
}

impl Theirs {
    pub fn is(&self, (kind, number): (Kind, u64)) -> bool {
        (self.kind, self.number) == (kind, number)
    }

    pub fn key(&self) -> (Kind, u64) {
        (self.kind, self.number)
    }

    /// Read, looked at, and to be put before him.
    pub fn ready(&self, now_ms: u64) -> bool {
        let open = match self.step {
            Step::Open => true,
            Step::Later(until) => until <= now_ms,
            _ => false,
        };
        open && self.made.is_some() && self.facts.is_some()
    }

    /// It waits for its reader or for him, and nothing he pressed is under way.
    pub fn waits(&self) -> bool {
        matches!(self.step, Step::Open | Step::Asked(_) | Step::Later(_))
    }

    /// He pressed something, and it is not carried out yet.
    pub fn under_way(&self) -> bool {
        use Step::{Close, File, Say, Take};
        matches!(self.step, Say { .. } | Close { .. } | Take(_) | File { .. })
    }

    /// The merge that is up, or to go up, for its gate.
    fn merge(&self) -> Option<&Merge> {
        match &self.step {
            Step::Take(t) => t.merge.as_ref(),
            _ => None,
        }
    }

    /// Its question is over: it goes on with `step`.
    pub fn goes_on(&mut self, step: Step) {
        (self.step, self.round) = (step, None);
    }
}

/// Every offer that is open, oldest first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Book {
    /// The root it is of, and the account that asked there last.
    pub root: String,
    pub login: String,
    /// This install could not speak for the project when that was last looked at: nothing is asked, and no answer is carried out.
    pub shut: bool,
    pub theirs: Vec<Theirs>,
    /// How many cards were asked, ever: no two have one number.
    pub rounds: u64,
    /// Merges whose branch is still to be taken away.
    pub over: Vec<Merge>,
    /// When GitHub was last asked.
    pub looked_ms: u64,
    /// The day the counts are of, and whose offers were read on it.
    pub day: String,
    pub reads: Vec<String>,
    /// The day of the last list, and what stood on it.
    pub listed_day: String,
    pub listed: Vec<(Kind, u64)>,
}

/// One writer of the book at a time.
static WRITES: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl Book {
    pub fn read(store: &Store) -> Result<Self> {
        Ok(store.get_meta::<Self>(BOOK)?.unwrap_or_default())
    }

    pub fn update<T>(store: &Store, change: impl FnOnce(&mut Self) -> T) -> Result<T> {
        Self::update_with(store, vec![], change)
    }

    /// Change the book as it stands now, with `more` in the one frame.
    pub fn update_with<T>(
        store: &Store,
        mut more: Vec<NewRecord>,
        change: impl FnOnce(&mut Self) -> T,
    ) -> Result<T> {
        let _one = WRITES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut b = Self::read(store)?;
        let out = change(&mut b);
        more.push(NewRecord::json(kinds::META, Some(BOOK), &b)?);
        store.append(&more)?;
        Ok(out)
    }

    pub fn of(&mut self, key: (Kind, u64)) -> Option<&mut Theirs> {
        self.theirs.iter_mut().find(|t| t.is(key))
    }

    /// Change the offer `key`. The branch of a merge that it lets go of is to be taken away: written with it, whatever let go of it.
    pub fn change(&mut self, key: (Kind, u64), change: impl FnOnce(&mut Theirs)) {
        let Some(t) = self.of(key) else { return };
        let had = t.merge().cloned();
        change(t);
        let has = t.merge().map(|m| m.commit.clone());
        self.over
            .extend(had.filter(|m| Some(&m.commit) != has.as_ref()));
    }

    /// The counts are of `day`.
    pub fn on(&mut self, day: &str) {
        if self.day != day {
            self.day = day.to_string();
            self.reads.clear();
        }
    }
}
