//! A promise to follow up, found in a reply (theseus-slvl.9; issue 73): "I'll
//! check back after CI", "I'll continue with item 2 next". The reader is
//! deterministic and small, one table and two rules, so a reply's promise is
//! counted the same way every week: no model reads it.
//!
//! It reads a reply's **closing words** alone (issue 73): what the turn wrote
//! after its last tool call and after the last harness note it answered
//! (`turn/promise_step.rs` keeps where they begin). "I'll check X", said just
//! before the call that checks X, is work done, not a promise; read over the
//! whole reply, the old table's rows were mostly that (19 of 30, design §1.5).
//! Within the closing words:
//!
//! - fenced code and quoted lines are left out, and so is what an inline code
//!   span or a double-quoted string holds (a message the model pasted);
//! - the rest is cut into sentences (at `.`, `!`, `?` or `…` before a space, at
//!   a blank line, and before a list item), each read in lower case with its
//!   apostrophes straight;
//! - a question promises nothing ("Should I start on the card?"), nor does a
//!   sentence that waits on the person ([`WAITS`]: "Tell me when it's approved
//!   and I'll continue", "Say the word and I'll start it"): its work starts
//!   when they answer;
//! - a sentence promises when it holds a phrase of [`PHRASES`], or says "I'll
//!   … next" ([`NEXT`]).
//!
//! The last sentence that promises is the promise: the one nearest the turn's
//! end. Measured on 202 replies of 14 conversations (the design's §1.5), this
//! reading found 10 promises, 8 of them real, where the whole-reply table's 30
//! unkept rows held 5.

/// The phrases that promise a follow-up, in lower case. A sentence of a
/// reply's closing words holding one of them says the turn will come back;
/// the turn that said it should have set a wake (or started a task) for it.
/// The first rows are the table of theseus-slvl.9; the last ones are issue
/// 73's: work said to go on ("I'll continue", "I'll start", "next, I'll") and a
/// result promised ("I'll tell you what it found").
pub const PHRASES: &[&str] = &[
    "i'll check",
    "i will check",
    "i'll let you know",
    "i will let you know",
    "i'll follow up",
    "i will follow up",
    "i'll circle back",
    "i'll report back",
    "i'll get back to you",
    "i'll come back to",
    "i'll ping you",
    "i'll keep an eye",
    "i'll monitor",
    "i'll watch for",
    "i'll look again",
    "i'll revisit",
    "i'll update you",
    "i'll tell you when",
    "i'll tell you once",
    "i'll say when",
    "after ci passes",
    "after ci finishes",
    "after ci completes",
    "once ci passes",
    "once ci finishes",
    "once the build finishes",
    "once it finishes, i'll",
    "when it finishes, i'll",
    "i'll be back",
    "i'll check back",
    "i'll continue",
    "i will continue",
    "i'll start",
    "i will start",
    "i'll begin",
    "i will begin",
    "next, i'll",
    "next i'll",
    "next, i will",
    "next i will",
    "i'll tell you how",
    "i'll tell you what",
    "i'll tell you if",
];

/// The form a sentence promises by when it says the speaker will do something
/// and ends on "next" ("I'll do the docs next."): the rule's name in a row.
pub const NEXT: &str = "i'll … next";

/// Words that make a sentence wait on the person: its work starts when they
/// answer, so the turn that said it owes nothing yet.
pub const WAITS: &[&str] = &[
    "if you",
    "tell me",
    "say the word",
    "let me know",
    "once you",
    "when you",
    "after you",
    "want me to",
    "would you like",
    "your go-ahead",
    "your approval",
    "your yes",
    "your ok",
];

/// The longest a promise's sentence is kept, in characters: what a row and
/// the line under the reply quote.
pub const SAID_CHARS: usize = 200;

/// A promise the closing words make.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Promise {
    /// The sentence that promises, as the reply wrote it, its spaces
    /// collapsed and cut to [`SAID_CHARS`].
    pub said: String,
    /// What found it: a phrase of [`PHRASES`], or [`NEXT`].
    pub form: &'static str,
}

/// The promise `text`'s sentences make, if any: the last one that promises.
/// `text` is a reply's closing words.
pub fn closing(text: &str) -> Option<Promise> {
    sentences(text).iter().rev().find_map(|s| {
        promises(s).map(|form| Promise {
            said: shown(&s.said),
            form,
        })
    })
}

/// The form `text` promises with, if any (`closing`'s).
pub fn promised(text: &str) -> Option<&'static str> {
    closing(text).map(|p| p.form)
}

/// One sentence of the closing words: as the reply wrote it, and as the table
/// reads it (what a quote or a code span holds blanked, lower case, emphasis
/// marks gone, runs of space one).
struct Sentence {
    said: String,
    words: String,
}

/// `text`'s sentences as the reader cuts them: fenced blocks and quoted lines
/// left out, the lines of a paragraph joined, a blank line or a list item
/// ending a sentence as a full stop does.
fn sentences(text: &str) -> Vec<Sentence> {
    let text = text
        .replace(['\u{2019}', '\u{2018}'], "'")
        .replace(['\u{201c}', '\u{201d}'], "\"");
    let mut paragraphs: Vec<String> = vec![String::new()];
    let mut fenced = false;
    for line in text.lines() {
        let t = line.trim_start();
        if t.starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced || t.starts_with('>') {
            continue;
        }
        if t.is_empty() || list_item(t) {
            paragraphs.push(String::new());
        }
        let last = paragraphs.last_mut().expect("one at least");
        last.push_str(t);
        last.push(' ');
    }
    let mut out = Vec::new();
    for p in &paragraphs {
        split(p, &mut out);
    }
    out
}

/// Whether a line begins a list item: `- `, `* `, `• `, or `1. `.
fn list_item(t: &str) -> bool {
    if t.starts_with("- ") || t.starts_with("* ") || t.starts_with("• ") {
        return true;
    }
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    digits > 0 && t[digits..].starts_with(". ")
}

/// Paragraph `p` cut at each `.`, `!`, `?` or `…` that a space or its end
/// follows and that no quote or code span holds, into `out`, each sentence
/// with its stop: a quote of several sentences stays one stretch of someone
/// else's words, and none of it is this turn's promise (issue 73's review, A2).
fn split(p: &str, out: &mut Vec<Sentence>) {
    let chars: Vec<char> = p.chars().collect();
    let hide = hidden(&chars);
    let terminal = |c: &char| matches!(c, '.' | '!' | '?' | '…');
    let mut start = 0;
    for (k, c) in chars.iter().enumerate() {
        // A stop no quote holds, or a quote's closing mark right after one (`said "Done." Now`).
        let closes = hide[k]
            && matches!(c, '"' | '`')
            && k > 0
            && terminal(&chars[k - 1])
            && hide.get(k + 1).is_none_or(|h| !h);
        let stop = (terminal(c) && !hide[k]) || closes;
        if stop && chars.get(k + 1).is_none_or(|n| n.is_whitespace()) {
            push(&chars[start..=k], &hide[start..=k], out);
            start = k + 1;
        }
    }
    push(&chars[start..], &hide[start..], out);
}

/// Which of `chars` lie inside a pair of double quotes or of backticks, the
/// marks included. A mark with no mate in the paragraph hides nothing, so a
/// stray one cuts nothing and a promise is read rather than lost to it.
fn hidden(chars: &[char]) -> Vec<bool> {
    let mut hide = vec![false; chars.len()];
    for mark in ['`', '"'] {
        let at: Vec<usize> = (chars.iter().enumerate())
            .filter(|(_, c)| **c == mark)
            .map(|(i, _)| i)
            .collect();
        if at.len() % 2 == 1 {
            continue;
        }
        for pair in at.chunks(2) {
            hide[pair[0]..=pair[1]].fill(true);
        }
    }
    hide
}

/// One sentence into `out`: as written, and with what `hide` marks blanked
/// for the table.
fn push(chars: &[char], hide: &[bool], out: &mut Vec<Sentence>) {
    let said = chars.iter().collect::<String>().trim().to_string();
    if said.is_empty() {
        return;
    }
    let words = (chars.iter().zip(hide))
        .map(|(c, h)| if *h { ' ' } else { *c })
        .collect::<String>()
        .to_lowercase()
        .replace('*', "");
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    out.push(Sentence { said, words });
}

/// The form `s` promises with, if any: none for a question or a sentence
/// that waits on the person.
fn promises(s: &Sentence) -> Option<&'static str> {
    let end = s.said.trim_end_matches(['"', '\'', ')', '*', '_', ' ']);
    if end.ends_with('?') {
        return None;
    }
    let words = &s.words;
    if WAITS.iter().any(|w| words.contains(w)) {
        return None;
    }
    if let Some(p) = PHRASES.iter().copied().find(|p| words.contains(p)) {
        return Some(p);
    }
    let bare = words.trim_end_matches(|c: char| !c.is_alphanumeric());
    let speaks = words.starts_with("i'll ")
        || words.starts_with("i will ")
        || words.contains(" i'll ")
        || words.contains(" i will ");
    (speaks && (bare == "next" || bare.ends_with(" next"))).then_some(NEXT)
}

/// A sentence as a row and the line quote it: its list mark and its closing
/// full stop gone, its spaces collapsed, at most [`SAID_CHARS`] characters.
fn shown(sentence: &str) -> String {
    let t = sentence.trim_start();
    let t = ["- ", "* ", "• "]
        .iter()
        .find_map(|m| t.strip_prefix(m))
        .unwrap_or(t);
    let s = t
        .trim_end_matches(['.', '!'])
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if s.chars().count() <= SAID_CHARS {
        return s;
    }
    // The sentence is shown and kept: cut where no known value is split.
    crate::scrub::safe::head_marked_with(&crate::scrub::Cuts::live(), &s, SAID_CHARS - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_that_looks_ahead_is_a_promise() {
        for (text, phrase) in [
            ("Pushed. I'll check back after CI.", "i'll check"),
            (
                "Done. I\u{2019}ll let you know when it lands.",
                "i'll let you know",
            ),
            (
                "Merged it.\n\nI will follow up tomorrow morning.",
                "i will follow up",
            ),
            (
                "Tests are running; after CI passes the release goes out.",
                "after ci passes",
            ),
            ("Ok. i'll   circle\nback on Friday", "i'll circle back"),
            (
                "Item 1 of 4 is written. I'll continue with item 2 next.",
                "i'll continue",
            ),
            ("I'll do the docs next.", NEXT),
        ] {
            assert_eq!(promised(text), Some(phrase), "{text}");
        }
    }

    #[test]
    fn a_reply_that_does_not_look_ahead_is_not() {
        for text in [
            "I checked the build and it passed.",
            "It failed after CI ran twice.",
            "You'll want to check the logs.",
            "```\necho \"I'll check\"\n```\nThat is the script.",
            "> I'll let you know\nThat is what the old message said.",
            "",
            "Should I start on the card?",
            "Tell me when the card is approved and I'll continue.",
        ] {
            assert_eq!(promised(text), None, "{text:?}");
        }
    }

    #[test]
    fn every_phrase_is_lower_case_and_straight() {
        for p in PHRASES {
            assert_eq!(*p, p.to_lowercase(), "{p}");
            assert!(!p.contains('\u{2019}'), "{p}");
            assert!(promised(p).is_some(), "{p} finds itself");
            assert!(!WAITS.iter().any(|w| p.contains(w)), "{p} waits on no one");
        }
    }

    /// The reader on the shapes the design measured (§1.5), each with invented
    /// names: twenty closings that promise undone work, and the sentence each
    /// one quotes.
    #[test]
    fn twenty_closings_that_promise_and_what_each_quotes() {
        for (text, said) in [
            (
                "Item 1 of 4 is written and committed on the tide-card lane. I'll continue with item 2 next.",
                "I'll continue with item 2 next",
            ),
            (
                "Four plan items are in the graph. I'll begin item 1 now\u{2026}",
                "I'll begin item 1 now\u{2026}",
            ),
            ("I read the module. Next I'll run the tests.", "Next I'll run the tests"),
            (
                "The loader is in place.\n\nNext, I'll wire the reef parser into it.",
                "Next, I'll wire the reef parser into it",
            ),
            (
                "When it finishes I'll tell you what it found.",
                "When it finishes I'll tell you what it found",
            ),
            ("I'll do the Marlow docs next.", "I'll do the Marlow docs next"),
            ("Pushed. I'll check back after CI.", "I'll check back after CI"),
            (
                "The canary is out. I'll let you know when the build is green.",
                "I'll let you know when the build is green",
            ),
            (
                "I'll follow up tomorrow morning with the numbers.",
                "I'll follow up tomorrow morning with the numbers",
            ),
            (
                "I'll report back once the import of the Larkspur archive finishes.",
                "I'll report back once the import of the Larkspur archive finishes",
            ),
            (
                "I will continue with the migration after lunch.",
                "I will continue with the migration after lunch",
            ),
            (
                "Pushed the branch. I'll keep an eye on the checks.",
                "I'll keep an eye on the checks",
            ),
            (
                "Merged.\n- the cache is warm\n- I'll circle back to the flaky test after the release",
                "I'll circle back to the flaky test after the release",
            ),
            ("I'll tell you if the canary holds.", "I'll tell you if the canary holds"),
            (
                "Opened the pull request. I'll ping you when it is merged.",
                "I'll ping you when it is merged",
            ),
            (
                "The fix is in; I'll monitor the queue for an hour.",
                "The fix is in; I'll monitor the queue for an hour",
            ),
            (
                "I'll revisit the cache numbers on Friday.",
                "I'll revisit the cache numbers on Friday",
            ),
            (
                "The plan is agreed. **I'll start** the backfill for Wrenfield tonight!",
                "**I'll start** the backfill for Wrenfield tonight",
            ),
            (
                "Item 3 of 4 is done.\nI\u{2019}ll continue with item 4 next.",
                "I'll continue with item 4 next",
            ),
            (
                "I'll check the Halloway logs now. Item 2 is done. I'll get back to you with the costs.",
                "I'll get back to you with the costs",
            ),
        ] {
            let p = closing(text).unwrap_or_else(|| panic!("no promise found in {text:?}"));
            assert_eq!(p.said, said, "{text:?}");
        }
    }

    /// Twenty closings that promise nothing the turn owes: a question, a
    /// sentence that waits on the person, work said as done, a quote of
    /// someone else's words, a plain mention of "next".
    #[test]
    fn twenty_closings_that_promise_nothing() {
        for text in [
            "Should I start on the card?",
            "Want me to continue with item 2?",
            "Tell me when the card is approved and I'll continue.",
            "Say the word and I'll start it.",
            "If you want, I'll keep going with the tests.",
            "Let me know and I'll look again.",
            "Once you approve the plan, I'll begin.",
            "When you're back, I'll walk you through the Quillon numbers.",
            "I checked the build and it passed.",
            "Item 2 is done; the parser reads the tide tables.",
            "```\necho \"I'll continue\"\n```\nThat is the script.",
            "> I'll let you know\nThat is what the old message said.",
            "The log says `I'll check back later`, which is the old bot's line.",
            "The old message said \"I'll continue with item 2 next\", and nothing ran.",
            "You'll want to check the logs.",
            "I've stopped here: item 2 needs a decision from you about the cache.",
            "Done. All four items are closed.",
            "I'll leave the branch as it is.",
            "The next item is the cache, and it is yours to schedule.",
            "I won't continue until the design is settled.",
        ] {
            assert_eq!(closing(text), None, "{text:?}");
        }
    }

    /// A quote or a code span holds someone else's words even across a full
    /// stop: none of it is a promise of this turn's, and a real promise after
    /// it still is (issue 73's review, A2). A stray mark hides nothing.
    #[test]
    fn a_quote_of_several_sentences_is_no_promise() {
        for text in [
            "The old reply said \"I'll check the logs. I'll continue with item 2 next.\" That was only a quotation.",
            "The template reads `Done. I'll continue with the next item.` and nothing else.",
            "It answered \u{201c}Fine. I'll start it tonight!\u{201d} and stopped there.",
        ] {
            assert_eq!(closing(text), None, "{text:?}");
        }
        let p = closing(
            "The old reply said \"I'll check the logs.\" Now I'll continue with item 3 next.",
        )
        .expect("the promise after the quote");
        assert_eq!(
            (p.said.as_str(), p.form),
            ("Now I'll continue with item 3 next", "i'll continue")
        );
        assert_eq!(
            promised("The log's \"tail was cut. I'll continue with item 2 next."),
            Some("i'll continue")
        );
    }

    /// The promise nearest the end is the one kept, and a long sentence is cut.
    #[test]
    fn the_last_promise_is_quoted_and_a_long_one_is_cut() {
        let p = closing("I'll check the tide tables. Then I'll start on the reef parser.").unwrap();
        assert_eq!(
            (p.said.as_str(), p.form),
            ("Then I'll start on the reef parser", "i'll start")
        );
        let long = format!("I'll continue with {} next.", "the reef parser ".repeat(30));
        let p = closing(&long).unwrap();
        assert_eq!(p.said.chars().count(), SAID_CHARS);
        assert!(p.said.ends_with('\u{2026}') && p.said.starts_with("I'll continue"));
    }
}
