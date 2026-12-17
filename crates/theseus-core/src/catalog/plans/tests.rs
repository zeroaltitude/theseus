//! Plans (issue 131): Cerebras's published figures for gpt-oss-120b, the smallest holding by default, a plan the
//! config names or gives, the plan laid over the row (the model's own `[catalog]` table winning), the config's
//! checks, and the provider's reported limit against the plan.

use std::collections::BTreeMap;

use super::*;
use crate::catalog::cerebras::{GPT_OSS, PROVIDER};
use crate::catalog::Catalog;
use crate::config::Config;

/// The template's config with the Cerebras provider declared, and `extra` after it (a plan line, plan tables).
fn cfg(extra: &str) -> anyhow::Result<Config> {
    let text = format!(
        "[secrets]\nanthropic_api_key = \"op://v/a/f\"\ncerebras_api_key = \"op://v/c/f\"\n\n\
         [providers.cerebras]\napi_base = \"https://api.cerebras.ai/v1\"\napi_key_secret = \"cerebras_api_key\"\n\
         kind = \"openai_chat\"\norigin = \"us\"\n{extra}"
    );
    Ok(Config::parse(&text)?.0)
}

/// The whole chain of `cfg(extra)`'s refusal.
fn refused(extra: &str) -> String {
    format!("{:#}", cfg(extra).unwrap_err())
}

fn catalog(c: &Config) -> Catalog {
    Catalog::configured(&c.catalog, c.all_providers())
}

/// Each figure Cerebras published for gpt-oss-120b on 2026-12-16, smallest plan first.
#[test]
fn the_published_plans_are_cerebras_figures_smallest_first() {
    let p = builtin(PROVIDER, GPT_OSS);
    assert_eq!(
        p.iter().map(|x| x.name).collect::<Vec<_>>(),
        ["free", "paygo"]
    );
    let free = p[0].limits;
    assert_eq!(
        (free.context_window, free.max_output_tokens),
        (Some(65_536), Some(32_768))
    );
    assert_eq!(
        (free.requests_per_minute, free.tokens_per_minute),
        (Some(5), Some(30_000))
    );
    assert_eq!(
        (free.tokens_per_minute_total, free.tokens_per_day),
        (Some(90_000), Some(1_000_000))
    );
    assert_eq!((free.input_per_mtok, free.output_per_mtok), (None, None));
    let paygo = p[1].limits;
    assert_eq!(
        (paygo.context_window, paygo.max_output_tokens),
        (Some(131_072), Some(40_960))
    );
    assert_eq!(
        (paygo.requests_per_minute, paygo.tokens_per_minute),
        (Some(1_000), Some(500_000))
    );
    assert_eq!(paygo.tokens_per_minute_total, Some(1_500_000));
    assert_eq!((paygo.tokens_per_day, paygo.requests_per_day), (None, None));
    assert_eq!(
        (paygo.input_per_mtok, paygo.output_per_mtok),
        (Some(0.35), Some(0.75))
    );
    assert!(p
        .iter()
        .all(|x| x.source.contains("inference-docs.cerebras.ai")));
    // Every other model is sold one way: its row is its plan.
    assert!(builtin("anthropic", "claude-sonnet-5-5").is_empty());
    assert!(builtin("openai", GPT_OSS).is_empty());
}

/// No `plan` set: the smallest published one holds, said as the default; its window, output cap and limits replace
/// the row's, and the row's list price stays (a free trial names none).
#[test]
fn unset_the_smallest_plan_holds() {
    let c = catalog(&cfg("").unwrap());
    let u = c.plan(GPT_OSS).expect("a plan is in use");
    assert_eq!(
        (u.plan.as_str(), u.set, u.provider.as_str()),
        ("free", false, PROVIDER)
    );
    let e = c.get(GPT_OSS).unwrap();
    assert_eq!((e.context_window, e.max_output_tokens), (65_536, 32_768));
    assert_eq!((e.input_per_mtok, e.output_per_mtok), (0.35, 0.75));
    // The code's own table, by default: the version is the built-in one.
    assert_eq!(c.version, crate::catalog::BUILTIN_VERSION);
    assert_eq!(
        u.words(),
        "cerebras plan free (by default): 65,536-token window, 30,000 tokens and 5 requests a minute"
    );
    // A model whose provider sells it one way has no plan.
    assert!(c.plan("claude-sonnet-5-5").is_none());
}

/// No Cerebras provider declared: no plan, and the row stands as the code has it.
#[test]
fn a_provider_the_config_does_not_declare_has_no_plan() {
    let c = catalog(&Config::example());
    assert!(c.plans.is_empty());
    assert_eq!(c.get(GPT_OSS).unwrap().context_window, 131_072);
}

/// `plan = "paygo"`: its figures, its price (the hits priced as its input), and the version says a plan was named.
#[test]
fn a_named_plan_sets_the_row() {
    let c = catalog(&cfg("plan = \"paygo\"\n").unwrap());
    let u = c.plan(GPT_OSS).unwrap();
    assert_eq!((u.plan.as_str(), u.set), ("paygo", true));
    let e = c.get(GPT_OSS).unwrap();
    assert_eq!((e.context_window, e.max_output_tokens), (131_072, 40_960));
    assert_eq!(e.cache_read_per_mtok, e.input_per_mtok);
    assert!(c.version.ends_with("+plan:1"), "{}", c.version);
}

/// A plan of the operator's own (a subscription whose figures are copied from the console), and figures given over
/// a published plan: each figure the config names wins, the rest are the published plan's.
#[test]
fn a_plan_the_config_gives_is_used_and_overrides_a_published_one() {
    let own = "plan = \"sub1\"\n\n[providers.cerebras.plans.sub1.\"gpt-oss-120b\"]\ncontext_window = 100000\n\
               max_output_tokens = 20000\nrequests_per_minute = 50\ntokens_per_minute = 60000\n\
               input_per_mtok = 0.5\noutput_per_mtok = 1.0\n";
    let c = catalog(&cfg(own).unwrap());
    let e = c.get(GPT_OSS).unwrap();
    assert_eq!((e.context_window, e.max_output_tokens), (100_000, 20_000));
    assert_eq!(
        (e.input_per_mtok, e.output_per_mtok, e.cache_read_per_mtok),
        (0.5, 1.0, 0.5)
    );
    assert_eq!(
        c.plan(GPT_OSS).unwrap().limits.tokens_per_minute,
        Some(60_000)
    );
    let over = "plan = \"free\"\n\n[providers.cerebras.plans.free.\"gpt-oss-120b\"]\ntokens_per_minute = 60000\n";
    let c = catalog(&cfg(over).unwrap());
    let l = c.plan(GPT_OSS).unwrap().limits;
    assert_eq!(
        (l.context_window, l.tokens_per_minute),
        (Some(65_536), Some(60_000))
    );
}

/// The model's own `[catalog]` table is the operator's word on the model: its figures beat the plan's, a cache
/// price it names among them, while a cache price it leaves at the row's input price follows the plan's.
#[test]
fn the_models_own_catalog_table_wins_over_the_plan() {
    let c = catalog(&cfg("\n[catalog.\"gpt-oss-120b\"]\ncontext_window = 50000\n").unwrap());
    let e = c.get(GPT_OSS).unwrap();
    assert_eq!((e.context_window, e.max_output_tokens), (50_000, 32_768));
    let own = "plan = \"sub1\"\n\n[providers.cerebras.plans.sub1.\"gpt-oss-120b\"]\ninput_per_mtok = 0.5\n\n\
               [catalog.\"gpt-oss-120b\"]\ncache_write_per_mtok = 2.0\n";
    let c = catalog(&cfg(own).unwrap());
    let e = c.get(GPT_OSS).unwrap();
    assert_eq!(
        (
            e.input_per_mtok,
            e.cache_read_per_mtok,
            e.cache_write_per_mtok,
            e.cache_write_1h_per_mtok
        ),
        (0.5, 0.5, 2.0, 0.5)
    );
}

/// The config refuses a plan nobody publishes or gives, a plan for a model the provider does not serve, and an
/// output cap that is not under its window.
#[test]
fn the_config_refuses_an_unknown_plan_and_a_bad_table() {
    let e = refused("plan = \"pro\"\n");
    assert!(
        e.contains("providers.cerebras.plan = \"pro\"") && e.contains("free, paygo"),
        "{e}"
    );
    let e =
        refused("\n[providers.cerebras.plans.x.\"claude-sonnet-5-5\"]\ncontext_window = 1000\n");
    assert!(e.contains("does not list as cerebras's"), "{e}");
    let e = refused("\n[providers.cerebras.plans.x.\"gpt-oss-120b\"]\ncontext_window = 1000\nmax_output_tokens = 1000\n");
    assert!(e.contains("not under its context_window"), "{e}");
    let e = refused("\n[providers.cerebras.plans.x.\"gpt-oss-120b\"]\noutput_per_mtok = -1.0\n");
    assert!(e.contains("zero or more"), "{e}");
    let e = refused("\n[providers.cerebras.plans.x.\"gpt-oss-120b\"]\ninput_per_mtok = nan\n");
    assert!(e.contains("zero or more"), "{e}");
    let e = refused("\n[providers.cerebras.plans.x.\"gpt-oss-120b\"]\ntokens_per_minute = 0\n");
    assert!(e.contains("above zero"), "{e}");
    let e = refused("\n[providers.cerebras.plans.x.\"gpt-oss-120b\"]\nwindow = 1000\n");
    assert!(e.contains("unknown field"), "{e}");
}

/// The provider's reported tokens a minute against the plan: either of the plan's figures agrees, anything else is
/// kept until a later call agrees, and health says it for a declared provider only.
#[test]
fn a_reported_limit_that_disagrees_is_kept_until_one_agrees() {
    let free = builtin(PROVIDER, GPT_OSS)[0].limits;
    assert!(!disagrees(&free, 30_000) && !disagrees(&free, 90_000));
    assert!(disagrees(&free, 500_000));
    assert!(
        !disagrees(&Limits::default(), 1),
        "a plan that names none agrees"
    );
    let c = cfg("").unwrap();
    let cat = catalog(&c);
    let heard = Heard::default();
    heard.note(&cat, GPT_OSS, Some(500_000));
    assert_eq!(heard.reported(GPT_OSS), Some(500_000));
    let s = status(&cat, c.all_providers(), &heard);
    assert_eq!(s.len(), 1);
    assert_eq!((s[0].plan.as_str(), s[0].set), ("free", false));
    assert_eq!(s[0].reported_tokens_per_minute, Some(500_000));
    heard.note(&cat, GPT_OSS, None);
    assert_eq!(
        heard.reported(GPT_OSS),
        Some(500_000),
        "no figure changes nothing"
    );
    heard.note(&cat, GPT_OSS, Some(30_000));
    assert_eq!(heard.reported(GPT_OSS), None);
    heard.note(&cat, "claude-sonnet-5-5", Some(1));
    assert_eq!(
        heard.reported("claude-sonnet-5-5"),
        None,
        "no plan, nothing to disagree with"
    );
    let none: BTreeMap<String, crate::config::ProviderConfig> = BTreeMap::new();
    assert!(status(&cat, &none, &heard).is_empty());
}
