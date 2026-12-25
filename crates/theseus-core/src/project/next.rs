//! What comes next, read from the records: the facts of `theseus_protocol::next::order`, which is the one function that
//! orders open tasks, and whether the day of one is over. Lists, answers, the weekly review and the engine ask here.

use std::collections::HashMap;

use theseus_protocol::next::{order, Item};
use theseus_protocol::plan::INBOX;
use theseus_protocol::tasks::{TaskKind, TaskRecord};

use super::more::Beside;
use super::planned::{whose, Whose};

/// The tasks the order is of: his, open, and with no run of their own.
fn is_listed<'a>(t: &TaskRecord, get: &dyn Fn(&str) -> Option<&'a TaskRecord>) -> bool {
    t.kind == TaskKind::Item
        && t.session.is_none()
        && !t.state.is_closed()
        && whose(t, get, &|_| false) == Whose::His
}

/// What `t`'s order is kept for: its project, or the Inbox.
pub fn place_of<'a>(t: &TaskRecord, get: &dyn Fn(&str) -> Option<&'a TaskRecord>) -> String {
    let up = |t: &&'a TaskRecord| t.parent.as_deref().and_then(get);
    std::iter::successors(t.parent.as_deref().and_then(get), up)
        .take(64)
        .find(|x| x.kind == TaskKind::Project)
        .map_or(INBOX.to_string(), |p| p.id.clone())
}

/// `t`'s date, or that of the nearest thing it is part of that has one.
fn due_of<'a>(t: &TaskRecord, get: &dyn Fn(&str) -> Option<&'a TaskRecord>) -> Option<u64> {
    let up = |t: &&'a TaskRecord| t.parent.as_deref().and_then(get);
    t.due_at_ms.or_else(|| {
        std::iter::successors(t.parent.as_deref().and_then(get), up)
            .take(64)
            .find_map(|x| x.due_at_ms)
    })
}

/// The open tasks of `all`, by id, in the order of what comes next; with `place`, of that one alone.
pub fn ordered(all: &[TaskRecord], beside: &Beside, place: Option<&str>) -> Vec<String> {
    let by: HashMap<&str, &TaskRecord> = all.iter().map(|t| (t.id.as_str(), t)).collect();
    let get = |id: &str| by.get(id).copied();
    let items: Vec<Item> = (all.iter().filter(|t| is_listed(t, &get)))
        .map(|t| (t, place_of(t, &get)))
        .filter(|(_, at)| place.is_none_or(|p| p == at))
        .map(|(t, at)| Item {
            hand: beside.hand(&at, &t.id),
            place: at,
            priority: (beside.of(&t.id))
                .and_then(|m| m.priority)
                .unwrap_or_default(),
            due_ms: due_of(t, &get),
            created_ms: t.created_at_ms,
            id: t.id.clone(),
        })
        .collect();
    order(&items)
}

/// Whether the day that `due` is on is over: what is due today is not late.
pub fn day_over(due_ms: u64, now_ms: u64) -> bool {
    let day = |ms: u64| {
        let l = crate::wake::local(ms);
        (l.year, l.month, l.day)
    };
    day(due_ms) < day(now_ms)
}

/// Whether `t` is late: open, and its own day is over.
pub fn late(t: &TaskRecord, now_ms: u64) -> bool {
    !t.state.is_closed() && t.due_at_ms.is_some_and(|d| day_over(d, now_ms))
}

/// Of `ids`, in their order, those that are late.
pub fn late_of(all: &[TaskRecord], ids: &[String], now_ms: u64) -> Vec<String> {
    let by: HashMap<&str, &TaskRecord> = all.iter().map(|t| (t.id.as_str(), t)).collect();
    ids.iter()
        .filter(|id| by.get(id.as_str()).is_some_and(|t| late(t, now_ms)))
        .cloned()
        .collect()
}
