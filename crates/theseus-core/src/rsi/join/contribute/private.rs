//! What keeps a person's own things out of what is sent (issue 160). A fault is found in somebody's private work, and
//! a fork, a pull request and an issue are public. So everything that would leave is read by code first ([`check`]):
//!
//! 1. **the person's own marks**: the machine's user, home folder and host name, the names, ids and handles the
//!    config and the store hold of people, project titles, e-mail addresses, long number ids;
//! 2. **the person's own words**: [`RUN`] or more words in a row that also stand in what the fix was made from.
//!
//! A mark or a run of words that the root's own tree holds already is no hit: it is public. What is found is never
//! sent, with or without a card. Secrets are `tree::cleared`'s, which runs before this.

use std::collections::HashSet;

/// This many words in a row, the same as in a conversation, are a quotation.
pub const RUN: usize = 8;
/// Digits in a row that read as somebody's id (a Discord id has 17 or more).
const ID_DIGITS: usize = 15;
/// The most hits named.
const NAMED: usize = 6;

/// A mark of the person's: what it is, in words, and the text looked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark {
    pub what: &'static str,
    pub text: String,
}

/// What this install knows of its person, and what the fix was made from.
#[derive(Debug, Clone, Default)]
pub struct Known {
    pub marks: Vec<Mark>,
    pub words: Vec<String>,
}

impl Known {
    /// A mark, unless it is too short to mean anybody.
    pub fn mark(&mut self, what: &'static str, text: &str) {
        let text = text.trim();
        let new = || !self.marks.iter().any(|m| m.text == text);
        if text.chars().filter(|c| c.is_alphanumeric()).count() >= 3 && new() {
            let text = text.to_string();
            self.marks.push(Mark { what, text });
        }
    }
}

/// One thing found in what would leave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub what: String,
    /// What was found: compared, and never said ([`said`]).
    pub text: String,
    /// The part of what would leave that holds it.
    pub at: String,
}

/// The parts of what would leave, each with its name.
pub type Parts<'a> = &'a [(String, String)];

/// Everything of the person's own in `parts`. `public` answers whether the root's own tree already holds a text (as a
/// mark, or as a run of plain words); it is asked only of what was found.
pub fn check(parts: Parts<'_>, known: &Known, public: &dyn Fn(&str, bool) -> bool) -> Vec<Hit> {
    let mut hits: Vec<Hit> = Vec::new();
    // Whether the text is the person's own: public already is not.
    let mut add = |what: &str, text: &str, at: &str, words: bool| {
        if public(text, words) {
            return false;
        }
        if hits.len() < NAMED && !hits.iter().any(|h| h.text.eq_ignore_ascii_case(text)) {
            hits.push(Hit {
                what: what.into(),
                text: text.into(),
                at: at.into(),
            });
        }
        true
    };
    let grams: HashSet<String> = known.words.iter().flat_map(|w| runs(w)).collect();
    for (at, text) in parts {
        let lower = text.to_lowercase();
        for m in &known.marks {
            if holds(&lower, &m.text.to_lowercase()) {
                add(m.what, &m.text, at, false);
            }
        }
        for e in emails(text) {
            add("an e-mail address", e, at, false);
        }
        for d in long_numbers(text) {
            add("a long number that reads as an id", d, at, false);
        }
        if !grams.is_empty() {
            // A quotation longer than a run is one hit: skip past the run that was found.
            let found = runs(text);
            let mut i = 0;
            while i < found.len() {
                let own = grams.contains(&found[i])
                    && add("words of your own conversation", &found[i], at, true);
                i += if own { RUN } else { 1 };
            }
        }
    }
    hits
}

/// Whether `text` holds `word` standing by itself: not inside a longer name.
pub fn holds(text: &str, word: &str) -> bool {
    let inside = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric());
    text.match_indices(word).any(|(i, w)| {
        let before = text[..i].chars().next_back();
        let after = text[i + w.len()..].chars().next();
        // A mark that begins or ends with a sign (`/home/x`) has its own edge there.
        !(inside(before) && inside(word.chars().next()))
            && !(inside(after) && inside(word.chars().next_back()))
    })
}

/// The text's words, plain: letters and digits, small.
pub fn plain_words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Every run of [`RUN`] words in `text`.
fn runs(text: &str) -> Vec<String> {
    plain_words(text)
        .windows(RUN)
        .map(|w| w.join(" "))
        .collect()
}

/// The e-mail addresses in `text`, but GitHub's no-reply ones and the domains kept for examples.
fn emails(text: &str) -> Vec<&str> {
    let part = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '+' | '%');
    text.split(|c: char| !(part(c) || c == '@'))
        .map(|w| w.trim_matches(|c| c == '.' || c == '-'))
        .filter(|w| {
            let Some((user, host)) = w.split_once('@') else {
                return false;
            };
            let host = host.to_ascii_lowercase();
            let end = host.rsplit('.').next().unwrap_or("");
            let kept = [
                "users.noreply.github.com",
                "noreply.github.com",
                "localhost",
            ];
            !user.is_empty()
                && host.contains('.')
                && end.len() >= 2
                && end.chars().all(|c| c.is_ascii_alphabetic())
                && !kept.contains(&host.as_str())
                && !["example", "invalid", "test", "local"].contains(&end)
                && !["example.com", "example.org", "example.net"]
                    .iter()
                    .any(|e| host == *e || host.ends_with(&format!(".{e}")))
                && user != "noreply"
        })
        .collect()
}

/// The runs of [`ID_DIGITS`] digits or more in `text` that stand by themselves.
fn long_numbers(text: &str) -> Vec<&str> {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| w.len() >= ID_DIGITS && w.bytes().all(|b| b.is_ascii_digit()))
        .collect()
}

/// What was found, in words for a card, a row and a log: its kind and its place, never the text itself.
pub fn said(hits: &[Hit]) -> String {
    let mut out: Vec<String> = Vec::new();
    for h in hits {
        let line = format!("{}, in {}", h.what, h.at);
        if !out.contains(&line) {
            out.push(line);
        }
    }
    out.join("; ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known() -> Known {
        let mut k = Known::default();
        k.mark("your name", "Marisol Quint");
        k.mark("your home folder", "/home/marisol");
        k.mark("your user name", "marisol");
        k.mark("somebody you know", "Bo");
        k.words.push(
            "Please book the ferry to Harbour Island for the ninth of May, two adults.".into(),
        );
        k
    }

    fn found(text: &str) -> Vec<String> {
        let parts = [("a commit message".to_string(), text.to_string())];
        check(&parts, &known(), &|t, _| t == "public-name")
            .into_iter()
            .map(|h| h.what)
            .collect()
    }

    #[test]
    fn a_persons_own_marks_are_found_and_only_as_words() {
        assert_eq!(found("by marisol quint."), ["your name", "your user name"]);
        assert_eq!(
            found("read /home/marisol/notes"),
            ["your home folder", "your user name"]
        );
        assert!(
            found("the marisolate crate").is_empty(),
            "inside a longer word is no mark"
        );
        assert!(found("Bo is too short to be looked for").is_empty());
        assert_eq!(found("ask m.q@harbour.io"), ["an e-mail address"]);
        assert!(
            found("me@example.com 5+me@users.noreply.github.com noreply@anthropic.com").is_empty()
        );
        assert_eq!(
            found("channel 159471966640799744"),
            ["a long number that reads as an id"]
        );
        assert!(found("sha 159471966640799744ab and 1700000000000").is_empty());
    }

    #[test]
    fn eight_words_in_a_row_are_a_quotation_whatever_stands_between_them() {
        let q = "assert_eq!(f(\"book the ferry, to Harbour-Island\nfor the ninth of May\"), 1);";
        assert_eq!(found(q), ["words of your own conversation"]);
        assert!(found("book the ferry to Harbour Island today").is_empty());
    }

    /// A name is not public because a longer word of the root's happens to hold it.
    #[test]
    fn a_name_inside_a_longer_word_is_not_that_word() {
        assert!(!holds("the repositories of the yard", "tori"));
        assert!(holds("ask tori, or the yard", "tori"));
    }

    /// What the root's own tree holds already is public, whoever's it is.
    #[test]
    fn what_the_root_already_says_is_no_hit() {
        let mut k = Known::default();
        k.mark("your user name", "public-name");
        k.words
            .push("the gate runs every check and the first failure stops it".into());
        let parts = [(
            "the change".to_string(),
            "public-name: the gate runs every check and the first failure stops it".to_string(),
        )];
        let seen = std::cell::RefCell::new(vec![]);
        let hits = check(&parts, &k, &|t, words| {
            seen.borrow_mut().push(words);
            t == "public-name" || t.starts_with("the gate runs")
        });
        assert_eq!(
            hits.len(),
            1,
            "{hits:?}: the next run of the same words is not public"
        );
        assert_eq!(seen.borrow().first(), Some(&false));
    }
}
