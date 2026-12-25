//! The one version of Jev this build asks, and what a call costs (design §2.6): kind `judge`, provider `typesafe`,
//! input and output prices per million tokens, and no cache prices. The two stand together, so no call goes out
//! that has no price.

use serde::{Deserialize, Serialize};

use crate::client::Usage;

/// Micro-dollars, the budget's unit.
pub type Micros = u64;
pub const MICROS_PER_USD: u64 = 1_000_000;

/// The output tokens a reservation allows a question: this much, plus
/// [`OUTPUT_PER_OPTION`] for each option or level, since an answer gives
/// every one a probability. Observed on the lane's live calls (2026-09-30):
/// a Noul 21 to 26 tokens, a Score of four levels 22, and a Choice about 45
/// with three options, 57 with four, and 73 to 87 with six or seven.
pub const OUTPUT_PER_QUESTION: u64 = 32;
pub const OUTPUT_PER_OPTION: u64 = 10;

/// What a reservation allows one question to output.
pub fn output_allowance(q: &crate::client::Question) -> u64 {
    use crate::client::Question;
    let options = match q {
        Question::Choice { options, .. } => options.len(),
        Question::Score { levels, .. } => levels.len(),
        Question::Noul { .. } => 0,
    };
    OUTPUT_PER_QUESTION + OUTPUT_PER_OPTION * options as u64
}

/// Input tokens a reservation adds for each option of a Choice, beyond its
/// bytes (theseus-q0rn): Jev bills a Choice's options above their text. A
/// live `categorize.v1` with 50 topics (52 options) billed 1,798 input
/// tokens against about 1,400 reserved by bytes alone; with 4 options, 688
/// against about 780. 10 a option covers the first with room and moves the
/// second by 40 tokens.
pub const INPUT_PER_OPTION: u64 = 10;

/// What a reservation adds to one question's input ([`INPUT_PER_OPTION`]).
pub fn input_allowance(q: &crate::client::Question) -> u64 {
    match q {
        crate::client::Question::Choice { options, .. } => INPUT_PER_OPTION * options.len() as u64,
        _ => 0,
    }
}

/// Input tokens Jev bills on every call beyond the request itself. Fitted
/// on the lane's live calls (2026-09-30): about 260 tokens a call, once per
/// call however many questions it carries; reserved with room to spare.
pub const CALL_OVERHEAD_TOKENS: u64 = 320;

/// Request bytes per billed input token, for the reservation. The live
/// calls billed about one token per 3 bytes of question text; the state's
/// own estimate (bytes / 4) is kept for its cap, not for money.
pub const RESERVE_BYTES_PER_TOKEN: u64 = 3;

/// The version of Jev every judgment is asked of, whatever its pack (issue 179). It stands here and nowhere else: a
/// pack holds questions and bars, no version. Before it moves, every pack is measured on both versions
/// (`packs/AGENTS`, "A new version of Jev"), and a pack that got worse has its question mended.
pub const JEV_MODEL: &str = "jev-1.16.0";

/// Dollars to micro-dollars, as the kernel converts them (rounded; zero for
/// anything not a positive finite number).
pub fn usd_to_micros(usd: f64) -> Micros {
    if usd.is_finite() && usd > 0.0 {
        (usd * MICROS_PER_USD as f64).round() as u64
    } else {
        0
    }
}

pub fn micros_to_usd(m: Micros) -> f64 {
    m as f64 / MICROS_PER_USD as f64
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JevPrice {
    /// Always `judge`: the core's catalog tells a judge row from a model row.
    pub kind: String,
    pub provider: String,
    /// Input and output together, in tokens.
    pub context_window: u64,
    /// The longest state Jev takes, in tokens.
    pub state_limit_tokens: u64,
    /// US dollars per million tokens.
    pub input_per_mtok: f64,
    pub output_per_mtok: f64,
    /// Where the figures came from, and whether they still need checking.
    pub source: String,
}

impl JevPrice {
    /// [`JEV_MODEL`]'s, as its maker's pages gave it on 2026-12-25: $0.042 a million input tokens (half of it until
    /// 2026-12-31, which is not counted on here), and the output free. The output is priced like the input all the
    /// same, so a reservation and a row say a little more than the bill, never less.
    pub fn jev() -> Self {
        Self {
            kind: "judge".into(),
            provider: "typesafe".into(),
            context_window: 64_000,
            state_limit_tokens: 32_000,
            input_per_mtok: 0.042,
            output_per_mtok: 0.042,
            source: "typesafe.ai/pricing, read 2026-12-25".into(),
        }
    }

    /// What a call's usage costs, rounded up to the next micro-dollar.
    pub fn cost_micros(&self, u: &Usage) -> Micros {
        micros_of(&[
            (u.input_tokens, self.input_per_mtok),
            (u.output_tokens, self.output_per_mtok),
        ])
    }

    pub fn cost_usd(&self, u: &Usage) -> f64 {
        (u.input_tokens as f64 * self.input_per_mtok
            + u.output_tokens as f64 * self.output_per_mtok)
            / 1_000_000.0
    }

    /// What a call reserves before it runs, rounded up per call: its whole
    /// request (the state and every question's text, at one token per 3
    /// bytes) plus Jev's per-call overhead at the input price, and the
    /// questions' output allowance ([`output_allowance`]) at the output
    /// price.
    ///
    /// §2.6 reserved the state's estimate and 64 output tokens a question.
    /// The live calls billed 395 to 479 input tokens for a 72-token state and
    /// one question, so that would have reserved about a third of the cost,
    /// and a Choice's output grows with its options; this covers every live
    /// call the lane made (see the lane report).
    pub fn reserve_micros(&self, request_bytes: usize, output_tokens: u64) -> Micros {
        self.reserve_tokens(request_bytes, 0, output_tokens)
    }

    /// [`JevPrice::reserve_micros`], with `input_tokens` more input.
    pub fn reserve_tokens(
        &self,
        request_bytes: usize,
        input_tokens: u64,
        output_tokens: u64,
    ) -> Micros {
        let input = CALL_OVERHEAD_TOKENS
            + input_tokens
            + (request_bytes as u64).div_ceil(RESERVE_BYTES_PER_TOKEN);
        micros_of(&[
            (input, self.input_per_mtok),
            (output_tokens, self.output_per_mtok),
        ])
    }

    /// What a request reserves (see [`JevPrice::reserve_micros`]), with each
    /// Choice's options' input ([`input_allowance`]).
    pub fn reserve_request(&self, req: &crate::client::Request) -> Micros {
        let output = req.questions.iter().map(|(_, q)| output_allowance(q)).sum();
        let input: u64 = req.questions.iter().map(|(_, q)| input_allowance(q)).sum();
        // An image's bytes are not its tokens: the text's size, and an
        // allowance for each image.
        let images = req.assets.len() as u64 * crate::client::IMAGE_TOKENS;
        self.reserve_tokens(req.text_len(), input + images, output)
    }
}

/// Σ tokens × price, rounded up to the next micro-dollar: a price in dollars
/// per million tokens is micro-dollars per token, so scaled by a million it is
/// an exact integer, and the sum is exact before the one rounding (the
/// core's catalog rounds the same way).
fn micros_of(terms: &[(u64, f64)]) -> Micros {
    let scaled: u128 = terms
        .iter()
        .map(|&(tokens, per_mtok)| tokens as u128 * usd_to_micros(per_mtok) as u128)
        .sum();
    u64::try_from(scaled.div_ceil(MICROS_PER_USD as u128)).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_2000_token_state_costs_about_84_micro_dollars_and_rounds_up() {
        let p = JevPrice::jev();
        let u = Usage {
            input_tokens: 2_000,
            output_tokens: 0,
        };
        assert_eq!(p.cost_micros(&u), 84);
        // The output counts as the input does, though the maker does not bill it: the safe side.
        let more = Usage {
            output_tokens: 100,
            ..u
        };
        assert_eq!(p.cost_micros(&more), 89);
        // One token is a fraction of a micro-dollar, charged as a whole one.
        let one = Usage {
            input_tokens: 1,
            output_tokens: 0,
        };
        assert_eq!(p.cost_micros(&one), 1);
        assert_eq!(p.cost_micros(&Usage::default()), 0);
        assert!((p.cost_usd(&u) - 0.000_084).abs() < 1e-12);
    }

    #[test]
    fn the_reservation_covers_the_whole_request_and_the_call_overhead() {
        let p = JevPrice::jev();
        // 320 + 900 / 3 = 620 input tokens, and 192 output tokens: 812
        // tokens at 0.042 is 34.104, rounded up.
        assert_eq!(p.reserve_micros(900, 192), 35);
        // The L1 live calls of 2026-09-30 (request bytes, the output
        // allowance of what they asked, billed in and out) fit inside their
        // reservations; the L2 calls are rebuilt and held in `tests.rs`.
        let choice4 = OUTPUT_PER_QUESTION + 4 * OUTPUT_PER_OPTION;
        let score4 = choice4;
        let noul = OUTPUT_PER_QUESTION;
        for (bytes, output, input_tokens, output_tokens) in [
            (1_205, choice4 + score4 + noul, 586, 98),
            (788, choice4, 479, 57),
            (618, score4, 424, 22),
            (539, noul, 395, 26),
        ] {
            let billed = p.cost_micros(&Usage {
                input_tokens,
                output_tokens,
            });
            assert!(p.reserve_micros(bytes, output) >= billed, "{bytes} bytes");
        }
    }

    #[test]
    fn a_choice_reserves_more_output_with_more_options() {
        use crate::client::{ChoiceOption, Question};
        let choice = |n: usize| Question::Choice {
            instructions: "Which one?".into(),
            options: (0..n)
                .map(|i| ChoiceOption {
                    id: format!("o{i}"),
                    means: None,
                })
                .collect(),
        };
        assert_eq!(output_allowance(&choice(6)), 92);
        assert_eq!(output_allowance(&choice(52)), 552);
        let noul = Question::Noul {
            instructions: "Is it?".into(),
            when_true: None,
            when_false: None,
        };
        assert_eq!(output_allowance(&noul), 32);
    }

    #[test]
    fn the_price_says_whose_it_is_and_where_it_was_read() {
        let row = JevPrice::jev();
        assert_eq!(row.kind, "judge");
        assert_eq!(row.provider, "typesafe");
        assert!(row.source.contains("typesafe.ai/pricing"));
    }
}
