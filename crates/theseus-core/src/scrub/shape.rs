//! Whether a word looks like a secret, where no vault says so.

/// The prefixes of the secrets the scrubber knows by shape, repeated here so
/// that the shape check stands on its own.
const SECRET_PREFIXES: &[&str] = &[
    "sk-",
    "sk_",
    "ghp_",
    "gho_",
    "ghs_",
    "github_pat_",
    "xox",
    "AKIA",
    "ASIA",
    "AIza",
    "eyJ",
    "-----BEGIN",
    "glpat-",
    "npm_",
    "rk_live",
    "pk_live",
];

/// Whether a word of `text` looks like a key, in words written for somebody else's eyes: one that begins as a key does and is long enough to
/// be one, or a long run of letters and digits. A commit's id, a UUID and "risk-free" are none.
pub(crate) fn holds_a_key(text: &str) -> bool {
    let apart = |c: char| c.is_whitespace() || "\"'`()<>[]{},;:=&?/|".contains(c);
    text.contains("-----BEGIN")
        || text.split(apart).any(|w| {
            let w = w.trim_matches(|c: char| !c.is_ascii_alphanumeric());
            // Keys with `-` and `_` among their letters: one piece with capitals, small letters and digits is enough.
            let mixed = |p: &str| {
                let has = |f: fn(&char) -> bool| p.chars().any(|c| f(&c));
                p.len() >= 10
                    && has(char::is_ascii_uppercase)
                    && has(char::is_ascii_lowercase)
                    && has(char::is_ascii_digit)
            };
            if w.len() >= 24 && w.split(['-', '_', '.', '+']).any(mixed) {
                return true;
            }
            // A commit's short id or its whole one is none; what is between them has the length of a key.
            if (24..=39).contains(&w.len()) && w.chars().all(|c| c.is_ascii_hexdigit()) {
                return true;
            }
            match SECRET_PREFIXES.iter().any(|p| w.contains(p)) {
                true => w.len() >= 16 && SECRET_PREFIXES.iter().any(|p| w.starts_with(p)),
                false => secret_shaped(w),
            }
        })
}

#[cfg(test)]
#[test]
fn a_key_among_words_is_seen_and_words_are_not_taken_for_one() {
    let long = "x7".repeat(20);
    for key in [
        format!("Is sk-ant-{long} a key?"),
        format!("token={long}"),
        format!("(ghp_{long})"),
        "-----BEGIN OPENSSH PRIVATE KEY-----".into(),
        "It is 9f86d081884c7d659a2feaa0c55ad015, he said.".into(),
        "key: aB3-dE5fGh7iJkL_mN9pQrStU-vWxYz2".into(),
    ] {
        assert!(holds_a_key(&key), "{key}");
    }
    for plain in [
        "A risk-free task-list for the desk-top, and sk-8 is a road.",
        "Commit 586bc1b12f0e4a7d9c3b5a6e7f8091a2b3c4d5e6 is the one.",
        "It is 123e4567-e89b-12d3-a456-426614174000, in ses_00000000000000000000000000000571.",
        "See https://example.com/tides/2027/january?pier=old&form=table.",
    ] {
        assert!(!holds_a_key(plain), "{plain}");
    }
}

/// Whether `v` has the shape of a secret: a known prefix, or a long run of
/// token characters mixing letters and digits that is not a commit id.
pub(crate) fn secret_shaped(v: &str) -> bool {
    if SECRET_PREFIXES.iter().any(|p| v.contains(p)) {
        return true;
    }
    let git_id = (7..=40).contains(&v.len()) && v.chars().all(|c| c.is_ascii_hexdigit());
    if git_id {
        return false;
    }
    v.split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+' | '/' | '=')))
        .any(|run| {
            run.len() >= 24
                && run.chars().any(|c| c.is_ascii_digit())
                && run.chars().any(|c| c.is_ascii_alphabetic())
                // A path or a hyphenated name has separators between short words.
                && !run.contains('/')
                && run.split(['-', '_']).all(|w| w.len() >= 8 || w.is_empty())
        })
}
