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
