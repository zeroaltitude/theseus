//! The status line (`theseus ask`, with `--trace` or without) says how fast the model wrote (issue 133): the rate
//! while it wrote, beside the total and the first token it already says, from eight output tokens.

use super::status_line;
use theseus_protocol::{Decode, TurnSubmitResult};

fn result(decode: Option<Decode>) -> TurnSubmitResult {
    TurnSubmitResult {
        session_id: "ses_a".into(),
        turn_id: "turn_a".into(),
        loops: 1,
        stop_reason: "end_turn".into(),
        model: "gpt-oss-120b".into(),
        provider: "cerebras".into(),
        profile: "gpt_oss".into(),
        elapsed_ms: 1_190,
        first_token_ms: Some(190),
        decode,
        ..Default::default()
    }
}

#[test]
fn the_status_line_says_the_rate_beside_the_total_and_the_first_token() {
    let d = Decode {
        output_tokens: 1_900,
        decode_ms: 1_000,
        calls: 1,
        written_tokens: Some(1_899),
    };
    let line = status_line(&result(Some(d)));
    assert!(
        line.contains(" · 1190 ms (first token 190 ms) · 1,899 tok/s · session ses_a"),
        "{line}"
    );
}

#[test]
fn a_short_reply_or_no_figures_say_no_rate() {
    let none = status_line(&result(None));
    assert!(
        none.contains(" · 1190 ms (first token 190 ms) · session ses_a"),
        "{none}"
    );
    // Under the cutoff of eight tokens (build 260).
    let short = Decode {
        output_tokens: 7,
        decode_ms: 10,
        calls: 1,
        written_tokens: Some(6),
    };
    assert_eq!(status_line(&result(Some(short))), none);
}
