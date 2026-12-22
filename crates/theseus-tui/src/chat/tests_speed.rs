//! A turn's line says how fast the model wrote (issue 133): `1.2 s · 1,899 tok/s · first token 190 ms · Sonnet 5.5`
//! from eight output tokens, and only its first token for a short reply (build 260).

use std::sync::Arc;

use crossterm::event::KeyCode;
use theseus_protocol::{Decode, TurnSubmitResult};

use super::tests::{Rig, SID};
use crate::tests::Answer;

/// The first turn is long (1,900 tokens, the first at 190 ms, the last at 1.19 s), the second short.
fn script() -> crate::tests::Script {
    let base = super::tests::script();
    let sent = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    Arc::new(move |m, p| -> Answer {
        if m != "turn.submit" {
            return base(m, p);
        }
        let n = sent.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let out = [1_900, 7][n.min(1)];
        let r = TurnSubmitResult {
            session_id: SID.into(),
            turn_id: format!("turn_s{n}"),
            output: format!("Answer {n}."),
            model: "claude-sonnet-5-5".into(),
            // The first turn's request was sent with a level, the second's with none (issue 147).
            level: (n == 0).then(|| "effort high".to_string()),
            profile: "sonnet".into(),
            elapsed_ms: 1_200,
            first_token_ms: Some(190),
            decode: Some(Decode {
                output_tokens: out,
                decode_ms: 1_000,
                calls: 1,
                written_tokens: Some(out - 1),
            }),
            stop_reason: "end_turn".into(),
            ..Default::default()
        };
        Ok(serde_json::to_value(r).unwrap())
    })
}

#[tokio::test(start_paused = true)]
async fn a_long_turns_line_says_its_rate_and_a_short_ones_does_not() {
    let mut r = Rig::with(100, 40, script()).await;
    r.ready().await;
    r.type_text("one").await;
    r.press(KeyCode::Enter).await;
    r.shows("1.2 s · 1,899 tok/s · first token 190 ms · Sonnet 5.5 · effort high")
        .await;
    r.type_text("two").await;
    r.press(KeyCode::Enter).await;
    r.shows("Answer 1.").await;
    let text = r.text();
    assert_eq!(text.matches("tok/s").count(), 1, "{text}");
    assert_eq!(
        text.matches("1.2 s · first token 190 ms · Sonnet 5.5")
            .count(),
        1,
        "{text}"
    );
}
