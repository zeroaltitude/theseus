//! How two lines compare: similar when their content words overlap (words of three letters or more, less a few
//! connectives: most of the shorter line's words are in the other, and a third of all the words are shared). A size for
//! a similarity, not a reading of what a sentence means.

use std::collections::BTreeSet;

/// The share of the shorter line's content words the other must hold, and
/// the share of all the words the two must have in common, for the same
/// directive said twice.
pub const SAME_OF_SHORTER: f64 = 0.6;
pub const SAME_OF_ALL: f64 = 0.3;

const CONNECTIVES: [&str; 12] = [
    "the", "and", "for", "with", "that", "this", "you", "your", "are", "but", "can", "please",
];

/// The content words of a line: words of three letters or more, lower case,
/// less a few connectives. One rule, read by [`same`] here and by
/// `owner_ask`'s cover (theseus-mqret), so the two cannot drift apart on what
/// a word worth comparing is.
pub fn content_words(text: &str) -> BTreeSet<String> {
    text.split(|c: char| !c.is_alphanumeric() && c != '\'')
        .map(|w| w.trim_matches('\'').to_lowercase())
        .filter(|w| w.chars().count() >= 3 && !CONNECTIVES.contains(&w.as_str()))
        .collect()
}

/// Whether two lines say the same thing, as far as their words show.
pub fn same(a: &str, b: &str) -> bool {
    let (a, b) = (content_words(a), content_words(b));
    let shared = a.intersection(&b).count();
    let all = a.union(&b).count();
    let shorter = a.len().min(b.len());
    if shared == 0 {
        return false;
    }
    shared as f64 / shorter as f64 >= SAME_OF_SHORTER && shared as f64 / all as f64 >= SAME_OF_ALL
}
