//! The loader's errors, without a secret's value: they go to the journal. A person who writes a key where its reference
//! belongs is told which setting it is and what a reference looks like, and the key stays where it is.

use serde::de::Error as _;

/// What a reference looks like.
const REFERENCES: &str =
    "a secret is never written here, only where it is: \"op://<vault>/<item>/<field>\", \
                          \"env:NAME\" or \"file:/path\"";
const NOT_SHOWN: &str = "(a value, not shown)";

/// A parse error by its place and the setting's name. toml's own words quote the line, with whatever value is in it.
pub(crate) fn place(text: &str, e: toml::de::Error) -> toml::de::Error {
    // plain cut: what stands before the error, to count its lines
    let Some(at) = e.span().and_then(|s| text.get(..s.start)) else {
        return toml::de::Error::custom(e.message());
    };
    let (line, start) = (
        at.matches('\n').count(),
        at.rfind('\n').map_or(0, |i| i + 1),
    );
    let quoted = text[start..].lines().next().and_then(|l| l.split_once('='));
    // Base64 in a text of many lines ends with `=` too, and is no name.
    let name = quoted.filter(|(_, v)| !v.trim().is_empty() && !v.starts_with('='));
    let name = name.map_or(String::new(), |(k, _)| format!(" (`{}`)", k.trim()));
    let (column, why) = (at[start..].chars().count() + 1, e.message());
    toml::de::Error::custom(format!("line {}, column {column}{name}: {why}", line + 1))
}

/// `e`, said of the settings `text`, with each value that stands in a secret's place taken out of its words.
pub(super) fn mask(text: &str, e: anyhow::Error) -> anyhow::Error {
    let none = crate::scrub::Scrubber::default();
    let held = crate::aws::durable::settings::held(text, &none).unwrap_or_default();
    let (said, mut out) = (format!("{e:#}"), format!("{e:#}"));
    for (_, v) in held.iter().filter(|(_, v)| !v.starts_with("op://")) {
        for as_said in [format!("{v:?}"), format!("`{v}`")] {
            out = out.replace(&as_said, NOT_SHOWN);
        }
        if crate::scrub::protectable(v) {
            out = out.replace(v, NOT_SHOWN);
        }
    }
    match out == said {
        true => e,
        false => anyhow::anyhow!("{out}. {REFERENCES}"),
    }
}
