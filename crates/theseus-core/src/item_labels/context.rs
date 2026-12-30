//! The labelled items in front of the model (build 316): what a notice may name when a call is made while an item that
//! seems to steer is in the context of the very request that made it. Read from the items and from the turn's own view
//! record, never from the conversation: an item no request of this turn carries is not among them.

use std::collections::BTreeSet;

use crate::content::{Flag, Label};
use crate::exchange::{self, Exchange, Root};
use crate::node::Body;
use crate::store::Store;
use crate::view::{record, Form, Pos, Space};

/// The most exchanges with the label that are looked at, newest first.
const TOUCHES: usize = 256;

/// The labels of `flag` that stand on items in the context of `turn`'s newest request, each once:
///
/// - what this turn itself took in and read;
/// - an earlier exchange the view laid: every item of one laid whole, the messages alone of one laid as spoken words;
/// - a summary (a fold) made of an exchange that holds one;
/// - a recalled item.
///
/// An error is one the caller must not read as "none".
pub fn standing_in(
    store: &Store,
    session: &str,
    turn: &str,
    flag: Flag,
) -> anyhow::Result<Vec<Label>> {
    let mut out: Vec<Label> = Vec::new();
    let mut seen = BTreeSet::new();
    let mut add = |node: &str, sid: &str| -> anyhow::Result<()> {
        if seen.insert(node.to_string()) {
            out.extend(super::standing(store, node, sid, flag)?);
        }
        Ok(())
    };
    for (node, _) in items_of(store, session, turn)? {
        add(&node, session)?;
    }
    let Some(view) = record::newest(store, turn)? else {
        return Ok(out);
    };
    let held = holding(store, flag)?;
    for s in &view.shown {
        let r = &s.piece.range;
        match &r.space {
            Space::Exchanges { place } => {
                let laid = |ex: &&Exchange| {
                    let at = Pos {
                        at_ms: ex.start_ms,
                        id: ex.turn_id.clone(),
                    };
                    ex.place == *place && r.first <= at && at <= r.last
                };
                for ex in held.iter().filter(laid) {
                    for (node, result) in items_of(store, &ex.session_id, &ex.turn_id)? {
                        if s.form == Form::Whole || !result {
                            add(&node, &ex.session_id)?;
                        }
                    }
                }
            }
            Space::Folds { .. } => {
                for ex in held_in_fold(store, &r.first.id, &held)? {
                    for (node, _) in items_of(store, &ex.session_id, &ex.turn_id)? {
                        add(&node, &ex.session_id)?;
                    }
                }
            }
            Space::Recalled { session, node } => add(node, session)?,
            _ => {}
        }
    }
    Ok(out)
}

/// The newest exchanges that hold a label of `flag`, by its touches: a view lays hundreds of exchanges, few hold one.
fn holding(store: &Store, flag: Flag) -> anyhow::Result<Vec<Exchange>> {
    let root = super::touch_root(flag);
    let mut out = Vec::new();
    for t in exchange::newest(store, Root::Thing(&root), TOUCHES)? {
        out.extend(exchange::exchange(store, &t.exchange)?);
    }
    Ok(out)
}

/// Those of `held` that the fold `id` stands for.
fn held_in_fold<'a>(
    store: &Store,
    id: &str,
    held: &'a [Exchange],
) -> anyhow::Result<Vec<&'a Exchange>> {
    let Some(fold) = crate::ladder::fold::node(store, id)? else {
        return Ok(Vec::new());
    };
    Ok((held.iter())
        .filter(|ex| fold.exchanges.contains(&ex.turn_id))
        .collect())
}

/// The nodes `turn` wrote in `session`, each with whether it is a tool's result.
fn items_of(store: &Store, session: &str, turn: &str) -> anyhow::Result<Vec<(String, bool)>> {
    Ok((store.session_nodes(session)?.into_iter())
        .filter(|(_, n)| n.turn_id.as_deref() == Some(turn))
        .map(|(_, n)| {
            let result = matches!(n.body, Body::ToolResult { .. });
            (n.id, result)
        })
        .collect())
}

/// The labelled items a fold was made from (the newest [`TOUCHES`] of each label looked at): a summary has no label of its
/// own, and this is what an inspector shows beside it.
pub fn of_fold(store: &Store, fold: &str) -> anyhow::Result<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for flag in Flag::ALL {
        let held = holding(store, flag)?;
        for ex in held_in_fold(store, fold, &held)? {
            for (node, _) in items_of(store, &ex.session_id, &ex.turn_id)? {
                let on = super::standing(store, &node, &ex.session_id, flag)?;
                if on.is_some() && !out.contains(&node) {
                    out.push(node);
                }
            }
        }
    }
    Ok(out)
}
