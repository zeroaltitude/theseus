//! Who holds a category (issue 85, the owner's decision D1 of 2026-12-08): a reverse key beside every
//! membership, so "the sessions filed under category C, newest first" is one bounded read in key order, never a
//! scan of every session's lists.
//!
//! - **The keys.** `onto.held:<category>␁<inverted as_of ms, 20 digits>␁<session>`, one per entry of a stored
//!   list (`onto:member:<session>:<kind>`), its value the session and the time ([`Held`]). They sort newest
//!   filed first, then by session id within one millisecond, as the touch index does. The prefix is outside
//!   `onto:` on purpose: every build's ontology load reads `onto:*` and warns of a key it cannot decode, so a key
//!   there would be read (and warned of) by an older build 71,000 times at each start.
//! - **Written beside each list.** `Board::write` and `Board::stage` are the only writers of a list; each puts,
//!   in the list's own frame, the keys the new list adds and a tombstone for each key the old list held and the
//!   new one does not ([`beside`]). The old list is the store's own record, not the snapshot's (which trims), so
//!   the keys mirror the stored lists exactly; a reader keeps only a held category's keys.
//! - **The mark.** `onto.held.mark` says the keys are whole: written when a backfill ends, and again in every
//!   list's frame while they are whole, so the mark's position is never older than the newest list a build that
//!   writes the keys wrote. A list newer than the mark was written by a build that does not (a rollback, a
//!   synthetic store): the keys are not whole, and the next start backfills ([`Board::backfill_held`]).
//! - **The backfill** is restartable, idempotent and bounded: it ends the mark first, then reads the lists a page
//!   at a time and puts only the keys that are missing, then reads the keys a page at a time and ends only those
//!   no stored list holds, then writes the mark. Each page is read and written under the board's writers' lock,
//!   so a list written meanwhile is never undone; memory is one page; a kill leaves no mark, and the next start
//!   goes on from what is written.
//! - **The store format is 62.** A META key is a keyed record, and a tombstone is a record every build since
//!   format 61 reads, so the keys need no new reader; the number moved with them on the owner's word (2026-12-08)
//!   so that a build older than the keys refuses the store ("install the newer theseusd") rather than write lists
//!   without them. The way back is the install's stopped-daemon backup. The mark still covers a list written
//!   without its keys (a restored backup, a synthetic store): the next start backfills. The keys' own layout is
//!   versioned by the mark ([`VERSION`]), as the index's tables are by theirs.

use std::sync::atomic::Ordering;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use theseus_ontology::{keys, MemberList, Record};
use theseus_store::{kinds, NewRecord, Store as _};

use crate::store::Store;

/// Every reverse key starts with this.
pub const PREFIX: &str = "onto.held:";
/// The mark: the keys are whole, as of its position.
pub const MARK: &str = "onto.held.mark";
/// The keys' layout. A reader that finds a mark of another version backfills.
pub const VERSION: u32 = 1;
/// Between a key's parts.
pub const SEP: char = '\u{1}';
/// Lists, or keys, a backfill reads at a time; and the most records it writes in one frame.
const PAGE: usize = 1_000;
const FRAME: usize = 2_000;

/// A reverse key's value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Held {
    pub session: String,
    pub as_of_ms: u64,
}

/// The mark's value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    pub version: u32,
}

/// The prefix of `category`'s keys.
pub fn of_category(category: &str) -> String {
    format!("{PREFIX}{category}{SEP}")
}

/// The key of `session` holding `category` since `as_of_ms`.
pub fn key(category: &str, as_of_ms: u64, session: &str) -> String {
    format!(
        "{}{:020}{SEP}{session}",
        of_category(category),
        u64::MAX - as_of_ms
    )
}

/// The keys a stored list holds, with their values.
fn keys_of(list: &MemberList) -> Vec<(String, Held)> {
    list.members
        .iter()
        .map(|m| {
            (
                key(m.category.as_str(), m.as_of_ms, &list.session),
                Held {
                    session: list.session.clone(),
                    as_of_ms: m.as_of_ms,
                },
            )
        })
        .collect()
}

/// The list the store holds at `key`, as stored (untrimmed); none when there is none or it does not read.
fn stored_list(store: &Store, key: &str) -> Result<Option<MemberList>> {
    let Some(r) = store.inner().latest_by_key(kinds::META, key)? else {
        return Ok(None);
    };
    Ok(r.decode::<MemberList>().ok())
}

/// The records that move the keys from `old` to `new` (one session's list of one kind): a put for each key the
/// new list adds, a tombstone for each the old one held and the new one does not.
pub fn diff(old: Option<&MemberList>, new: &MemberList) -> Result<Vec<NewRecord>> {
    let before: Vec<(String, Held)> = old.map(keys_of).unwrap_or_default();
    let after = keys_of(new);
    let mut out = Vec::new();
    for (k, _) in &before {
        if !after.iter().any(|(a, _)| a == k) {
            out.push(NewRecord::delete_meta(k));
        }
    }
    for (k, v) in &after {
        if !before.iter().any(|(b, _)| b == k) {
            out.push(NewRecord::json(kinds::META, Some(k), v)?);
        }
    }
    Ok(out)
}

/// What a frame that writes `records` writes beside them: the keys each list moves (against the store's list,
/// or the one an earlier record of the same frame put), and the mark when the keys are whole (`whole`).
pub fn beside(store: &Store, records: &[Record], whole: bool) -> Result<Vec<NewRecord>> {
    let mut out = Vec::new();
    let mut put: Vec<MemberList> = Vec::new();
    for r in records {
        let Record::Members(l) = r else { continue };
        let key = keys::members(&l.session, &l.kind);
        let old = match put
            .iter()
            .rposition(|p| p.session == l.session && p.kind == l.kind)
        {
            Some(i) => Some(put[i].clone()),
            None => stored_list(store, &key)?,
        };
        out.extend(diff(old.as_ref(), l)?);
        put.push(l.clone());
    }
    if whole && !put.is_empty() {
        out.push(NewRecord::json(
            kinds::META,
            Some(MARK),
            &Mark { version: VERSION },
        )?);
    }
    Ok(out)
}

/// Whether the keys are whole: a mark of this version, no older than `newest_list` (the newest stored list's
/// position; 0 when there is none, and then there is nothing to project).
pub fn whole(store: &Store, newest_list: u64) -> Result<bool> {
    if newest_list == 0 {
        return Ok(true);
    }
    let Some(r) = store.inner().latest_by_key(kinds::META, MARK)? else {
        return Ok(false);
    };
    let ok = r.decode::<Mark>().is_ok_and(|m| m.version == VERSION);
    Ok(ok && r.position >= newest_list)
}

/// Up to `n` holders of `category`, newest filed first, strictly after `after` (`(as_of_ms, session)`; an empty
/// session stands before every holder of its millisecond).
pub fn page(
    store: &Store,
    category: &str,
    after: Option<(u64, &str)>,
    n: usize,
) -> Result<Vec<Held>> {
    let prefix = of_category(category);
    let recs = match after {
        None => store.inner().first_with_prefix(kinds::META, &prefix, n)?,
        Some((at, s)) => {
            let from = format!("{}\u{0}", key(category, at, s));
            let from = match s.is_empty() {
                // Before every holder of `at`: its time, then nothing.
                true => format!("{prefix}{:020}{SEP}", u64::MAX - at),
                false => from,
            };
            store
                .inner()
                .first_with_prefix_from(kinds::META, &prefix, &from, n)?
        }
    };
    #[cfg(test)]
    HELD_READ.with(|c| c.set(c.get() + recs.len()));
    Ok(recs
        .iter()
        .filter_map(|r| r.decode::<Held>().ok())
        .collect())
}

#[cfg(test)]
thread_local! {
    /// Reverse keys this thread read: a page's cost, as a test counts it.
    pub(crate) static HELD_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What a backfill did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Backfilled {
    /// Stored lists read, keys put, keys ended, and how long it took.
    pub lists: u64,
    pub put: u64,
    pub ended: u64,
    pub ms: u64,
}

/// A backfill under way: where it is, and what it did so far ([`super::Board::backfill_step`]).
#[derive(Debug)]
pub struct Backfill {
    phase: Phase,
    /// The key the next page starts at.
    from: String,
    pub done: Backfilled,
    started: std::time::Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Lists,
    Keys,
    Done,
}

impl super::Board {
    /// Whether the keys are whole now, as the snapshot's load and every backfill left them.
    pub fn held_whole(&self) -> bool {
        self.held_whole.load(Ordering::Acquire)
    }

    /// Make the keys whole when they are not, in one call: [`Backfilled`] when it ran, none when they were.
    pub fn backfill_held(&self, store: &Store) -> Result<Option<Backfilled>> {
        let Some(mut b) = self.backfill_start(store)? else {
            return Ok(None);
        };
        while self.backfill_step(store, &mut b)? {}
        Ok(Some(b.done))
    }

    /// Begin a backfill when the keys are not whole (none when they are): the snapshot is built first (its load
    /// finds the newest list), and the mark ends, so a backfill cut short leaves none.
    pub fn backfill_start(&self, store: &Store) -> Result<Option<Backfill>> {
        self.snapshot(store)?;
        if self.held_whole() {
            return Ok(None);
        }
        let _w = theseus_store::blocking(|| self.writes.lock().unwrap());
        if store.inner().latest_by_key(kinds::META, MARK)?.is_some() {
            store.append(&[NewRecord::delete_meta(MARK)])?;
        }
        Ok(Some(Backfill {
            phase: Phase::Lists,
            from: keys::MEMBERS.to_string(),
            done: Backfilled::default(),
            started: std::time::Instant::now(),
        }))
    }

    /// One page of a backfill, under the writers' lock: the stored lists' missing keys put, then the keys no
    /// stored list holds ended, then the mark. Whether there is more to do.
    pub fn backfill_step(&self, store: &Store, b: &mut Backfill) -> Result<bool> {
        let _w = theseus_store::blocking(|| self.writes.lock().unwrap());
        let prefix = match b.phase {
            Phase::Lists => keys::MEMBERS,
            Phase::Keys => PREFIX,
            Phase::Done => return Ok(false),
        };
        let recs = store
            .inner()
            .first_with_prefix_from(kinds::META, prefix, &b.from, PAGE)?;
        let mut frame = Vec::new();
        for r in &recs {
            match b.phase {
                Phase::Lists => {
                    let Ok(l) = r.decode::<MemberList>() else {
                        continue;
                    };
                    b.done.lists += 1;
                    for (k, v) in keys_of(&l) {
                        if store.inner().latest_by_key(kinds::META, &k)?.is_none() {
                            frame.push(NewRecord::json(kinds::META, Some(&k), &v)?);
                        }
                    }
                }
                _ => {
                    let Some(k) = r.key.as_deref() else { continue };
                    if !still_held(store, k)? {
                        frame.push(NewRecord::delete_meta(k));
                    }
                }
            }
        }
        for chunk in frame.chunks(FRAME) {
            store.append(chunk)?;
            match b.phase {
                Phase::Lists => b.done.put += chunk.len() as u64,
                _ => b.done.ended += chunk.len() as u64,
            }
        }
        match (recs.len() == PAGE, recs.last().and_then(|r| r.key.clone())) {
            (true, Some(k)) => b.from = format!("{k}\u{0}"),
            _ if b.phase == Phase::Lists => {
                b.phase = Phase::Keys;
                b.from = PREFIX.to_string();
            }
            _ => {
                // Whole: the mark, and every list's frame writes it from now on.
                store.append(&[NewRecord::json(
                    kinds::META,
                    Some(MARK),
                    &Mark { version: VERSION },
                )?])?;
                self.held_whole.store(true, Ordering::Release);
                b.phase = Phase::Done;
                b.done.ms = b.started.elapsed().as_millis() as u64;
                return Ok(false);
            }
        }
        Ok(true)
    }
}

/// Whether a stored list holds the entry reverse key `k` names: the session's list of the category's kind holds
/// the category at that time.
fn still_held(store: &Store, k: &str) -> Result<bool> {
    let Some(rest) = k.strip_prefix(PREFIX) else {
        return Ok(false);
    };
    let mut parts = rest.splitn(3, SEP);
    let (Some(category), Some(inv), Some(session)) = (parts.next(), parts.next(), parts.next())
    else {
        return Ok(false);
    };
    let Ok(inv) = inv.parse::<u64>() else {
        return Ok(false);
    };
    let at = u64::MAX - inv;
    let Some(kind) = category.split_once(':').map(|(k, _)| k) else {
        return Ok(false);
    };
    let Some(l) = stored_list(store, &keys::members(session, kind))? else {
        return Ok(false);
    };
    Ok(l.members
        .iter()
        .any(|m| m.category.as_str() == category && m.as_of_ms == at))
}

#[cfg(test)]
#[path = "tests_held.rs"]
mod tests;
