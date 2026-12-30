//! The labelled items in front of the model (build 316): what a notice may name when a call is made while an item that
//! seems to steer is in the context of the very request that made it. Read from what the turn's newest request was
//! built of (its view record and its compilation), never from the conversation: an item no request of this turn
//! carries is not among them, and neither is a result that stands there only as Theseus's own receipt.
//!
//! Every item laid is asked for its own record, so nothing is missed for being old or for others being newer. That is a
//! keyed read an item, some hundreds for a full window: for a card or a notice, not for every call.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use anyhow::Context as _;

use crate::content::{Flag, Label};
use crate::node::{Body, Node};
use crate::store::{Store, Transcript};
use crate::view::{record, Form, Slot, Space};

/// The labels of `flag` that stand on items in the context of `turn`'s newest request, each once:
///
/// - what this turn itself took in and read, and the notes and the brief written into its conversation before it;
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
    let Some(view) = record::newest(store, turn)? else {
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
    for s in &view.shown {
        let r = &s.piece.range;
        match &r.space {
            Space::Exchanges { .. } if s.piece.slot != Slot::Here => {
                for (id, sid) in laid_as_text(store, &r.first.id, s.form)? {
                    front.add(&id, &sid)?;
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

    /// The turn's own nodes, and the notes the request lays between its exchanges (`window`'s, by turn).
    fn own(&mut self, turn: &str, window: &HashSet<&str>) -> anyhow::Result<()> {
        let notes = crate::compiler::view::between::notes(self.own, turn, window);
        for (_, n) in self.own {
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

/// The nodes of exchange `turn` whose own text `form` lays, each with its session.
fn laid_as_text(store: &Store, turn: &str, form: Form) -> anyhow::Result<Vec<(String, String)>> {
    let Some(ex) = crate::exchange::exchange(store, turn)? else {
        return Ok(Vec::new());
    };
    let nodes: Vec<Node> = (store.transcript(&ex.session_id)?.iter())
        .filter(|(_, n)| n.turn_id.as_deref() == Some(turn))
        .map(|(_, n)| (**n).clone())
        .collect();
    let laid = crate::view::text::forms::laid(&nodes, form);
    Ok((laid.into_iter())
        .map(|id| (id, ex.session_id.clone()))
        .collect())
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
