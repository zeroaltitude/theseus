//! An exchange's nodes as the store holds them (issue 110). A session's records are kept in WAL position order, not by
//! turn, so an exchange's nodes are a run of its session's records:
//!
//! - **Where it begins**: its first message's record, or, for a live exchange, its place's touch (written in the frame
//!   that opens it), whichever is first; then back over the session's records just before that, while they are its own
//!   turn's nodes, until a node of another turn or the session's start: no window cuts it. A turn's catch-up (a wake, a
//!   report, a job's late result, resumed work: `turn::catch_up`) is written under its turn's id before its exchange
//!   opens, and a job's late result absorbed by a turn carries that turn's id (`ToolRuntime::result_node`), so it is
//!   read as that turn's.
//! - **Where it ends**: through its reply, and on until the next turn's first node. A message of the next turn written
//!   before the reply (queued while this turn ran) is passed over; only this turn's nodes are kept.
//! - **A late result of another turn** met in the run (a cancel writes a background job's end under the turn that
//!   started it, `ToolRuntime::cancelled_results`, after later turns ran) is kept apart as a stray: a search reads it
//!   with its own turn's exchange, by that exchange's permissions and filters, and it is never a boundary. A raw open
//!   of that exchange finds it by looking on from its run for the answers to its background calls left unanswered
//!   there ([`answers_after`]).
//! - **A rebuilt exchange with no message** has no position to begin from (its touch was written by the rebuild, after
//!   its nodes): its turn's nodes are read from the whole session by its turn's id, within a bound.
//! - A node read here is the record the range met; [`fresh`] reads it as its newest record says (erased stays erased).
//!

use std::sync::Arc;

use anyhow::Result;
use theseus_store::{kinds, Record, Store as _};

use crate::exchange::{self, Exchange, Root};
use crate::node::{Body, Node};
use crate::store::Store;

/// Records a session is read in at a time.
const SCAN_PAGE: usize = 256;
/// WAL positions looked back over at first for a turn's catch-up before its message or touch; widened eightfold while
/// the session's records in the window are all the turn's own, until one of another turn or the session's start.
const BACK_FIRST: u64 = 256;

/// One stored node of an exchange's range, at its WAL position.
pub(crate) struct Held {
    pub position: u64,
    pub node: Arc<Node>,
}

/// An exchange's range ([`range`]): its turn's nodes, the late results of other turns met in it, the records read,
/// whether the bound cut it, and the last position it read.
pub(crate) struct Ranged {
    pub held: Vec<Held>,
    pub strays: Vec<Held>,
    pub read: usize,
    pub cut: bool,
    pub last: u64,
}

/// Whether `n` is a late result (a job's end, written after its call's turn moved on).
fn late(n: &Node) -> bool {
    matches!(n.body, Body::ToolResult { late: true, .. })
}

/// Where exchange `ex`'s run of records is known to have begun by: its first message's record, or a live exchange's
/// place touch, whichever is first. None for a rebuilt exchange with no message.
fn anchor(store: &Store, ex: &Exchange) -> Result<Option<u64>> {
    let mut first: Option<u64> = None;
    let mut keep = |p: u64| first = Some(first.map_or(p, |f| f.min(p)));
    for id in ex.messages.iter().chain(ex.ask.iter()) {
        if let Some(r) = store.inner().latest_by_key(kinds::NODE, id)? {
            keep(r.position);
        }
    }
    if !ex.rebuilt {
        let root = Root::Place(&ex.place);
        if let Some(p) = exchange::touch_position(store, root, ex.start_ms, &ex.turn_id)? {
            keep(p);
        }
    }
    Ok(first)
}

/// Whether exchange `ex` has a run of records to read ([`anchor`]): every exchange but a rebuilt one with no message.
pub(crate) fn has_run(ex: &Exchange) -> bool {
    !ex.rebuilt || ex.ask.is_some() || !ex.messages.is_empty()
}

/// The session's records with positions in `from..to`, oldest first.
fn records_between(store: &Store, session: &str, from: u64, to: u64) -> Result<Vec<Record>> {
    let mut out = Vec::new();
    let mut after = from.saturating_sub(1);
    loop {
        let recs = store.inner().scan_scope(session, after, SCAN_PAGE)?;
        let Some(last) = recs.last().map(|r| r.position) else {
            break;
        };
        let full = recs.len() == SCAN_PAGE;
        out.extend(
            recs.into_iter()
                .filter(|r| r.position >= from && r.position < to),
        );
        if !full || last >= to {
            break;
        }
        after = last;
    }
    Ok(out)
}

/// The first position of `ex`'s turn's run: back from `at` over the session's records while they are the turn's own
/// nodes (or no node: another kind of record, a node of no turn, or another turn's late result), until a node of
/// another turn or the session's start. Each window read is eight times the last, so the work is about the records
/// between the run and the turn before it.
fn begun(store: &Store, ex: &Exchange, at: u64) -> Result<u64> {
    let cache = store.node_cache();
    let mut span = BACK_FIRST;
    loop {
        let from = at.saturating_sub(span);
        let recs = records_between(store, &ex.session_id, from, at)?;
        let mut first = at;
        let mut bounded = false;
        for r in recs.iter().rev() {
            if r.kind != kinds::NODE {
                continue;
            }
            let n = cache.node_once(r.position, &r.payload)?;
            match n.turn_id.as_deref() {
                Some(t) if t == ex.turn_id => first = r.position,
                Some(_) if late(&n) => {}
                Some(_) => {
                    bounded = true;
                    break;
                }
                None => {}
            }
        }
        if bounded || from == 0 {
            return Ok(first);
        }
        span = span.saturating_mul(8);
    }
}

/// Exchange `ex`'s turn's nodes in its session, oldest first, each as its record was read there ([module docs](self)),
/// reading at most `most` records.
pub(crate) fn range(store: &Store, ex: &Exchange, most: usize) -> Result<Ranged> {
    let Some(at) = anchor(store, ex)? else {
        return whole_session(store, ex, most);
    };
    let first = begun(store, ex, at)?;
    let reply = match &ex.reply {
        Some(id) => (store.inner().latest_by_key(kinds::NODE, id)?).map(|r| r.position),
        None => None,
    };
    let cache = store.node_cache();
    let mut out = Ranged {
        held: Vec::new(),
        strays: Vec::new(),
        read: 0,
        cut: false,
        last: first,
    };
    let mut after = first.saturating_sub(1);
    'scan: loop {
        let recs = store.inner().scan_scope(&ex.session_id, after, SCAN_PAGE)?;
        let Some(last) = recs.last().map(|r| r.position) else {
            break;
        };
        for r in recs.iter().filter(|r| r.position >= first) {
            if out.read >= most {
                out.cut = true;
                break 'scan;
            }
            out.read += 1;
            out.last = r.position;
            if r.kind != kinds::NODE {
                continue;
            }
            let n = cache.node_once(r.position, &r.payload)?;
            let held = Held {
                position: r.position,
                node: n.clone(),
            };
            match n.turn_id.as_deref() {
                Some(t) if t == ex.turn_id => out.held.push(held),
                // Another turn's late result: read with its own exchange, never a boundary.
                Some(_) if late(&n) => out.strays.push(held),
                // The next turn's first node past the reply: this exchange's run is read.
                Some(_) if reply.is_none_or(|rp| r.position > rp) => break 'scan,
                _ => {}
            }
        }
        if recs.len() < SCAN_PAGE {
            break;
        }
        after = last;
    }
    Ok(out)
}

/// A rebuilt exchange with no message: its own turn's nodes, read from the whole session by its turn's id, at most
/// `most` records examined.
fn whole_session(store: &Store, ex: &Exchange, most: usize) -> Result<Ranged> {
    let cache = store.node_cache();
    let needle = ex.turn_id.as_bytes();
    let mut out = Ranged {
        held: Vec::new(),
        strays: Vec::new(),
        read: 0,
        cut: false,
        last: 0,
    };
    let mut after = 0u64;
    'scan: loop {
        let recs = store.inner().scan_scope(&ex.session_id, after, SCAN_PAGE)?;
        let Some(last) = recs.last().map(|r| r.position) else {
            break;
        };
        for r in &recs {
            if out.read >= most {
                out.cut = true;
                break 'scan;
            }
            out.read += 1;
            out.last = r.position;
            let holds = !needle.is_empty() && r.payload.windows(needle.len()).any(|w| w == needle);
            if r.kind != kinds::NODE || !holds {
                continue;
            }
            let n = cache.node_once(r.position, &r.payload)?;
            if n.turn_id.as_deref() == Some(ex.turn_id.as_str()) {
                out.held.push(Held {
                    position: r.position,
                    node: n,
                });
            }
        }
        if recs.len() < SCAN_PAGE {
            break;
        }
        after = last;
    }
    Ok(out)
}

/// `h`'s node as it reads now: as read when its record is the node's newest; else the newest record, unless that is
/// a tombstone (erased stays erased).
pub(crate) fn fresh(store: &Store, h: &Held) -> Result<Option<Arc<Node>>> {
    let Some(r) = store.inner().latest_by_key(kinds::NODE, &h.node.id)? else {
        return Ok(Some(h.node.clone()));
    };
    if r.position == h.position {
        return Ok((!matches!(h.node.body, Body::Erased { .. })).then(|| h.node.clone()));
    }
    let n = store.node_cache().node_once(r.position, &r.payload)?;
    Ok((!matches!(n.body, Body::Erased { .. })).then_some(n))
}

/// Exchange `ex`'s turn's nodes as they read now, oldest first, erased ones left out, at most `most` records read, and
/// whether that bound cut them: what a record of its calls is built from (`ladder::ran::of_exchange`) and what a raw
/// open shows.
pub(crate) fn own_nodes(
    store: &Store,
    ex: &Exchange,
    most: usize,
) -> Result<(Vec<Arc<Node>>, bool)> {
    let r = range(store, ex, most)?;
    let after = answers_after(store, ex, &r, most)?;
    let mut out = Vec::new();
    // A node rewritten since holds two records in the run: it is read once, as its newest says.
    let mut seen = std::collections::HashSet::new();
    for h in r.held.iter().chain(after.iter()) {
        if seen.insert(h.node.id.clone()) {
            out.extend(fresh(store, h)?);
        }
    }
    Ok((out, r.cut))
}

/// The late results of `ex`'s turn written after its run (a cancel writes a background job's end under the turn that
/// started it, after later turns ran): for each background call of the run that the run holds no late result for, the
/// session is read on from the run's end, a record decoded only when its bytes hold one of those calls' correlation
/// ids, until each is answered or `most` records are read.
pub(crate) fn answers_after(
    store: &Store,
    ex: &Exchange,
    run: &Ranged,
    most: usize,
) -> Result<Vec<Held>> {
    let correlation = |n: &Node| match &n.body {
        Body::ToolResult {
            correlation_id: Some(c),
            ..
        } => Some(c.clone()),
        _ => None,
    };
    let answered: std::collections::HashSet<String> = (run.held.iter())
        .filter(|h| late(&h.node))
        .filter_map(|h| correlation(&h.node))
        .collect();
    let mut open: Vec<String> = (run.held.iter())
        .filter(|h| {
            matches!(
                h.node.body,
                Body::ToolResult {
                    status: crate::node::ResultStatus::Background,
                    late: false,
                    ..
                }
            )
        })
        .filter_map(|h| correlation(&h.node))
        .filter(|c| !answered.contains(c))
        .collect();
    let mut out = Vec::new();
    if open.is_empty() || run.cut {
        return Ok(out);
    }
    let cache = store.node_cache();
    let (mut after, mut read) = (run.last, 0usize);
    'scan: loop {
        let recs = store.inner().scan_scope(&ex.session_id, after, SCAN_PAGE)?;
        let Some(last) = recs.last().map(|r| r.position) else {
            break;
        };
        for r in recs.iter().filter(|r| r.kind == kinds::NODE) {
            read += 1;
            if read > most {
                break 'scan;
            }
            let holds = |c: &String| r.payload.windows(c.len()).any(|w| w == c.as_bytes());
            if !open.iter().any(holds) {
                continue;
            }
            let n = cache.node_once(r.position, &r.payload)?;
            let theirs = n.turn_id.as_deref() == Some(ex.turn_id.as_str()) && late(&n);
            if let Some(c) = correlation(&n).filter(|c| theirs && open.contains(c)) {
                open.retain(|o| o != &c);
                out.push(Held {
                    position: r.position,
                    node: n,
                });
                if open.is_empty() {
                    break 'scan;
                }
            }
        }
        if recs.len() < SCAN_PAGE {
            break;
        }
        after = last;
    }
    Ok(out)
}
