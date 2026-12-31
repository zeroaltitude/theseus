//! What became of each change (issues 160 and 172): one record in the store's META, written as each step ends, so a
//! restart between two steps goes on with the next one.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use theseus_store::{kinds, NewRecord};

use super::card::Ask;
use crate::store::Store;

/// The META record.
const BOOK: &str = "self.contribute.book";
/// The META key prefix of a question's answer, written in the answer's own frame.
const ANSWER: &str = "self.contribute.answer.";
/// The META record of the person's standing yes ([`Always`]).
const ALWAYS: &str = "self.contribute.always";
/// The same, for the answers on the pull requests.
const ALWAYS_ANSWERS: &str = "self.contribute.always.answers";

/// One of a change's two questions: send it, use it here.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// Not come to yet.
    #[default]
    Open,
    /// Its card waits: the question's id.
    Asked(String),
    /// Yes, and not done yet (a card's, or the standing yes).
    Agreed,
    /// Built, and handed to what installs it (its unit, the helper or its card): waiting for it to run.
    Handed,
    /// Done.
    Done,
    /// The person said no.
    No,
    /// It ended without being done, and why.
    Stopped(String),
}

impl Step {
    pub fn settled(&self) -> bool {
        matches!(self, Self::Done | Self::No | Self::Stopped(_))
    }
}

/// A pull request that was opened, and how it stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Opened {
    pub root: String,
    pub number: u64,
    pub url: String,
    pub state: PullState,
    /// Which closing `state` is of.
    #[serde(default)]
    pub closed: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PullState {
    Open,
    /// Merged, as this commit of the root's.
    Accepted(String),
    Declined,
}

/// One closing of a pull request, by Theseus.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shut {
    pub url: String,
    pub closed: String,
}

/// One change, by its branch and head.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub branch: String,
    pub head: String,
    pub item: String,
    pub title: String,
    pub at_ms: u64,
    pub send: Step,
    /// What was agreed to be sent, whole: the account, the places, the steps, the commit and the text. A try after a
    /// cut one does exactly this or asks again.
    pub agreed: Option<Ask>,
    pub pull: Option<Opened>,
    pub here: Step,
    /// The commit of the last build made here with it.
    pub built: Option<String>,
    /// A commit with it that this Theseus has run.
    pub used: Option<String>,
    /// How often its build was handed on and nothing came of it.
    #[serde(default)]
    pub tries: u32,
    /// The card that asks whether to go on using it, once it was declined.
    pub kept: Option<String>,
    /// Why it waits, as it was last written.
    pub waits: Option<String>,
    /// It is not to be in a build any more: the root holds it, or the person let it go.
    pub out: bool,
    /// Its end is in the ledger (`self.contributed`, `done`).
    pub ended: bool,
    /// The merge of it that main is about to be moved to, or was: written before the push, so that a stop after it is
    /// found for what it is (`ours`).
    #[serde(default)]
    pub merge: Option<Tried>,
    /// It takes a merge back: whose word that was (`rsi::revert`).
    #[serde(default)]
    pub undo: Option<crate::rsi::revert::Cause>,
    /// The closing of its pull request that his retry was about: that one is opened again, and no later one.
    #[serde(default)]
    pub again: Option<String>,
    /// The closings of its pull requests that were Theseus's own act, each by the address and the time GitHub gave it. Written
    /// only where Theseus closes one: how a pull request is found to stand (`pull`) says nothing of who closed it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shut: Vec<Shut>,
    /// Nothing of it is left on GitHub but its pull request: that was told how it ended, and its branch is gone.
    #[serde(default)]
    pub gone: bool,
    /// What was said on its pull request, as far as it was read (`talk`).
    #[serde(default)]
    pub talk: Talk,
}

/// What the root's people said on a pull request, and what became of it. It goes along to the change that takes the pull
/// request over.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Talk {
    /// What was read and is done with (`github::Word::key`).
    pub read: Vec<String>,
    /// Theseus's own comments.
    pub own: Vec<u64>,
    /// The answer that is on its way, and the question that asks for it. It is about words that are not in `read` yet.
    pub answer: Option<(Step, Ask)>,
    /// What was asked of the change, and when, while its item is with its builder for it.
    pub asked: Option<(String, u64)>,
    /// How often it went back so.
    pub back: u32,
    /// A working copy is being made for that: one that is there after a stop is ours to take away.
    #[serde(default)]
    pub making: bool,
    /// What was said on a change of our own that keeps its merge until he says that it goes on.
    #[serde(default)]
    pub hold: Option<String>,
}

impl Talk {
    /// Nothing more becomes of the version that is up until this is settled.
    pub fn waits(&self) -> bool {
        self.answer.is_some() || self.asked.is_some() || self.hold.is_some()
    }
}

/// A merge made, gated and signed, as its row will say it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tried {
    pub commit: String,
    pub gate: String,
    pub numbers: serde_json::Value,
}

impl Change {
    /// Part of what this Theseus runs, or is about to: it ran, or its build was made and handed on.
    pub fn in_line(&self) -> bool {
        let handed = self.here == Step::Done && self.built.is_some();
        !self.out && (self.used.is_some() || handed)
    }

    /// `ask` is agreed to and goes up now. Another commit than the one before is another branch and pull request, and what
    /// was known of those is not this one's.
    pub fn agree(&mut self, ask: Ask) {
        let is = |a: &Ask| match a {
            Ask::Send {
                sending,
                root,
                fork,
                ..
            } => Some((sending.commit.clone(), root.clone(), fork.clone())),
            _ => None,
        };
        // Closed, and that is written: only his own retry comes back to it, and then it is opened again, however often
        // that is cut off.
        let closed = self
            .pull
            .as_ref()
            .filter(|p| p.state == PullState::Declined);
        if let Some(p) = closed.filter(|p| self.gone && !p.closed.is_empty()) {
            self.again = Some(p.closed.clone());
        }
        if self.agreed.as_ref().and_then(is) != is(&ask) {
            self.pull = None;
            self.merge = None;
            self.again = None;
        }
        self.agreed = Some(ask);
        self.send = Step::Agreed;
        self.gone = false;
    }

    /// It is there: its branch, and the pull request `p` where there is one.
    pub fn is_up(&mut self, p: Option<Opened>) {
        self.pull = p;
        self.send = Step::Done;
        self.waits = None;
        self.again = None;
    }

    /// The commit GitHub merged its pull request as, by a hand's press.
    pub fn by_hand(&self) -> Option<String> {
        match self.pull.as_ref().map(|p| &p.state) {
            Some(PullState::Accepted(m)) => Some(m.clone()),
            _ => None,
        }
    }

    /// A contributor's change that was to be proposed, whose pull request the key could not open: the person does.
    pub fn opened_by_hand(&self) -> bool {
        let proposes = matches!(
            &self.agreed,
            Some(Ask::Send {
                propose: true,
                joins: None,
                ..
            })
        );
        proposes && self.send == Step::Done && self.pull.is_none() && !self.gone
    }

    /// Theseus merges it itself.
    pub fn joins(&self) -> bool {
        matches!(&self.agreed, Some(Ask::Send { joins: Some(_), .. }))
    }

    /// What was sent of it.
    pub fn sent(&self) -> Option<&super::sending::Sending> {
        match &self.agreed {
            Some(Ask::Send { sending, .. }) => Some(sending),
            _ => None,
        }
    }

    /// Its pull request, while that is open.
    pub fn open_pull(&self) -> Option<&Opened> {
        (self.pull.as_ref()).filter(|p| p.state == PullState::Open && !self.gone)
    }

    /// Something that was said on its pull request, while that is open, comes before whatever else becomes of it.
    pub fn talks(&self) -> bool {
        self.open_pull().is_some() && self.talk.waits()
    }

    /// The commit that is his to press for: the one sent, where its card named protected things.
    pub fn pressed(&self) -> Option<&str> {
        match &self.agreed {
            Some(Ask::Send {
                sending,
                joins: Some(j),
                ..
            }) if !j.protected.trim().is_empty() => Some(&sending.commit),
            _ => None,
        }
    }

    /// The commit a person names it by: the build that brought it in, which is its own alone.
    pub fn commit(&self) -> Option<&str> {
        self.built.as_deref().or(self.used.as_deref())
    }
}

/// Every change, oldest first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Book {
    pub changes: Vec<Change>,
    /// The faults offered to the root, where nothing is built here (`report`).
    #[serde(default)]
    pub reports: Vec<super::report::Reported>,
    /// When GitHub was last asked about the open pull requests.
    pub asked_ms: u64,
}

/// One writer of the book at a time: each reads it, changes what is its own, and writes it.
static WRITES: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl Book {
    pub fn read(store: &Store) -> Result<Self> {
        Ok(store.get_meta::<Self>(BOOK)?.unwrap_or_default())
    }

    /// Change the book as it stands now.
    pub fn update<T>(store: &Store, change: impl FnOnce(&mut Self) -> T) -> Result<T> {
        Self::update_with(store, vec![], change)
    }

    /// The same, with `more` in the one frame.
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

    pub fn find(&self, branch: &str, head: &str) -> Option<&Change> {
        self.changes
            .iter()
            .find(|c| c.branch == branch && c.head == head)
    }

    /// The change of `head`, to write one thing of it.
    pub fn of(&mut self, head: &str) -> Option<&mut Change> {
        self.changes.iter_mut().find(|c| c.head == head)
    }

    /// The change of `item` whose pull request its next version, `head`, goes on: the one it was asked for there, whatever became
    /// of that since (a closed one takes nothing more, and no other is opened for it), or a contributor's that is open.
    /// One that is open comes first. Any other of a root of one's own is replaced (`offer::REPLACED`).
    pub fn goes_on(&self, item: &str, head: &str) -> Option<&Change> {
        let is = |c: &&Change| {
            let on = c.talk.asked.is_some()
                || (c.open_pull().is_some() && (!c.joins() || c.talk.waits()));
            c.item == item && c.head != head && c.undo.is_none() && on
        };
        let all = self.changes.iter().filter(|_| !item.is_empty());
        all.filter(is).min_by_key(|c| c.open_pull().is_none())
    }

    /// `head` has the place of every version of the same item before it.
    pub fn replaces(&mut self, head: &str) {
        let is = |c: &Change| c.head == head && !c.item.is_empty();
        let Some(at) = self.changes.iter().position(is) else {
            return;
        };
        let (before, from) = self.changes.split_at_mut(at);
        for c in before.iter_mut().filter(|c| c.item == from[0].item) {
            c.out = true;
        }
    }

    /// Write what a pass knows of `c`. What others write meanwhile (that it ran, that it was let go) is theirs and stays.
    pub fn pass(&mut self, c: &Change) {
        self.passed(c);
        // It is on the pull request of the version before it: that one has it no more, and what was said there goes along.
        let Some(number) = c
            .open_pull()
            .map(|p| p.number)
            .filter(|_| c.sent().is_some_and(|s| s.after.is_some()))
        else {
            return;
        };
        let has =
            |o: &&mut Change| o.head != c.head && o.open_pull().is_some_and(|p| p.number == number);
        let Some(old) = self.changes.iter_mut().find(has) else {
            return;
        };
        old.pull = None;
        old.gone = true;
        let mut talk = std::mem::take(&mut old.talk);
        (talk.asked, talk.answer, talk.hold) = (None, None, None);
        if let Some(new) = self.of(&c.head) {
            new.talk = talk;
        }
    }

    fn passed(&mut self, c: &Change) {
        let same = |o: &&mut Change| o.branch == c.branch && o.head == c.head;
        let Some(o) = self.changes.iter_mut().find(same) else {
            self.changes.push(c.clone());
            return;
        };
        let theirs = o.clone();
        *o = c.clone();
        o.used = theirs.used;
        o.kept = theirs.kept;
        o.out = theirs.out;
        o.talk = theirs.talk;
        if o.used.is_some() {
            o.here = Step::Done;
        }
    }

    /// A contributor's pull requests that are open; those of a root of its own are the join's.
    pub fn open_pulls(&self) -> usize {
        let theirs = |c: &&Change| !c.joins() && c.open_pull().is_some();
        self.changes.iter().filter(theirs).count()
    }
}

/// The person's answer to a question, as its frame wrote it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Said {
    Yes,
    No,
}

pub fn answer(store: &Store, question: &str) -> Result<Option<Said>> {
    store.get_meta::<Said>(&format!("{ANSWER}{question}"))
}

pub fn answer_row(question: &str, said: Said) -> Result<NewRecord> {
    NewRecord::json(kinds::META, Some(&format!("{ANSWER}{question}")), &said)
}

/// The standing yes a card's third button gave: for one root and one fork, and the steps that card named.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Always {
    /// Its id, which `theseus grants end` takes; empty once it was ended.
    pub id: String,
    /// The GitHub account the card named.
    pub login: String,
    pub root: String,
    pub fork: String,
    pub propose: bool,
    /// It is for the answers on the pull requests, and for nothing else: a record of its own.
    #[serde(default)]
    pub answers: bool,
}

impl Always {
    /// The one for sending changes.
    pub fn read(store: &Store) -> Result<Option<Self>> {
        Ok(Self::all(store)?.into_iter().find(|a| !a.answers))
    }

    /// Both: for sending changes, and for answering.
    pub fn all(store: &Store) -> Result<Vec<Self>> {
        let mut all = vec![];
        for key in [ALWAYS, ALWAYS_ANSWERS] {
            all.extend(store.get_meta::<Self>(key)?.filter(|a| !a.id.is_empty()));
        }
        Ok(all)
    }

    pub fn row(&self) -> Result<NewRecord> {
        let key = if self.answers { ALWAYS_ANSWERS } else { ALWAYS };
        NewRecord::json(kinds::META, Some(key), self)
    }

    /// Whether it covers an answer on a pull request to `root`, as `login`.
    pub fn answers_on(&self, login: &str, root: &str) -> bool {
        self.answers
            && self.login.eq_ignore_ascii_case(login)
            && self.root.eq_ignore_ascii_case(root)
    }

    /// Whether it covers sending as `login` from `fork` to `root`, with a pull request when `propose`.
    pub fn covers(&self, login: &str, root: &str, fork: &str, propose: bool) -> bool {
        self.login.eq_ignore_ascii_case(login)
            && self.root.eq_ignore_ascii_case(root)
            && self.fork.eq_ignore_ascii_case(fork)
            && (self.propose || !propose)
    }

    pub fn words(&self) -> String {
        if self.answers {
            return format!(
                "answer on your pull requests to {}, with no card",
                self.root
            );
        }
        match self.propose {
            true => format!(
                "send every accepted fix of Theseus to {} and propose it to {}, with no card",
                self.fork, self.root
            ),
            false => format!(
                "send every accepted fix of Theseus to {}, with no card",
                self.fork
            ),
        }
    }
}
