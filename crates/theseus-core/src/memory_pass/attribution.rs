//! Attribution (M6 §2.6, step 31a): whether a recalled item was used, deterministically. Pure: the pass reads the
//! turn's reply and calls, the item's excerpt, and the entities the tender
//! named, and hands them here.
//!
//! - **Used** when one of the item's entities is in the reply's entities or
//!   a tool call's input's, or a run of [`RUN_WORDS`] of its excerpt's words
//!   is in the reply's.

use std::collections::BTreeSet;

use serde::Serialize;

/// The words of a run that make an item used.
pub const RUN_WORDS: usize = 8;

/// What the turn did with its recall: its reply's text and entities, and
/// its calls' inputs' entities.
pub struct Turned<'a> {
    pub reply: &'a str,
    pub reply_entities: &'a BTreeSet<String>,
    pub call_entities: &'a BTreeSet<String>,
}

/// Why an item counts as used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Use {
    pub used: bool,
    /// `entity:<term>` (the reply's or a call's: `in`), or `run`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub by: Vec<String>,
}

/// Whether the item (its excerpt, and its entities) was used in `t`.
pub fn used(excerpt: &str, entities: &BTreeSet<String>, t: &Turned<'_>) -> Use {
    let mut by: Vec<String> = Vec::new();
    for e in entities {
        if t.reply_entities.contains(e) {
            by.push(format!("entity:{e} in reply"));
        } else if t.call_entities.contains(e) {
            by.push(format!("entity:{e} in a call"));
        }
    }
    if shares_a_run(excerpt, t.reply) {
        by.push("run".into());
    }
    Use {
        used: !by.is_empty(),
        by,
    }
}

/// Whether `reply` holds a run of [`RUN_WORDS`] of `excerpt`'s words.
pub fn shares_a_run(excerpt: &str, reply: &str) -> bool {
    let a = words(excerpt);
    let b = words(reply);
    if a.len() < RUN_WORDS || b.len() < RUN_WORDS {
        return false;
    }
    let runs: BTreeSet<&[String]> = b.windows(RUN_WORDS).collect();
    a.windows(RUN_WORDS).any(|w| runs.contains(w))
}

/// A text's words, lowercased: letters, digits, and apostrophes (curly ones read straight), split on everything else.
fn words(text: &str) -> Vec<String> {
    let lower = text.to_lowercase().replace(['\u{2019}', '\u{2018}'], "'");
    lower
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .map(|w| w.trim_matches('\'').to_string())
        .filter(|w| !w.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(xs: &[&str]) -> BTreeSet<String> {
        xs.iter().map(|s| s.to_string()).collect()
    }

    /// Attribution on fixtures: an entity in the reply or a call's input,
    /// an 8-word run of the excerpt in the reply, or neither.
    #[test]
    fn an_item_is_used_by_an_entity_or_a_run_of_its_words() {
        let excerpt = "The staging port of the Larkspur service is 8082 since the move to crates/heron/src/main.rs";
        let item = set(&["path:crates/heron/src/main.rs", "file:main.rs"]);
        let none = BTreeSet::new();
        let reply_e = set(&["file:main.rs"]);
        let t = Turned {
            reply: "It lives in main.rs.",
            reply_entities: &reply_e,
            call_entities: &none,
        };
        let u = used(excerpt, &item, &t);
        assert!(u.used);
        assert_eq!(u.by, ["entity:file:main.rs in reply"]);
        let call_e = set(&["path:crates/heron/src/main.rs"]);
        let t = Turned {
            reply: "Reading it.",
            reply_entities: &none,
            call_entities: &call_e,
        };
        assert_eq!(
            used(excerpt, &item, &t).by,
            ["entity:path:crates/heron/src/main.rs in a call"]
        );
        let t = Turned {
            reply: "As noted, the staging port of the Larkspur service is 8082 today.",
            reply_entities: &none,
            call_entities: &none,
        };
        assert_eq!(used(excerpt, &item, &t).by, ["run"]);
        // Seven words in a row are not a run.
        let t = Turned {
            reply: "the staging port of the Larkspur service was moved",
            reply_entities: &none,
            call_entities: &none,
        };
        assert!(!used(excerpt, &item, &t).used);
    }
}
