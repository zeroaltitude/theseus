//! What a question's card keeps behind a button: the exact command, or a change's lines. The card says in words what a yes does; **Show code** puts the rest on the card and **Hide code** takes it off
//! again (`runtime/code_press.rs`).
//!
//! - **Nothing is kept for it.** What is hidden is read from the question each time, and whether it is shown is the message's
//!   own: a button made before a restart works after it.
//! - **Never hidden:** what is asked, the risk, why it asks, a warning, and what a yes and a no do. The card of a
//!   changed setting shows what changes whole, as it always did.
//! - **A change of a line or so stays in sight** (`ConfirmPreview::is_code`): the card is no longer with it than with the words that would
//!   say where it is.
//! - What the card has no room for goes to the presser alone, whole, in messages of its own ([`Hidden::open`]).

use theseus_protocol::diff::post_shown;
use theseus_protocol::{ConfirmPreview, ConfirmRequest, PlainWords};

use super::post::units;
use super::{clip, PART_LIMIT};

/// The most messages one press is answered with.
const MESSAGES: usize = 12;
/// What begins the part that a press put on the card: its last character shows nowhere, and nothing that is shown holds
/// one of it before a line's end (`post_shown` writes it out), so it is found again for what it is.
const SHOWN: &str = "\n-# Shown:\u{200b}\n";

/// What a card hides: the exact lines, and how Discord colours them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hidden {
    lang: &'static str,
    code: String,
}

/// `n` of `one`, in words.
fn count(n: usize, one: &str) -> String {
    match n {
        1 => format!("1 {one}"),
        n => format!("{n} {one}s"),
    }
}

/// `body` in a block that nothing in it closes, and with what a reader would not see written out.
fn fenced(lang: &str, body: &str) -> String {
    let mut out = String::new();
    let mut before = ' ';
    for c in post_shown(body.trim_end_matches('\n')).chars() {
        if (before, c) == ('`', '`') {
            out.push('\u{200b}');
        }
        out.push(c);
        before = c;
    }
    format!("```{lang}\n{out}\n```")
}

/// The command a question runs, as its preview has it: the lines, and where it runs.
fn command(req: &ConfirmRequest) -> Option<&str> {
    let p = req.preview.as_ref()?;
    (p.kind == ConfirmPreview::COMMAND && p.is_code()).then_some(p.body.as_str())
}

/// The change a question makes, where the card hides it.
fn changed(req: &ConfirmRequest) -> Option<&str> {
    let p = req.preview.as_ref()?;
    (p.kind == ConfirmPreview::DIFF && p.is_code()).then_some(p.body.as_str())
}

/// What the card of `req` hides, if anything.
pub fn of(req: &ConfirmRequest) -> Option<Hidden> {
    if req.plain.as_ref().is_some_and(|p| !p.detail.is_empty()) {
        return None;
    }
    let hidden = |lang, code: &str| Hidden {
        lang,
        code: code.into(),
    };
    let command = command(req).map(|c| hidden("sh", c));
    command.or_else(|| changed(req).map(|d| hidden("diff", d)))
}

/// What the card says in the place of its code, or nothing where it hides none.
pub fn note(req: &ConfirmRequest) -> Option<String> {
    if let Some(c) = command(req) {
        // The line under the command says where it runs.
        let lines = c.lines().count().saturating_sub(1).max(1);
        return Some(format!(
            "\n-# The exact command, {}, and where it runs: **{SHOW}**",
            count(lines, "line")
        ));
    }
    let change = changed(req)?;
    let of = |sign: char| {
        let named = |l: &str| l.starts_with("+++ ") || l.starts_with("--- ");
        (change.lines().filter(|l| l.starts_with(sign) && !named(l))).count()
    };
    Some(format!(
        "\n-# The change adds {} and takes out {}: **{SHOW}**",
        count(of('+'), "line"),
        of('-')
    ))
}

/// What a command's card says it runs, where the call's own words had to cut it: that it is a command, how long, how it
/// begins, and what its asker says it is for.
pub fn in_words(req: &ConfirmRequest, p: &PlainWords) -> Option<String> {
    let body = command(req)?;
    if !p.what.contains('…') {
        return None;
    }
    let line = body.rsplit_once("\nin ").map_or(body, |(c, _)| c);
    let root = match p.what.ends_with(" as root") {
        true => " as root",
        false => "",
    };
    let line = line
        .strip_prefix("sudo ")
        .filter(|_| !root.is_empty())
        .unwrap_or(line);
    let begins: Vec<&str> = line.split_whitespace().collect();
    let begins = clip(&begins.join(" ").replace('`', "'"), 60);
    let why = match p.why.trim() {
        "" => String::new(),
        w if w == p.held.trim() || req.floor => String::new(),
        w => format!("\nwhat it is for, in its own words: {}", clip(w, 300)),
    };
    Some(format!(
        "**run** a command{root}, {} characters long, that begins `{begins}`{why}",
        line.chars().count()
    ))
}

/// The button's words on a card that hides its code alone.
pub const SHOW: &str = "Show code";

impl super::Buttons {
    /// These without the button that shows the code: the ones that answer.
    pub(crate) fn answers(&self) -> &Self {
        match self {
            Self::Code(rest, ..) => rest,
            b => b,
        }
    }

    pub(crate) fn answers_mut(&mut self) -> &mut Self {
        match self {
            Self::Code(rest, ..) => rest,
            b => b,
        }
    }
}

impl Hidden {
    /// The button's words: to show it, or, `open`, to hide it.
    pub fn label(open: bool) -> &'static str {
        match open {
            false => SHOW,
            true => "Hide code",
        }
    }

    /// The card `content` with what it hides on it, in a message that holds `most`; and what goes to the presser alone,
    /// where the card has not the room for all of it.
    pub fn open(&self, content: &str, most: usize) -> (String, Vec<String>) {
        let whole = format!("{content}{SHOWN}{}", fenced(self.lang, &self.code));
        if units(&whole) <= most {
            return (whole, vec![]);
        }
        let parts = self.messages();
        let n = count(parts.len(), "message");
        let said = format!("{content}{SHOWN}-# It is too long for this card: all of it is in {n} below, for you alone.");
        // A card with no room even for that stays as it is: the messages say what they are.
        match units(&said) <= most {
            true => (said, parts),
            false => (content.to_string(), parts),
        }
    }

    /// All of it in messages of its own, each block of code whole in its message.
    fn messages(&self) -> Vec<String> {
        let room = PART_LIMIT - 80;
        // A row of backticks takes twice its room.
        let mut parts: Vec<String> = (chunks(&self.code, room - 20).iter())
            .flat_map(|c| {
                let block = fenced(self.lang, c);
                match units(&block) <= room {
                    true => vec![block],
                    false => chunks(c, room / 9)
                        .iter()
                        .map(|c| fenced(self.lang, c))
                        .collect(),
                }
            })
            .collect();
        let n = parts.len();
        parts.truncate(MESSAGES);
        let mut out: Vec<String> = (parts.into_iter().enumerate())
            .map(|(i, p)| format!("-# ({}/{n})\n{p}", i + 1))
            .collect();
        if n > MESSAGES {
            out.push(format!(
                "It goes on for {} more, which are not shown here: read all of it in the web UI, or with `theseus answer`, \
                 before you answer.",
                count(n - MESSAGES, "message")
            ));
        }
        out
    }
}

/// `s` in pieces of at most `most` units: cut at a line's end, and within a line only where it is longer than that.
fn chunks(s: &str, most: usize) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut used = 0;
    for l in s.split_inclusive('\n') {
        if used > 0 && used + units(l) > most {
            out.push(String::new());
            used = 0;
        }
        for c in l.chars() {
            if used + c.len_utf16() > most {
                out.push(String::new());
                used = 0;
            }
            if let Some(last) = out.last_mut() {
                last.push(c);
            }
            used += c.len_utf16();
        }
    }
    out
}

/// The lines of a command, for a view that is the presser's alone.
pub fn command_shown(req: &ConfirmRequest) -> Option<String> {
    command(req).map(|c| format!("\n{}", fenced("sh", c)))
}

/// The card `content` without what a press put on it.
pub fn closed(content: &str) -> &str {
    content.rfind(SHOWN).map_or(content, |at| &content[..at])
}

#[cfg(test)]
mod tests;
