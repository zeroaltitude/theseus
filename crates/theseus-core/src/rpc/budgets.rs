//! `budget.list` (step 42a, theseus-ext.7): where the money is. Each open
//! execution's budget as its record holds it, where its limit comes from,
//! its session's lifetime cost, its last reset, and its waiting question,
//! with its tasks under it; the totals; and the judge's day budget.
//!
//! FAST (§9): it reads records, never the history. The open executions come
//! by their state terms (`Kernel::open_executions`), each session's record
//! and place by key, and a reset's time and approver from one ledger page of
//! one row, by the `budget.reset` kind and the session's tag. While the
//! index's shape is built after a start that page is not there, and the row
//! says so instead of scanning.

use std::collections::BTreeMap;

use theseus_kernel::{micros_to_usd as usd, Execution, Micros};
use theseus_protocol::{
    BudgetListResult, BudgetQuestionInfo, BudgetResetInfo, BudgetRow, BudgetTotals, JudgeDayBudget,
    LedgerKind,
};

use super::server::RpcFailure;
use super::Core;
use crate::session::SessionRecord;

/// The newest rows of a session's resets read for its last: its own, past
/// any of an execution the session had before (a session has one at a time).
const PAGE: usize = 8;

/// Why a reset's row is not read while the index's shape is built.
const UNREAD: &str = "the ledger's index is being built after the start; ask again in a moment";

impl Core {
    /// `budget.list`.
    pub fn budget_list(&self) -> Result<BudgetListResult, RpcFailure> {
        let open = self.kernel.open_executions()?;
        let mut rows: BTreeMap<String, BudgetRow> = BTreeMap::new();
        let mut order: Vec<(u64, String)> = Vec::new();
        for e in &open {
            order.push((e.created_at_ms, e.id.clone()));
            rows.insert(e.id.clone(), self.budget_row(e)?);
        }
        order.sort();
        // Each task under its parent, when the parent is open; a task whose
        // parent has ended is listed on its own.
        let mut top: Vec<String> = Vec::new();
        let mut tasks: Vec<(String, String)> = Vec::new();
        for (_, id) in &order {
            match rows[id].parent.clone() {
                Some(p) if rows.contains_key(&p) => tasks.push((p, id.clone())),
                _ => top.push(id.clone()),
            }
        }
        let mut children: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (parent, id) in tasks {
            children.entry(parent).or_default().push(id);
        }
        let mut executions: Vec<BudgetRow> = top
            .iter()
            .filter_map(|id| budget_tree(id, &mut rows, &children))
            .collect();
        // Keep rows unreachable from a root, including parent loops. Removing
        // each row before descending also terminates a cycle.
        for (_, id) in &order {
            executions.extend(budget_tree(id, &mut rows, &children));
        }
        let totals = totals(&self.kernel, &open, &executions);
        let j = self.runner.judge.health();
        Ok(BudgetListResult {
            executions,
            totals,
            config_limit_usd: self.cfg.kernel.session_limit_usd.unwrap_or(0.0),
            judge: Some(JudgeDayBudget {
                enabled: j.enabled,
                day: j.day,
                limit_usd: j.limit_usd,
                spent_usd: j.spend_today_usd,
                paused: j.paused,
            }),
            day_ceiling: Some(day_ceiling(&self.kernel)),
        })
    }

    /// One execution's row, from its record, its session's, and its place.
    fn budget_row(&self, e: &Execution) -> Result<BudgetRow, RpcFailure> {
        let b = &e.budget;
        let session = self.store.get_session::<SessionRecord>(&e.session_id)?;
        let (limit_from, limit_by) = self.limit_source(e);
        let carve_held = e.parent.as_deref().map(|p| {
            self.kernel
                .execution(p)
                .ok()
                .flatten()
                .and_then(|parent| {
                    parent
                        .budget
                        .reservations
                        .get(&theseus_kernel::tasks::carve_key(&e.id))
                        .copied()
                })
                .unwrap_or(0)
        });
        let (last_reset, last_reset_unread) = match b.resets {
            0 => (None, None),
            _ => match self.last_reset(e) {
                Ok(r) => (r, None),
                Err(why) => (None, Some(why)),
            },
        };
        Ok(BudgetRow {
            execution_id: e.id.clone(),
            session_id: e.session_id.clone(),
            kind: e.kind.as_str().into(),
            state: e.state.as_str().into(),
            title: session
                .as_ref()
                .and_then(|s| s.title.clone().or_else(|| s.label.clone())),
            limit_usd: usd(b.limit_micros),
            limit_from: limit_from.into(),
            limit_by,
            mode: Some(
                // A sum the owner named is where it asks, whatever its limit would do.
                match self.kernel.overdraws(e)
                    && crate::named_sum::of(&self.store, &e.session_id)?.is_none()
                {
                    true => "notify",
                    false => "ask",
                }
                .into(),
            ),
            spent_usd: usd(b.spent_micros),
            reserved_usd: usd(b.reserved_micros),
            held_unknown_usd: usd(b.held_unknown_micros),
            available_usd: theseus_kernel::left_usd(self.kernel.room(e)).unwrap_or(0.0),
            recent: self.kernel.recent_spend(e).map(|r| r.usd()),
            lifetime_usd: session.as_ref().map_or(0.0, |s| s.cost_usd),
            resets: b.resets,
            last_reset,
            last_reset_unread,
            question: b.question.clone().map(|q| BudgetQuestionInfo {
                needs_usd: usd(b.question_needs_micros),
                turn_id: self.budget_question_turn(&q),
                correlation_id: q,
            }),
            parent: e.parent.clone(),
            carve_held_usd: carve_held.map(usd),
            fan_out: e.helper_of().map(str::to_string),
            tasks: Vec::new(),
        })
    }

    /// The turn whose call the budget question `id` waits on.
    fn budget_question_turn(&self, id: &str) -> Option<String> {
        super::budget_turn(&self.kernel.action(id).ok()??)
    }

    /// Where an execution's limit comes from: a task's carve; the config's,
    /// which it follows (theseus-3pj); a place's ceiling, which pins it
    /// while it caps it (38a); or its own, pinned when it opened.
    fn limit_source(&self, e: &Execution) -> (&'static str, Option<String>) {
        if let Some(p) = &e.parent {
            let parent = self
                .kernel
                .execution(p)
                .ok()
                .flatten()
                .map_or_else(|| p.clone(), |x| x.session_id);
            return ("carve", Some(parent));
        }
        if e.budget.unlimited() {
            return ("none", None);
        }
        if !e.budget.pinned {
            return ("config", None);
        }
        match self.runner.view_of(&e.session_id).ceiling {
            Some(c) if c.spend_limit_micros.is_some() => ("place", Some(c.place.clone())),
            _ => ("pinned", None),
        }
    }

    /// The execution's last `budget.reset` row: one ledger page of the
    /// session's newest few, by kind and session. `Err` while the index's shape is built.
    fn last_reset(&self, e: &Execution) -> Result<Option<BudgetResetInfo>, String> {
        let page = theseus_store::Page {
            kind: theseus_store::kinds::LEDGER,
            tags: super::methods::ledger_tags(
                Some(LedgerKind::BudgetReset.as_str()),
                Some(&e.session_id),
            ),
            after: None,
            before: None,
            since_ms: None,
            until_ms: None,
            limit: PAGE,
        };
        let out = match self.store.ledger_page(&page) {
            Ok(Some(out)) => out,
            Ok(None) => return Err(UNREAD.into()),
            Err(err) => return Err(format!("its row was not read: {err:#}")),
        };
        for r in out.records.iter().rev() {
            let row: crate::ledger::LedgerRow = r
                .decode()
                .map_err(|err| format!("its row did not decode: {err:#}"))?;
            // A session's rows of an execution before this one are not its.
            if row.data["execution_id"].as_str().is_some_and(|x| x != e.id) {
                continue;
            }
            return Ok(Some(BudgetResetInfo {
                at_ms: row.at_unix_ms,
                by: row.data["by"].as_str().unwrap_or("?").into(),
                spent_before_usd: row.data["spent_before_usd"].as_f64().unwrap_or(0.0),
            }));
        }
        Ok(None)
    }
}

/// Attach descendants before moving their parent's row out of the map.
fn budget_tree(
    id: &str,
    rows: &mut BTreeMap<String, BudgetRow>,
    children: &BTreeMap<String, Vec<String>>,
) -> Option<BudgetRow> {
    let mut row = rows.remove(id)?;
    if let Some(ids) = children.get(id) {
        row.tasks = ids
            .iter()
            .filter_map(|id| budget_tree(id, rows, children))
            .collect();
    }
    Some(row)
}

/// The totals: the money of the top-level rows (a task's spend is its
/// parent's, and its carve its parent's reservation), each session's
/// lifetime, and the questions waiting. Added in micro-dollars.
fn totals(kernel: &theseus_kernel::Kernel, open: &[Execution], top: &[BudgetRow]) -> BudgetTotals {
    let by_id: BTreeMap<&str, &Execution> = open.iter().map(|e| (e.id.as_str(), e)).collect();
    let mut t = BudgetTotals::default();
    let (mut limit, mut spent, mut reserved, mut held, mut available): (
        Micros,
        Micros,
        Micros,
        Micros,
        Micros,
    ) = (0, 0, 0, 0, 0);
    let mut lifetime: i64 = 0;
    for row in top {
        t.executions += 1;
        if let Some(e) = by_id.get(row.execution_id.as_str()) {
            let b = &e.budget;
            limit += b.limit_micros;
            spent += b.spent_micros;
            reserved += b.reserved_micros;
            held += b.held_unknown_micros;
            // What has no limit has nothing left of one.
            available += Some(kernel.room(e))
                .filter(|m| *m != Micros::MAX)
                .unwrap_or(0);
        }
        let mut pending = vec![row];
        while let Some(r) = pending.pop() {
            lifetime += super::spend::whole_micros(r.lifetime_usd);
            t.questions += u32::from(r.question.is_some());
            t.tasks += r.tasks.len() as u32;
            pending.extend(&r.tasks);
        }
    }
    t.limit_usd = usd(limit);
    t.spent_usd = usd(spent);
    t.reserved_usd = usd(reserved);
    t.held_unknown_usd = usd(held);
    t.available_usd = usd(available);
    // A sum of each session's figure at the micro-dollar, as `ledger.spend` makes its total: a float sum's last bits
    // depend on the order it is added in.
    t.lifetime_usd = lifetime as f64 / 1e6;
    t
}

/// The daemon's day ceiling as `budget.list` shows it (theseus-kp20): a read
/// of the kernel's counter, never the store's.
pub(crate) fn day_ceiling(kernel: &theseus_kernel::Kernel) -> theseus_protocol::DayCeilingBudget {
    let c = kernel.day_ceiling();
    let t = c.today(c.now());
    let past = t.past();
    theseus_protocol::DayCeilingBudget {
        reached: t.reached(),
        day: t.day,
        ceiling_usd: usd(t.limit),
        spent_usd: usd(t.spent),
        held_usd: usd(t.held),
        reached_at_ms: t.reached_at_ms,
        turns_at_ms: t.turns_at_ms,
        turns_at: t.turns_at,
        mode: if t.notify { "notify" } else { "stop" }.into(),
        runaway_usd: usd(t.runaway),
        step_usd: if t.notify { usd(t.step) } else { 0.0 },
        past,
    }
}
