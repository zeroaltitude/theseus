//! How fast the model wrote a reply (issue 133): its output rate, tokens a second while it wrote, and the time to its
//! first token, as every surface says them. The Discord reply's footer, the CLI's status line (`theseus ask`, with
//! `--trace` or without), the terminal UI's line after a reply, and the cockpit's turn header (its own copy,
//! `cockpit/src/lib/speed.ts`, with the same rule) print them.
//!
//! The figures are the provider calls' own: each call's output tokens from its usage (the model's reasoning included,
//! since this is decode speed) and its writing window from its own stream ([`Window`]). A turn of several loops adds
//! its calls: its rate is the tokens written inside the windows over the windows' summed time, so the time spent in
//! tools, and each call's wait before it began writing, are left out. A call whose stream cannot show when its tokens
//! were written (it came in one burst, it never said its end, or it hid reasoning it was billed for) is not counted,
//! so a rate is never made from a guess.

use serde::{Deserialize, Serialize};

use crate::TurnSubmitResult;

/// A reply of fewer output tokens than this says no rate (build 260; 40 before it, which hid a "thanks" or a "hi"). It
/// is low because the window, not the token count, is what makes a rate honest: a call that cannot support one is
/// never counted ([`Window::supports`]). A first token is said whatever the count.
pub const SPEED_MIN_TOKENS: u64 = 8;

/// Under this many milliseconds of writing, a rate is said to two significant figures (`2,800 tok/s`, not `2,846`):
/// the window is stored to the nearest millisecond, so a 13 ms window is good to about ±4%, and four figures would
/// claim more than it measured.
pub const SPEED_ROUGH_MS: u64 = 100;

/// At most this many pieces of output an arrival, on average, after the window's opening: more is a burst that a pause
/// in the reader split (a held reply read in two parts a few milliseconds apart), not a model writing. A paced stream
/// carries one or two pieces an arrival (gpt-oss-120b's host one, Claude's paced text one); Claude's thinking burst and
/// the paced text after it about three.
pub const SPEED_MAX_PIECES_AN_ARRIVAL: u32 = 16;

/// One provider call's writing window, as its own stream showed it (issue 133, build 260). The daemon's provider arms
/// build it as the events arrive (`theseus-core`'s `provider/pace.rs`); [`Decode::add_call`] decides from it whether
/// the call can be counted.
///
/// An *arrival* is a run of network reads with less than a millisecond between them: the bytes a burst delivers at
/// once. The window opens at the arrival in which the stream showed the model began writing (an Anthropic call's
/// first content block, a Responses call's first item begun, a Chat Completions call's first piece of output) and
/// closes at the stream's own end.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Window {
    /// From the arrival that opened the window to the stream's own end, in microseconds.
    pub span_us: u64,
    /// The pieces of output (deltas of text, reasoning or a call's arguments) from the opening arrival on.
    pub pieces: u32,
    /// Of them, the ones in the opening arrival itself: they were written before the window opened.
    pub first: u32,
    /// The arrivals after the opening one that carried pieces.
    #[serde(default)]
    pub arrivals: u32,
    /// Whether the stream said its own end (Anthropic's `message_stop`, the Responses API's `response.completed`,
    /// Chat Completions' `[DONE]`), rather than only stopping.
    pub ended: bool,
    /// Whether the call was billed for reasoning its stream did not carry and did not show the start of, so the
    /// tokens were written before the window opened.
    pub hidden: bool,
}

impl Window {
    /// Whether the window can carry a rate: the stream said its end, hid nothing before it opened, and delivered its
    /// output after its opening arrival over enough arrivals. One burst (everything in the arrival that opened the
    /// window, as when a server holds the whole reply and sends it at once) shows no writing time at all, and a burst
    /// split by a pause carries more than [`SPEED_MAX_PIECES_AN_ARRIVAL`] pieces an arrival.
    pub fn supports(&self) -> bool {
        let after = self.pieces.saturating_sub(self.first);
        self.ended
            && !self.hidden
            && after > 0
            && after <= self.arrivals.saturating_mul(SPEED_MAX_PIECES_AN_ARRIVAL)
    }

    /// The window to the nearest millisecond.
    pub fn ms(&self) -> u64 {
        self.span_us.saturating_add(500) / 1000
    }

    /// Of a call's output tokens, the ones written inside the window: those in the opening arrival are taken off in
    /// proportion to its pieces (a stream that sends about fifteen tokens a piece, as gpt-oss-120b's host does, would
    /// otherwise count its first fifteen against no time).
    pub fn written(&self, output_tokens: u64) -> u64 {
        if self.pieces == 0 {
            return 0;
        }
        let after = u128::from(self.pieces.saturating_sub(self.first));
        (u128::from(output_tokens) * after / u128::from(self.pieces)) as u64
    }
}

/// What a turn's provider calls wrote and how long they took to write it, inside each call's writing window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Decode {
    /// The counted calls' output tokens, the model's reasoning included.
    pub output_tokens: u64,
    /// Each counted call's writing window, summed (ms).
    pub decode_ms: u64,
    /// The calls counted.
    pub calls: u32,
    /// Of the output tokens, the ones written inside the windows (build 260). Absent on a row from builds 257 to 259,
    /// whose window ran from the first delta and could be one burst: such a row says no rate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub written_tokens: Option<u64>,
}

impl Decode {
    /// One provider call, from its own usage and its stream's window. It counts only when the window supports a rate
    /// ([`Window::supports`]), the call wrote at least two tokens, and the window rounds to at least a millisecond. A
    /// call without them adds nothing, so a rate is never made from a guess.
    pub fn add_call(&mut self, output_tokens: u64, window: Option<&Window>) {
        let Some(w) = window.filter(|w| w.supports()) else {
            return;
        };
        let (ms, written) = (w.ms(), w.written(output_tokens));
        if output_tokens < 2 || ms == 0 || written == 0 {
            return;
        }
        self.output_tokens = self.output_tokens.saturating_add(output_tokens);
        self.decode_ms = self.decode_ms.saturating_add(ms);
        self.calls = self.calls.saturating_add(1);
        self.written_tokens = Some(self.written_tokens.unwrap_or(0).saturating_add(written));
    }

    /// Tokens a second while the model wrote: the tokens written inside the counted windows over the windows' summed
    /// time. None when nothing was counted, the reply is short (under [`SPEED_MIN_TOKENS`]), or the row is from before
    /// the window.
    pub fn per_second(&self) -> Option<f64> {
        let written = self.written_tokens?;
        if self.calls == 0 || self.decode_ms == 0 || self.output_tokens < SPEED_MIN_TOKENS {
            return None;
        }
        Some(written as f64 * 1000.0 / self.decode_ms as f64)
    }

    /// `1,900 tok/s`, or None as [`Decode::per_second`]. Two significant figures under [`SPEED_ROUGH_MS`].
    pub fn rate_words(&self) -> Option<String> {
        self.per_second()
            .map(|r| format!("{} tok/s", rate(r, self.decode_ms)))
    }
}

impl TurnSubmitResult {
    /// The reply's speed as a footer says it, beside its total time: `1,900 tok/s · first token 190 ms`. Each part
    /// stands alone: the first token whenever it is known (the last loop's, the one the reply itself began with, as
    /// the CLI and the cockpit show it), the rate whenever [`Decode::rate_words`] has one. None with neither.
    pub fn speed_words(&self) -> Option<String> {
        let rate = self.decode.as_ref().and_then(Decode::rate_words);
        let first = (self.first_token_ms).map(|ms| format!("first token {}", first_token(ms)));
        match (rate, first) {
            (Some(r), Some(f)) => Some(format!("{r} · {f}")),
            (r, f) => r.or(f),
        }
    }
}

/// A rate in whole tokens with thousands grouped (`1,900`), or one decimal under ten (`8.5`). From a window under
/// [`SPEED_ROUGH_MS`], two significant figures (`2,800`). Every rounding is half up and made once, from the rate itself,
/// so the cockpit's copy (`Math.round`) says the same digits.
fn rate(r: f64, decode_ms: u64) -> String {
    let tenths = (r * 10.0).round() / 10.0;
    if tenths < 10.0 {
        return format!("{tenths:.1}");
    }
    let mut n = r.round() as u64;
    if decode_ms < SPEED_ROUGH_MS {
        let digits = (r.floor() as u64).to_string().len() as u32;
        let step = 10u64.pow(digits.saturating_sub(2));
        n = (r / step as f64).round() as u64 * step;
    }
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

    /// A window that said its end and hid nothing: `span_ms` long, `pieces` pieces from its opening arrival on,
    /// `first` of them in that arrival.
    fn win(span_ms: u64, pieces: u32, first: u32) -> Window {
        Window {
            span_us: span_ms * 1000,
            pieces,
            first,
            arrivals: pieces - first,
            ended: true,
            hidden: false,
        }
    }

    fn one(out: u64, w: Window) -> Decode {
        let mut d = Decode::default();
        d.add_call(out, Some(&w));
        d
    }

    /// The owner's measurement of 2026-12-17, as invented figures: 1,900 tokens in 100 pieces over 1.0 s of writing,
    /// one piece (19 tokens) in the arrival that opened the window: (1,900 − 19) / 1.0 s.
    #[test]
    fn one_calls_rate_is_its_tokens_after_the_first_over_its_time_after_the_first() {
        let d = one(1_900, win(1_000, 100, 1));
        assert_eq!(
            d,
            Decode {
                output_tokens: 1_900,
                decode_ms: 1_000,
                calls: 1,
                written_tokens: Some(1_881),
            }
        );
        assert_eq!(d.per_second(), Some(1_881.0));
        assert_eq!(d.rate_words().as_deref(), Some("1,881 tok/s"));
    }

    /// Several loops: the tokens written inside each call's window over the windows' summed time; the time between
    /// the calls (tools) and each call's wait before it began writing count nowhere.
    #[test]
    fn many_loops_add_their_tokens_and_their_decode_times() {
        let mut d = Decode::default();
        d.add_call(201, Some(&win(1_000, 201, 1))); // 200 written in 1.0 s
        d.add_call(601, Some(&win(3_000, 601, 1))); // 600 written in 3.0 s
        assert_eq!(
            d,
            Decode {
                output_tokens: 802,
                decode_ms: 4_000,
                calls: 2,
                written_tokens: Some(800),
            }
        );
        assert_eq!(d.per_second(), Some(200.0));
        assert_eq!(d.rate_words().as_deref(), Some("200 tok/s"));
    }

    /// A call whose stream cannot support a rate adds nothing: no window, no end said, reasoning hidden before the
    /// window, one burst (every piece in the opening arrival), no pieces, under two tokens, or under half a
    /// millisecond of window.
    #[test]
    fn a_call_missing_a_figure_is_not_counted() {
        let mut d = Decode::default();
        d.add_call(500, None);
        assert_eq!(d, Decode::default());
        let unended = Window {
            ended: false,
            ..win(1_000, 50, 1)
        };
        assert_eq!(one(500, unended), Decode::default());
        let hidden = Window {
            hidden: true,
            ..win(1_000, 50, 1)
        };
        assert_eq!(one(500, hidden), Decode::default());
        assert_eq!(one(500, win(1_000, 50, 50)), Decode::default());
        assert_eq!(one(500, win(1_000, 0, 0)), Decode::default());
        assert_eq!(one(1, win(1_000, 50, 1)), Decode::default());
        assert_eq!(one(0, win(1_000, 50, 1)), Decode::default());
        let under = Window {
            span_us: 499,
            ..win(0, 50, 1)
        };
        let spread_thin = Window {
            arrivals: 0,
            ..win(1_000, 50, 1)
        };
        assert_eq!(one(500, spread_thin), Decode::default());
        assert_eq!(one(500, under), Decode::default());
        // Beside a counted call, it changes nothing.
        let mut d = one(201, win(1_000, 201, 1));
        d.add_call(900, Some(&win(9_000, 90, 90)));
        assert_eq!(d, one(201, win(1_000, 201, 1)));
    }

    /// Nothing counted, or a reply under the cutoff, says no rate; at the cutoff it does.
    #[test]
    fn a_short_reply_or_none_counted_says_no_rate() {
        assert_eq!(Decode::default().per_second(), None);
        assert_eq!(one(SPEED_MIN_TOKENS - 1, win(100, 7, 1)).per_second(), None);
        assert!(one(SPEED_MIN_TOKENS, win(100, 8, 1)).per_second().is_some());
        // Two loops whose sum reaches the cutoff are not short.
        let mut d = one(5, win(100, 5, 1));
        d.add_call(5, Some(&win(100, 5, 1)));
        assert_eq!(d.per_second(), Some(40.0));
    }

    #[test]
    fn a_slow_rate_keeps_a_decimal_and_a_fast_one_groups_its_thousands() {
        assert_eq!(
            one(86, win(10_000, 86, 1)).rate_words().as_deref(),
            Some("8.5 tok/s")
        );
        assert_eq!(
            one(25_001, win(10_000, 25_001, 1)).rate_words().as_deref(),
            Some("2,500 tok/s")
        );
        assert_eq!(
            one(1_000_001, win(1_000, 1_000_001, 1))
                .rate_words()
                .as_deref(),
            Some("1,000,000 tok/s")
        );
        assert_eq!(rate(999.6, 1_000), "1,000");
    }

    fn result(decode: Option<Decode>, first_token_ms: Option<u64>) -> TurnSubmitResult {
        TurnSubmitResult {
            decode,
            first_token_ms,
            ..Default::default()
        }
    }

    /// The footer's words: the rate, then the first token (ms under a second, s from one); either alone when the
    /// other is missing (a short reply, a turn with no figures, or a daemon before them still says its first token);
    /// nothing with neither.
    #[test]
    fn the_footer_says_the_rate_and_the_first_token_or_nothing() {
        let d = Some(Decode {
            output_tokens: 1_900,
            decode_ms: 1_000,
            calls: 1,
            written_tokens: Some(1_899),
        });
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
            Some("1,899 tok/s · first token 0 ms")
        );
        assert_eq!(
            result(Some(one(5, win(200, 5, 1))), Some(190))
                .speed_words()
                .as_deref(),
            Some("first token 190 ms")
        );
        assert_eq!(
            result(None, Some(190)).speed_words().as_deref(),
            Some("first token 190 ms")
        );
        assert_eq!(result(None, None).speed_words(), None);
    }

    /// A daemon before the field sends none, and a turn with no rate sends none: the result reads as it did.
    #[test]
    fn the_field_is_absent_when_unset_and_optional_when_read() {
        let v = serde_json::to_value(result(None, None)).unwrap();
        assert!(v.get("decode").is_none());
        let back: TurnSubmitResult = serde_json::from_value(v).unwrap();
        assert_eq!(back.decode, None);
    }

    /// The edges of the cutoff (build 260): seven tokens say no rate, eight do, and the first token is said either
    /// way.
    #[test]
    fn the_cutoff_is_eight_tokens_and_the_first_token_stands_alone() {
        assert_eq!(SPEED_MIN_TOKENS, 8);
        let below = Some(one(7, win(20, 7, 1)));
        assert_eq!(
            result(below, Some(290)).speed_words().as_deref(),
            Some("first token 290 ms")
        );
        let at = Some(one(8, win(20, 8, 1)));
        assert_eq!(
            result(at, Some(290)).speed_words().as_deref(),
            Some("350 tok/s · first token 290 ms")
        );
    }

    /// A tiny window (the ledger's gpt-oss-120b reply of 2026-12-18: 38 tokens, the window 13 ms): it is said, to two
    /// significant figures, since ±0.5 ms of rounding is ±4% of it; a window of 1 ms still says a figure, and one of
    /// 100 ms or more says every figure.
    #[test]
    fn a_tiny_window_says_two_significant_figures() {
        // Three pieces, one in the opening arrival: 25 of the 38 tokens written in 13 ms, 1,923 tok/s.
        let d = one(38, win(13, 3, 1));
        assert_eq!(d.written_tokens, Some(25));
        assert_eq!(d.rate_words().as_deref(), Some("1,900 tok/s"));
        // The old figure, every token less one over the same 13 ms, was 2,846: now it reads 2,800.
        let old_count = Decode {
            output_tokens: 38,
            decode_ms: 13,
            calls: 1,
            written_tokens: Some(37),
        };
        assert_eq!(old_count.rate_words().as_deref(), Some("2,800 tok/s"));
        assert_eq!(
            one(9, win(1, 9, 1)).rate_words().as_deref(),
            Some("8,000 tok/s")
        );
        assert_eq!(
            one(301, win(100, 301, 1)).rate_words().as_deref(),
            Some("3,000 tok/s")
        );
        assert_eq!(
            one(286, win(100, 286, 1)).rate_words().as_deref(),
            Some("2,850 tok/s")
        );
        assert_eq!(rate(85.4, 13), "85");
        assert_eq!(rate(8.54, 13), "8.5");
    }

    /// Every rounding is half up and made once (the review of build 260): 6.25 says `6.3` (Rust's own formatting would
    /// say `6.2`, the cockpit `6.3`), 144.7 from a short window says `140` (not `150`, by way of `145`), and 9.96 says
    /// `10`.
    #[test]
    fn a_rate_is_rounded_once_and_half_up() {
        assert_eq!(rate(6.25, 4_000), "6.3");
        assert_eq!(rate(11.0 * 1000.0 / 76.0, 76), "140");
        assert_eq!(rate(9.96, 1_000), "10");
        assert_eq!(rate(1_250.0, 50), "1,300");
        assert_eq!(rate(99.6, 50), "100");
    }

    /// A held reply read in two parts a pause apart (the review of build 260: 680 tokens in reads 2 ms apart would have
    /// said 170,000 tok/s) carries far more than sixteen pieces an arrival: no rate. A paced stream of the same pieces,
    /// one or two an arrival, carries one.
    #[test]
    fn a_burst_split_by_a_pause_supports_no_rate() {
        let split = Window {
            arrivals: 1,
            ..win(2, 300, 150)
        };
        assert!(!split.supports());
        assert_eq!(one(680, split), Decode::default());
        let paced = Window {
            arrivals: 150,
            ..win(4_000, 300, 1)
        };
        assert!(paced.supports());
        let thinking = Window {
            arrivals: 21,
            ..win(3_379, 56, 0)
        };
        assert!(thinking.supports());
        let at_the_bound = Window {
            arrivals: 2,
            ..win(100, 33, 1)
        };
        assert!(at_the_bound.supports());
        let over = Window {
            arrivals: 2,
            ..win(100, 34, 1)
        };
        assert!(!over.supports());
    }

    /// The Claude turn of 2026-12-18 20:55 (the owner's ledger): two loops, 897 output tokens, `decode_ms` 71, which
    /// read as about 12,600 tok/s. Its second call's headers came with the whole reply (first byte 5,913 ms, end
    /// 5,918): one burst, not counted. Its first began its tool call at 3,217 ms and ended at 4,668: 217 tokens in
    /// 1,451 ms, 150 tok/s, which is Sonnet's speed.
    #[test]
    fn a_burst_is_not_counted_and_the_ledgers_claude_turn_reads_at_its_models_speed() {
        let mut d = Decode::default();
        d.add_call(217, Some(&win(1_451, 40, 0)));
        d.add_call(680, Some(&win(5, 300, 300)));
        assert_eq!(
            d,
            Decode {
                output_tokens: 217,
                decode_ms: 1_451,
                calls: 1,
                written_tokens: Some(217),
            }
        );
        assert_eq!(d.rate_words().as_deref(), Some("150 tok/s"));
        // The old row, with no written tokens, says no rate at all.
        let old_row: Decode =
            serde_json::from_str(r#"{"calls":2,"decode_ms":71,"output_tokens":897}"#).unwrap();
        assert_eq!(old_row.per_second(), None);
    }
}
