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
