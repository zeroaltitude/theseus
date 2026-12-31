//! What a question's card keeps behind a button: the exact command, a change's lines, and a long list of the changes a merge
//! brings. The card says in words what a yes does; **Show code** puts the rest on the card and **Hide code** takes it off
//! again (`runtime/code_press.rs`).
//!
//! - **Nothing is kept for it.** What is hidden is read from the question each time, and whether it is shown is the message's
//!   own: a button made before a restart works after it.
//! - **Never hidden:** what is asked, the risk, why it asks, a warning, and what a yes and a no do. Of the daemon's own cards
//!   only those of a merge and of an install are folded, at marks the daemon itself writes; one of a changed setting shows
//!   what changes whole, as it always did.
//! - **A change of a line or so stays in sight** (`ConfirmPreview::is_code`): the card is no longer with it than with the words that would
//!   say where it is.
//! - What the card has no room for goes to the presser alone, whole, in messages of its own ([`Hidden::open`]).

use theseus_core::rsi::changes::{ITEM, LISTED};
use theseus_core::rsi::join::contribute::CHANGE_WHOLE;
use theseus_core::rsi::join::root_install;
use theseus_protocol::diff::post_shown;
use theseus_protocol::work::ask::{OLD_OWN_CARD, OWN_CARD};
use theseus_protocol::{ConfirmPreview, ConfirmRequest, PlainWords};

use super::post::units;
use super::settings::md;
use super::{clip, PART_LIMIT};

/// How many of a long list stay on the card.
const LIST: usize = 6;
/// The most messages one press is answered with.
const MESSAGES: usize = 12;
/// What begins the part that a press put on the card: its last character shows nowhere, and nothing that is shown holds
/// one of it before a line's end (`post_shown` writes it out), so it is found again for what it is.
const SHOWN: &str = "\n-# Shown:\u{200b}\n";

/// What a card hides.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hidden {
    /// A list, whole.
    list: Option<String>,
    /// The exact lines, and how Discord colours them.
    code: Option<(&'static str, String)>,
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

/// Whether `tool` is the daemon's own card of a merge or of an install.
pub fn folds(tool: &str) -> bool {
    [OWN_CARD, OLD_OWN_CARD, root_install::ACK].contains(&tool)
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
    if folds(&req.tool) {
        return fold(&req.plain.as_ref()?.detail).1;
    }
    if req.plain.as_ref().is_some_and(|p| !p.detail.is_empty()) {
        return None;
    }
    let code = command(req).map(|c| ("sh", c.to_string()));
    let code = code.or_else(|| changed(req).map(|d| ("diff", d.to_string())));
    code.map(|code| Hidden {
        list: None,
        code: Some(code),
    })
}

/// The words of a merge's or an install's card without its long list and its code, and those; as it is where it has neither.
pub fn fold(detail: &str) -> (String, Option<Hidden>) {
    let mut words = detail.to_string();
    let mut hidden = Hidden::default();
    // The last that begins so is the change (`CHANGE_WHOLE`): each of its lines has a sign before it, so the first line
    // that is a fence closes it.
    if let Some(at) = words.rfind(CHANGE_WHOLE) {
        let from = at + CHANGE_WHOLE.len();
        if let Some(n) = words[from..].find("\n```") {
            let code = words[from..from + n].to_string();
            let note = format!(
                "The change, whole: {}, behind the button below.",
                count(code.lines().count(), "line")
            );
            words.replace_range(at..from + n + "\n```".len(), &note);
            hidden.code = Some(("diff", code));
        }
    }
    if let Some((from, to, all)) = long_list(&words) {
        hidden.list = Some(words[from..to].to_string());
        let kept: Vec<&str> = words[from..to].lines().take(LIST + 1).collect();
        let note = format!(
            "{}\n{ITEM}and {} more, behind the button below",
            kept.join("\n"),
            all - LIST
        );
        words.replace_range(from..to, &note);
    }
    let any = hidden != Hidden::default();
    (words, any.then_some(hidden))
}

/// Where the first list of changes is, its heading with it, and how many it has: none where all of it may stay.
fn long_list(words: &str) -> Option<(usize, usize, usize)> {
    let mut at = 0;
    let mut list: Option<(usize, usize, usize)> = None;
    for l in words.split_inclusive('\n') {
        let line = l.trim_end_matches('\n');
        list = match list {
            Some((from, _, n)) if line.starts_with(ITEM) => Some((from, at + line.len(), n + 1)),
            // A heading with nothing under it is none.
            Some((_, _, 0)) | None => line.ends_with(LISTED).then_some((at, at + line.len(), 0)),
            Some(_) => break,
        };
        at += l.len();
    }
    list.filter(|(_, _, n)| *n > LIST + 1)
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
    pub fn label(&self, open: bool) -> &'static str {
        match (&self.list, &self.code, open) {
            (Some(_), None, false) => "Show the whole list",
            (Some(_), None, true) => "Hide the whole list",
            (Some(_), Some(_), false) => "Show code and list",
            (Some(_), Some(_), true) => "Hide code and list",
            (None, _, false) => SHOW,
            (None, _, true) => "Hide code",
        }
    }

    fn whole(&self) -> String {
        let list = self.list.as_ref().map(|l| md(l));
        let code = self.code.as_ref().map(|(lang, c)| fenced(lang, c));
        list.into_iter().chain(code).collect::<Vec<_>>().join("\n")
    }

    /// The card `content` with what it hides on it, in a message that holds `most`; and what goes to the presser alone,
    /// where the card has not the room for all of it.
    pub fn open(&self, content: &str, most: usize) -> (String, Vec<String>) {
        let whole = format!("{content}{SHOWN}{}", self.whole());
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
        let mut parts = vec![];
        if let Some(l) = &self.list {
            parts.extend(chunks(l, room / 2).iter().map(|c| md(c)));
        }
        if let Some((lang, code)) = &self.code {
            // A row of backticks takes twice its room.
            parts.extend(chunks(code, room - 20).iter().flat_map(|c| {
                let block = fenced(lang, c);
                match units(&block) <= room {
                    true => vec![block],
                    false => chunks(c, room / 9)
                        .iter()
                        .map(|c| fenced(lang, c))
                        .collect(),
                }
            }));
        }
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
