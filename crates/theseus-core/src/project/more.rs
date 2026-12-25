//! What the tasks have beside their records (`theseus_protocol::plan_more`), and his own order of them, in META:
//!
//! - `plan.more:<task>`: priority, a start, notes, links; of a project, that Theseus takes its next task by itself;
//! - `plan.order:<project, or tsk_inbox>`: the tasks he put in an order there, the first of them first;
//! - `plan.pot:<budget>`: what Theseus has spent of a budget that a project gave it. Each budget has its own, which only
//!   grows: no undo and no other budget touches it.
//!
//! The acts write them, in the frame of the act and into its undo (`acts.rs`, `kept.rs`); the pot is the engine's.

use std::collections::{BTreeMap, HashMap};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use theseus_protocol::plan_more::{MorePatch, PlanLink, PlanMore, Priority, MAX_LINKS, MAX_NOTES};
use theseus_store::{kinds, NewRecord, Store as _};

use super::kept::meta;
use crate::store::Store;

const MORE: &str = "plan.more:";
const ORDER: &str = "plan.order:";
const POT: &str = "plan.pot:";
/// The longest address of a link.
const MAX_URL: usize = 2000;

pub fn get(store: &Store, task: &str) -> Result<PlanMore> {
    Ok(store
        .get_meta(&format!("{MORE}{task}"))?
        .unwrap_or_default())
}

/// When `task` may begin. What cannot be read begins nothing: a day from now.
pub fn start_of(store: &Store, task: &str) -> Option<u64> {
    match get(store, task) {
        Ok(m) => m.start_at_ms,
        Err(e) => {
            tracing::warn!(error = %format!("{e:#}"), task, "when a task may begin was not read");
            Some(theseus_protocol::now_unix_ms() + super::week::DAY_MS)
        }
    }
}

pub fn record(task: &str, m: &PlanMore) -> Result<NewRecord> {
    meta(&format!("{MORE}{task}"), m)
}

/// His order of a place, and how often it was changed: an undo gives back only the one its act left.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Order {
    pub rev: u64,
    pub ids: Vec<String>,
}

pub fn order_of(store: &Store, place: &str) -> Result<Order> {
    Ok(store
        .get_meta(&format!("{ORDER}{place}"))?
        .unwrap_or_default())
}

pub fn order_record(place: &str, o: &Order) -> Result<NewRecord> {
    meta(&format!("{ORDER}{place}"), o)
}

/// What has been spent of the budget `id` (`Takes::id`); none for one that was never given.
pub fn pot_of(store: &Store, id: &str) -> Result<Option<u64>> {
    store.get_meta(&format!("{POT}{id}"))
}

pub fn pot(store: &Store, id: &str) -> Result<u64> {
    Ok(pot_of(store, id)?.unwrap_or_default())
}

pub fn pot_record(id: &str, spent_micros: u64) -> Result<NewRecord> {
    meta(&format!("{POT}{id}"), &spent_micros)
}

/// All of it, read once for a list.
#[derive(Debug, Clone, Default)]
pub struct Beside {
    more: HashMap<String, PlanMore>,
    orders: HashMap<String, Order>,
}

impl Beside {
    pub fn read(store: &Store) -> Result<Self> {
        let mut out = Self::default();
        for r in store.inner().latest_with_prefix(kinds::META, MORE)? {
            let m: PlanMore = r.decode()?;
            if let Some(id) = r.key.as_deref().and_then(|k| k.strip_prefix(MORE)) {
                if !m.is_empty() {
                    out.more.insert(id.to_string(), m);
                }
            }
        }
        for r in store.inner().latest_with_prefix(kinds::META, ORDER)? {
            if let Some(place) = r.key.as_deref().and_then(|k| k.strip_prefix(ORDER)) {
                out.orders.insert(place.to_string(), r.decode()?);
            }
        }
        Ok(out)
    }

    /// With what an act has changed of it and not written yet.
    pub(super) fn with(
        mut self,
        more: &BTreeMap<String, PlanMore>,
        orders: &BTreeMap<String, Order>,
    ) -> Self {
        self.more
            .extend(more.iter().map(|(k, v)| (k.clone(), v.clone())));
        self.orders
            .extend(orders.iter().map(|(k, v)| (k.clone(), v.clone())));
        self
    }

    pub fn of(&self, task: &str) -> Option<&PlanMore> {
        self.more.get(task)
    }

    /// Where he put `task` in the order of `place`.
    pub fn hand(&self, place: &str, task: &str) -> Option<usize> {
        let order = &self.orders.get(place)?.ids;
        order.iter().position(|id| id == task)
    }

    /// Whether any task is given to a running task or a panel.
    pub fn given_any(&self) -> bool {
        self.more.values().any(|m| m.given.is_some())
    }

    /// Whether any project has Theseus take its next task by itself.
    pub fn takes_any(&self) -> bool {
        self.more.values().any(|m| m.takes.is_some())
    }
}

/// What `p` makes of `was`; `when` reads a date's words.
pub fn patched(
    was: &PlanMore,
    p: &MorePatch,
    when: &dyn Fn(&str) -> Result<u64, String>,
) -> Result<PlanMore, String> {
    let mut m = was.clone();
    if let Some(w) = p.priority.as_deref().map(str::trim) {
        m.priority = match w {
            "" | "none" => None,
            w => Some(Priority::named(w).ok_or_else(|| {
                format!("a priority is `first`, `normal`, `later` or `none`, not `{w}`")
            })?),
        };
    }
    if let Some(w) = p.start.as_deref().map(str::trim) {
        m.start_at_ms = match w {
            "" | "none" => None,
            w => Some(when(w)?),
        };
    }
    if let Some(n) = &p.notes {
        if n.chars().count() > MAX_NOTES {
            return Err(format!("notes are at most {MAX_NOTES} characters"));
        }
        m.notes = Some(n.trim().to_string()).filter(|n| !n.is_empty());
    }
    if let Some(l) = &p.links {
        m.links = links(l)?;
    }
    Ok(m)
}

/// The links as they are kept: each address once.
fn links(raw: &[PlanLink]) -> Result<Vec<PlanLink>, String> {
    let mut out: Vec<PlanLink> = Vec::new();
    for l in raw {
        let url = l.url.trim();
        let web = url.starts_with("https://") || url.starts_with("http://");
        if !web || url.len() > MAX_URL || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(format!(
                "a link is a web address, whole (https://…): not `{}`",
                crate::scrub::safe::head(url, 80).0
            ));
        }
        if out.iter().any(|x| x.url == url) {
            continue;
        }
        let title = l.title.as_deref().map(str::trim).unwrap_or_default();
        if title.contains('\n') || title.chars().count() > super::items::MAX_TITLE {
            return Err("a link's title is one line".into());
        }
        out.push(PlanLink {
            url: url.to_string(),
            title: Some(title.to_string()).filter(|t| !t.is_empty()),
        });
    }
    if out.len() > MAX_LINKS {
        return Err(format!("a task has at most {MAX_LINKS} links"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn when(s: &str) -> Result<u64, String> {
        s.parse().map_err(|_| format!("no time: {s}"))
    }

    /// What is said changes, `none` and nothing clear, and the rest stays.
    #[test]
    fn a_patch_changes_what_it_names() {
        let p = |priority: Option<&str>, start: Option<&str>, notes: Option<&str>| MorePatch {
            priority: priority.map(Into::into),
            start: start.map(Into::into),
            notes: notes.map(Into::into),
            links: None,
            help: None,
            remind: None,
        };
        let a = patched(
            &PlanMore::default(),
            &p(Some("first"), Some("70"), Some(" bring the rope ")),
            &when,
        )
        .unwrap();
        assert_eq!(a.priority, Some(Priority::First));
        assert_eq!(a.start_at_ms, Some(70));
        assert_eq!(a.notes.as_deref(), Some("bring the rope"));
        let b = patched(&a, &p(Some("none"), None, Some("")), &when).unwrap();
        assert_eq!((b.priority, b.start_at_ms, b.notes), (None, Some(70), None));
        assert!(patched(&a, &p(Some("p1"), None, None), &when).is_err());
        assert!(patched(&a, &p(None, Some("soon"), None), &when).is_err());
    }

    /// A link is a whole web address, kept once.
    #[test]
    fn a_link_is_an_address() {
        let l = |u: &str| PlanLink {
            url: u.into(),
            title: Some(" ".into()),
        };
        let kept = links(&[
            l("https://harbour.example/a"),
            l(" https://harbour.example/a "),
        ]);
        assert_eq!(
            kept.unwrap(),
            [PlanLink {
                url: "https://harbour.example/a".into(),
                title: None
            }]
        );
        for bad in [
            "harbour.example",
            "javascript:alert(1)",
            "https://a b",
            "file:///etc",
        ] {
            assert!(links(&[l(bad)]).is_err(), "{bad}");
        }
    }
}
