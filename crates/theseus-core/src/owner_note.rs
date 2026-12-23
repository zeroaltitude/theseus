//! The shape of every message Theseus sends the owner unasked (theseus-x8b9k, issue 163), in his order:
//!
//! 1. **What happened**, on the first line, after a kind tag, in words a person uses: the thing's own name first, no rule's
//!    number, no setting, no id.
//! 2. **What it means and what he can do**, if anything, from the second line on. Money that was never spent is said as what a
//!    call could have cost ([`could_cost`]).
//! 3. **What only a reader of the settings or the log wants** (a rule's number, a setting, an id, a command that names one), last
//!    and small, on one line ([`detailed`]).
//!
//! [`jargon`] finds what is in the wrong place, and each producer's test asks it (`tests_owner_note`).
//!
//! The Discord DM task flow (the task reply, its started and thread lines, the
//! board, the forum, the approval and question cards, the budget question and
//! the task reports) is locked and does not use it.

pub mod told;

/// What the owner is meant to do with a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Nothing: just telling you.
    Fyi,
    /// You need to do something.
    Action,
    /// Choose.
    Decision,
    /// Something is wrong.
    Alert,
    /// A reminder the owner set: his own words are the title.
    Reminder,
}

/// Every kind, in the order of their tags.
const KINDS: [Kind; 5] = [
    Kind::Fyi,
    Kind::Action,
    Kind::Decision,
    Kind::Alert,
    Kind::Reminder,
];

impl Kind {
    pub fn tag(self) -> &'static str {
        match self {
            Kind::Fyi => "ℹ️ FYI",
            Kind::Action => "✋ Action",
            Kind::Decision => "❓ Decision",
            Kind::Alert => "⚠️ Alert",
            Kind::Reminder => "⏰ Reminder",
        }
    }
}

/// The first two lines: `<tag> · <title>`, then the trigger, with no trailing
/// newline. The tag is the message's one icon: a glyph the title starts with
/// is dropped ("⚠️ Alert · Tide check failed", never "⚠️ Alert · ✗ Tide check
/// failed": the owner, 2026-10-22), except in a reminder, whose title is the
/// owner's own words.
pub fn head(kind: Kind, title: &str, trigger: &str) -> String {
    let title = match kind {
        Kind::Reminder => title,
        _ => title.trim_start_matches(is_glyph).trim_start(),
    };
    format!("{} · {title}\n{trigger}", kind.tag())
}

/// An icon's character: not ASCII (so a backtick, a quote or `$` is kept),
/// not a letter or a digit.
fn is_glyph(c: char) -> bool {
    !c.is_ascii() && !c.is_alphanumeric()
}

/// `head`, then the body on the next line (nothing more when it is empty).
pub fn note(kind: Kind, title: &str, trigger: &str, body: &str) -> String {
    let h = head(kind, title, trigger);
    let body = body.trim_end_matches('\n');
    if body.is_empty() {
        h
    } else {
        format!("{h}\n{body}")
    }
}

/// A change of Theseus's own as a person names it, from its branch: `self/2026-10-20-lsp-timeouts` is "lsp timeouts".
pub fn change_called(branch: &str) -> String {
    let last = branch.rsplit('/').next().unwrap_or(branch);
    let words: Vec<&str> = last.split('-').filter(|w| !w.is_empty()).collect();
    let dated = words.len() > 3
        && words[..3]
            .iter()
            .all(|w| w.chars().all(|c| c.is_ascii_digit()))
        && words[0].len() == 4;
    let words = if dated { &words[3..] } else { &words[..] };
    match words.is_empty() {
        true => "its change".into(),
        false => format!("\u{201c}{}\u{201d}", words.join(" ")),
    }
}

/// `s` as the start of a sentence.
pub fn sentence(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

/// Why something failed, as a person reads it: the words of `class (words)` alone, and the class for the small line. A reason of
/// another form is its own words.
pub fn plain_why(reason: &str) -> (&str, Option<&str>) {
    let is_class = |c: &str| !c.is_empty() && c.chars().all(|c| c.is_ascii_lowercase() || c == '_');
    match reason.split_once(" (") {
        Some((class, words)) if is_class(class) && !words.trim_end_matches(')').is_empty() => {
            (words.strip_suffix(')').unwrap_or(words), Some(class))
        }
        _ => (reason, None),
    }
}

/// How the last line starts. Discord draws a line that begins so small.
const DETAILS: &str = "-# Details: ";

/// `text`, with what only a reader of the settings or the log wants as its last line; unchanged when there is none.
pub fn detailed(text: &str, details: &[&str]) -> String {
    let d: Vec<&str> = (details.iter().map(|d| d.trim()))
        .filter(|d| !d.is_empty())
        .collect();
    match d.is_empty() {
        true => text.to_string(),
        false => format!("{text}\n{DETAILS}{}", d.join(" · ")),
    }
}

/// A note as a terminal prints it, which draws no line small.
pub fn on_a_terminal(text: &str) -> String {
    text.replace(DETAILS, "Details: ")
}

/// What a call that was not made could have cost, and never as if it had been spent.
pub fn could_cost(usd: f64) -> String {
    format!("could have cost up to {}", money(usd))
}

/// An amount as a person says it: cents from a cent up, and never `$0.00` for something.
pub fn money(usd: f64) -> String {
    match usd {
        u if u > 0.0 && u < 0.01 => "under a cent".into(),
        u if u >= 100.0 => format!("${u:.0}"),
        u => format!("${u:.2}"),
    }
}

/// The first piece of a note, before its details, that a person would have to look up: a rule's number, a setting's name, an
/// id. None in a note written as it should be. The owner's own words and a server's may hold anything: a test asks it of the
/// harness's words.
pub fn jargon(text: &str) -> Option<String> {
    let said = text.split(DETAILS).next().unwrap_or(text);
    const IDS: [&str; 8] = [
        "ses_", "tsk_", "exe_", "act_", "cor_", "jdg_", "wak_", "nar_",
    ];
    let words = said.split(|c: char| c.is_whitespace() || "()`,;\"\u{201c}\u{201d}".contains(c));
    let mut before = "";
    for w in words.filter(|w| !w.is_empty()) {
        let id = IDS.iter().any(|i| {
            w.strip_prefix(i)
                .is_some_and(|r| r.chars().next().is_some_and(char::is_alphanumeric))
        });
        // `[kernel]`, `[aws.accounts.1]`: a table of the settings.
        let table = (w.strip_prefix('[').and_then(|r| r.split_once(']'))).is_some_and(|(t, _)| {
            !t.is_empty()
                && t.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "._<>".contains(c))
        });
        // `spend_limit_usd`: a setting, which no word of a person's looks like.
        let setting = w.matches('_').count() >= 1
            && w.chars().all(|c| c.is_ascii_lowercase() || c == '_')
            && !w.starts_with('_');
        let rule = before.eq_ignore_ascii_case("rule")
            && w.starts_with(|c: char| c.is_ascii_uppercase())
            && w[1..].starts_with(|c: char| c.is_ascii_digit());
        if id || table || setting || rule {
            return Some(w.to_string());
        }
        before = w;
    }
    None
}

/// The kind a text's first line names as `head` writes it (`<tag> · `), or
/// none for a text with no such head. The Discord binding reads it to send an
/// FYI to the owner's notices place.
pub fn kind_of(text: &str) -> Option<Kind> {
    let first = text.lines().next()?;
    KINDS.into_iter().find(|k| {
        first
            .strip_prefix(k.tag())
            .is_some_and(|r| r.starts_with(" · "))
    })
}

/// A day on this machine's clock, for a body's "since when": `2026-10-21`.
pub fn day(unix_ms: u64) -> String {
    let l = crate::wake::local(unix_ms);
    format!("{:04}-{:02}-{:02}", l.year, l.month, l.day)
}

/// Whether a text starts as `head` writes it: a kind tag, ` · `, a title that
/// starts with no icon of its own (a reminder's may), and a non-empty second
/// line. The tests of every producer ask it.
pub fn is_headed(text: &str) -> bool {
    let mut lines = text.lines();
    let (Some(first), Some(second)) = (lines.next(), lines.next()) else {
        return false;
    };
    let titled = KINDS.iter().any(|&k| {
        first
            .strip_prefix(k.tag())
            .and_then(|r| r.strip_prefix(" · "))
            .and_then(|t| t.chars().next())
            .is_some_and(|c| !c.is_whitespace() && (k == Kind::Reminder || !is_glyph(c)))
    });
    titled && !second.trim().is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_is_said_in_its_words_and_its_code_is_apart() {
        let long = "overloaded (the provider is busy (try la";
        for (reason, want) in [
            (
                "invalid_request (invalid request (400): no such field)",
                (
                    "invalid request (400): no such field",
                    Some("invalid_request"),
                ),
            ),
            (long, ("the provider is busy (try la", Some("overloaded"))),
            ("an internal error (x)", ("an internal error (x)", None)),
            (
                "its budget of $1.00 is spent",
                ("its budget of $1.00 is spent", None),
            ),
            ("timeout ()", ("timeout ()", None)),
        ] {
            assert_eq!(plain_why(reason), want);
        }
    }

    #[test]
    fn a_head_is_a_tagged_title_and_a_trigger() {
        let t = note(
            Kind::Alert,
            "Disk is low",
            "free space passed 5 GB",
            "body\n",
        );
        assert_eq!(t, "⚠️ Alert · Disk is low\nfree space passed 5 GB\nbody");
        assert!(is_headed(&t));
        assert!(!is_headed("Disk is low\nfree space"));
        assert!(!is_headed("ℹ️ FYI · Title"));
        assert!(!is_headed("ℹ️ FYI ·  Title\nwhy"));
        assert!(!is_headed("ℹ️ FYI · Title\n "));
        assert_eq!(note(Kind::Fyi, "A", "b", ""), "ℹ️ FYI · A\nb");
        let r = note(Kind::Reminder, "stretch", "a reminder you set", "");
        assert_eq!(r, "⏰ Reminder · stretch\na reminder you set");
        assert!(is_headed(&r));
    }

    #[test]
    fn what_a_person_would_look_up_goes_last_and_small() {
        let t = note(
            Kind::Alert,
            "Chart the reef stopped",
            "Nothing was spent.",
            "",
        );
        let said = detailed(&t, &["rule A4", "", "`[kernel] spend_limit_usd`"]);
        assert_eq!(
            said,
            "⚠️ Alert · Chart the reef stopped\nNothing was spent.\n-# Details: rule A4 · `[kernel] spend_limit_usd`"
        );
        assert_eq!(detailed(&t, &[""]), t);
        assert_eq!(jargon(&said), None);
        assert!(on_a_terminal(&said).ends_with("\nDetails: rule A4 · `[kernel] spend_limit_usd`"));
        for (bad, what) in [
            ("Rule A4 refused a stop", "A4"),
            ("$2.80 (`[kernel] spend_limit_hard_multiple`)", "[kernel]"),
            ("set daily_budget_usd higher", "daily_budget_usd"),
            ("it is ses_01a2 that stopped", "ses_01a2"),
        ] {
            assert_eq!(jargon(bad).as_deref(), Some(what), "{bad}");
        }
        for good in [
            "The rule is: ask first",
            "Say `theseus self pause`, or [open it](x)",
            "It is in #theseus-notify",
        ] {
            assert_eq!(jargon(good), None, "{good}");
        }
        assert_eq!(
            change_called("self/2026-10-20-lsp-timeouts"),
            "\u{201c}lsp timeouts\u{201d}"
        );
        assert_eq!(change_called("self/b"), "\u{201c}b\u{201d}");
        assert_eq!(could_cost(2.7968), "could have cost up to $2.80");
        assert_eq!(
            (money(0.0), money(0.004), money(250.0)),
            ("$0.00".into(), "under a cent".into(), "$250".into())
        );
    }

    /// The kind's tag is the one icon: a title's own glyph is dropped, and a
    /// text that keeps one is not headed; a reminder's title is the owner's
    /// words, whatever they start with (the owner, 2026-10-22).
    #[test]
    fn a_title_carries_no_icon_after_the_tag() {
        let t = head(Kind::Alert, "✗ Tide check failed: a timeout", "its run");
        assert_eq!(t, "⚠️ Alert · Tide check failed: a timeout\nits run");
        assert_eq!(
            head(Kind::Action, "🔁 Tide check: skipped", "spent"),
            "✋ Action · Tide check: skipped\nspent"
        );
        assert_eq!(
            head(Kind::Fyi, "`theseus` is up", "w"),
            "ℹ️ FYI · `theseus` is up\nw"
        );
        assert!(!is_headed("⚠️ Alert · ✗ Tide check failed\nits run"));
        let r = head(Kind::Reminder, "🌱 water the plants", "a reminder you set");
        assert_eq!(r, "⏰ Reminder · 🌱 water the plants\na reminder you set");
        assert!(is_headed(&r));
    }

    /// A head names its kind; a text without one, or with the tag only in a
    /// later line or with no ` · ` after it, names none.
    #[test]
    fn a_head_names_its_kind() {
        for k in KINDS {
            assert_eq!(kind_of(&note(k, "Title", "why", "body")), Some(k));
        }
        assert_eq!(kind_of("ℹ️ FYI · A"), Some(Kind::Fyi));
        assert_eq!(kind_of("plain words\nℹ️ FYI · A"), None);
        assert_eq!(kind_of("ℹ️ FYI: A"), None);
        assert_eq!(kind_of(""), None);
    }
}
