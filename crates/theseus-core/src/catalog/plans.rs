//! A model's limits by the way its key is bought (issue 131, the owner's design of 2026-12-16 16:20): "each
//! subscription level has a different context window ... then the user will have to set the mode of the api key
//! (on demand, sub 1, sub 2, etc) to set the parameters". A **plan** is one such way: its window, its output cap,
//! its requests and tokens a minute (and a day), and its price, for one model of one provider.
//!
//! - **Built in**: the plans a provider publishes, per model, smallest first ([`builtin`]). Today Cerebras's
//!   `gpt-oss-120b`: `free` (the free trial) and `paygo` (pay as you go), from Cerebras's pages read 2026-12-16:
//!   <https://inference-docs.cerebras.ai/models/openai-oss.md> and
//!   <https://inference-docs.cerebras.ai/support/rate-limits.md>.
//! - **Named in the config**: `[providers.<name>.plans.<plan>."<model>"]` gives a plan of the operator's own, or
//!   replaces the figures a built-in plan names. Cerebras's subscriptions ("multiple tiers", per model, lower limits
//!   than pay as you go) publish no figures: the operator copies his from the provider's console. No figure is ever
//!   invented here.
//! - **Which plan is in use**: `[providers.<name>] plan = "<plan>"`. Unset, the smallest published plan (the first
//!   of [`builtin`]) holds: a key is never assumed to be on a bigger plan than the provider says the least is.
//!
//! The plan in use is laid over the model's catalog row (`Catalog::configured`): its window and output cap replace
//! the row's, and its prices where it names them (a free trial's credits name none, so the row's list price stays:
//! the reservation is never smaller than a paid call). The per-minute figures go nowhere in the row: the context
//! fit reads them (`routing::model::room`), and health and `theseus why` say the plan. A provider's rate-limit
//! headers that disagree with the plan are said in health ([`Seen`]).
//!
//! Payment added to one organization does not apply to a key of another: a key whose organization has no payment
//! is refused `402` whatever plan is set here.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// One plan's figures for one model. Every field is optional in the config, where a plan names only what differs
/// from a built-in one of the same name; a built-in plan names what its provider publishes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// The window, in tokens: what a request and its output may hold together.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
    /// The most output one call may ask for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_output_tokens: Option<u32>,
    /// Requests a minute.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requests_per_minute: Option<u64>,
    /// Tokens a minute the provider counts against the key: for Cerebras the uncached input and the output a call
    /// asks for (`max_completion_tokens`), which it reserves before the call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens_per_minute: Option<u64>,
    /// Tokens a minute, cached input included, where the provider publishes a second, larger figure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens_per_minute_total: Option<u64>,
    /// Requests a day.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requests_per_day: Option<u64>,
    /// Tokens a day.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens_per_day: Option<u64>,
    /// US dollars a million input tokens (a cache hit at this price too, where the row prices it so).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_per_mtok: Option<f64>,
    /// US dollars a million output tokens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_per_mtok: Option<f64>,
}

impl Limits {
    /// `over`'s figures where it names them, else these.
    pub fn with(self, over: &Limits) -> Limits {
        Limits {
            context_window: over.context_window.or(self.context_window),
            max_output_tokens: over.max_output_tokens.or(self.max_output_tokens),
            requests_per_minute: over.requests_per_minute.or(self.requests_per_minute),
            tokens_per_minute: over.tokens_per_minute.or(self.tokens_per_minute),
            tokens_per_minute_total: over
                .tokens_per_minute_total
                .or(self.tokens_per_minute_total),
            requests_per_day: over.requests_per_day.or(self.requests_per_day),
            tokens_per_day: over.tokens_per_day.or(self.tokens_per_day),
            input_per_mtok: over.input_per_mtok.or(self.input_per_mtok),
            output_per_mtok: over.output_per_mtok.or(self.output_per_mtok),
        }
    }

    /// The plan's figures in a short line: `65,536-token window, 30,000 tokens and 5 requests a minute`.
    pub fn words(&self) -> String {
        let n = |v: u64| crate::narrative::thousands(v);
        let mut parts = Vec::new();
        if let Some(w) = self.context_window {
            parts.push(format!("{}-token window", n(w)));
        }
        match (self.tokens_per_minute, self.requests_per_minute) {
            (Some(t), Some(r)) => {
                parts.push(format!("{} tokens and {} requests a minute", n(t), n(r)))
            }
            (Some(t), None) => parts.push(format!("{} tokens a minute", n(t))),
            (None, Some(r)) => parts.push(format!("{} requests a minute", n(r))),
            (None, None) => {}
        }
        parts.join(", ")
    }
}

impl Limits {
    /// [`Self::words`] as health says them (issue 131): where the plan names tokens a minute, how the two limits are
    /// weighed, so that neither is taken for the other: `65,536-token window, 30,000 tokens and 5 requests a minute
    /// (the window holds one request; the tokens a minute refill each minute)`.
    pub fn health_words(&self) -> String {
        let words = self.words();
        match (self.context_window, self.tokens_per_minute) {
            (Some(_), Some(_)) => {
                format!("{words} (the window holds one request; the tokens a minute refill each minute)")
            }
            (None, Some(_)) => format!("{words} (they refill each minute)"),
            _ => words,
        }
    }
}

/// A plan a provider publishes for a model: its name, its figures, and where they were read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Published {
    pub name: &'static str,
    pub limits: Limits,
    pub source: &'static str,
}

/// Cerebras's pages for gpt-oss-120b, read 2026-12-16.
const CEREBRAS_GPT_OSS: &str = "https://inference-docs.cerebras.ai/models/openai-oss.md and \
                                https://inference-docs.cerebras.ai/support/rate-limits.md, read 2026-12-16";

/// The plans `provider` publishes for `model`, smallest first: the first is the one a key with no `plan` set is
/// taken to be on. Empty for a model whose provider sells it one way only (the row is then the plan).
pub fn builtin(provider: &str, model: &str) -> &'static [Published] {
    match (provider, model) {
        (super::cerebras::PROVIDER, super::cerebras::GPT_OSS) => &CEREBRAS_GPT_OSS_PLANS,
        _ => &[],
    }
}

/// gpt-oss-120b on Cerebras. The free trial: a 65,536-token window ("65k") and a 32,768-token output cap, 5
/// requests and 30,000 tokens a minute (90,000 with cached input), a million tokens an hour and a day; its calls
/// are paid with credits, so it names no price. Pay as you go: 131,072 and 40,960 ("40k"), 1,000 requests and
/// 500,000 tokens a minute (1.5 million with cached input), no hourly or daily cap, $0.35 in and $0.75 out a million
/// tokens. Cerebras's subscriptions publish no figures: an operator on one names its plan in the config.
const CEREBRAS_GPT_OSS_PLANS: [Published; 2] = [
    Published {
        name: "free",
        limits: Limits {
            context_window: Some(65_536),
            max_output_tokens: Some(32_768),
            requests_per_minute: Some(5),
            tokens_per_minute: Some(30_000),
            tokens_per_minute_total: Some(90_000),
            requests_per_day: None,
            tokens_per_day: Some(1_000_000),
            input_per_mtok: None,
            output_per_mtok: None,
        },
        source: CEREBRAS_GPT_OSS,
    },
    Published {
        name: "paygo",
        limits: Limits {
            context_window: Some(131_072),
            max_output_tokens: Some(40_960),
            requests_per_minute: Some(1_000),
            tokens_per_minute: Some(500_000),
            tokens_per_minute_total: Some(1_500_000),
            requests_per_day: None,
            tokens_per_day: None,
            input_per_mtok: Some(0.35),
            output_per_mtok: Some(0.75),
        },
        source: CEREBRAS_GPT_OSS,
    },
];

/// A provider's plans as the config gives them: `plan`, and `plans.<plan>."<model>"`.
#[derive(Debug, Clone, Copy)]
pub struct Setting<'a> {
    pub plan: Option<&'a str>,
    pub plans: &'a BTreeMap<String, BTreeMap<String, Limits>>,
}

/// The plan a model runs under: its name, whether the config named it, and its figures.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct InUse {
    pub provider: String,
    pub plan: String,
    /// The config named the plan (`plan = ...`); false where the smallest published one holds by default.
    pub set: bool,
    pub limits: Limits,
}

impl InUse {
    /// `cerebras plan free (by default): 65,536-token window, 30,000 tokens and 5 requests a minute`.
    pub fn words(&self) -> String {
        let how = if self.set { "" } else { " (by default)" };
        let figures = self.limits.words();
        match figures.is_empty() {
            true => format!("{} plan {}{how}", self.provider, self.plan),
            false => format!("{} plan {}{how}: {figures}", self.provider, self.plan),
        }
    }
}

/// The plan `model` of `provider` runs under, or none: a model with no published plan and none in the config, or
/// a `plan` named that neither publishes nor the config gives for this model (`Config::validate` refuses a plan
/// name no model of the provider has).
pub fn in_use(provider: &str, model: &str, s: Setting<'_>) -> Option<InUse> {
    let published = builtin(provider, model);
    let given = |name: &str| s.plans.get(name).and_then(|m| m.get(model));
    let (name, set) = match s.plan {
        Some(p) => (p.to_string(), true),
        None => (published.first()?.name.to_string(), false),
    };
    let base = published.iter().find(|p| p.name == name).map(|p| p.limits);
    let limits = match (base, given(&name)) {
        (Some(b), Some(g)) => b.with(g),
        (Some(b), None) => b,
        (None, Some(g)) => *g,
        (None, None) => return None,
    };
    Some(InUse {
        provider: provider.to_string(),
        plan: name,
        set,
        limits,
    })
}

/// Whether a plan of this name exists for any model of `provider`: published, or given in the config.
pub fn known(provider_models: &[(&str, &str)], name: &str, s: Setting<'_>) -> bool {
    s.plans.contains_key(name)
        || provider_models
            .iter()
            .any(|(p, m)| builtin(p, m).iter().any(|x| x.name == name))
}

/// What a provider's rate-limit headers said against the plan in use, by model: the tokens a minute it reported
/// where that is neither of the plan's figures. Health says it; nothing acts on it. In memory: a restart forgets
/// it until the next call reports again.
#[derive(Debug, Default)]
pub struct Heard(std::sync::Mutex<BTreeMap<String, u64>>);

impl Heard {
    /// A call on `model` came back with the provider's tokens-a-minute limit `reported`: kept where it disagrees
    /// with the model's plan, and forgotten where it agrees. A model with no plan, or a call whose headers name no
    /// such limit, changes nothing.
    pub fn note(&self, catalog: &super::Catalog, model: &str, reported: Option<u64>) {
        let (Some(u), Some(r)) = (catalog.plan(model), reported) else {
            return;
        };
        let mut m = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match disagrees(&u.limits, r) {
            true => m.insert(model.to_string(), r),
            false => m.remove(model),
        };
    }

    /// The tokens a minute the provider reported for `model`, where it disagreed with the plan.
    pub fn reported(&self, model: &str) -> Option<u64> {
        let m = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        m.get(model).copied()
    }
}

/// Health's plan block: each model whose provider the config declares and sells it more than one way (the plans
/// [`super::Catalog::configured`] laid).
pub fn status(
    catalog: &super::Catalog,
    providers: &BTreeMap<String, crate::config::ProviderConfig>,
    heard: &Heard,
) -> Vec<theseus_protocol::PlanStatus> {
    (catalog.plans.iter())
        .filter(|(_, u)| providers.contains_key(&u.provider))
        .map(|(model, u)| theseus_protocol::PlanStatus {
            provider: u.provider.clone(),
            model: model.clone(),
            plan: u.plan.clone(),
            set: u.set,
            words: u.limits.health_words(),
            reported_tokens_per_minute: heard.reported(model),
        })
        .collect()
}

/// Whether a reported tokens-a-minute limit disagrees with the plan: the plan names one and the report is neither
/// it nor its cached-input total. A plan that names none agrees with anything.
pub fn disagrees(limits: &Limits, reported: u64) -> bool {
    let named = [limits.tokens_per_minute, limits.tokens_per_minute_total];
    named.iter().any(Option::is_some) && !named.contains(&Some(reported))
}

impl super::Catalog {
    /// The catalog a daemon runs on: the built-in table with the config's `[catalog."<id>"]` tables over it
    /// ([`super::Catalog::with_overrides`]), and the plan of each model whose provider the config declares laid
    /// over its row ([`in_use`]): the plan's
    /// window, output cap and prices replace the row's where the plan names them and the model's own
    /// `[catalog."<id>"]` table does not (the operator's own word on a model wins). A row priced with its cache hits
    /// at the input price keeps them so at the plan's input price. A plan the config named, or figures it gave,
    /// mark the version (`+plan:<n>`); the smallest published plan, holding by default, is the code's own table.
    pub fn configured(
        overrides: &BTreeMap<String, super::CatalogRow>,
        providers: &BTreeMap<String, crate::config::ProviderConfig>,
    ) -> Self {
        let mut c = Self::with_overrides(overrides);
        let mut named = 0;
        for (model, e) in c.entries.iter_mut() {
            // A plan is the key's: a model whose provider the config does not declare has none.
            let Some(p) = providers.get(&e.provider) else {
                continue;
            };
            let s = Setting {
                plan: p.plan.as_deref(),
                plans: &p.plans,
            };
            let Some(u) = in_use(&e.provider, model, s) else {
                continue;
            };
            let own = overrides.get(model);
            let free = |f: fn(&super::CatalogRow) -> bool| own.is_none_or(|r| !f(r));
            let l = u.limits;
            if let Some(w) = l
                .context_window
                .filter(|_| free(|r| r.context_window.is_some()))
            {
                e.context_window = w;
            }
            if let Some(o) =
                (l.max_output_tokens).filter(|_| free(|r| r.max_output_tokens.is_some()))
            {
                e.max_output_tokens = o;
            }
            if let Some(i) = l
                .input_per_mtok
                .filter(|_| free(|r| r.input_per_mtok.is_some()))
            {
                // A cache price the row sets at its input price follows the plan's input price, unless the model's
                // own `[catalog]` table names that price.
                let was = e.input_per_mtok;
                e.input_per_mtok = i;
                if e.cache_read_per_mtok == was && free(|r| r.cache_read_per_mtok.is_some()) {
                    e.cache_read_per_mtok = i;
                }
                if e.cache_write_per_mtok == was && free(|r| r.cache_write_per_mtok.is_some()) {
                    e.cache_write_per_mtok = i;
                }
                if e.cache_write_1h_per_mtok == was && free(|r| r.cache_write_1h_per_mtok.is_some())
                {
                    e.cache_write_1h_per_mtok = i;
                }
            }
            if let Some(o) = l
                .output_per_mtok
                .filter(|_| free(|r| r.output_per_mtok.is_some()))
            {
                e.output_per_mtok = o;
            }
            if u.set || s.plans.values().any(|m| m.contains_key(model)) {
                named += 1;
            }
            c.plans.insert(model.clone(), u);
        }
        if named > 0 {
            c.version = format!("{}+plan:{named}", c.version);
        }
        c
    }
}

/// The config's plans, checked (`Config::validate`): a `plan` names one its provider publishes for a model it
/// serves or one the config gives; each plan the config gives names models the catalog has and this provider
/// serves (a row names its provider by the table's name, so `[providers.<name>]` must be that name); a window is
/// more than the output cap.
pub fn validate(
    catalog: &super::Catalog,
    providers: &BTreeMap<String, crate::config::ProviderConfig>,
) -> anyhow::Result<()> {
    for (name, p) in providers {
        let served: Vec<(&str, &str)> = (catalog.entries.iter())
            .filter(|(_, e)| e.provider == *name)
            .map(|(m, e)| (e.provider.as_str(), m.as_str()))
            .collect();
        let s = Setting {
            plan: p.plan.as_deref(),
            plans: &p.plans,
        };
        if let Some(plan) = s.plan.filter(|plan| !known(&served, plan, s)) {
            let published: Vec<&str> = (served.iter())
                .flat_map(|(p, m)| builtin(p, m).iter().map(|x| x.name))
                .collect();
            anyhow::bail!(
                "providers.{name}.plan = {plan:?} is no plan of {name}'s: it publishes {} and the config gives \
                 {}; a plan of your own goes under providers.{name}.plans.{plan}.\"<model>\"",
                if published.is_empty() { "none".into() } else { published.join(", ") },
                if p.plans.is_empty() { "none".into() } else { p.plans.keys().cloned().collect::<Vec<_>>().join(", ") },
            );
        }
        for (plan, models) in &p.plans {
            for (model, l) in models {
                if !served.iter().any(|(_, m)| m == model) {
                    anyhow::bail!(
                        "providers.{name}.plans.{plan}.\"{model}\" names a model the catalog does not list as \
                         {name}'s"
                    );
                }
                let prices = [l.input_per_mtok, l.output_per_mtok];
                if prices.iter().flatten().any(|p| !p.is_finite() || *p < 0.0) {
                    anyhow::bail!(
                        "providers.{name}.plans.{plan}.\"{model}\": a price is in US dollars per million tokens, zero \
                         or more"
                    );
                }
                let counts = [
                    l.context_window,
                    l.max_output_tokens.map(u64::from),
                    l.requests_per_minute,
                    l.tokens_per_minute,
                    l.tokens_per_minute_total,
                    l.requests_per_day,
                    l.tokens_per_day,
                ];
                if counts.contains(&Some(0)) {
                    anyhow::bail!(
                        "providers.{name}.plans.{plan}.\"{model}\": a window, a cap or a limit is above zero"
                    );
                }
                if let (Some(w), Some(o)) = (l.context_window, l.max_output_tokens) {
                    if u64::from(o) >= w {
                        anyhow::bail!(
                            "providers.{name}.plans.{plan}.\"{model}\": max_output_tokens {o} is not under its \
                             context_window {w}"
                        );
                    }
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
