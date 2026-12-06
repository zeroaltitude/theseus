//! A question put to the owner, found in the message a stop ends on (issue 73,
//! Phase 3: once the owner has said yes to a piece of work, the agent does not
//! ask again whether to start it). `turn/reask_step.rs` holds such a reply
//! once while a pursuit carries his yes.
//!
//! **Why the reader is broad, and a model decides.** The phase's replay read
//! the owner's Discord conversations from 10-18 to 12-06 (read only): after 50
//! approvals (26 yeses, 24 asks for work), the agent asked again 25 times, 20
//! of the approvals at least once. The re-asks were offers ("I can pick it up
//! from there if you want") and options more than questions ("Should I…?": 2
//! of 25), so phrase lists could not find them: the best pre-registered
//! phrase reader kept 7 of 25 at a precision of 18%, and a reader of the
//! owner's yes found 13 of the 50 approvals. Telling a re-ask from a new
//! question takes what the owner said yes to. So this reader finds every
//! question or offer to him, the same sentences the promise reader skips
//! (`promise::WAITS`), and the guard lets the model, which reads the
//! conversation, answer `new` for one his yes did not cover: the question
//! then goes to him as it was. 23 of the 25 re-asks were about work a pursuit
//! carries (11 to go on to the next step, 7 to pick it back up, 5 how to run
//! it), which is why the guard acts where a pursuit holds the yes.
//!
//! Measured after that choice, on the same labelled replies: this reader finds
//! 23 of the 25 re-asks (17 of them offers with no question mark), and fires
//! on 53 of the 54 new questions and on 41 of the 74 replies that asked
//! nothing (a sentence of scope, "nothing ships without your yes", holds a
//! phrase that waits on him). Each such hold costs one more call, which the
//! model answers `new`: the price of a reader that cannot tell them apart.

use super::promise::{sentences, shown, WAITS};

/// A sentence is a question: `asked`'s `form`.
pub const QUESTION: &str = "question";
/// A sentence offers to act once the person says so: `asked`'s `form`.
pub const OFFER: &str = "offer";

/// A question or an offer a stop's message puts to the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    /// The sentence, as the reply wrote it, its spaces collapsed and cut to
    /// `promise::SAID_CHARS`.
    pub said: String,
    /// [`QUESTION`] or [`OFFER`].
    pub form: &'static str,
}

/// The last question or offer `text` puts to the person, if any: a sentence
/// that ends in `?` (outside a quote or a code span, as the promise reader
/// cuts them), or one that waits on the person (`promise::WAITS`: "Say the
/// word and I'll start item 2", "Let me know if you want the rest").
pub fn asked(text: &str) -> Option<Asked> {
    sentences(text).iter().rev().find_map(|s| {
        // Read as the table reads it: a `?` a quote or a code span holds is blanked there.
        let end = s.words.trim_end_matches(['"', '\'', ')', '*', '_', ' ']);
        let form = if end.ends_with('?') {
            QUESTION
        } else if WAITS.iter().any(|w| s.words.contains(w)) {
            OFFER
        } else {
            return None;
        };
        Some(Asked {
            said: shown(&s.said),
            form,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Invented sentences of the shapes the replay found: questions, offers that
    /// wait on the person, and options put to him.
    #[test]
    fn a_question_or_an_offer_to_the_person_is_found() {
        for (text, form) in [
            ("Item 1 is done. Should I start item 2?", QUESTION),
            ("Want me to go on with the rest of the tide card?", QUESTION),
            (
                "The import stalled at the reef table. Pick it back up?",
                QUESTION,
            ),
            (
                "Two ways to run it: as a task, or here in the DM. Which do you want?",
                QUESTION,
            ),
            ("I can pick it up from the reef table if you want.", OFFER),
            ("Say the word and I'll start on item 3.", OFFER),
            ("Let me know if you'd like the second half done too.", OFFER),
            ("**Should I merge it to main?**", QUESTION),
        ] {
            let got = asked(text).unwrap_or_else(|| panic!("found nothing in {text:?}"));
            assert_eq!(got.form, form, "{text:?}");
        }
    }

    /// The last one is the one quoted: the nearest the turn's end.
    #[test]
    fn the_last_question_is_the_one_quoted() {
        let got =
            asked("Should I write the docs? Item 2 is done. Want me to start item 3?").unwrap();
        assert_eq!(got.said, "Want me to start item 3?");
    }

    /// No question and no offer: reports, promises, a question inside code or
    /// a quote, and a fenced block.
    #[test]
    fn a_report_or_a_promise_asks_nothing() {
        for text in [
            "Item 2 is done. The tests pass.",
            "I'll continue with item 3 next.",
            "The log says `why did it fail?` on line 3.",
            "He wrote \"is it done?\" in the issue. It is.",
            "```\nready?\n```\nThe script is in place.",
            "",
        ] {
            assert_eq!(asked(text), None, "{text:?}");
        }
    }
}
