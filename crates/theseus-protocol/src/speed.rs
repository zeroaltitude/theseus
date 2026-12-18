//! How fast the model wrote a reply (issue 133): its output rate, tokens a second after the first token, and the time
//! to that first token, as every surface says them. The Discord reply's footer, the CLI's status line (`theseus ask`,
//! with `--trace` or without), the terminal UI's line after a reply, and the cockpit's turn header (its own copy,
//! `cockpit/src/lib/speed.ts`, with the same rule) print them.
//!
//! The figures are the provider calls' own: each call's output tokens from its usage (the model's reasoning included,
//! since this is decode speed) and its time after its first token from its own timing. Nothing is estimated. A turn of
//! several loops adds its calls: its rate is its output tokens over its summed decode time, so the time spent in
//! tools, and each call's wait for its first token, are left out.

use serde::{Deserialize, Serialize};

use crate::TurnSubmitResult;

/// A reply of fewer output tokens than this says no rate: over a few dozen tokens a rate is mostly the stream's
/// granularity (a whole 40-token reply can arrive in two chunks), so the number would be noise.
pub const SPEED_MIN_TOKENS: u64 = 40;

/// What a turn's provider calls wrote and how long they took to write it, after each call's first token.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Decode {
    /// The counted calls' output tokens, the model's reasoning included.
    pub output_tokens: u64,
    /// Each counted call's time from its first token to its end, summed (ms).
    pub decode_ms: u64,
    /// The calls counted.
    pub calls: u32,
}

impl Decode {
    /// One provider call, from its own usage and timing. It counts only with every figure: a first token after the
    /// call began (a zero is no measurement), at least two output tokens, and some time after its first token. A call
    /// without them adds nothing, so a rate is never made from a guess.
    pub fn add_call(&mut self, output_tokens: u64, first_token_ms: Option<u64>, total_ms: u64) {
        let Some(first) = first_token_ms.filter(|&ms| ms > 0) else {
            return;
        };
        let after = total_ms.saturating_sub(first);
        if output_tokens < 2 || after == 0 {
            return;
        }
        self.output_tokens = self.output_tokens.saturating_add(output_tokens);
        self.decode_ms = self.decode_ms.saturating_add(after);
        self.calls = self.calls.saturating_add(1);
    }

    /// Tokens a second after the first token: the counted output tokens, less each call's first, over the summed
    /// time after each call's first token. One call: (output tokens − 1) / (total time − time to the first token).
    /// None when nothing was counted or the reply is short (under [`SPEED_MIN_TOKENS`]).
    pub fn per_second(&self) -> Option<f64> {
        if self.calls == 0 || self.decode_ms == 0 || self.output_tokens < SPEED_MIN_TOKENS {
            return None;
        }
        let tokens = self.output_tokens.saturating_sub(u64::from(self.calls));
        Some(tokens as f64 * 1000.0 / self.decode_ms as f64)
    }

    /// `1,900 tok/s`, or None as [`Decode::per_second`].
    pub fn rate_words(&self) -> Option<String> {
        self.per_second().map(|r| format!("{} tok/s", rate(r)))
    }
}

impl TurnSubmitResult {
    /// The reply's speed as a footer says it, beside its total time: `1,900 tok/s · first token 190 ms`. The first
    /// token is the last loop's, the one the reply itself began with (the figure the CLI and the cockpit already
    /// show). None when there is no rate: a short reply, a turn with no figures, or a daemon before them.
    pub fn speed_words(&self) -> Option<String> {
        let rate = self.decode.as_ref()?.rate_words()?;
        Some(match self.first_token_ms.filter(|&ms| ms > 0) {
            Some(ms) => format!("{rate} · first token {}", first_token(ms)),
            None => rate,
        })
    }
}

/// A rate in whole tokens with thousands grouped (`1,900`), or one decimal under ten (`8.5`).
fn rate(r: f64) -> String {
    if r < 10.0 {
        return format!("{r:.1}");
    }
    let n = r.round() as u64;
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

/// `190 ms` under a second, `1.2 s` from one.
fn first_token(ms: u64) -> String {
    match ms {
        0..=999 => format!("{ms} ms"),
        _ => format!("{:.1} s", ms as f64 / 1000.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(out: u64, first: Option<u64>, total: u64) -> Decode {
        let mut d = Decode::default();
        d.add_call(out, first, total);
        d
    }

    /// The owner's measurement of 2026-12-17, as invented figures: 1,900 tokens, the first at 190 ms, all of them by
    /// 1.19 s: (1,900 − 1) / 1.0 s.
    #[test]
    fn one_calls_rate_is_its_tokens_after_the_first_over_its_time_after_the_first() {
        let d = one(1_900, Some(190), 1_190);
        assert_eq!(
            d,
            Decode {
                output_tokens: 1_900,
                decode_ms: 1_000,
                calls: 1
            }
        );
        assert_eq!(d.per_second(), Some(1_899.0));
        assert_eq!(d.rate_words().as_deref(), Some("1,899 tok/s"));
    }

    /// Several loops: the turn's output tokens (less each call's first) over its summed decode time; the time
    /// between the calls (tools) and each call's wait for its first token count nowhere.
    #[test]
    fn many_loops_add_their_tokens_and_their_decode_times() {
        let mut d = Decode::default();
        d.add_call(201, Some(900), 1_900); // 200 after the first in 1.0 s
        d.add_call(601, Some(4_000), 7_000); // 600 after the first in 3.0 s
        assert_eq!(
            d,
            Decode {
                output_tokens: 802,
                decode_ms: 4_000,
                calls: 2
            }
        );
        assert_eq!(d.per_second(), Some(200.0));
        assert_eq!(d.rate_words().as_deref(), Some("200 tok/s"));
    }

    /// A call missing a figure adds nothing: no first token, under two tokens, or no time after its first token.
    #[test]
    fn a_call_missing_a_figure_is_not_counted() {
        assert_eq!(one(500, None, 2_000), Decode::default());
        assert_eq!(one(500, Some(0), 2_000), Decode::default());
        assert_eq!(one(1, Some(100), 2_000), Decode::default());
        assert_eq!(one(0, Some(100), 2_000), Decode::default());
        assert_eq!(one(500, Some(2_000), 2_000), Decode::default());
        assert_eq!(one(500, Some(3_000), 2_000), Decode::default());
        // Beside a counted call, it changes nothing.
        let mut d = one(201, Some(100), 1_100);
        d.add_call(900, None, 9_000);
        assert_eq!(d, one(201, Some(100), 1_100));
    }

    /// Nothing counted, or a short reply, says no rate.
    #[test]
    fn a_short_reply_or_none_counted_says_no_rate() {
        assert_eq!(Decode::default().per_second(), None);
        assert_eq!(one(SPEED_MIN_TOKENS - 1, Some(100), 200).per_second(), None);
        assert!(one(SPEED_MIN_TOKENS, Some(100), 200).per_second().is_some());
        // Two loops whose sum is long enough are not short.
        let mut d = one(30, Some(100), 200);
        d.add_call(30, Some(100), 200);
        assert_eq!(d.per_second(), Some(290.0));
    }

    #[test]
    fn a_slow_rate_keeps_a_decimal_and_a_fast_one_groups_its_thousands() {
        assert_eq!(
            one(86, Some(1_000), 11_000).rate_words().as_deref(),
            Some("8.5 tok/s")
        );
        assert_eq!(
            one(25_001, Some(200), 10_200).rate_words().as_deref(),
            Some("2,500 tok/s")
        );
        assert_eq!(
            one(1_000_001, Some(1), 1_001).rate_words().as_deref(),
            Some("1,000,000 tok/s")
        );
        assert_eq!(rate(999.6), "1,000");
    }

    fn result(decode: Option<Decode>, first_token_ms: Option<u64>) -> TurnSubmitResult {
        TurnSubmitResult {
            decode,
            first_token_ms,
            ..Default::default()
        }
    }

    /// The footer's words: the rate, then the first token (ms under a second, s from one); the rate alone with no
    /// first token; nothing at all for a short reply, a turn with no figures, or a daemon before them.
    #[test]
    fn the_footer_says_the_rate_and_the_first_token_or_nothing() {
        let d = Some(one(1_900, Some(190), 1_190));
        assert_eq!(
            result(d, Some(190)).speed_words().as_deref(),
            Some("1,899 tok/s · first token 190 ms")
        );
        assert_eq!(
            result(d, Some(1_240)).speed_words().as_deref(),
            Some("1,899 tok/s · first token 1.2 s")
        );
        assert_eq!(
            result(d, None).speed_words().as_deref(),
            Some("1,899 tok/s")
        );
        assert_eq!(
            result(d, Some(0)).speed_words().as_deref(),
            Some("1,899 tok/s")
        );
        assert_eq!(
            result(Some(one(12, Some(190), 200)), Some(190)).speed_words(),
            None
        );
        assert_eq!(result(None, Some(190)).speed_words(), None);
    }

    /// A daemon before the field sends none, and a turn with no rate sends none: the result reads as it did.
    #[test]
    fn the_field_is_absent_when_unset_and_optional_when_read() {
        let v = serde_json::to_value(result(None, None)).unwrap();
        assert!(v.get("decode").is_none());
        let back: TurnSubmitResult = serde_json::from_value(v).unwrap();
        assert_eq!(back.decode, None);
    }
}
