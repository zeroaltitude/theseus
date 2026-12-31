//! The labelled items in front of the model (build 316): what a notice may name when a call is made while an item that
//! seems to steer is in the context of the very request that made it. Read from what that request was
//! built of (its view record and its compilation), never from the conversation: an item it did not
//! carry is not among them, and neither is a result that stands there only as Theseus's own receipt.
//!
//! Every item laid is asked for its own record, so nothing is missed for being old or for others being newer. That is a
//! few keyed reads an item, over a window's exchanges and every exchange a fold stands for: work for a card or a notice,
//! never for every call.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use anyhow::Context as _;

use crate::content::{Flag, Label};
use crate::node::{Body, Node};
use crate::store::{Store, Transcript};
use crate::stub::{Kind, Stub};
use crate::view::{record, Form, Slot, Space};

/// The labels of `flag` that stand on items in the context of the request that brought the call `correlation_id`, each
/// once (see [`Asked`] for what that request held). The call says which request: it may run after his yes, in a turn of
/// its own, or behind later steps of its turn, and what came meanwhile was not in front of the model when it asked.
///
/// An error is one the caller must not read as "none".
pub fn standing_at(
    store: &Store,
    session: &str,
    correlation_id: &str,
    flag: Flag,
) -> anyhow::Result<Vec<Label>> {
    let own = store.transcript(session)?;
    // The answer the call's own node names, never the turn that runs it: after his yes a new turn runs the rest of an
    // older answer's calls.
    let made_by = |n: &Stub| match (n.kind == Kind::ToolCall).then(|| n.node())?.body {
        Body::ToolCall {
            correlation_id: Some(ref c),
            ref assistant_node,
            ..
        } if c == correlation_id => Some(assistant_node.clone()),
        _ => None,
    };
    let answer = (own.iter().rev())
        .find_map(|(_, n)| made_by(n))
        .context("the call's node is not there")?;
    let at = (own.iter())
        .rposition(|(_, n)| n.id == answer)
        .context("the answer that made the call is not there")?;
    let turn =
        (own[at].1.turn_id.clone()).context("the answer that made the call names no turn")?;
    Asked::by(&own, &turn, Some(at)).labels(store, session, &own, flag)
}

/// [`standing_at`], for the newest request of `turn`: the one its newest answer came to, or, before any, the one its
/// input opens.
pub fn standing_in(
    store: &Store,
    session: &str,
    turn: &str,
    flag: Flag,
) -> anyhow::Result<Vec<Label>> {
    let own = store.transcript(session)?;
    Asked::by(&own, turn, answer_of(&own, turn)).labels(store, session, &own, flag)
}

/// Where the newest answer of `turn` stands in `nodes`.
fn answer_of(nodes: &[(u64, Stub)], turn: &str) -> Option<usize> {
    (nodes.iter())
        .rposition(|(_, n)| n.kind == Kind::AssistantMessage && n.turn_id.as_deref() == Some(turn))
}

/// One request of a turn, by what it held:
///
/// - what the turn itself had taken in and read by then (a result that a call of the answer to it brought is in no
///   request yet), and the notes and the brief written into the conversation before the turn;
/// - the window's items, and those of an exchange laid as text, each in the form it was laid in;
/// - what a summary (a fold) was made of;
/// - a recalled item.
struct Asked<'a> {
    turn: &'a str,
    /// How many of the conversation's nodes stood when it was sent.
    until: usize,
    /// The compilation its answer names; none for one whose answer names none.
    compilation: Option<String>,
}

impl<'a> Asked<'a> {
    /// The request that the answer at `answer` of `own` came to; with no answer, the one that is next.
    fn by(own: &[(u64, Stub)], turn: &'a str, answer: Option<usize>) -> Self {
        let compilation = answer.and_then(|i| match &own[i].1.node().body {
            Body::AssistantMessage { compilation_id, .. } => compilation_id.clone(),
            _ => None,
        });
        Self {
            turn,
            until: answer.unwrap_or(own.len()),
            compilation,
        }
    }

    /// The view it was built from: the one its compilation names, else the turn's newest.
    fn view(&self, store: &Store) -> anyhow::Result<Option<record::ViewRecord>> {
        if let Some(c) = &self.compilation {
            let view = record::read(store, c)?.context("the view of the request is not there")?;
            return Ok(Some(view));
        }
        let (mut views, unread) = record::of_turn_unread(store, self.turn)?;
        anyhow::ensure!(
            unread.is_empty(),
            "a view of the turn does not read: {unread:?}"
        );
        Ok(views.pop())
    }

    fn labels(
        &self,
        store: &Store,
        session: &str,
        own: &Transcript,
        flag: Flag,
    ) -> anyhow::Result<Vec<Label>> {
        let mut front = Front::new(store, session, own, flag);
        let Some(view) = self.view(store)? else {
            front.own(self, &HashSet::new())?;
            return Ok(front.out);
        };
        front.laid(self, &view)?;
        Ok(front.out)
    }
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

    /// What the request `asked` laid of its `view`, and the conversation's own.
    fn laid(&mut self, asked: &Asked<'_>, view: &record::ViewRecord) -> anyhow::Result<()> {
        let sent = (self.store.get_compilation(&view.compilation)?)
            .context("the compilation of the request's view is not there")?;
        // What a clearing pass turned into its one-line stand-in, and the window's exchanges by the form each was laid in.
        self.gone = crate::compiler::clearing::drops(sent.budget.as_ref())
            .filter_map(|d| d.node_id.clone())
            .collect();
        let window: BTreeMap<&str, Form> = (view.shown.iter())
            .filter(|s| s.piece.slot == Slot::Here)
            .filter(|s| matches!(s.piece.range.space, Space::Exchanges { .. }))
            .map(|s| (s.piece.range.first.id.as_str(), s.form))
            .collect();
        self.own(asked, &window.keys().copied().collect())?;
        for id in &sent.includes {
            let Some((_, n)) = self.store.get_node(id)? else {
                continue;
            };
            // A result of an exchange not laid whole is its receipt.
            let form = n.turn_id.as_deref().and_then(|t| window.get(t));
            if is_result(&n) && form.is_some_and(|f| *f != Form::Whole) {
                continue;
            }
            self.add(&n.id, &n.session_id)?;
        }
        // The renderer that laid the pieces beside the window says which of an exchange's words it kept.
        let text = crate::view::wire_text::TextRenderer {
            store: self.store,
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
                        if let Some((_, n)) = self.store.get_node(&id)? {
                            self.add(&id, &n.session_id)?;
                        }
                    }
                }
                Space::Folds { .. } => {
                    for (id, sid) in folded(self.store, &r.first.id)? {
                        self.add(&id, &sid)?;
                    }
                }
                Space::Recalled { session, node } => self.add(node, session)?,
                _ => {}
            }
        }
        Ok(())
    }

    /// The turn's own nodes that the request held, and the notes it laid between its exchanges (`window`'s, by turn).
    fn own(&mut self, asked: &Asked<'_>, window: &HashSet<&str>) -> anyhow::Result<()> {
        let before = &self.own[..asked.until];
        let notes = crate::compiler::view::between::notes(before, asked.turn, window);
        for (_, n) in before {
            if n.turn_id.as_deref() == Some(asked.turn) || notes.contains(&n.id) {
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
