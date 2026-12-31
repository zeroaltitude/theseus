//! What stands under an answer given beside a working turn (`docs/design/an-answer-at-once.md`), as a reply's footer
//! stands under a reply: the profile and model that wrote it, its own cost, that the turn still works and for how long,
//! and the turn's link. It rides in the answer's post (`kind: "answer"`, its `footer`), so a post from a daemon before it
//! has none and is drawn as it was. What was not known is absent, and nothing is said of it.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(default)]
pub struct BesideFooter {
    #[serde(skip_serializing_if = "String::is_empty")]
    #[cfg_attr(test, ts(as = "Option<String>", optional))]
    pub profile: String,
    /// The model that served the call.
    #[serde(skip_serializing_if = "String::is_empty")]
    #[cfg_attr(test, ts(as = "Option<String>", optional))]
    pub model: String,
    /// The call's own cost.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub cost_usd: Option<f64>,
    /// How long the turn had run when the answer was written; none when it had ended by then.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub working_ms: Option<u64>,
    /// The turn in the cockpit.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub inspect_url: Option<String>,
}

impl BesideFooter {
    /// Its words in a reply's order, but for the link, which each surface draws its own way.
    pub fn bits(&self) -> Vec<String> {
        let named = [&self.profile, &self.model].into_iter();
        let mut bits: Vec<String> = named.filter(|s| !s.is_empty()).cloned().collect();
        bits.extend(self.cost_usd.map(crate::cost::usd));
        let ran = |ms| format!("still working, {} so far", crate::human_time::span(ms));
        bits.extend(self.working_ms.map(ran));
        bits
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_not_known_is_left_out() {
        let whole = BesideFooter {
            profile: "opus".into(),
            model: "claude-opus-5-6".into(),
            cost_usd: Some(0.0312),
            working_ms: Some(12 * 60_000 + 5_000),
            inspect_url: None,
        };
        assert_eq!(
            whole.bits().join(" · "),
            "opus · claude-opus-5-6 · $0.0312 · still working, 12m so far"
        );
        let some: BesideFooter = serde_json::from_str(r#"{"model": "m", "newer": 1}"#).unwrap();
        assert_eq!(some.bits(), ["m"]);
        assert!(BesideFooter::default().bits().is_empty());
        assert_eq!(
            serde_json::to_string(&BesideFooter::default()).unwrap(),
            "{}"
        );
    }
}
