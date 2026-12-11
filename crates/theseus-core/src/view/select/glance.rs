//! What the judges are shown of HERE and EVERYWHERE (issue 101, part 2; `docs/design/judge-focus.md`): the
//! same two looks the model's context is made of (the owner's shape of a turn's context, 2026-11-24), cut to
//! a judge's size. The judges' inbound state read a session's old transcript instead, unlabelled and with no
//! age, so another subject could stand as "the last reply".
//!
//! - **HERE**: the place's newest exchanges before the message, at most `At::here`, read on the place's own
//!   timeline newest first through the view's walker ([`Walk`]) as the ladder's window is made
//!   (`ladder::read::window`): only exchanges since the place's `/new` mark, only those recorded at this place,
//!   and only those the turn's gate admits, chosen over what it admits. It is the window's newest end, read
//!   by the timeline rather than the ladder because a replay asks it as of a past message (`At::before`),
//!   where the ladder knows only today's window.
//! - **EVERYWHERE**: the view's own selector ([`Everywhere::look`]) with its count set to `At::everywhere`:
//!   other places' newest, leaving out this place, tasks' workings, wakes and what the gate denies. A turn
//!   with no person (a wake, a task) is told none of it, as the model is not.
//!
//! Each exchange comes back with the words of the message that opened it and of its final reply (the
//! ledger's `ask` and `reply` nodes), and, for a line from elsewhere, its one-line `did` summary as a reader
//! may show it. Nothing here is cut: the judge's builder clips each side.

use anyhow::Result;

use super::super::timeline::{Cursor, ExchangeRef, Timeline, TimelineRoot};
use super::super::wire::{OnceLadder, StoreTimeline};
use super::super::{Anchor, AtHand, Form, PointOfView, Pos, Present, Reason, Snapshot};
use super::everywhere::Everywhere;
use super::make::{self, Cut};
use super::sources::Sources;
use super::walk::Walk;
use super::Band;
use crate::store::Store;
use crate::view::gate::Gate;
use crate::view::sources_store::{Sessions, StoreSources};

/// The most references of the place's timeline read for HERE: enough for its exchanges when a few of the
/// newest are another place's or denied, bounded as every walk is.
pub const HERE_READ_MOST: usize = 60;

/// Where and when the looks are taken.
pub struct At<'a> {
    /// The message's place (`exchange::place_of`), or a task's own (`task:<id>`).
    pub place: &'a str,
    /// Who opened the turn, by the ledger's person; `None` for a turn no person opened.
    pub person: Option<&'a str>,
    /// The judged turn: its own exchange, open while it runs, is never one of HERE's.
    pub turn: Option<&'a str>,
    /// Only exchanges strictly older than this (a replay's message); `None` for now.
    pub before: Option<Cursor>,
    pub now_ms: u64,
    /// HERE's count.
    pub here: usize,
    /// EVERYWHERE's count.
    pub everywhere: usize,
}

/// One exchange, as a judge is shown it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    pub turn_id: String,
    pub place: String,
    pub person: Option<String>,
    /// When it began; its end, once answered.
    pub start_ms: u64,
    pub end_ms: Option<u64>,
    /// The words of the message that opened it.
    pub said: String,
    /// The words of its final reply, once there is one.
    pub reply: Option<String>,
    /// Its one-line summary as a reader may show it (EVERYWHERE's lines only).
    pub did: Option<String>,
}

/// The two looks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Glance {
    /// The place's newest exchanges, oldest first.
    pub here: Vec<Seen>,
    /// Other places' newest, oldest first.
    pub everywhere: Vec<Seen>,
}

/// A timeline that pages from `before` when the caller asks from the newest: the store's, as of a past
/// message.
struct AsOf<'a> {
    inner: StoreTimeline<'a>,
    before: Option<Cursor>,
}

impl Timeline for AsOf<'_> {
    fn newest(
        &self,
        root: &TimelineRoot,
        before: Option<&Cursor>,
        n: usize,
    ) -> Result<Vec<ExchangeRef>> {
        let from = match (before, self.before.as_ref()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        self.inner.newest(root, from, n)
    }

    fn persons(&self) -> Result<Vec<String>> {
        self.inner.persons()
    }
}

struct Snap<'a> {
    now_ms: u64,
    timeline: AsOf<'a>,
}

impl Snapshot for Snap<'_> {
    fn now_ms(&self) -> u64 {
        self.now_ms
    }
    fn timeline(&self) -> &dyn Timeline {
        &self.timeline
    }
    fn at_hand(&self, _: &Anchor) -> Option<AtHand> {
        None
    }
}

/// HERE and EVERYWHERE for `at`, through `gate` (the turn's own permit; a reader that is no turn's view,
/// such as the replay, passes an unscoped one).
pub fn glance(store: &Store, gate: &dyn Gate, at: &At<'_>) -> Result<Glance> {
    let mark = crate::ladder::new_mark(store, at.place)?;
    let sessions = Sessions::default();
    let sources = StoreSources {
        store,
        mark: mark.clone().map(|m| (at.place, m)),
        recalled: Vec::new(),
        sessions: &sessions,
        own: at.turn,
    };
    let base = crate::ladder::view::StoreLadder(store);
    let ladder = OnceLadder::new(&base);
    let mut sizes = crate::config::context::Sizes::default();
    sizes.everywhere = at.everywhere;
    let src = Sources {
        gate,
        exchanges: &sources,
        ladder: &ladder,
        folds: &sources,
        places: &sources,
        waiting: &sources,
        things: &sources,
        names: &sources,
        tasks: &sources,
        recall: &sources,
        people: &sources,
        message: "",
        sizes,
    };
    let pov = PointOfView {
        anchor: Anchor::Place(at.place.to_string()),
        person: at.person.map(str::to_string),
        present: Present::Unknown,
        at_hand: None,
        now_ms: at.now_ms,
    };
    let snap = Snap {
        now_ms: at.now_ms,
        timeline: AsOf {
            inner: StoreTimeline(store),
            before: at.before.clone(),
        },
    };
    let here = here(store, &src, &pov, &snap, at, mark.as_ref())?;
    let mut everywhere = Vec::new();
    if !gate.own_place_only() && at.everywhere > 0 {
        let look = Everywhere::new(src).look(&pov, &snap)?;
        for p in look.pieces {
            if let Some(mut s) = seen(store, &p.range.first.id)? {
                s.did = crate::ladder::did::did(store, &s.turn_id)?
                    .map(|d| crate::ladder::did::shown_line(store, &d));
                everywhere.push(s);
            }
        }
        everywhere.reverse();
    }
    Ok(Glance { here, everywhere })
}

/// HERE: the place's newest exchanges since its mark that the gate admits, oldest first.
fn here(
    store: &Store,
    src: &Sources<'_>,
    pov: &PointOfView,
    snap: &dyn Snapshot,
    at: &At<'_>,
    mark: Option<&Pos>,
) -> Result<Vec<Seen>> {
    let mut out = Vec::new();
    if at.here == 0 {
        return Ok(out);
    }
    let mut walk = Walk::new(
        snap,
        [TimelineRoot::Place(at.place.to_string())],
        HERE_READ_MOST,
    );
    while out.len() < at.here {
        let Some(touch) = walk.next_touch()? else {
            break;
        };
        let Some(e) = touch else { continue };
        let pos = Pos {
            at_ms: e.at_ms,
            id: e.turn_id.clone(),
        };
        // Newest first: once past the place's `/new` mark, every exchange left is its past.
        if mark.is_some_and(|m| pos <= *m) {
            break;
        }
        if at.turn == Some(e.turn_id.as_str()) {
            continue;
        }
        let Some(f) = src.exchanges.facts(&e.turn_id)? else {
            continue;
        };
        if f.place != at.place {
            continue;
        }
        let piece = make::exchange(
            &e,
            &f,
            Band::WindowWords,
            Reason::Window,
            Form::Spoken,
            Cut::Window,
        );
        if !make::admits(src, pov, &piece) {
            continue;
        }
        if let Some(s) = seen(store, &e.turn_id)? {
            out.push(s);
        }
    }
    out.reverse();
    Ok(out)
}

/// One exchange's record and words; `None` when the ledger holds no exchange for the turn.
fn seen(store: &Store, turn: &str) -> Result<Option<Seen>> {
    let Some(ex) = crate::exchange::exchange(store, turn)? else {
        return Ok(None);
    };
    let words = |id: Option<&String>| -> Result<Option<String>> {
        let Some(id) = id else { return Ok(None) };
        Ok(store
            .get_node(id)?
            .and_then(|(_, n)| crate::ladder::did::words(&n))
            .filter(|w| !w.trim().is_empty()))
    };
    let said = match words(ex.ask.as_ref())? {
        Some(w) => w,
        None => words(ex.messages.first())?.unwrap_or_default(),
    };
    Ok(Some(Seen {
        reply: words(ex.reply.as_ref())?,
        said,
        turn_id: ex.turn_id,
        place: ex.place,
        person: ex.person,
        start_ms: ex.start_ms,
        end_ms: ex.end_ms,
        did: None,
    }))
}
