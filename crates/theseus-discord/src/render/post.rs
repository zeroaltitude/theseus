//! The words a GitHub act posts, on its card (issue 93): whole, never cut. The owner judges a
//! reply or a comment by reading it, so the card quotes every character of the call's `post`
//! preview (the call's own input: the question is bound to it). When the card's message cannot
//! hold them, the words go first, as messages of their own, and the card with its buttons after
//! them, so the buttons stay last.
//!
//! Each line is a quote line, as a mail draft's is (`preview::mail`). Nothing in them may act on
//! Discord: an `@` is broken, so they can mention no one; so is a second backtick in a row (no
//! code block opens and swallows the card), a spoiler's second bar (nothing is hidden), and a
//! masked link's `](` (the address shows, not only its words). The break is a zero-width space,
//! which Discord draws as nothing, so the words read exactly as they post. A character a reader
//! would not see is written out (`diff::post_shown`).

use theseus_protocol::diff::post_shown;
use theseus_protocol::{ConfirmPreview, ConfirmRequest};

use super::PART_LIMIT;

/// What breaks a run Discord would act on: a zero-width space.
const BREAK: char = '\u{200b}';

/// How a cut line's next row begins, after its quote mark: the line goes on from the row above.
pub(super) const GOES_ON: &str = "↪ ";

/// The most a row of the quote takes, in UTF-16 units (how Discord counts): a message's limit,
/// less its heading.
const ROW: usize = PART_LIMIT - 80;

/// A message's length as Discord counts it.
pub(crate) fn units(s: &str) -> usize {
    s.encode_utf16().count()
}

/// The words of a post preview, if `req` carries one.
pub(crate) fn words(req: &ConfirmRequest) -> Option<&str> {
    req.preview
        .as_ref()
        .filter(|p| p.kind == ConfirmPreview::POST)
        .map(|p| p.body.as_str())
}

/// One line as a quote line, every run Discord would act on broken.
fn quoted(line: &str) -> String {
    let mut out = String::from("> ");
    let mut prev = None;
    for c in line.chars() {
        let breaks = matches!(
            (prev, c),
            (Some('`'), '`') | (Some('|'), '|') | (Some(']'), '(')
        );
        if breaks {
            out.push(BREAK);
        }
        out.push(c);
        if c == '@' {
            out.push(BREAK);
        }
        prev = Some(c);
    }
    // An empty quote line still draws as one.
    if line.is_empty() {
        out.push(BREAK);
    }
    out
}

/// The rows of the quote: one per line, and a line too long for a message cut into rows at a
/// space where it can be (else between two characters), each row after the first marked
/// [`GOES_ON`].
fn rows(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in post_shown(body).split('\n') {
        let mut rest = line;
        let mut first = true;
        loop {
            let lead = if first { "" } else { GOES_ON };
            let whole = quoted(&format!("{lead}{rest}"));
            if units(&whole) <= ROW {
                out.push(whole);
                break;
            }
            // Each character costs at most itself and one break.
            let mut room = ROW - units(&quoted(lead));
            let mut cut = 0;
            for (i, c) in rest.char_indices() {
                let cost = c.len_utf16() + 1;
                if cost > room {
                    break;
                }
                room -= cost;
                cut = i + c.len_utf8();
            }
            let cut = match rest[..cut].rfind(' ') {
                Some(i) if i > cut / 2 => i + 1,
                _ => cut.max(rest.chars().next().map_or(0, char::len_utf8)),
            };
            out.push(quoted(&format!("{lead}{}", &rest[..cut])));
            rest = &rest[cut..];
            first = false;
        }
    }
    out
}

/// The whole quote, for a card whose message holds it.
pub(super) fn quote(body: &str) -> String {
    format!("\n{}", rows(body).join("\n"))
}

/// The words as messages of their own, each under a message's limit and headed with which of
/// how many it is.
pub(super) fn messages(body: &str) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    let mut cur = String::new();
    for row in rows(body) {
        if !cur.is_empty() && units(&cur) + units(&row) + 1 > ROW {
            parts.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push('\n');
        }
        cur.push_str(&row);
    }
    parts.push(cur);
    let n = parts.len();
    parts
        .into_iter()
        .enumerate()
        .map(|(i, p)| format!("-# What it posts, whole ({}/{n}):\n{p}", i + 1))
        .collect()
}

/// What the card says in the quote's place when the words went first.
fn above(body: &str, n: usize) -> String {
    let chars = body.chars().count();
    let msgs = match n {
        1 => "the message".to_string(),
        n => format!("the {n} messages"),
    };
    format!("\n> -# its words, all {chars} characters, are {msgs} just above this card")
}

/// A card's message and the messages before it. `card` draws the card around a preview's words:
/// with the whole quote when the message holds it; else the post's words go first as messages
/// of their own, and the card says where they are. Any other card is `card` of its usual hunk.
pub(super) fn fit(
    req: &ConfirmRequest,
    hunk: String,
    card: impl Fn(&str) -> String,
) -> (String, Vec<String>) {
    match words(req) {
        Some(body) => around(body, card),
        None => (card(&hunk), Vec::new()),
    }
}

/// A message drawn around a post's words, `body`: the whole quote in it when it holds them,
/// else the words first as messages of their own and the message saying where they are.
pub(crate) fn around(body: &str, card: impl Fn(&str) -> String) -> (String, Vec<String>) {
    let whole = card(&quote(body));
    if units(&whole) <= PART_LIMIT {
        return (whole, Vec::new());
    }
    let parts = messages(body);
    (card(&above(body, parts.len())), parts)
}

/// `s` in at most `max` UTF-16 units (how Discord counts), cut with an ellipsis if longer.
pub(crate) fn clip_units(s: &str, max: usize) -> String {
    if units(s) <= max {
        return s.to_string();
    }
    let mut out = String::new();
    let mut used = 1;
    for c in s.chars() {
        if used + c.len_utf16() > max {
            break;
        }
        used += c.len_utf16();
        out.push(c);
    }
    out.push('…');
    out
}

#[cfg(test)]
mod tests;
