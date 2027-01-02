//! Every landing and how far it is, in one record of the store's: written as each step ends, and before one that cannot be done twice.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use theseus_store::{kinds, NewRecord};

use super::gate::Green;
use super::tool::STEERED;
use crate::store::Store;

const KEY: &str = "landing.book";
/// How many that are over are kept.
const KEPT: usize = 50;
/// One writer at a time.
static WRITES: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// One finished piece of work on its way from a commit to the running program.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Landing {
    /// The call that asked for it, whose wake brings its caller the word of how it ended.
    pub call: String,
    pub session: String,
    pub execution: String,
    /// What it changes, in one line. It is public.
    pub title: String,
    /// Which review it had, or why it needed none: the caller's words.
    pub review: String,
    pub commit: String,
    pub at_ms: u64,
    pub step: Step,
    /// The merge that main is about to be moved to, or was: written before the push.
    pub merge: Option<String>,
    /// When main took it.
    pub merged_ms: u64,
    /// When it was over, however it ended.
    pub ended_ms: u64,
    /// What main's gate said of that merge.
    pub green: Option<Green>,
    /// Why it stands still, where it does.
    pub waits: Option<String>,
    /// Since when it cannot even be looked at.
    pub failing_ms: Option<u64>,
    /// The guarded files it changes: the owner hears them with its end.
    pub guarded: Vec<String>,
    /// The commit whose every line Jev found fit to be public, or that the owner said yes to in spite of a finding.
    pub cleared: Option<String>,
    /// Where nobody could say whether it may be public: the owner hears them with its end.
    pub unsure: Vec<String>,
    /// Whoever called in his DM was told that it gets no turn once this is live.
    pub quiet: bool,
    /// When the daemon itself put the question to him that this one is ([`Landing::asks`]), with its guarded files by name.
    pub asked_ms: u64,
    /// The post that question is, which the next one about the same work takes the place of.
    pub question: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// To be merged.
    #[default]
    Waits,
    /// Main holds it, and the program that runs does not yet.
    Merged,
    /// The program that runs holds it.
    Live,
    /// Main holds it, it does not run, and why.
    NotLive(String),
    /// It was not merged, and why.
    Stopped(String),
}

impl Landing {
    /// Something of it is still to do.
    pub fn goes_on(&self) -> bool {
        matches!(self.step, Step::Waits | Step::Merged)
    }

    /// What stopped it is his to let go: it is a question to him.
    pub fn asks(&self) -> bool {
        matches!(&self.step, Step::Stopped(w) if w == STEERED || w.starts_with(GUARDED))
    }
}

/// How the reason begins of every stop for guarded files.
pub(super) const GUARDED: &str = "it changes guarded files";
/// How long a question stays in the book.
const ASKED_KEPT_MS: u64 = 90 * 86_400_000;

/// Oldest first.
pub fn read(store: &Store) -> Result<Vec<Landing>> {
    Ok(store.get_meta(KEY)?.unwrap_or_default())
}

/// Change the book as it stands now, in one frame with the records that `change` gives.
fn write(
    store: &Store,
    change: impl FnOnce(&mut Vec<Landing>) -> Result<Vec<NewRecord>>,
) -> Result<()> {
    let _one = (WRITES.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut all = read(store)?;
    let mut records = change(&mut all)?;
    // A question is kept longer: pushed out, his yes to it would be one to anything.
    let old = theseus_protocol::now_unix_ms().saturating_sub(ASKED_KEPT_MS);
    let stays = |l: &Landing| l.goes_on() || l.asks() && l.ended_ms > old;
    let mut drop = (all.iter().filter(|l| !stays(l)).count()).saturating_sub(KEPT);
    all.retain(|l| {
        let goes = drop > 0 && !stays(l);
        drop -= usize::from(goes);
        !goes
    });
    records.push(NewRecord::json(kinds::META, Some(KEY), &all)?);
    store.append(&records)?;
    Ok(())
}

/// Whether the wake `short`, by the end of its id, brings the word of a landing: what it says is for whoever called, and no
/// place shows it above the answer.
pub fn woke(store: &Store, short: &str) -> bool {
    let of = |l: &Landing| theseus_kernel::wake_id(&l.call).ends_with(short);
    read(store).is_ok_and(|all| all.iter().any(of))
}

/// Put `l` into the book.
pub fn add(store: &Store, l: Landing) -> Result<()> {
    write(store, |all| {
        all.push(l);
        Ok(vec![])
    })
}

/// Change what the book has of the landing that `call` asked for.
pub fn of(store: &Store, call: &str, change: impl FnOnce(&mut Landing)) -> Result<()> {
    with(store, call, |l| {
        change(l);
        Ok(vec![])
    })
}

/// The same, in one frame with the records that `change` gives.
pub fn with(
    store: &Store,
    call: &str,
    change: impl FnOnce(&mut Landing) -> Result<Vec<NewRecord>>,
) -> Result<()> {
    write(store, |all| match all.iter_mut().find(|l| l.call == call) {
        Some(l) => change(l),
        None => Ok(vec![]),
    })
}
