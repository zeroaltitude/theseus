//! A failure told inside a 200 stream, on either of OpenAI's protocols. Most are the stream's: they pass with time, and
//! the call is made again. One kind is not: the provider's own policy declined what was sent. The same request is declined
//! again, and OpenAI asks that it not be sent again and that a person be told why.

use serde_json::{json, Value};

use crate::provider::{text_of, ModelResponse, ProviderError, Usage, MISALIGNED};

/// How many characters of what the model wrote count as one token where the provider did not count them: a few more tokens
/// than English prose has, since a budget reads the sum.
const CHARS_PER_TOKEN: u64 = 3;

/// A field of the error that `ev` carries: in its failed response, under `error`, or at the event's own top, where the
/// Responses API's `error` event has it.
pub(super) fn said<'a>(ev: &'a Value, key: &str) -> Option<&'a str> {
    [&ev["response"]["error"], &ev["error"], ev]
        .into_iter()
        .find_map(|e| e[key].as_str())
}

/// The error that `ev`'s failure is, `message` its words. A decline carries the refusal it is to a turn: `so_far` gives the
/// answer as far as it got, and whether the provider said what the call used. Where it did not, that is not known to be
/// nothing, so the call is counted at `est_input` and what was written, and the refusal says it is an estimate.
pub(super) fn failure(
    ev: &Value,
    message: String,
    est_input: u64,
    so_far: impl FnOnce() -> (ModelResponse, bool),
) -> ProviderError {
    let code = said(ev, "code");
    if !declined(code, &message) {
        return ProviderError::Stream {
            kind: "response_failed".into(),
            message,
        };
    }
    let (mut answer, counted) = so_far();
    // Nothing acts on a declined answer: its calls and its reasoning go, and what it said stays.
    answer.content.retain(|b| b["type"] == "text");
    answer.invalid_tool_inputs.clear();
    let written = text_of(&answer.content);
    let mut details =
        json!({"type": "refusal", "category": category(code, &message), "explanation": message});
    if let Some(c) = code {
        details["code"] = json!(c);
    }
    if !counted {
        answer.usage = Usage {
            input_tokens: est_input,
            output_tokens: (written.chars().count() as u64).div_ceil(CHARS_PER_TOKEN),
            ..Default::default()
        };
        details["usage_estimated"] = json!(true);
    }
    // The provider's words, said to be its own and not the model's: without them the turn would end in silence.
    let gap = if written.is_empty() { "" } else { "\n\n" };
    let why = format!("{gap}[The provider declined this request. Its words:] {message}");
    answer.content.push(json!({"type": "text", "text": why}));
    answer.text = text_of(&answer.content);
    answer.stop_reason = Some("refusal".into());
    answer.stop_details = Some(details);
    ProviderError::Declined {
        message,
        code: code.map(str::to_string),
        answer: Box::new(answer),
    }
}

/// Whether a failure is the provider's policy declining what was sent. Its codes for that all end alike (`cyber_policy`,
/// `bio_policy`, `image_content_policy_violation`). Its words tell where the code does not: `invalid_prompt` is a policy's
/// block or a fault of the input, and a code can be missing.
fn declined(code: Option<&str>, message: &str) -> bool {
    code.is_some_and(|c| c.ends_with("_policy") || c.ends_with("_policy_violation"))
        || message.contains("was flagged")
        || message.contains("been flagged")
}

/// The refusal's category, in the words the harness has rules for. A decline of no kind it knows is a general one, which is
/// a hard decline too: the same model is not asked again.
fn category(code: Option<&str>, message: &str) -> &'static str {
    match code {
        Some("cyber_policy") => "cyber",
        Some("bio_policy") => "bio",
        Some("misalignment_policy_violation") => MISALIGNED,
        _ if message.contains("cybersecurity") => "cyber",
        _ => "general_harms",
    }
}
