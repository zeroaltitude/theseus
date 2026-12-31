//! The labelled items in front of the model (build 316): what a notice may name when a call is made while an item that
//! seems to steer is in the context of the very request that made it. Read from what the turn's newest request was
//! built of (its view record and its compilation), never from the conversation: an item no request of this turn
//! carries is not among them, and neither is a result that stands there only as Theseus's own receipt.
//!
//! Every item laid is asked for its own record, so nothing is missed for being old or for others being newer. That is a
//! few keyed reads an item, over a window's exchanges and every exchange a fold stands for: work for a card or a notice,
//! never for every call.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use anyhow::Context as _;

use crate::content::{Flag, Label};
use crate::node::{Body, Node};
use crate::store::{Store, Transcript};
use crate::view::{record, Form, Slot, Space};

/// The labels of `flag` that stand on items in the context of `turn`'s newest request, each once:
///
/// - what this turn itself took in and read, up to the model's newest answer in it (a result that a call of that very
///   answer brought is in no request yet), and the notes and the brief written into its conversation before it;
/// - the window's items, and those of an exchange laid as text, each in the form it was laid in;
/// - what a summary (a fold) was made of;
/// - a recalled item.
///
/// An error is one the caller must not read as "none".
pub fn standing_in(
    store: &Store,
    session: &str,
    turn: &str,
    flag: Flag,
) -> anyhow::Result<Vec<Label>> {
    let own = store.transcript(session)?;
    let mut front = Front::new(store, session, &own, flag);
    let (views, unread) = record::of_turn_unread(store, turn)?;
    anyhow::ensure!(
        unread.is_empty(),
        "a view of the turn does not read: {unread:?}"
    );
    let Some(view) = views.last() else {
        front.own(turn, &HashSet::new())?;
        return Ok(front.out);
    };
    let sent = (store.get_compilation(&view.compilation)?)
        .context("the compilation of the turn's view is not there")?;
    // What a clearing pass turned into its one-line stand-in, and the window's exchanges by the form each was laid in.
    front.gone = crate::compiler::clearing::drops(sent.budget.as_ref())
        .filter_map(|d| d.node_id.clone())
        .collect();
    let window: BTreeMap<&str, Form> = (view.shown.iter())
        .filter(|s| s.piece.slot == Slot::Here)
        .filter(|s| matches!(s.piece.range.space, Space::Exchanges { .. }))
        .map(|s| (s.piece.range.first.id.as_str(), s.form))
        .collect();
    front.own(turn, &window.keys().copied().collect())?;
    for id in &sent.includes {
        let Some((_, n)) = store.get_node(id)? else {
            continue;
        };
        // A result of an exchange not laid whole is its receipt.
        let form = n.turn_id.as_deref().and_then(|t| window.get(t));
        if is_result(&n) && form.is_some_and(|f| *f != Form::Whole) {
            continue;
        }
        front.add(&n.id, &n.session_id)?;
    }
    // The renderer that laid the pieces beside the window says which of an exchange's words it kept.
    let text = crate::view::wire_text::TextRenderer {
        store,
        kernel: None,
        sessions: None,
        zone: &crate::recall::stamp::system,
        since: None,
    };
    for s in &view.shown {
        let r = &s.piece.range;
        match &r.space {
            Space::Exchanges { .. } if s.piece.slot != Slot::Here => {
                for id in text.nodes_laid(&s.piece, s.form)? {
                    if let Some((_, n)) = store.get_node(&id)? {
                        front.add(&id, &n.session_id)?;
                    }
                }
            }
            Space::Folds { .. } => {
                for (id, sid) in folded(store, &r.first.id)? {
                    front.add(&id, &sid)?;
                }
            }
            Space::Recalled { session, node } => front.add(node, session)?,
            _ => {}
        }
    }
    Ok(front.out)
}

/// What stands in front of the model, as it is gathered.
struct Front<'a> {
    store: &'a Store,
    session: &'a str,
    own: &'a Transcript,
    held: HashSet<&'a str>,
    flag: Flag,
    gone: HashSet<String>,
    seen: BTreeSet<String>,
    out: Vec<Label>,
}

impl<'a> Front<'a> {
    fn new(store: &'a Store, session: &'a str, own: &'a Transcript, flag: Flag) -> Self {
        Self {
            store,
            session,
            own,
            held: own.iter().map(|(_, n)| n.id.as_str()).collect(),
            flag,
            gone: HashSet::new(),
            seen: BTreeSet::new(),
            out: Vec::new(),
        }
    }

    /// The turn's own nodes that its newest request held, and the notes the request lays between its exchanges
    /// (`window`'s, by turn). The model's newest answer ends them: what a call of it brought came after the request.
    fn own(&mut self, turn: &str, window: &HashSet<&str>) -> anyhow::Result<()> {
        let notes = crate::compiler::view::between::notes(self.own, turn, window);
        let ours = |n: &crate::stub::Stub| n.turn_id.as_deref() == Some(turn);
        let answer = (self.own.iter())
            .rposition(|(_, n)| ours(n) && n.kind == crate::stub::Kind::AssistantMessage);
        for (_, n) in &self.own[..answer.unwrap_or(self.own.len())] {
            if n.turn_id.as_deref() == Some(turn) || notes.contains(&n.id) {
                self.add(&n.id, &n.session_id)?;
            }
        }
        Ok(())
    }

    /// `node`, written in `home`: its label, when it stands for this conversation (a fork holds its source's items) or,
    /// for an item this one does not hold, for its own.
    fn add(&mut self, node: &str, home: &str) -> anyhow::Result<()> {
        if self.gone.contains(node) || !self.seen.insert(node.to_string()) {
            return Ok(());
        }
        let reader = match self.held.contains(node) {
            true => self.session,
            false => home,
        };
        let label = super::standing(self.store, node, reader, self.flag)?;
        self.out.extend(label);
        Ok(())
    }
}

fn is_result(n: &Node) -> bool {
    matches!(n.body, Body::ToolResult { .. })
}

/// The nodes the fold `id` was made of, each with its session; each session read once.
fn folded(store: &Store, id: &str) -> anyhow::Result<Vec<(String, String)>> {
    let Some(fold) = crate::ladder::fold::node(store, id)? else {
        return Ok(Vec::new());
    };
    let mut by: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for turn in fold.exchanges {
        if let Some(ex) = crate::exchange::exchange(store, &turn)? {
            by.entry(ex.session_id).or_default().insert(turn);
        }
    }
    let mut out = Vec::new();
    for (sid, turns) in by {
        for (_, n) in store.transcript(&sid)?.iter() {
            if n.turn_id.as_deref().is_some_and(|t| turns.contains(t)) {
                out.push((n.id.clone(), sid.clone()));
            }
        }
    }
    Ok(out)
}

/// The labelled items a fold was made from: a summary has no label of its own, and this is what an inspector shows
/// beside it.
pub fn of_fold(store: &Store, fold: &str) -> anyhow::Result<Vec<String>> {
    let mut out = Vec::new();
    for (node, sid) in folded(store, fold)? {
        let (item, flags) = super::of_item(store, &node, &sid)?;
        let r = super::Reading {
            session: &sid,
            flags: &flags,
        };
        if item.is_some_and(|i| Flag::ALL.into_iter().any(|f| i.stands(f, r))) {
            out.push(node);
        }
    }
    Ok(out)
}
