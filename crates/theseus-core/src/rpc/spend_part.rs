//! `ledger.spend` by `part` (342): what every dollar was for, by the one rule of `part.rs`. The turns are the ones every
//! other axis counts, and the groups add up to `total_usd` and `beside_usd`, to the micro-dollar.

use std::collections::{HashMap, HashSet};

use theseus_protocol::{LedgerSpendParams, LedgerSpendResult, SpendFlow, SpendGroup, Usage};

use theseus_kernel::micros_to_usd;

use super::server::RpcFailure;
use super::spend::{micros, whole_micros, Booked, DEFAULT_GROUPS, MAX_GROUPS, NO_MODEL};
use super::Core;
use crate::part::{belongs, Belongs, Sorter, PARTS};

/// The time of a window with no end: no row is this late.
const OPEN_END: u64 = u64::MAX / 4;

#[derive(Default)]
pub(super) struct Names(pub(super) HashMap<String, SpendGroup>);

impl Names {
    fn add(
        &mut self,
        (key, label): Belongs,
        model: &str,
        usd: f64,
        calls: u64,
        usage: &Usage,
    ) -> &mut SpendGroup {
        let g = self.0.entry(key).or_insert_with_key(|key| SpendGroup {
            key: key.clone(),
            label,
            part: key.split(':').next().map(str::to_string),
            // A task opens itself, and never its reviewer; a routine, its conversation.
            open: (key.strip_prefix("work:"))
                .filter(|s| s.starts_with("ses_"))
                .map(str::to_string),
            ..Default::default()
        });
        g.usd = micros(g.usd + usd);
        let at = g.flows.iter().position(|f| f.model == model);
        let at = at.unwrap_or_else(|| {
            g.flows.push(SpendFlow {
                model: model.into(),
                ..Default::default()
            });
            g.flows.len() - 1
        });
        let f = &mut g.flows[at];
        f.usd = micros(f.usd + usd);
        f.turns += calls;
        crate::turn::add_usage(&mut f.usage, usage);
        g
    }

    /// The costliest first in the parts' order, and the names past `shown` as one in each part. Upkeep's few stay.
    fn shown(mut self, shown: usize) -> Vec<SpendGroup> {
        let all = self.0.drain().map(|(_, g)| g);
        let (mut upkeep, mut all): (Vec<_>, Vec<_>) =
            all.partition(|g| g.key.starts_with("upkeep:"));
        let costliest = |a: &SpendGroup, b: &SpendGroup| {
            b.usd.total_cmp(&a.usd).then_with(|| a.key.cmp(&b.key))
        };
        all.sort_by(costliest);
        upkeep.sort_by(costliest);
        for g in all.split_off(shown.min(all.len())) {
            let part = g.part.unwrap_or_default();
            for f in &g.flows {
                let rest = belongs(&part, "rest", "");
                self.add(rest, &f.model, f.usd, f.turns, &f.usage);
            }
            if let Some(rest) = self.0.get_mut(&format!("{part}:rest")) {
                rest.turns += g.turns;
                rest.sessions += g.sessions;
                rest.tools = Some(rest.tools.unwrap_or(0) + g.tools.unwrap_or(0));
                rest.last_ms = rest.last_ms.max(g.last_ms);
                let n = rest.folded.unwrap_or(0) + 1;
                rest.folded = Some(n);
                rest.label = format!("{n} smaller");
            }
        }
        all.extend(self.0.into_values().chain(upkeep));
        all.sort_by_key(|g| PARTS.iter().position(|p| g.part.as_deref() == Some(p)));
        all
    }
}

/// What stands beside the turns, in dollars, and how much of it, in micros, is the most some calls may have cost.
type Beside = (f64, Option<u64>);

impl Core {
    /// Fills `out`'s groups with the parts' names, each with its flows, and says what stands beside the turns.
    pub(super) fn spend_by_part(
        &self,
        p: &LedgerSpendParams,
        turns: &[Booked],
        out: &mut LedgerSpendResult,
    ) -> Result<(), RpcFailure> {
        let (names, beside) = self.by_part(&mut Sorter::new(self), p, turns)?;
        let shown = p.limit.unwrap_or(DEFAULT_GROUPS).clamp(1, MAX_GROUPS);
        out.at_most_usd = beside.and_then(|b| b.1).map(micros_to_usd);
        out.beside_usd = beside.map(|b| b.0);
        out.groups = names.shown(shown);
        Ok(())
    }

    /// Every name of the window's turns with what was for it, and what stands beside the turns, with what of it is the most
    /// some calls may have cost, in micros.
    pub(super) fn by_part(
        &self,
        sorter: &mut Sorter<'_>,
        p: &LedgerSpendParams,
        turns: &[Booked],
    ) -> Result<(Names, Option<Beside>), RpcFailure> {
        let mut names = Names::default();
        let mut so_far: HashMap<&str, f64> = HashMap::new();
        let mut seen = HashSet::new();
        for t in turns {
            // What the turn adds to its session's rounded sum: so these add up to the total exactly.
            let sum = so_far.entry(&t.session).or_insert(0.0);
            let was = whole_micros(*sum);
            *sum += t.usd.unwrap_or(0.0);
            let usd = (whole_micros(*sum) - was) as f64 / 1e6;
            let of = sorter.of(&t.session, t.turn.as_deref());
            let first = seen.insert((of.0.clone(), t.session.as_str()));
            let model = t.model.as_deref().unwrap_or(NO_MODEL);
            let g = names.add(of, model, usd, 1, &t.usage);
            g.turns += 1;
            g.sessions += u64::from(first);
            g.tools = Some(g.tools.unwrap_or(0) + t.tools);
            g.last_ms = g.last_ms.max(Some(t.at_ms));
            if g.key.starts_with("place:") {
                g.open = Some(t.session.clone());
            }
        }
        // One session's turns are asked for: what stands beside the turns is not among them.
        let mut beside = None;
        if p.session_id.is_none() {
            let (since, until) = (p.since_ms.unwrap_or(0), p.until_ms.unwrap_or(OPEN_END));
            let paid = self.beside.window(&self.store, since, until)?;
            let all = |c: &crate::beside::Costs| c.values().map(|c| c.micros).sum::<u64>();
            let most = |c: &crate::beside::Costs| c.values().map(|c| c.at_most).sum::<u64>();
            beside =
                (paid.as_ref()).map(|c| (all(c) as f64 / 1e6, Some(most(c)).filter(|m| *m > 0)));
            for (whose, c) in paid.unwrap_or_default() {
                let (whose, model) = whose.split_once('|').unwrap_or((&whose, ""));
                let of = match whose {
                    "judging" => belongs("upkeep", whose, "Judging"),
                    "memory" => belongs("upkeep", whose, "Memory"),
                    "other" => belongs("upkeep", whose, "Other upkeep"),
                    session => sorter.of(session, None),
                };
                names.add(of, model, c.micros as f64 / 1e6, c.calls, &c.usage);
            }
        }
        Ok((names, beside))
    }
}
