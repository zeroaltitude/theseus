//! Notes written into a session between its turns (issue 44, issue 46): a card's outcome told to the
//! conversation that asked, a thread's move, join, seal or home note, a brief, a text the owner published
//! there. Such a node has no turn, so no exchange holds it and the window never lays it; the transcript
//! sent it on every later turn, so a view turn sends the ones written since the oldest exchange of this
//! session that its window lays (since its previous turn when the window lays none), before its own
//! nodes. Imported history (its own kinds) stays out. A note once moved to a thread is sent as any other
//! (2026-11-22: nothing is withheld by a move).

use std::collections::HashSet;

use crate::node::Origin;
use crate::stub::{Kind, Stub};
use crate::wake_home::{is_told, told_as_read, TOLD_ROOM, TOLD_SENT};

/// The ids of the notes of `nodes` (a session's, in order) that `turn` sends: a person's or the harness's
/// message with no turn, after the first node of an exchange `window` lays (after the session's last node
/// of another turn when it lays none). Before a session's
/// first turn there are none: what precedes it is its opening (a task's brief and pieces), which the view
/// lays as the window's head (`turn::view_step::task`). What the owner was told here (`wake_home::is_told`) is
/// sent wherever it stands, before a first turn too, or his answer would be to nothing; of these only the newest few.
pub(crate) fn notes(nodes: &[(u64, Stub)], turn: &str, window: &HashSet<&str>) -> HashSet<String> {
    let note = |n: &Stub| n.turn_id.is_none() && n.kind == Kind::UserMessage;
    // By what the stub says first: a long session's messages are not decoded for it.
    let told = |n: &Stub| note(n) && n.origin == Origin::Harness && is_told(n);
    let mut read = 0;
    let few = (nodes.iter().rev())
        .filter(|(_, n)| told(n))
        .take(TOLD_SENT)
        .take_while(|(_, n)| {
            let newest = read == 0;
            read += told_as_read(n).len();
            newest || read <= TOLD_ROOM
        })
        .map(|(_, n)| n.id.clone());
    let Some(last) =
        (nodes.iter()).rposition(|(_, n)| n.turn_id.as_deref().is_some_and(|t| t != turn))
    else {
        return few.collect();
    };
    let laid = |n: &Stub| n.turn_id.as_deref().is_some_and(|t| window.contains(t));
    let since = (nodes.iter())
        .position(|(_, n)| laid(n))
        .unwrap_or(last + 1);
    nodes[since..]
        .iter()
        .filter(|(_, n)| note(n) && !told(n))
        .map(|(_, n)| n.id.clone())
        .chain(few)
        .collect()
}
