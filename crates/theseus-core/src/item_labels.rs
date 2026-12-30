//! Jev's labels on the item (issue 44): what the content pack said about ONE item, kept beside its node
//! (`labels.<node>`), so "what does Jev say about this node?" has an answer wherever the node is read from.
//!
//! - **The one place a label stands** (build 316). Until then a label also stood on the conversation, and calls were
//!   held or refused for it. Nothing asks what a conversation carries any more.
//! - **Failed is not clean.** An ask that failed, was refused or could not be built is kept as that, and an
//!   answer already kept is never replaced by a later failure ([`ItemLabels::asked`]).
//! - **No record is "not judged then".** An item from before this record has none, and nothing backfills it.
//! - **In front of the model.** [`context::standing_in`] lists the labelled items in the context of one turn's request.
//! - **A description, not a permission.** Nothing is refused for it. An injection label is told once to the owner and
//!   beside the item to the model (`turn/steering_step.rs`), and keeps the item out of recall.
//!
//! - **A touch beside it** (issue 44): each raised label also writes the touch `label:<flag>` by its item's turn,
//!   at that turn's time ([`touch_root`], [`landing`]), in the same frame, a reply's too, so "everything labelled
//!   personal" is a timeline the history tool reads, as a topic's is, and one turn holds one key of a label
//!   whatever path its frames took. Nothing that acts reads it.
//!
//! A new META family (`labels.`): no stored record gains a field, so no store-format step. The touch is the
//! touch index's own `Touch`, under a root of a family it already holds.

use serde::{Deserialize, Serialize};
use theseus_judge::band::Band;
use theseus_protocol::{ItemFlag, ItemLabelsView, ItemQuestion};
use theseus_store::{kinds, NewRecord, Store as _};

use crate::content::{ContentFlags, Flag, ItemKind, Label};
use crate::store::Store;

pub mod context;
pub mod kept;

/// An item's record: `labels.<node id>`.
pub const PREFIX: &str = "labels.";

/// The pack a label no model raised is said to come from.
pub const DETERMINISTIC: &str = "deterministic";

/// One question's answer, as the item keeps it. A question the pack did not ask has no answer here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    pub question: Flag,
    /// `yes`, `no`, or another of the pack's choices.
    pub choice: String,
    pub confidence: f64,
    pub band: Band,
}

/// The content pack's ask about the item: what it said, or why it said nothing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Asked {
    pub pack: String,
    pub at_ms: u64,
    /// `answered`, `shadow` (rows from before issue 176: answered, and nothing raised), or why there is no answer:
    /// `failed` (twice), `refused` (the day's budget, or a reply's share of it), `unbuilt` (no state or client),
    /// `truncated` (a reply the batch's piece bound left no piece for). An answer with `truncated` set below
    /// was read in part, and is never read as clean.
    pub outcome: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub answers: Vec<Answer>,
    #[serde(default)]
    pub pieces: u32,
    #[serde(default)]
    pub truncated: bool,
}

impl Asked {
    /// Whether it holds the pack's answer (a shadow answer is one).
    pub fn answered(&self) -> bool {
        matches!(self.outcome.as_str(), "answered" | "shadow")
    }
}

/// What Jev said about one item.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ItemLabels {
    pub node: String,
    pub kind: ItemKind,
    pub source: String,
    /// When the item entered its session: an older build's removal of the session's flag at or after it covers it.
    pub entered_ms: u64,
    /// The pack's ask, when it was asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked: Option<Asked>,
    /// Each flag raised on the item, once: the pack's at its bar, or a source that needs no model.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub raised: Vec<Label>,
    /// The owner's removals: of this item's flag ([`clear`]), and an older build's removals of a session's label that
    /// named this item, each with the session it was removed from and speaking for that session alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<ItemRemoved>,
}

/// One removal kept on an item.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ItemRemoved {
    /// The session an older build removed its label from; empty for the item's own, which every reader reads.
    pub session: String,
    pub flag: Flag,
    pub by: String,
    pub via: String,
    pub at_ms: u64,
}

/// Whom an item is read for: a session, and what its record held of labels until build 316, for the removals made
/// there.
#[derive(Clone, Copy)]
pub struct Reading<'a> {
    pub session: &'a str,
    pub flags: &'a ContentFlags,
}

impl ItemLabels {
    pub fn new(node: &str, kind: ItemKind, source: &str, entered_ms: u64) -> Self {
        Self {
            node: node.into(),
            kind,
            source: source.into(),
            entered_ms,
            asked: None,
            raised: Vec::new(),
            removed: Vec::new(),
        }
    }

    /// Keep `a` as the pack's ask, unless it is a failure and an answer is already kept: a later failure
    /// never makes an answered item read as unanswered, and nothing makes a failed one read as clean.
    pub fn asked(&mut self, a: Asked) {
        if !a.answered() && self.asked.as_ref().is_some_and(Asked::answered) {
            return;
        }
        self.asked = Some(a);
    }

    /// Whether `f` stands on the item, read for `r`: raised, and not removed since.
    pub fn stands(&self, f: Flag, r: Reading<'_>) -> bool {
        self.raised.iter().any(|l| l.flag == f) && self.removal(f, r).is_none()
    }

    /// The owner's removal that covers `f` on this item read for `r`, as `(by, via)`: the item's own; an older
    /// build's kept on the item for that session; or, for an input, that session's own at or after the item entered.
    /// A reply's label was never a session's, so no session's removal covers it.
    pub fn removal<'a>(&'a self, f: Flag, r: Reading<'a>) -> Option<(&'a str, &'a str)> {
        let own = (self.removed.iter().rev())
            .find(|x| x.flag == f && (x.session.is_empty() || x.session == r.session));
        if let Some(x) = own {
            return Some((x.by.as_str(), x.via.as_str()));
        }
        if !self.kind.came_in() {
            return None;
        }
        (r.flags.removed.iter().rev())
            .find(|x| x.flag == f && x.at_ms >= self.entered_ms)
            .map(|x| (x.by.as_str(), x.via.as_str()))
    }

    /// Its record.
    pub fn record(&self) -> anyhow::Result<NewRecord> {
        NewRecord::json(kinds::META, Some(&key(&self.node)), self)
    }
}

/// The key of `node`'s record.
pub fn key(node: &str) -> String {
    format!("{PREFIX}{node}")
}

/// `node`'s record, as last written, today's shape or the older one (`kept`). One that reads as neither is an error,
/// never "no labels".
pub fn read(store: &Store, node: &str) -> anyhow::Result<Option<ItemLabels>> {
    let Some(r) = store.inner().latest_by_key(kinds::META, &key(node))? else {
        return Ok(None);
    };
    match kept::of_record(&r) {
        kept::Kept::Whole(i) | kept::Kept::Older(i) => Ok(Some(i)),
        kept::Kept::Unread => anyhow::bail!("the record {} does not read", key(node)),
    }
}

// ------------------------------------------------------------ the label's touch (issue 44)

/// The touch index's root a raised label is kept under, beside its exchange: `label:<flag>`, so "everything
/// labelled personal" is a timeline the history tool reads (`history_tool::page`), as a topic's is. A
/// description beside the label: nothing that acts reads it.
pub fn touch_root(flag: Flag) -> String {
    format!("label:{}", flag.as_str())
}

/// Where `node`'s labels touch: its turn and session, **at its turn's own time** ([`at`]), so one turn holds one
/// key of a label on every path: a label raised before its exchange opens (a configured name in the message),
/// one raised after (the reply's), one whose frame the log kept through a failed append and indexed at the next
/// open. A turn whose id carries no time (an old hand-written id) keeps the old rule: its exchange's start, or
/// with no exchange on record the node's own time. None for a node that names no turn, or that cannot be read.
pub fn landing(store: &Store, node: &str) -> Option<(String, String, u64)> {
    let (_, n) = store.get_node(node).ok().flatten()?;
    let turn = n.turn_id?;
    if let Some(at) = at(&turn) {
        return Some((turn, n.session_id, at));
    }
    match crate::exchange::exchange(store, &turn) {
        Ok(Some(ex)) => Some((ex.turn_id, ex.session_id, ex.start_ms)),
        Ok(None) => Some((turn, n.session_id, n.created_at_ms)),
        Err(e) => {
            tracing::warn!(node, error = %format!("{e:#}"), "content: an item's exchange was not read, so its labels touch nothing");
            None
        }
    }
}

/// When turn `turn`'s labels are keyed: when the runner minted its id (`crate::id_ms`; a steered message shares
/// it), before its message and its exchange were written. A line of a label's page still says when its exchange
/// opened, which can be a little later (`history_tool::page`). None for an id of another shape.
pub fn at(turn: &str) -> Option<u64> {
    crate::id_ms(turn)
}

/// When the touch whose key starts `root` (`touch.thing:label:personal`) by turn `turn` belongs: [`at`] for a
/// label's root, none for any other root. `exchange.rebuild` leaves a label there rather than move it to its
/// exchange's start, so a later write of the label finds its one key.
pub fn keyed_at(root: &str, turn: &str) -> Option<u64> {
    let labels = format!(
        "{}{}",
        crate::exchange::TOUCH_PREFIX,
        crate::exchange::Root::Thing("label:").key()
    );
    root.starts_with(&labels).then(|| at(turn)).flatten()
}

/// The touches of `flags`, raised on an item, at its `landing`: one a flag, the same key however often it is
/// written.
pub fn touches(
    (turn, session, at): (&str, &str, u64),
    flags: impl IntoIterator<Item = Flag>,
) -> Vec<NewRecord> {
    (flags.into_iter())
        .filter_map(|f| {
            let root = touch_root(f);
            crate::exchange::touch(crate::exchange::Root::Thing(&root), turn, session, at)
        })
        .collect()
}

/// The touches of the labels raised on each node of `raised`, each at its node's [`landing`]. Read before a
/// frame takes its session's lock, and written in that frame.
pub fn touches_of<'a>(
    store: &Store,
    raised: impl IntoIterator<Item = (&'a str, Vec<Flag>)>,
) -> Vec<NewRecord> {
    let mut out = Vec::new();
    for (node, flags) in raised.into_iter().filter(|(_, f)| !f.is_empty()) {
        if let Some((turn, session, at)) = landing(store, node) {
            out.extend(touches((&turn, &session, at), flags));
        }
    }
    out
}

/// Raise `label` on its item. True when the item did not hold the flag yet: a second raise keeps the first label and
/// is told no one.
pub fn raise(item: &mut ItemLabels, label: Label) -> bool {
    if item.raised.iter().any(|l| l.flag == label.flag) {
        return false;
    }
    item.raised.push(label);
    item.raised.sort_by_key(|l| l.flag);
    true
}

/// The owner cleared `flag` on this item: kept on it, for every reader.
pub fn clear(item: &mut ItemLabels, flag: Flag, by: &str, via: &str, at_ms: u64) {
    item.removed.push(ItemRemoved {
        session: String::new(),
        flag,
        by: by.into(),
        via: via.into(),
        at_ms,
    });
}

/// What a session's record held of labels until build 316; empty for a session that is not there.
fn held_by(store: &Store, session: &str) -> anyhow::Result<ContentFlags> {
    if session.is_empty() {
        return Ok(ContentFlags::default());
    }
    Ok(store
        .get_session::<crate::session::SessionRecord>(session)?
        .and_then(|r| r.data)
        .map(|b| *b)
        .unwrap_or_default())
}

/// `node`'s record against what `session`'s record held, as every reader of one item reads it: the record of
/// `labels.<node>`, else, for an item labelled before items kept their own, one made of the label a session's record
/// names it by: the reader's, or the one the item was written in (a fork made since copied none). None when nothing was
/// said of it.
pub fn of_item(
    store: &Store,
    node: &str,
    session: &str,
) -> anyhow::Result<(Option<ItemLabels>, ContentFlags)> {
    let old = held_by(store, session)?;
    let named = |f: &ContentFlags| -> Vec<Label> {
        (f.labels.iter().filter(|l| l.node.as_deref() == Some(node)))
            .cloned()
            .collect()
    };
    let mut item = read(store, node)?;
    let mut labels = named(&old);
    if item.is_none() && labels.is_empty() {
        let home = store.get_node(node)?.map(|(_, n)| n.session_id);
        if let Some(home) = home.filter(|h| h != session) {
            labels = named(&held_by(store, &home)?);
        }
    }
    for l in labels {
        let i = item.get_or_insert_with(|| ItemLabels::new(node, l.kind, &l.source, l.at_ms));
        raise(i, l);
    }
    Ok((item, old))
}

/// The label of `flag` that stands on `node` of `session`, or none. An error is one the caller must not read as clean.
pub fn standing(
    store: &Store,
    node: &str,
    session: &str,
    flag: Flag,
) -> anyhow::Result<Option<Label>> {
    let (item, old) = of_item(store, node, session)?;
    let r = Reading {
        session,
        flags: &old,
    };
    Ok(item
        .filter(|i| i.stands(flag, r))
        .and_then(|i| i.raised.into_iter().find(|l| l.flag == flag)))
}

/// The records of a frame, by node: read once from the store and changed in memory, so two landings of one
/// node in one frame write one record that holds both.
#[derive(Default)]
pub struct Pending {
    items: Vec<ItemLabels>,
    /// Nodes whose stored record could not be read: nothing is written for them in this frame, so a kept
    /// answer is never overwritten by a fresh record after a transient error.
    unread: Vec<String>,
}

impl Pending {
    /// `node`'s record in this frame: the one already changed, else the stored one, else a new one. None
    /// when the stored record could not be read (logged): the landing writes nothing for that item.
    pub fn of(
        &mut self,
        store: &Store,
        (node, kind, source, entered_ms): (&str, ItemKind, &str, u64),
    ) -> Option<&mut ItemLabels> {
        if self.unread.iter().any(|n| n == node) {
            return None;
        }
        let at = match self.items.iter().position(|i| i.node == node) {
            Some(at) => at,
            None => {
                let stored = match read(store, node) {
                    Ok(s) => s,
                    Err(e) => {
                        tracing::warn!(node, error = %format!("{e:#}"), "content: an item's labels were not read, so this landing writes none for it");
                        self.unread.push(node.into());
                        return None;
                    }
                };
                let fresh = || ItemLabels::new(node, kind, source, entered_ms);
                self.items.push(stored.unwrap_or_else(fresh));
                self.items.len() - 1
            }
        };
        Some(&mut self.items[at])
    }

    /// The frame's records.
    pub fn records(&self) -> anyhow::Result<Vec<NewRecord>> {
        self.items.iter().map(ItemLabels::record).collect()
    }
}

// ------------------------------------------------------------ the reader

/// What an item's record says: `labelled`, `clean`, `failed`, `not_judged`.
pub fn state(item: Option<&ItemLabels>, r: Reading<'_>) -> &'static str {
    let Some(item) = item else {
        return "not_judged";
    };
    if Flag::ALL.into_iter().any(|f| item.stands(f, r)) {
        return "labelled";
    }
    match &item.asked {
        // Answered, but not all of it was read (`truncated`): never clean (issue 44).
        Some(a) if a.answered() && !a.truncated => "clean",
        Some(_) => "failed",
        // Only a source that needs no model wrote it: what it raised was removed.
        None if !item.raised.is_empty() => "clean",
        None => "not_judged",
    }
}

/// The view of `item` (the record of `node`, if any), read for `r` and with its exchange's `topics`.
pub fn view(
    node: &str,
    item: Option<&ItemLabels>,
    r: Reading<'_>,
    topics: Vec<String>,
) -> ItemLabelsView {
    let band = |b: Band| match serde_json::to_value(b) {
        Ok(serde_json::Value::String(s)) => s,
        _ => String::new(),
    };
    let mut v = ItemLabelsView {
        node: node.into(),
        state: state(item, r).into(),
        topics,
        ..Default::default()
    };
    let Some(item) = item else {
        return v;
    };
    v.kind = Some(item.kind.as_str().into());
    v.source = Some(item.source.clone());
    if let Some(a) = &item.asked {
        v.pack = Some(a.pack.clone());
        v.at_ms = Some(a.at_ms);
        v.why = match (a.answered(), a.truncated) {
            (false, _) => Some(a.outcome.clone()),
            (true, true) => Some("truncated".into()),
            (true, false) => None,
        };
        v.questions = Flag::ALL
            .into_iter()
            .map(|f| match a.answers.iter().find(|x| x.question == f) {
                Some(x) => ItemQuestion {
                    question: f.as_str().into(),
                    said: x.choice.clone(),
                    band: Some(band(x.band)),
                    confidence: Some(x.confidence),
                },
                None => ItemQuestion {
                    question: f.as_str().into(),
                    said: "not_asked".into(),
                    ..Default::default()
                },
            })
            .collect();
    }
    v.flags = item
        .raised
        .iter()
        .map(|l| ItemFlag {
            flag: l.flag.as_str().into(),
            band: band(l.band),
            confidence: l.confidence,
            source: l.source.clone(),
            pack: match l.judgment.is_empty() {
                true => DETERMINISTIC.into(),
                false => (item.asked.as_ref()).map_or_else(String::new, |a| a.pack.clone()),
            },
            at_ms: l.at_ms,
            removed: (item.removal(l.flag, r)).map(|(by, via)| format!("{by} {via}")),
        })
        .collect();
    v
}

/// The categories `onto.v1` filed the exchange of `turn` under, read from the touches it wrote
/// (`names::topics`): for each category the ontology holds, one read of the exact key the touch has, at the
/// exchange's start (or, where the sink wrote before the exchange was stored, its message's time). Nothing is
/// written; a turn with no exchange has none.
pub fn topics(
    store: &Store,
    ontology: &theseus_ontology::Ontology,
    turn: &str,
) -> anyhow::Result<Vec<String>> {
    let Some(ex) = crate::exchange::exchange(store, turn)? else {
        return Ok(Vec::new());
    };
    let mut times = vec![ex.start_ms];
    if let Some((_, n)) = (ex.ask.as_deref()).and_then(|a| store.get_node(a).ok().flatten()) {
        times.push(n.created_at_ms);
    }
    let sep = crate::exchange::SEP;
    let mut out = Vec::new();
    for c in (ontology.categories()).filter(|c| !c.is_gone() && c.kind() != "project") {
        let id = c.id.as_str();
        for at in &times {
            let key = format!(
                "{}thing:{id}{sep}{:020}{sep}{turn}",
                crate::exchange::TOUCH_PREFIX,
                u64::MAX - at
            );
            if store.get_meta::<crate::exchange::Touch>(&key)?.is_some() {
                out.push(id.to_string());
                break;
            }
        }
    }
    out.sort();
    Ok(out)
}

/// What Jev says of `node`, read for its own session, with its
/// exchange's topics when an `ontology` is given. The one reader (`node.reach`, `view.show`, and any
/// assembler later).
pub fn of_node(
    store: &Store,
    ontology: Option<&theseus_ontology::Ontology>,
    node: &str,
) -> anyhow::Result<ItemLabelsView> {
    let own = store.get_node(node)?.map(|(_, n)| n.session_id);
    of_node_in(store, ontology, node, own.as_deref().unwrap_or_default())
}

/// What Jev says of `node`, read for `session` (a fork holds the same nodes, and a removal an older build made there
/// is its own).
pub fn of_node_in(
    store: &Store,
    ontology: Option<&theseus_ontology::Ontology>,
    node: &str,
    session: &str,
) -> anyhow::Result<ItemLabelsView> {
    let (item, flags) = of_item(store, node, session)?;
    let found = store.get_node(node)?.map(|(_, n)| n);
    let topics = match (ontology, found.as_ref().and_then(|n| n.turn_id.as_deref())) {
        (Some(o), Some(turn)) => topics(store, o, turn)?,
        _ => Vec::new(),
    };
    let r = Reading {
        session,
        flags: &flags,
    };
    Ok(view(node, item.as_ref(), r, topics))
}

/// The items of `session` a label stands on, in the transcript's order. One keyed read a node, and only a labelled one
/// is read further: a page asks this every few seconds of a conversation of thousands. An item whose record does not
/// read is among them, as `failed`: it is not known to be clean.
pub fn labelled_in(store: &Store, session: &str) -> anyhow::Result<Vec<ItemLabelsView>> {
    let transcript = store.transcript(session)?;
    // The items an older build named in a session's record alone: this one's, and those a fork's items were written in.
    let mut homes: std::collections::BTreeSet<&str> = [session].into();
    homes.extend(transcript.iter().map(|(_, n)| n.session_id.as_str()));
    let mut old = std::collections::BTreeSet::new();
    for home in homes {
        let labels = held_by(store, home)?.labels;
        old.extend(labels.into_iter().filter_map(|l| l.node));
    }
    let mut out = Vec::new();
    for (_, n) in transcript.iter() {
        let said = match read(store, &n.id) {
            Ok(Some(i)) => !i.raised.is_empty(),
            Ok(None) => false,
            Err(_) => true,
        };
        if !said && !old.contains(&n.id) {
            continue;
        }
        match of_node_in(store, None, &n.id, session) {
            Ok(v) if v.state == "labelled" => out.push(v),
            Ok(_) => {}
            Err(_) => out.push(ItemLabelsView {
                node: n.id.clone(),
                state: "failed".into(),
                why: Some("its record does not read".into()),
                ..ItemLabelsView::default()
            }),
        }
    }
    Ok(out)
}

/// The items a piece of a view is read from, by node, as `view show` reads its text (`view::record::text`):
/// the ask, the person's other messages and the reply of its first and last exchange, or the node a recall
/// found. None for a piece made from items (a card, a fact); a fold's are its sources' ([`context::of_fold`]).
pub fn items_of_piece(store: &Store, kind: &str, first: &str, last: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    match kind {
        "exchanges" => {
            for turn in [first, last] {
                let Ok(Some(ex)) = crate::exchange::exchange(store, turn) else {
                    continue;
                };
                let ids = (ex.ask.iter()).chain(&ex.messages).chain(&ex.reply);
                for id in ids {
                    if !out.contains(id) {
                        out.push(id.clone());
                    }
                }
            }
        }
        "recalled" => out.push(first.to_string()),
        _ => {}
    }
    out
}

/// Each item of a piece, one line each (`<node>: <what>`), for a person reading the view.
pub fn piece_lines(
    store: &Store,
    ontology: Option<&theseus_ontology::Ontology>,
    (kind, first, last): (&str, &str, &str),
) -> Vec<String> {
    if kind == "folds" {
        // A summary's labels are those of the items it was made from.
        let nodes = context::of_fold(store, first).unwrap_or_default();
        return (nodes.iter())
            .filter_map(|n| Some((n, of_node(store, None, n).ok()?)))
            .map(|(n, v)| format!("made from {n}: {}", v.line()))
            .collect();
    }
    items_of_piece(store, kind, first, last)
        .into_iter()
        .map(|n| match of_node(store, ontology, &n) {
            Ok(v) => format!("{n}: {}", v.line()),
            Err(e) => format!("{n}: not read ({e})"),
        })
        .collect()
}

#[cfg(test)]
mod tests;
