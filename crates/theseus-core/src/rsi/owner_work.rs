//! What the owner asked for, in records from before build 325: an item of the backlog could be taken up by a session of his
//! outside the loop, and is marked so. The loop goes on leaving such an item out; `self retry` gives it back. His work is
//! no item of the loop's any more: it is landed (`join::handed::asked`).

use theseus_protocol::tasks::TaskRecord;

use super::backlog;

/// The evidence that a session outside the loop has the item, by the owner's word: `owner-asked:<session>`.
pub(crate) const ASKED: &str = "owner-asked:";

/// Whether a session outside the loop has this item: its last word is the owner's ask, not his retry (which gives it to
/// the loop).
pub(crate) fn taken(t: &TaskRecord) -> bool {
    let word = t.evidence.iter().rev().find_map(|e| {
        if e.identity == backlog::attempts::RETRIED {
            return Some(false);
        }
        e.identity.starts_with(ASKED).then_some(true)
    });
    word == Some(true)
}
