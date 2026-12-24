//! Whether a task's budget is enough for one call of its model, asked before the task is opened (issue 163).
//!
//! A call reserves the most it could cost before it runs. Under a limit that notifies, a task may spend up to a multiple of its
//! budget (`[kernel] spend_limit_hard_multiple`), and a call that could pass that is not made. So a task whose budget is too
//! small for even one call was opened, failed at once, and told the owner twice: a budget typed as a cent, on a dear model. It is
//! refused where it is typed instead, with the least that would do and a model it would do for.
//!
//! A task with no model of its own named gets one from its brief, so it is refused only where no model's call would fit.

use std::collections::BTreeMap;

use theseus_kernel::{usd, KernelConfig, Micros};

use crate::catalog::Catalog;
use crate::config::Config;
use crate::owner_note::money;

/// What a task's first request carries before its brief, on the high side: its tools and what it is told of where it runs.
/// The reservation counts all of it, so a figure under it lets in a task that ends at its first call.
const FIRST_REQUEST_TOKENS: u64 = 60_000;
/// The brief's tokens, with the estimate's margin: two bytes each is on the high side.
const BRIEF_BYTES_PER_TOKEN: u64 = 2;

/// The most one call may cost, by profile: those whose model has a price.
pub type Costs = BTreeMap<String, Micros>;

/// `brief_bytes` is the task's own brief, which its first request carries whole (0 where it is not at hand).
pub fn costs(cfg: &Config, catalog: &Catalog, brief_bytes: usize) -> Costs {
    let input = FIRST_REQUEST_TOKENS + (brief_bytes as u64).div_ceil(BRIEF_BYTES_PER_TOKEN);
    (cfg.all_profiles().iter())
        .filter_map(|(name, p)| {
            let price = catalog.get(&p.model)?;
            let most = price.reserve_micros(p.effective_max_tokens(catalog), input);
            Some((name.clone(), most))
        })
        .collect()
}

/// Why a task under `parent` on `profile` (none: its brief picks) with a budget of `limit` could not make one call; none when it
/// could, or where its budget stops nothing: one that asks at its limit asks the owner, as before.
pub fn refused(
    kernel: &theseus_kernel::Kernel,
    parent: &theseus_kernel::Execution,
    costs: &Costs,
    profile: Option<&str>,
    limit: Micros,
) -> Option<String> {
    let times = kernel.config().spend_hard_multiple;
    too_small(times, costs, profile, limit).filter(|_| kernel.task_overdraws(parent))
}

fn too_small(times: u64, costs: &Costs, profile: Option<&str>, limit: Micros) -> Option<String> {
    if times == 0 {
        return None;
    }
    let fits = |need: Micros| need <= limit.saturating_mul(times);
    let cheapest = costs.iter().min_by_key(|(_, c)| **c);
    let (on, need) = match profile {
        Some(p) => (p.to_string(), *costs.get(p)?),
        None => ("any model here".to_string(), *cheapest?.1),
    };
    if fits(need) {
        return None;
    }
    // Up to the next cent: what it says would do does.
    let least = need.div_ceil(times).div_ceil(10_000) * 10_000;
    let or = (cheapest.filter(|(p, c)| fits(**c) && Some(p.as_str()) != profile))
        .map(|(p, _)| format!(", or have it run on {p}"))
        .unwrap_or_default();
    Some(format!(
        "a budget of {} is too small for one call on {on}. Give it at least {}{or}",
        money(theseus_kernel::micros_to_usd(limit)),
        usd(least),
    ))
}

/// The budget to try a failed task again with (issue 163), in dollars, where what is left of its own would not pay for one more
/// call: twice what it had, and at least one call's worst case, to the next dollar. None where its budget was not what
/// stopped it.
pub fn more_for(
    k: &KernelConfig,
    costs: &Costs,
    profile: Option<&str>,
    (spent, limit): (Micros, Micros),
) -> Option<u64> {
    let times = k.spend_hard_multiple;
    let need = *costs.get(profile?)?;
    let stopped = k.spend_limit_notify
        && times > 0
        && spent.saturating_add(need) > limit.saturating_mul(times);
    stopped.then(|| limit.saturating_mul(2).max(need).div_ceil(1_000_000))
}

/// [`more_for`] a task that has just failed, on the model its session is on.
pub fn more_after(
    runner: &crate::turn::TurnRunner,
    kernel: &theseus_kernel::Kernel,
    e: &theseus_kernel::Execution,
) -> Option<u64> {
    if e.state != theseus_kernel::ExecState::Failed {
        return None;
    }
    let rec = runner
        .store
        .get_session::<crate::session::SessionRecord>(&e.session_id);
    let profile = rec.ok().flatten()?.last_target?.profile;
    let costs = costs(&runner.cfg, &runner.catalog, 0);
    let money = (e.budget.spent_micros, e.budget.limit_micros);
    more_for(kernel.config(), &costs, Some(&profile), money)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kernel(times: u64) -> KernelConfig {
        KernelConfig {
            spend_hard_multiple: times,
            spend_limit_notify: true,
            ..KernelConfig::default()
        }
    }

    #[test]
    fn a_budget_too_small_for_one_call_says_what_would_do() {
        let costs: Costs = [("opus", 2_796_816), ("haiku", 90_000)]
            .map(|(p, c)| (p.to_string(), c))
            .into();
        let said = |p, limit| too_small(10, &costs, p, limit);
        assert_eq!(
            said(Some("opus"), 10_000).unwrap(),
            "a budget of $0.01 is too small for one call on opus. Give it at least $0.28, or have it run on haiku"
        );
        assert_eq!(
            said(Some("opus"), 280_000),
            None,
            "what it says would do does"
        );
        assert_eq!(said(Some("haiku"), 10_000), None);
        assert_eq!(said(None, 10_000), None, "its brief may pick haiku");
        assert_eq!(
            said(None, 1_000).unwrap(),
            "a budget of under a cent is too small for one call on any model here. Give it at least $0.01"
        );
        assert_eq!(said(Some("unpriced"), 1), None);
        assert_eq!(
            too_small(0, &costs, Some("opus"), 1),
            None,
            "nothing stops it"
        );
    }

    #[test]
    fn a_task_its_budget_stopped_is_offered_enough() {
        let costs: Costs = [("opus".to_string(), 2_796_816)].into();
        let k = kernel(10);
        let more = |spent, limit| more_for(&k, &costs, Some("opus"), (spent, limit));
        assert_eq!(more(0, 10_000), Some(3), "one call's worst case");
        assert_eq!(more(48_000_000, 5_000_000), Some(10), "twice what it had");
        assert_eq!(
            more(1_000_000, 5_000_000),
            None,
            "something else stopped it"
        );
        assert_eq!(more_for(&kernel(0), &costs, Some("opus"), (0, 1)), None);
    }

    /// The shipped profiles: each has a price, and a budget of a dollar is enough for one call of any.
    #[test]
    fn every_shipped_profile_can_start_on_a_dollar() {
        let cfg = Config::example();
        let catalog = Catalog::configured(&cfg.catalog, cfg.all_providers());
        let costs = costs(&cfg, &catalog, 0);
        let (mut priced, mut all): (Vec<_>, Vec<_>) =
            (costs.keys().collect(), cfg.all_profiles().keys().collect());
        priced.sort();
        all.sort();
        assert_eq!(priced, all, "each has a price");
        for p in costs.keys() {
            assert_eq!(too_small(10, &costs, Some(p), 1_000_000), None, "{p}");
        }
    }
}
