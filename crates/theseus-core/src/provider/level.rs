//! The thinking level a request goes out with, in a reply footer's words (issue 147; the owner,
//! Discord message 1584770210445918220, 2026-12-21 20:11 MST: "theseus lists the model used, but
//! not the thinking level, and it should list both").
//!
//! It is read from the request about to be sent, by the provider's name (`Provider::name`, which a
//! wrapper passes through), through the same functions that write that wire ([`of`]), so a level a
//! route, a fit or a pin changed is named as it was used, and the config is never read for it:
//! - Anthropic: the effort the request runs at (its last per-message effort, else
//!   `output_config.effort`), or its thinking budget, or "no thinking" when the request turns
//!   thinking off; nothing when it sets neither (a model with no such setting).
//! - OpenAI's Responses wire: the reasoning effort it sends (`reasoning.effort`); Chat
//!   Completions: its `reasoning_effort`. Nothing when the request sends none: the model's own
//!   default is not guessed at.

use serde_json::Value;

use super::ProviderRequest;

/// The words for an effort level, as the footer shows it: `effort high`.
pub fn effort_words(e: &str) -> String {
    format!("effort {e}")
}

/// The level `req` goes out with on the provider named `provider` (`Provider::name`): Anthropic's
/// Messages wire, OpenAI's Responses or Chat Completions; none for any other provider (a fake, a
/// test double), which says nothing it does not know.
pub fn of(provider: &str, req: &ProviderRequest) -> Option<String> {
    match provider {
        "anthropic" => anthropic(req),
        "openai" => super::openai::responses_level(req),
        "openai_chat" => super::openai::chat_level(req),
        _ => None,
    }
}

/// An Anthropic request's level ([`of`]).
pub fn anthropic(req: &ProviderRequest) -> Option<String> {
    let effort = crate::compiler::effort::effective(req).and_then(|e| {
        serde_json::to_value(e)
            .ok()
            .and_then(|v| v.as_str().map(effort_words))
    });
    let thinking = req.thinking.as_ref();
    let kind = thinking.and_then(|t| t.get("type")).and_then(Value::as_str);
    let budget = thinking
        .and_then(|t| t.get("budget_tokens"))
        .and_then(Value::as_u64);
    let with = |head: String| match &effort {
        Some(e) => format!("{head}, {e}"),
        None => head,
    };
    match (kind, budget) {
        (Some("disabled"), _) => Some(with("no thinking".into())),
        (Some("enabled"), Some(b)) => Some(with(format!("thinking {} tokens", thousands(b)))),
        (Some("adaptive"), _) => Some(effort.unwrap_or_else(|| "adaptive thinking".into())),
        _ => effort,
    }
}

/// `n` with a comma between each three digits: `16,000`.
fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn req(thinking: Option<Value>, output_config: Option<Value>) -> ProviderRequest {
        ProviderRequest {
            model: "claude-x".into(),
            max_tokens: 100,
            system: vec![],
            messages: vec![json!({"role": "user", "content": [{"type": "text", "text": "hi"}]})],
            tools: vec![],
            thinking,
            output_config,
            cache_control: None,
            betas: vec![],
            extra: Default::default(),
            image_tokens: 0,
        }
    }

    /// Each Anthropic shape names what the request carries, and nothing it does not.
    #[test]
    fn an_anthropic_request_names_its_effort_its_budget_or_no_thinking() {
        let adaptive = Some(json!({"type": "adaptive", "display": "summarized"}));
        let high = Some(json!({"effort": "high"}));
        assert_eq!(
            anthropic(&req(adaptive.clone(), high.clone())).as_deref(),
            Some("effort high")
        );
        assert_eq!(
            anthropic(&req(adaptive, None)).as_deref(),
            Some("adaptive thinking")
        );
        let budget = Some(json!({"type": "enabled", "budget_tokens": 16000}));
        assert_eq!(
            anthropic(&req(budget.clone(), None)).as_deref(),
            Some("thinking 16,000 tokens")
        );
        assert_eq!(
            anthropic(&req(budget, high.clone())).as_deref(),
            Some("thinking 16,000 tokens, effort high")
        );
        let off = Some(json!({"type": "disabled"}));
        assert_eq!(anthropic(&req(off, None)).as_deref(), Some("no thinking"));
        // A model with no such setting: nothing, not a guess.
        assert_eq!(anthropic(&req(None, None)), None);
        assert_eq!(anthropic(&req(None, high)).as_deref(), Some("effort high"));
    }

    /// The per-message effort the request runs at wins over its top-level one: the level is the
    /// request's own, as the provider reads it.
    #[test]
    fn a_per_message_effort_is_the_level_the_request_runs_at() {
        let mut r = req(
            Some(json!({"type": "adaptive"})),
            Some(json!({"effort": "high"})),
        );
        r.messages.insert(
            0,
            json!({"role": "system", "output_config": {"effort": "low"}}),
        );
        assert_eq!(anthropic(&r).as_deref(), Some("effort low"));
    }

    /// OpenAI's two wires name the reasoning effort each sends, and nothing when it sends none; a
    /// provider this does not know names nothing.
    #[test]
    fn openai_names_the_reasoning_effort_it_sends_and_others_name_nothing() {
        let named = req(
            Some(json!({"type": "adaptive"})),
            Some(json!({"effort": "medium"})),
        );
        assert_eq!(of("openai", &named).as_deref(), Some("effort medium"));
        assert_eq!(of("openai_chat", &named).as_deref(), Some("effort medium"));
        // Responses: a budget alone is sent as its band; thinking off sends no reasoning at all.
        let budget = req(
            Some(json!({"type": "enabled", "budget_tokens": 20000})),
            None,
        );
        assert_eq!(of("openai", &budget).as_deref(), Some("effort high"));
        let off = req(
            Some(json!({"type": "disabled"})),
            Some(json!({"effort": "high"})),
        );
        assert_eq!(of("openai", &off), None);
        // Chat sends `reasoning_effort` only for a named effort, in its three words.
        assert_eq!(of("openai_chat", &budget), None);
        let max = req(None, Some(json!({"effort": "max"})));
        assert_eq!(of("openai_chat", &max).as_deref(), Some("effort high"));
        assert_eq!(of("fake", &named), None);
        assert_eq!(of("anthropic", &named).as_deref(), Some("effort medium"));
    }

    #[test]
    fn thousands_puts_a_comma_between_each_three_digits() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1000), "1,000");
        assert_eq!(thousands(1_234_567), "1,234,567");
    }
}
