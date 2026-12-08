//! The pipeline's side of setting aside a directory the loop did not open (issue 89; what proves a directory a
//! stray, and what the move does, is [`crate::rsi::stray`]'s doc):
//! - each tick, after the moves, sets aside every stray old enough and unused: one `self.pipeline.cleared` row each
//!   (`reason = set_aside`) with its name, age and size, and the command that puts it back;
//! - an item's end-of-build cleanup also sets aside the directories that carry its id (`orig-<slug>`), at once;
//! - the morning notice tells what was done ("Set aside"), what is left standing and why ("Left alone"), and, for a
//!   directory the loop could not move or a process uses, what the owner can run ("Waits for you").

use anyhow::Result;
use serde_json::json;

use super::queues::{Entry, Queues};
use super::{Cleared, Moved, Transition, Write};
use crate::rpc::Core;
use crate::rsi::stray::{self, Done, Item, Left, Stray};
use crate::rsi::tree::Place;

/// The reason a `self.pipeline.cleared` row carries when it set something aside.
pub const REASON: &str = "set_aside";

/// Every item the queues name, with whether its build is running (building: its session works now).
pub(crate) fn items_of(q: &Queues) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    let queues = [
        (&q.ready, false),
        (&q.building, true),
        // A green branch's builder is done: its tree is closed, and review and join never run in a stray.
        (&q.reviewing, false),
        (&q.joining, false),
        (&q.held, false),
        (&q.parking, false),
        (&q.ended, false),
        (&q.dropped, false),
        (&q.joined, false),
        (&q.closed, false),
        (&q.stale, false),
    ];
    for (es, building) in queues {
        for e in es {
            match out.iter_mut().find(|i| i.id == e.item) {
                Some(i) => i.building |= building,
                None => out.push(Item::of(&e.item, building)),
            }
        }
    }
    out
}

/// The row of one directory set aside.
pub(crate) fn row(d: &Done, why: String) -> Moved {
    let m = Moved::new(
        d.carries.as_deref().unwrap_or(""),
        format!(
            "the directory {} was set aside (the loop did not open it)",
            d.name
        ),
    )
    .with("reason", REASON)
    .with("tree", d.name.as_str())
    .with("trees", vec![d.from.display().to_string()])
    .with("from", d.from.display().to_string())
    .with("to", d.to.display().to_string())
    .with("age_ms", d.age_ms)
    .with("bytes", d.bytes)
    .with("files", d.files)
    .why(why)
    .undo(d.undo());
    m.numbers(json!({"trees": 0, "age_ms": d.age_ms, "bytes": d.bytes, "files": d.files}))
}

fn said(w: &mut Write, d: &Done, why: String, now_ms: u64) -> Result<()> {
    let key = format!("aside:{}:{now_ms}", d.name);
    w.say(key, Transition::Cleared(Cleared(row(d, why))))
}

impl Core {
    /// The tick's pass: set aside every stray that is old enough and unused (nothing without the trees' lock).
    pub(super) async fn pipeline_strays(
        &self,
        place: &Place,
        q: &Queues,
        w: &mut Write,
        now_ms: u64,
    ) -> Result<()> {
        let items = items_of(q);
        let report = theseus_store::blocking(|| stray::set_aside_old(place, &items, now_ms));
        for d in &report.moved {
            let why = format!(
                "no mark of the loop's, no worktree of its repo and no item's tree; {} old, \
                 untouched and unused, so it held no build and was moved aside, never deleted",
                stray::age_words(d.age_ms)
            );
            said(w, d, why, now_ms)?;
        }
        Ok(())
    }

    /// The directories that carry `item`'s id (`orig-<slug>`), set aside at once: found and moved, and said by the
    /// caller. Nothing is taken when whose id a name carries cannot be read from every item the pipeline knows.
    pub(crate) fn carried_moves(&self, place: &Place, item: &str) -> Vec<Done> {
        let me = Item::of(item, false);
        if !stray::any_carries(place, &me) {
            return Vec::new();
        }
        let mut items = match self.pipeline_queues(place, super::GRACE) {
            Ok(Some(q)) => items_of(&q),
            _ => return Vec::new(),
        };
        items.retain(|i| i.id != me.id);
        items.push(me.clone());
        stray::set_aside_carried(place, &me, &items, theseus_protocol::now_unix_ms()).moved
    }

    /// An ended item's cleanup, for what its tree's removal does not reach (`orig-<slug>`), with its rows in the
    /// tick's frame.
    pub(super) async fn set_aside_carried(
        &self,
        place: &Place,
        e: &Entry,
        reason: &str,
        w: &mut Write,
    ) -> Result<()> {
        let moved = theseus_store::blocking(|| self.carried_moves(place, &e.item));
        let now_ms = theseus_protocol::now_unix_ms();
        for d in &moved {
            let why = format!(
                "its build {reason} and this directory carries its id: moved aside, never deleted"
            );
            said(w, d, why, now_ms)?;
        }
        Ok(())
    }

    /// The same for a tree closed outside a tick (a green branch: `self.propose_change` closes the builder's tree
    /// as it hands the change in): each directory is one row, written at once.
    pub(crate) fn set_aside_carried_now(&self, place: &Place, item: &str, reason: &str) {
        let moved = theseus_store::blocking(|| self.carried_moves(place, item));
        for d in &moved {
            let why = format!(
                "its build {reason} and this directory carries its id: moved aside, never deleted"
            );
            self.rec(None).record(&Cleared(row(d, why)));
        }
    }

    /// What the morning notice says of the directories the loop did not open that are still standing:
    /// `(left alone, waits for you)`, each line with its numbers and the command that moves it.
    pub(crate) fn strays_told(&self, now_ms: u64) -> (Vec<String>, Vec<String>) {
        let Some(repo) = self.cfg.self_improve.repo.clone() else {
            return Default::default();
        };
        let place = self.tools.self_pr.place(&repo);
        let Ok(Some(q)) = self.pipeline_queues(&place, super::GRACE) else {
            return Default::default();
        };
        let items = items_of(&q);
        let (mut left, mut waits) = (Vec::new(), Vec::new());
        for s in stray::standing(&place, &items, now_ms) {
            let Some(why) = &s.left else {
                // Due, and the tick has not come round to it yet.
                left.push(line(
                    &place,
                    &s,
                    "the loop sets it aside at its next tick",
                    now_ms,
                ));
                continue;
            };
            match why {
                Left::Young => {
                    let more = stray::SET_ASIDE_AFTER
                        .as_millis()
                        .saturating_sub(s.age_ms as u128) as u64;
                    left.push(line(
                        &place,
                        &s,
                        &format!(
                            "the loop sets it aside when it is {} old, in {}, if it is still unclaimed",
                            stray::age_words(stray::SET_ASIDE_AFTER.as_millis() as u64),
                            stray::age_words(more)
                        ),
                        now_ms,
                    ));
                }
                Left::Building(item) => left.push(line(
                    &place,
                    &s,
                    &format!(
                        "it carries the id of {item}, whose build is running: left until that ends"
                    ),
                    now_ms,
                )),
                Left::Unread => waits.push(line(
                    &place,
                    &s,
                    "not all of it could be read (too many entries or an unreadable part), so its age is not \
                     proven and the loop did not move it",
                    now_ms,
                )),
                Left::InUse(who) => waits.push(line(
                    &place,
                    &s,
                    &format!("{who}, so the loop did not move it"),
                    now_ms,
                )),
                Left::NotMovable { why, .. } => waits.push(line(
                    &place,
                    &s,
                    &format!("the loop could not move it: {why}"),
                    now_ms,
                )),
            }
        }
        (left, waits)
    }
}

/// One stray, in a line: what it is, its numbers, why it stands and the command that moves it.
fn line(place: &Place, s: &Stray, said: &str, now_ms: u64) -> String {
    format!(
        "\u{2022} trees/{}: not the loop's (no mark, not a worktree of its repo, no item's tree), so it holds no \
         build slot. {} old, {} files, {}. {said}. To move it aside now: `{}`",
        s.name,
        stray::age_words(s.age_ms),
        s.files,
        stray::size_words(s.bytes),
        s.command(place, now_ms)
    )
}
