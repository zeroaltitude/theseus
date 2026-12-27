//! What the board keeps in sight though what it hangs from is quiet or over (issues 155 and 156), each with everything
//! above it:
//!
//! - **what waits for the owner**: a failure he has not dismissed, however old, under a conversation at rest or a task
//!   that ended. The snapshot used to list a root only for what needed him or worked by the rollup, which counts a
//!   failure apart, so after a reload or a restart no surface showed it and there was nothing to dismiss;
//! - **a paused task**: held by the owner, so he can let it go on or end it (issue 40);
//! - **the roles of a panel that lives**: a role that reported stays with its panel until the panel ends;
//! - **the newest finished tasks** the owner has not reviewed, as many as the watch asks.
//!
//! What he cleared (`list.clear`) is kept by none of the last two.
//!
//! A panel is kept whole or not at all: a role kept for any of these brings the others, whatever they ended as, so a group
//! never shows some of its roles as if they were all, nor what they cost as if it were the whole.

use std::collections::{HashMap, HashSet};

use theseus_protocol::work::{WorkKind, WorkView};
use theseus_protocol::Level;

use super::{Dirty, Scope, WorkBoard};
use crate::ledger::LedgerRow;
use crate::Core;

/// Whether `v` stays in sight whatever is above it, and on the board whatever its root has ended.
pub(super) fn stays(v: &WorkView) -> bool {
    if v.attention.level == Level::NeedsYou {
        return true;
    }
    let task = v.kind == WorkKind::Task;
    let lives = v.panel.as_ref().is_some_and(|p| p.ended.is_none());
    task && ((v.paused && !v.state.ended()) || (lives && v.cleared_at_ms.is_none()))
}

/// Whether `v` holds what is above it in sight: it stays, or it is a task that works.
fn holds(v: &WorkView) -> bool {
    stays(v) || (v.kind == WorkKind::Task && v.state.working())
}

impl WorkBoard {
    /// The ids a snapshot under `scope` keeps beside what is under way, each with all that is above it.
    pub(super) fn kept(&self, ended: usize, scope: &Scope) -> HashSet<&str> {
        let seen = |v: &&WorkView| scope.sees(&v.root) || scope.sees(&v.id);
        let mut keep: Vec<&WorkView> = (self.views.values())
            .filter(|v| holds(v))
            .filter(seen)
            .collect();
        // None asked for, none looked for: the pruning asks for none, at a step that ends a task.
        let all = (self.views.values()).take(if ended == 0 { 0 } else { usize::MAX });
        let mut over: Vec<&WorkView> = all
            .filter(|v| v.kind == WorkKind::Task && v.state.ended() && v.cleared_at_ms.is_none())
            .filter(seen)
            .collect();
        over.sort_by_key(|v| {
            (
                std::cmp::Reverse(v.ended_at_ms.unwrap_or(v.at_ms)),
                v.id.clone(),
            )
        });
        keep.extend(over.into_iter().take(ended));
        self.with_above(keep, seen)
    }

    /// The ids of `keep`, each with all that is above it, and with the other roles of every panel met on the way.
    fn with_above<'a>(
        &'a self,
        mut keep: Vec<&'a WorkView>,
        seen: impl Fn(&&'a WorkView) -> bool,
    ) -> HashSet<&'a str> {
        let mut roles: HashMap<&str, Vec<&WorkView>> = HashMap::new();
        for v in self.views.values().filter(seen) {
            if let Some(p) = &v.panel {
                roles.entry(p.id.as_str()).or_default().push(v);
            }
        }
        let mut out: HashSet<&str> = HashSet::new();
        while let Some(v) = keep.pop() {
            let mut at = Some(v);
            while let Some(x) = at {
                if !out.insert(x.id.as_str()) {
                    break;
                }
                let others = (x.panel.as_ref()).and_then(|p| roles.remove(p.id.as_str()));
                keep.extend(others.into_iter().flatten());
                at = x.parent.as_deref().and_then(|p| self.views.get(p));
            }
        }
        out
    }

    /// The ids that leave the board of `ended` (when each ended, its id), the oldest first, so that `most` stay beside those
    /// that are kept. A panel leaves whole, when the last of its roles would, and what one that stays hangs from stays with
    /// it: a view takes all that is below it as it leaves, and a task that had just ended went so, its end told to no one.
    pub(super) fn leaving(&self, mut ended: Vec<(u64, String)>, most: usize) -> Vec<String> {
        if ended.len() <= most {
            return Vec::new();
        }
        let kept = self.kept(0, &Scope::default());
        ended.retain(|(_, id)| !kept.contains(id.as_str()));
        ended.sort();
        let stay = ended.split_off(ended.len().saturating_sub(most));
        let stay = stay.iter().filter_map(|(_, id)| self.views.get(id));
        let held = self.with_above(stay.collect(), |_| true);
        (ended.into_iter().map(|(_, id)| id))
            .filter(|id| !held.contains(id.as_str()))
            .collect()
    }

    /// A panel's step: the place of each of its tasks, read again.
    pub(super) fn take_panels(&mut self, core: &Core, rows: &[LedgerRow], d: &mut Dirty) {
        for r in rows.iter().filter(|r| r.kind == "task.panel") {
            let Some(p) = r.data["panel"]
                .as_str()
                .and_then(|id| crate::task_panel::read(&core.store, id))
            else {
                continue;
            };
            for (exec, part) in p.parts() {
                if let Some(e) = self.execs.get_mut(&exec) {
                    e.panel = Some(part);
                    d.execs.insert(exec);
                }
            }
        }
    }
}
