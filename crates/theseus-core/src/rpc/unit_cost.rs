//! What a unit of a conversation cost, as its page reads it (366). Nothing of it is stored, so an old unit says it too.
//!
//! - **An answer** says beside its total how that splits: `cost_split`. It is worked out from the answer's own usage at the
//!   prices known now, and said only where that comes to what was charged: another price was in force then, or the provider
//!   named its own, and the split is not known.
//! - **A tool's result** says what that tool itself paid: `cost_usd`. Most pay nothing, and say nothing.
//! - **What was read** has no number of its own: the model is paid for all of it at once.

use std::time::Duration;

use serde_json::{json, Map, Value};
use theseus_protocol::{NodeInfo, Usage};

use super::Core;
use crate::catalog::Catalog;

impl Core {
    pub(super) fn with_cost(&self, mut info: NodeInfo) -> NodeInfo {
        let Some(d) = info.detail.as_object_mut() else {
            return info;
        };
        let (key, says) = match info.kind.as_str() {
            "assistant_message" => ("cost_split", split(&self.catalog, d, info.at_unix_ms)),
            "tool_result" => ("cost_usd", paid(&d["meta"]).map(|usd| json!(usd))),
            _ => return info,
        };
        if let Some(v) = says {
            d.insert(key.into(), v);
        }
        info
    }
}

fn split(catalog: &Catalog, d: &Map<String, Value>, at_ms: u64) -> Option<Value> {
    let cost = d.get("cost_usd")?.as_f64().filter(|c| *c > 0.0)?;
    let usage: Usage = serde_json::from_value(d.get("usage")?.clone()).ok()?;
    let price = catalog.get(d.get("model")?.as_str()?)?;
    let parts = [Some(at_ms), None].map(|at| price.parts_usd(&usage, at));
    let came_to = |p: &&[(&str, f64); 4]| {
        let sum: f64 = p.iter().map(|(_, usd)| usd).sum();
        (sum - cost).abs() < 2e-6
    };
    let parts = parts.iter().find(came_to)?;
    Some(
        parts
            .iter()
            .map(|(k, usd)| (k.to_string(), json!(usd)))
            .collect::<Map<_, _>>()
            .into(),
    )
}

/// What a tool paid, by what its result keeps of it.
fn paid(meta: &Value) -> Option<f64> {
    let heard = || {
        let s = meta.get("speech")?;
        let price = crate::catalog::speech_price(s["provider"].as_str()?, s["model"].as_str()?)?;
        let long = Duration::try_from_secs_f64(s["seconds"].as_f64()?).ok()?;
        let micros = price.cost_micros(long, s["chars"].as_u64().unwrap_or(0) as usize);
        Some(theseus_kernel::micros_to_usd(micros))
    };
    (meta["cost_usd"].as_f64())
        .or_else(|| meta["subagent"]["cost_usd"].as_f64())
        .or_else(heard)
        .filter(|usd| *usd > 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_splits_into_what_was_charged_or_says_nothing() {
        let catalog = Catalog::builtin();
        let model = "claude-sonnet-5-5";
        let usage = Usage {
            input_tokens: 1_000,
            output_tokens: 200,
            cache_read_input_tokens: 50_000,
            cache_creation_input_tokens: 3_000,
            cache_creation_1h_input_tokens: 1_000,
            ..Default::default()
        };
        let price = catalog.get(model).unwrap();
        let cost = theseus_kernel::micros_to_usd(price.cost_micros(&usage));
        let d = |cost: f64| json!({"model": model, "usage": usage, "cost_usd": cost});
        let of = |cost: f64| split(&catalog, d(cost).as_object().unwrap(), 1);
        let parts = of(cost).unwrap();
        let sum: f64 = ["input", "cache_read", "cache_write", "output"]
            .map(|k| parts[k].as_f64().unwrap())
            .iter()
            .sum();
        assert!((sum - cost).abs() < 2e-6, "{parts} is {cost}");
        assert!(parts["cache_write"].as_f64() > parts["input"].as_f64());
        assert_eq!(of(cost * 1.5), None, "charged at another price");
        assert_eq!(of(0.0), None);
    }

    #[test]
    fn a_tools_result_says_what_that_tool_paid() {
        assert_eq!(paid(&json!({"cost_usd": 0.25})), Some(0.25));
        assert_eq!(paid(&json!({"subagent": {"cost_usd": 0.5}})), Some(0.5));
        let heard = json!({"speech": {"provider": "deepgram", "model": "nova-3", "seconds": 60.0, "chars": 9}});
        assert!(paid(&heard).unwrap() > 0.0);
        for free in [json!({}), json!({"cost_usd": 0.0}), json!(null)] {
            assert_eq!(paid(&free), None);
        }
    }
}
