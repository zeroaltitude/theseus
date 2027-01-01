//! A builder's finished branch, put before the owner as one card (build 307; `docs/design/handed-in.md`).
//!
//! The agents who build Theseus beside his own loop hand a branch in (`self.hand_in`): the commit, and their words of it.
//! That proves nothing. [`intake`] looks at the commit itself, by the join's own readings, and refuses what cannot go on; then
//! the owner is asked, on a card of the join's (`contribute::card`, `Ask::Handed`). His yes is for that very commit, which
//! becomes the second parent of the merge: a press with a fresh code, or a plain one where his signature is on the commit for
//! everything protected.
//! [`land`] merges it with the join's own steps: the lock, main's gate on the merge, the signature, the door, the install.
//!
//! What strangers offer goes by `join::takes`, which refuses anything guarded; nothing of theirs comes by here.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use theseus_protocol::handed::{GuardedWords, HandedView, SelfHandedResult};
use theseus_store::{kinds, NewRecord};

use super::contribute::book::Tried;
use super::contribute::ours::Installs;
use super::short;
use crate::rpc::Core;
use crate::store::Store;

pub mod asked;
pub mod intake;
mod land;
#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
mod tests_asked;
#[cfg(test)]
mod tests_his_day;

pub(super) use land::Landing;

/// What the card of a branch asks, whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offered {
    /// This hand-in, and no other: the moment it was taken in, and never the same twice.
    pub id: u64,
    pub name: String,
    pub commit: String,
    /// Who handed it in, as the daemon knows them.
    pub by: String,
    pub title: String,
    pub what: String,
    /// What the card opens with, in the builder's words; none from one who gave none (`rsi::what_why`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<crate::rsi::what_why::Lines>,
    pub guarded: Vec<GuardedWords>,
    pub tests: String,
    pub review: String,
    /// The tests it takes out or changes, as main's guard names them.
    pub changed: Vec<String>,
    /// Where the builder's report is kept.
    pub report: String,
    pub installs: Installs,
    /// His signature is on it for everything protected.
    pub signed: bool,
    /// His own request led to it (`asked`): no card was asked, and who called for it hears how it goes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by_his_request: Option<asked::Asker>,
}

/// How far a branch came.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// To be asked.
    #[default]
    Open,
    /// Its card waits: the question's id.
    Asked(String),
    /// Yes, and not merged yet.
    Agreed,
    /// Main holds it, as this merge.
    Merged(String),
    No,
    /// It was not merged, and why.
    Refused(String),
    /// Another commit by its name took its place.
    Replaced,
}

impl Step {
    fn over(&self) -> bool {
        !matches!(self, Self::Open | Self::Asked(_) | Self::Agreed)
    }
}

/// One branch that was handed in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Handed {
    pub offered: Offered,
    /// What it touches that is protected, as his card names it.
    pub protected: String,
    pub at_ms: u64,
    pub step: Step,
    /// The merge that main is about to be moved to, or was: written before the push.
    #[serde(default)]
    pub merge: Option<Tried>,
    /// It is merged, and its install is still to be handed on.
    #[serde(default)]
    pub installs: bool,
    /// What he asked for: the program that serves holds it, or he was told why not.
    #[serde(default)]
    pub live: bool,
}

/// Every branch handed in, oldest first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Book {
    pub handed: Vec<Handed>,
}

/// What a handed-in branch is called in the join's rows, before its own name.
pub const NAMED: &str = "handed/";
const BOOK: &str = "self.handed.book";
/// How many that are over are kept.
const KEPT: usize = 50;
/// One writer at a time.
static WRITES: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl Book {
    pub fn read(store: &Store) -> Result<Self> {
        Ok(store.get_meta::<Self>(BOOK)?.unwrap_or_default())
    }

    /// Change the book as it stands now, with `more` in the one frame.
    pub fn update<T>(
        store: &Store,
        mut more: Vec<NewRecord>,
        change: impl FnOnce(&mut Self) -> T,
    ) -> Result<T> {
        let _one = WRITES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut b = Self::read(store)?;
        let out = change(&mut b);
        let over = b.handed.iter().filter(|h| h.step.over() && !h.installs);
        let mut drop = over.count().saturating_sub(KEPT);
        b.handed.retain(|h| {
            let goes = drop > 0 && h.step.over() && !h.installs;
            drop -= usize::from(goes);
            !goes
        });
        more.push(NewRecord::json(kinds::META, Some(BOOK), &b)?);
        store.append(&more)?;
        Ok(out)
    }

    pub fn of(&mut self, id: u64) -> Option<&mut Handed> {
        self.handed.iter_mut().find(|h| h.offered.id == id)
    }
}

impl Core {
    /// Change what the book has of the hand-in `o`, with `more` in the frame.
    fn handed_kept(
        &self,
        o: &Offered,
        more: Vec<NewRecord>,
        change: impl FnOnce(&mut Handed),
    ) -> Result<()> {
        Book::update(&self.store, more, |b| {
            if let Some(h) = b.of(o.id) {
                change(h);
            }
        })
    }

    /// `self.handed`: what was handed in, and how each stands.
    pub fn self_handed(&self) -> Result<SelfHandedResult> {
        let book = Book::read(&self.store)?;
        let handed = (book.handed.into_iter().rev())
            .map(|h| {
                let (state, words) = match &h.step {
                    Step::Open => (
                        "waits",
                        "its card is asked once Jev has judged that it may be public".to_string(),
                    ),
                    Step::Asked(_) => ("waits", "its card waits for the owner".into()),
                    Step::Agreed => (
                        "agreed",
                        match super::refused(self) {
                            Some(why) => {
                                format!("he said yes; it is merged once this clears: {why}")
                            }
                            None => {
                                "he said yes; main's gate runs on the merge, then main moves".into()
                            }
                        },
                    ),
                    Step::Merged(m) => ("merged", format!("main holds it, as {}", short(m))),
                    Step::No => ("no", "he said no".into()),
                    Step::Refused(why) => ("refused", format!("not merged: {why}")),
                    Step::Replaced => (
                        "replaced",
                        "another commit was handed in by its name".into(),
                    ),
                };
                HandedView {
                    name: h.offered.name,
                    commit: h.offered.commit,
                    title: h.offered.title,
                    by: h.offered.by,
                    at_ms: h.at_ms,
                    state: state.into(),
                    words,
                }
            })
            .collect();
        Ok(SelfHandedResult { handed })
    }

    /// Whether a pass has something to do for a branch that was handed in.
    pub(in crate::rsi) fn handed_due(&self) -> Result<bool> {
        use super::contribute::card::Stands;
        for h in Book::read(&self.store)?.handed {
            let due = match &h.step {
                Step::Open | Step::Agreed => true,
                Step::Asked(q) => self.contribute_stands(q)? != Stands::Waiting,
                _ => h.installs,
            };
            if due {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
