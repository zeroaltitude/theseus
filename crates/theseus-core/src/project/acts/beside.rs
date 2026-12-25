//! The acts on what a task has beside its record (`project/more.rs`): its priority, start, notes and links; his order of a
//! place; and that a project has Theseus take its next task by itself, with his yes to each task that is meant. The rule, the
//! check and the frame are the parent's.

use std::collections::BTreeMap;

use theseus_protocol::plan::{self as wire, PlanAct, PlanMore, Takes};
use theseus_protocol::plan_more::MorePatch;
use theseus_protocol::stage::{self, ToDo};
use theseus_protocol::tasks::{TaskKind, TaskRecord};

use super::{broken, doing, named, no, Desk, Doing, Hand, No, World, Written};
use crate::project::doing::Taken;
use crate::project::kept::{marks, meta, Undoing, MARKS};
use crate::project::more::{self, Beside, Order};
use crate::project::next;
use crate::project::planned::{by_id, planned};
use crate::task_graph as graph;

/// The most tasks Theseus works on at once for one project.
const MOST_AT_ONCE: u32 = 8;

impl Desk<'_> {
    /// What `id` has beside its record, as this act has it so far.
    pub(super) fn beside(&self, id: &str) -> Result<PlanMore, No> {
        match self.more.get(id) {
            Some(m) => Ok(m.clone()),
            None => more::get(self.w.store, id).map_err(broken),
        }
    }

    /// `p` in what `id` has beside its record.
    pub(super) fn patch_more(&mut self, id: &str, p: &MorePatch) -> Result<(), No> {
        if p.is_empty() {
            return Ok(());
        }
        let t = self.get(id)?;
        if t.kind != TaskKind::Item && (p.priority.is_some() || p.start.is_some()) {
            return no("a task has a priority and a start; a milestone and a project have a date");
        }
        let was = self.beside(id)?;
        let now = more::patched(&was, p, self.w.when)?;
        let due = self.get(id)?.due_at_ms;
        if p.start.is_some() && now.start_at_ms.zip(due).is_some_and(|(s, d)| s > d) {
            return no(format!(
                "{} would begin after the day it is due",
                named(self.get(id)?)
            ));
        }
        // The later word wins: what he gives a priority goes by that, and not by where it stood.
        if now.priority != was.priority {
            self.leave_order(id)?;
        }
        // Whose words its notes and links hold now: a run is told them, with the labels of where they came from.
        let noted = (&was.notes, &was.links) != (&now.notes, &now.links);
        if let Some((session, _)) = self.hand.turn.clone().filter(|_| noted) {
            let mut m = match self.marks.get(id) {
                Some(m) => m.clone(),
                None => marks(self.w.store, id).map_err(broken)?,
            };
            if !m.noted_by.contains(&session) {
                m.noted_by.push(session);
                self.marks.insert(id.into(), m);
            }
        }
        if now != was {
            self.more.insert(id.into(), now);
        }
        Ok(())
    }

    // -------------------------------------------------- his order

    fn place_now(&self, id: &str) -> Result<String, No> {
        let t = self.get(id)?;
        Ok(next::place_of(t, &|p| by_id(&self.now, p)))
    }

    /// His order of `place`, as this act has it so far.
    fn order_in(&self, place: &str) -> Result<Order, No> {
        match self.orders.get(place) {
            Some(o) => Ok(o.clone()),
            None => more::order_of(self.w.store, place).map_err(broken),
        }
    }

    /// `ids` as his order of `place` from now on.
    fn orders_now(&mut self, place: &str, ids: Vec<String>) -> Result<(), No> {
        let stored = more::order_of(self.w.store, place).map_err(broken)?;
        let rev = stored.rev + 1;
        self.orders.insert(place.into(), Order { rev, ids });
        Ok(())
    }

    /// `id` stands in his order no more; whether it did.
    fn leave_order(&mut self, id: &str) -> Result<bool, No> {
        let place = self.place_now(id)?;
        let mut ids = self.order_in(&place)?.ids;
        let had = ids.len();
        ids.retain(|x| x != id);
        let left = ids.len() != had;
        if left {
            self.orders_now(&place, ids)?;
        }
        Ok(left)
    }

    /// `id` is part of `parent` from now on. Where that is another place, it and what is under it stand in the order of the old
    /// one no more; and by his own hand it is a yes to them there, for a project's next task: he put them where Theseus takes
    /// them.
    pub(super) fn goes_to(&mut self, id: &str, parent: Option<String>) -> Result<(), No> {
        let under: Vec<String> = (graph::subtree(&self.now, id).into_iter())
            .filter(|t| t.session.is_none() && !t.state.is_closed())
            .map(|t| t.id.clone())
            .collect();
        let was = self.place_now(id)?;
        let mut to = self.get(id)?.clone();
        to.parent.clone_from(&parent);
        let other = next::place_of(&to, &|p| by_id(&self.now, p)) != was;
        for t in under.iter().filter(|_| other) {
            self.leave_order(t)?;
        }
        self.at(id)?.parent = parent;
        if self.hand.his {
            self.yes.extend(under);
        }
        Ok(())
    }

    /// Where `id` stands in his order: right before or after another, in what that one is in. Everything that stood above it is
    /// in his order with it, so that what he saw is what stays; what stood below goes on by priority and date.
    pub(super) fn ordered(
        &mut self,
        id: &str,
        (before, after): (Option<&str>, Option<&str>),
    ) -> Result<(), No> {
        self.open(id)?;
        if self.get(id)?.kind != TaskKind::Item {
            return no("a task is put in order; a milestone goes by its date");
        }
        let Some(by) = before.or(after) else {
            if self.leave_order(id)? {
                let what = "in the order of priority and date again".to_string();
                self.placed.insert(id.into(), what);
            }
            return Ok(());
        };
        if before.is_some() && after.is_some() {
            return no("say `before` or `after`, and not both");
        }
        if by == id {
            return no("a task does not stand before or after itself");
        }
        self.open(by)?;
        if self.get(by)?.kind != TaskKind::Item {
            return no(
                "a task is put before or after a task: move it into a milestone or a project",
            );
        }
        self.take_up(by)?;
        self.take_up(id)?;
        let parent = self.get(by)?.parent.clone();
        if self.get(id)?.parent != parent {
            self.goes_to(id, parent)?;
        }
        let place = self.place_now(by)?;
        let beside = Beside::read(self.w.store).map_err(broken)?;
        let beside = beside.with(&self.more, &self.orders);
        let mut all = next::ordered(&self.now, &beside, Some(&place));
        // The last that stood in his order already stays in it, and so does all above it.
        let had = (all.iter())
            .rposition(|x| x != id && beside.hand(&place, x).is_some())
            .map(|i| all[i].clone());
        all.retain(|x| x != id);
        let Some(at) = all.iter().position(|x| x == by) else {
            return no(format!(
                "{} stands in no order of yours",
                named(self.get(by)?)
            ));
        };
        all.insert(at + usize::from(after.is_some()), id.to_string());
        let last = [Some(id.to_string()), had];
        let last = (last.iter().flatten())
            .filter_map(|x| all.iter().position(|y| y == x))
            .max()
            .unwrap_or(0);
        all.truncate(last + 1);
        self.orders_now(&place, all)?;
        let side = if after.is_some() { "after" } else { "before" };
        let what = format!("right {side} {} in your order now", named(self.get(by)?));
        self.placed.insert(id.into(), what);
        Ok(())
    }

    /// His orders that an undo gives back: each that nobody has changed since the act. Whether any was.
    pub(super) fn orders_back(&mut self, u: &Undoing) -> Result<bool, No> {
        let mut back = false;
        for (place, (was, now)) in &u.orders {
            if self.order_in(place)?.rev == now.rev && was.ids != now.ids {
                self.orders_now(place, was.ids.clone())?;
                back = true;
            }
        }
        if back {
            for id in u.placed.keys().filter(|id| by_id(&self.now, id).is_some()) {
                self.placed.insert(id.clone(), String::new());
            }
        }
        Ok(back)
    }

    /// Whether where it stands in his order is all that this act changed of `t`: that is no change of the task itself.
    pub(super) fn only_placed(&self, t: &TaskRecord) -> bool {
        self.placed.contains_key(&t.id)
            && !self.more.contains_key(&t.id)
            && by_id(&self.was, &t.id) == Some(t)
    }

    // -------------------------------------------------- a project's next task, by itself

    /// That Theseus takes the next task of `id` by itself, or does so no more: his own hand alone, both ways. A new budget is a
    /// yes to every task that is open there now and nobody's: he was shown them.
    pub(super) fn takes(&mut self, a: &PlanAct) -> Result<(), No> {
        let PlanAct::Take {
            id,
            budget_usd,
            at_once,
            tasks,
        } = a
        else {
            unreachable!("asked for Take alone")
        };
        if !self.hand.his {
            return Err(No::NotHis(
                "Only the owner has Theseus take a project's next task by itself, or not any more, by his own hand. Nothing \
                 changed."
                    .into(),
            ));
        }
        self.open(id)?;
        let mut m = self.beside(id)?;
        let had = m.takes.take();
        // The same press twice gives one budget.
        if had.as_ref().is_some_and(|t| t.id == self.w.key) {
            return Ok(());
        }
        let many = at_once.or(had.as_ref().map(|t| t.at_once)).unwrap_or(1);
        if !(1..=MOST_AT_ONCE).contains(&many) {
            return no(format!("1 to {MOST_AT_ONCE} tasks at a time"));
        }
        m.takes = match (budget_usd, had) {
            (Some(b), _) if !(b.is_finite() && *b >= 0.01) => {
                return no("a budget is at least one cent")
            }
            (Some(b), _) => {
                let there: Vec<String> = (graph::subtree(&self.now, id).into_iter())
                    .filter(|t| t.kind == TaskKind::Item && !t.state.is_closed())
                    .filter(|t| ToDo::of(&t.owner) == ToDo::Unsaid && planned(&self.now, t))
                    .map(|t| t.id.clone())
                    .filter(|t| tasks.as_ref().is_none_or(|shown| shown.contains(t)))
                    .collect();
                self.yes.extend(there);
                Some(Takes {
                    id: self.w.key.clone(),
                    budget_micros: theseus_kernel::usd_to_micros(*b),
                    at_once: many,
                    at_ms: self.w.now_ms,
                })
            }
            // How many at once, and nothing else.
            (None, Some(had)) if at_once.is_some() => Some(Takes {
                at_once: many,
                ..had
            }),
            (None, None) if at_once.is_some() => {
                return no("say what it may spend in all: a budget in dollars")
            }
            (None, None) => {
                return no(format!(
                    "Theseus does not take the tasks of {} by itself",
                    named(self.get(id)?)
                ))
            }
            (None, Some(_)) => None,
        };
        self.more.insert(id.clone(), m);
        Ok(())
    }

    /// What this act writes beside the records: what changed of what the tasks have there, his orders, and his yes to tasks
    /// that the act changes in nothing else.
    pub(super) fn beside_metas(&self, out: &mut Written, now: &Undoing) -> Result<(), No> {
        for (id, m) in &self.more {
            out.metas.push(more::record(id, m).map_err(broken)?);
        }
        for (place, o) in &self.orders {
            out.metas
                .push(more::order_record(place, o).map_err(broken)?);
        }
        for id in (self.yes.iter()).filter(|id| !now.entries.iter().any(|e| e.id == **id)) {
            let mut m = marks(self.w.store, id).map_err(broken)?;
            m.yes = Some(self.yes_to(self.get(id)?, &self.beside(id)?));
            out.metas
                .push(meta(&format!("{MARKS}{id}"), &m).map_err(broken)?);
        }
        Ok(())
    }

    /// His orders before this act and after it, for its undo, and what was put in them.
    pub(super) fn orders_changed(&self, into: &mut Undoing) -> Result<(), No> {
        for (place, now) in &self.orders {
            let was = more::order_of(self.w.store, place).map_err(broken)?;
            if was.ids != now.ids {
                into.orders.insert(place.clone(), (was, now.clone()));
            }
        }
        into.placed = self.placed.clone();
        Ok(())
    }
}

/// `task` taken for its project `of`, whose next one it is, with `budget` out of what the project gave: Theseus's from now on,
/// in its turn. It is what he let the project do, and no change he has to be told of: he is told what came of it.
pub fn take_next(
    w: &World<'_>,
    tasks: Vec<TaskRecord>,
    (task, of, budget_micros): (&str, &Taken, u64),
    hand: &Hand,
) -> Result<Written, No> {
    let mut d = Desk::new(w, tasks, hand, &super::Asked::default());
    d.quiet = true;
    let title = named(d.get(&of.project)?);
    let entry = d.note("taken in its turn", Some(&format!("the next of {title}")));
    let t = d.at(task)?;
    t.owner = stage::THESEUS.into();
    t.evidence.push(entry);
    let kept = Doing {
        at_ms: w.now_ms,
        budget_micros: Some(budget_micros),
        settled: true,
        taken: Some(of.clone()),
        ..Doing::default()
    };
    d.doing.insert(task.into(), kept);
    d.check()?;
    d.done(None, &[])
}

/// What a run has spent goes to the budget its task came out of, whichever the project has by now.
pub(super) fn spent_of(
    d: &Desk<'_>,
    kept: &doing::Doing,
    spent: u64,
) -> Result<Option<theseus_store::NewRecord>, No> {
    let Some(of) = kept.taken.as_ref().filter(|_| spent > 0) else {
        return Ok(None);
    };
    let had = more::pot(d.w.store, &of.budget).map_err(broken)?;
    more::pot_record(&of.budget, had.saturating_add(spent))
        .map(Some)
        .map_err(broken)
}

/// The lines for what was put in his order, one each.
pub(super) fn placed_lines(
    placed: &BTreeMap<String, String>,
    title: &dyn Fn(&str) -> Option<String>,
) -> Vec<wire::PlanLine> {
    (placed.iter())
        .filter(|(_, what)| !what.is_empty())
        .filter_map(|(id, what)| {
            Some(wire::PlanLine {
                what: what.clone(),
                titles: vec![title(id)?],
                ids: vec![id.clone()],
            })
        })
        .collect()
}
