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
use crate::project::given;
use crate::project::kept::{marks, meta, Side, Undoing, MARKS};
use crate::project::more::{self, Beside, Order};
use crate::project::next;
use crate::project::planned::{by_id, planned};
use crate::task_graph as graph;

/// The run or panel that had `task` has ended without closing it: it is the owner's again. The engine's, and no act to take
/// back.
pub fn came_back(
    w: &World<'_>,
    tasks: Vec<TaskRecord>,
    task: &str,
    hand: &Hand,
) -> Result<Written, No> {
    let mut d = Desk::new(w, tasks, hand, &super::Asked::default());
    d.quiet = true;
    d.has_no_more(task)?;
    let entry = d.note("given back", None);
    d.given_settled()?;
    d.at(task)?.evidence.push(entry);
    d.done(None, &[])
}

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

    /// That `id` does not begin after the day it is due.
    pub(super) fn begins_in_time(&self, id: &str) -> Result<(), No> {
        let t = self.get(id)?;
        let start = self.beside(id)?.start_at_ms;
        match start.zip(t.due_at_ms) {
            Some((s, d)) if s > d => {
                no(format!("{} would begin after the day it is due", named(t)))
            }
            _ => Ok(()),
        }
    }

    // -------------------------------------------------- given to a run or a panel

    /// `ids` go to the running task or panel that `to` names (`given.rs`): his own word alone. The tasks stay his by their
    /// records, so that they are his again when that has ended without them.
    pub(super) fn give(&mut self, ids: &[String], to: &str) -> Result<(), No> {
        if !self.hand.is_his_word() {
            return Err(No::NotHis(
                "Only the owner gives a task to a run or a panel, by his own hand or in his own words. Nothing changed.".into(),
            ));
        }
        let mut g = (self.w.taker)(to).map_err(No::Words)?;
        g.at_ms = self.w.now_ms;
        let run = graph::of_session(&g.to);
        for id in ids {
            self.open(id)?;
            self.not_held(id)?;
            let had = self.beside(id)?.given;
            if had.is_some_and(|h| h.to == g.to) {
                return no(format!("{} has {} already", g.said(), named(self.get(id)?)));
            }
            // What works on it already is not given it a second time.
            if graph::subtree(&self.now, id).iter().any(|t| t.id == run) {
                return no(format!(
                    "{} works on {} already",
                    g.said(),
                    named(self.get(id)?)
                ));
            }
            // That one could not finish it.
            let (mut parts, waits) = given::open_of(&self.now, self.get(id)?);
            parts.retain(|p| !ids.contains(&p.id));
            let list = |l: &[&TaskRecord]| {
                wire::listed(&l.iter().map(|t| t.title.clone()).collect::<Vec<_>>())
            };
            if !parts.is_empty() {
                return no(format!(
                    "{} has parts that are open: {}. Give those, or finish them first. Nothing changed.",
                    named(self.get(id)?),
                    list(&parts)
                ));
            }
            if !waits.is_empty() {
                return no(format!(
                    "{} waits for {}: give it when that is done, or take that off it first. Nothing changed.",
                    named(self.get(id)?),
                    list(&waits)
                ));
            }
            self.taken(id, "given to a run", self.hand.his)?;
            self.at(id)?.owner = stage::HIS.into();
            let mut m = self.beside(id)?;
            m.given = Some(g.clone());
            self.more.insert(id.clone(), m);
        }
        Ok(())
    }

    /// Whether `id` was given to the run in `session`, or to its panel, as this act found it.
    pub(super) fn was_given(&self, id: &str, session: &str) -> bool {
        let g = more::get(self.w.store, id).ok().and_then(|m| m.given);
        g.is_some_and(|g| given::is_with(self.w.store, &g, session))
    }

    /// What has ended is with nobody (an Undo of the end puts it back), and whoever had a task before this act, and has it no
    /// more, holds it no more.
    pub(super) fn given_settled(&mut self) -> Result<(), No> {
        let ids: Vec<String> = self.changed().iter().map(|t| t.id.clone()).collect();
        for id in ids {
            if self.get(&id)?.state.is_closed() {
                self.has_no_more(&id)?;
            }
            let had = more::get(self.w.store, &id).map_err(broken)?.given;
            let Some(had) =
                had.filter(|g| self.beside(&id).is_ok_and(|m| m.given.as_ref() != Some(g)))
            else {
                continue;
            };
            let holds = self.get(&id)?.claim.as_ref().map(|c| c.session.clone());
            if holds.is_some_and(|s| given::is_with(self.w.store, &had, &s)) {
                self.at(&id)?.claim = None;
            }
        }
        Ok(())
    }

    /// Where the run that has a task ends that, or hands it back, by this act, it is told nothing of it.
    fn given_known(&self, out: &mut Written) -> Result<(), No> {
        let Some((session, _)) = &self.hand.turn else {
            return Ok(());
        };
        let mut heard = given::Heard::read(self.w.store).map_err(broken)?;
        for t in self.changed() {
            let more = self.beside(&t.id)?;
            match t.state.is_closed() || more.given.is_none() {
                true => heard.knows(&t.id, session),
                false => heard.wrote(&t.id, session, given::mark(t, &more, &self.now, session)),
            }
        }
        out.metas.extend(heard.record().map_err(broken)?);
        Ok(())
    }

    /// Whoever had `id` has it no more.
    pub(super) fn has_no_more(&mut self, id: &str) -> Result<(), No> {
        let mut m = self.beside(id)?;
        if m.given.take().is_some() {
            self.more.insert(id.into(), m);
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
    /// one no more. By his own hand that is a yes to it there, for a project's next task, and to nothing under it that he was
    /// not shown; by another hand, what is Theseus's to do among them is asked about again.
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
        if other {
            let run = self.hand.turn.as_ref().map(|(s, _)| s.clone());
            for t in under.iter().filter(|_| run.is_some()) {
                if self.kept(t)?.at_work() == run.as_deref() {
                    return no("a run does not move its own task to another place");
                }
            }
            self.no_yes.extend(under.iter().cloned());
            if self.hand.his {
                self.says_yes([id.to_string()]);
            }
        }
        if other && !self.hand.is_his_word() {
            for t in &under {
                self.asks(t, doing::CHANGED)?;
            }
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
            // As a move there: what comes into a project starts as the project says.
            self.comes_into(id)?;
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

    /// He says yes to `ids`, as they are after this.
    pub(super) fn says_yes(&mut self, ids: impl IntoIterator<Item = String>) {
        for id in ids {
            self.no_yes.remove(&id);
            self.yes.insert(id);
        }
    }

    /// Whether his orders can be given back by an undo, all of them or none: only where all else it did is given back (`whole`)
    /// and nobody has changed any of them since; none where it changed none.
    pub(super) fn orders_same(&self, u: &Undoing, whole: bool) -> Result<Option<bool>, No> {
        let mut same = whole;
        let mut any = false;
        for (place, (_, now)) in u.orders.iter().filter(changed) {
            any = true;
            same &= self.order_in(place)?.rev == now.rev;
        }
        Ok(any.then_some(same))
    }

    /// Whether where `id` stands in his order, or what is in it does, is part of what this act did with it.
    pub(super) fn in_orders(&self, u: &Undoing, id: &str) -> bool {
        let has = |o: &Order, id: &str| o.ids.iter().any(|x| x == id);
        let out = |id: &str| {
            u.orders
                .values()
                .any(|(was, now)| has(was, id) && !has(now, id))
        };
        let under = graph::subtree(&self.now, id).into_iter();
        u.placed.contains_key(id) || out(id) || under.into_iter().any(|t| out(&t.id))
    }

    /// His orders given back where they can be (`same`). What was taken away or put elsewhere (`ids`) stands in the one it left no
    /// more, with all that is in it. Nothing that was put back has a yes; and what is Theseus's and is in another place now is
    /// asked about again.
    pub(super) fn orders_back(
        &mut self,
        u: &Undoing,
        same: Option<bool>,
        ids: &[String],
    ) -> Result<(), No> {
        for id in ids {
            let one = u.entries.iter().find(|e| e.id == *id);
            // Where it stood until now: it, and what is in it, stand in the order there no more.
            let old = by_id(&self.was, id).map(|t| next::place_of(t, &|p| by_id(&self.was, p)));
            let gone = by_id(&self.now, id).is_none_or(|t| t.state.is_closed());
            let moved = gone || old.as_ref() != Some(&self.place_now(id)?);
            // Its own yes goes; one to what is in it only where that is in another place now, or the budget is another.
            let deep = one
                .and_then(|e| e.before.as_ref().map(|b| (b, &e.after)))
                .is_none_or(|(was, now)| {
                    let shut = |s: &Side| s.state.is_closed();
                    let budget = |s: &Side| s.more.takes.as_ref().map(|t| t.id.clone());
                    moved || budget(was) != budget(now) || shut(was) != shut(now)
                });
            self.no_yes.insert(id.clone());
            if !deep {
                continue;
            }
            let under: Vec<(String, bool)> = (graph::subtree(&self.now, id).into_iter())
                .map(|t| (t.id.clone(), t.session.is_none() && !t.state.is_closed()))
                .collect();
            if let Some(old) = old.filter(|_| moved) {
                let mut order = self.order_in(&old)?.ids;
                let had = order.len();
                order.retain(|x| !under.iter().any(|(id, _)| id == x));
                if order.len() != had {
                    self.orders_now(&old, order)?;
                }
            }
            for (t, open) in under {
                if moved && open {
                    self.asks(&t, doing::AGAIN)?;
                }
                self.no_yes.insert(t);
            }
        }
        if same != Some(true) {
            return Ok(());
        }
        let theirs: Vec<_> = u.orders.iter().filter(changed).collect();
        for (place, (was, _)) in theirs {
            self.orders_now(place, was.ids.clone())?;
        }
        for id in u.placed.keys().filter(|id| by_id(&self.now, id).is_some()) {
            self.placed.insert(id.clone(), String::new());
        }
        Ok(())
    }

    /// Whether `u` took a budget away or put another in its place, which taking it back does not give again.
    pub(super) fn takes_no_more(&self, u: &Undoing) -> bool {
        u.entries.iter().any(|e| {
            let had = e.before.as_ref().is_some_and(|b| b.more.takes.is_some());
            let now = self.beside(&e.id).is_ok_and(|m| m.takes.is_some());
            had && !now
        })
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
        // One confirmation gives one budget, also when it comes again after that budget was replaced or taken away.
        if budget_usd.is_some()
            && (more::pot_of(self.w.store, &self.w.key).map_err(broken)?).is_some()
        {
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
                // A yes to those he was shown, as they were shown (their versions are asked first), and to no other that
                // stands there: also one that had a yes before.
                let there = (graph::subtree(&self.now, id).into_iter())
                    .filter(|t| t.kind == TaskKind::Item && !t.state.is_closed())
                    .filter(|t| ToDo::of(&t.owner) == ToDo::Unsaid && planned(&self.now, t));
                let shown = |t: &&TaskRecord| tasks.as_ref().is_none_or(|s| s.contains(&t.id));
                let (yes, no): (Vec<_>, Vec<_>) = there.partition(shown);
                let ids =
                    |v: Vec<&TaskRecord>| v.into_iter().map(|t| t.id.clone()).collect::<Vec<_>>();
                let (yes, no) = (ids(yes), ids(no));
                self.no_yes.extend(no);
                self.says_yes(yes);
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
        self.given_known(out)?;
        for (id, m) in &self.more {
            out.metas.push(more::record(id, m).map_err(broken)?);
            // A budget's account is there from the first moment, and says from then on that it was given.
            if let Some(t) = &m.takes {
                if (more::pot_of(self.w.store, &t.id).map_err(broken)?).is_none() {
                    out.metas.push(more::pot_record(&t.id, 0).map_err(broken)?);
                }
            }
        }
        for (place, o) in &self.orders {
            out.metas
                .push(more::order_record(place, o).map_err(broken)?);
        }
        let rest = |id: &&String| !now.entries.iter().any(|e| e.id == **id);
        for id in self.yes.iter().chain(&self.no_yes).filter(rest) {
            let mut m = marks(self.w.store, id).map_err(broken)?;
            let had = m.yes.clone();
            m.yes = match self.no_yes.contains(id) || self.undoes {
                true => None,
                false => Some(self.yes_to(self.get(id)?, &self.beside(id)?)),
            };
            if m.yes != had {
                out.metas
                    .push(meta(&format!("{MARKS}{id}"), &m).map_err(broken)?);
            }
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

fn changed((_, (was, now)): &(&String, &(Order, Order))) -> bool {
    was.ids != now.ids
}
