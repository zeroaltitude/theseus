//! A reply's footer says how fast the model wrote (issue 133): `4.2 s · 1,899 tok/s · first token 190 ms`, beside
//! the total, from eight output tokens; the first token alone when the reply was short or the rate's figures are
//! missing (build 260).

use super::*;
use serde_json::json;

fn result_of(decode: Option<Value>, first_token_ms: Option<u64>) -> TurnSubmitResult {
    let mut v = super::tests::ended("t1", None);
    v["first_token_ms"] = json!(first_token_ms);
    if let Some(d) = decode {
        v["decode"] = d;
    }
    serde_json::from_value(v).unwrap()
}

#[test]
fn a_long_replys_footer_says_its_rate_and_first_token_beside_the_total() {
    let f = footer(&result_of(
        Some(json!({"output_tokens": 1900, "decode_ms": 1000, "calls": 1, "written_tokens": 1899})),
        Some(190),
    ));
    assert!(
        f.contains(" · 4.2 s · 1,899 tok/s · first token 190 ms"),
        "{f}"
    );
}

/// A short reply (under eight tokens), a turn with no figures, and a daemon before the field: no rate, and the first
/// token still said beside the total (build 260).
#[test]
fn a_short_reply_or_missing_figures_change_nothing() {
    let before = footer(&result_of(None, Some(190)));
    assert!(
        !before.contains("tok/s") && before.contains(" · 4.2 s · first token 190 ms"),
        "{before}"
    );
    let short = footer(&result_of(
        Some(json!({"output_tokens": 7, "decode_ms": 10, "calls": 1, "written_tokens": 6})),
        Some(190),
    ));
    assert_eq!(short, before);
}

/// Issue 147: beside the model, the footer names the thinking level the request that wrote the reply was sent with,
/// as the daemon read it from that request; a model with no such setting, and a daemon before the field, name
/// nothing; a held turn names no model and no level.
#[test]
fn the_footer_names_the_thinking_level_beside_the_model() {
    let mut v = super::tests::ended("t1", None);
    v["level"] = json!("effort high");
    let f = footer(&serde_json::from_value(v.clone()).unwrap());
    assert!(
        f.starts_with("-# sonnet · claude-sonnet-5 · effort high · 2 loops"),
        "{f}"
    );
    v["level"] = json!("thinking 16,000 tokens");
    let f = footer(&serde_json::from_value(v.clone()).unwrap());
    assert!(
        f.contains("claude-sonnet-5 · thinking 16,000 tokens · "),
        "{f}"
    );
    v.as_object_mut().unwrap().remove("level");
    let none = footer(&serde_json::from_value(v.clone()).unwrap());
    assert!(
        none.starts_with("-# sonnet · claude-sonnet-5 · 2 loops"),
        "{none}"
    );
    v["level"] = json!("effort high");
    v["stop_reason"] = json!("held");
    let held = footer(&serde_json::from_value(v).unwrap());
    assert!(!held.contains("effort high"), "{held}");
}
