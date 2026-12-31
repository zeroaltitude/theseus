//! A finished task, answered without being opened (issue 156): what was asked, what came of it, whether anything is
//! left for the owner, and what it changed. The daemon makes the card once, from what the store holds, and every
//! surface shows the same lines ([`TaskCard`]).
//!
//! No model is called for it. The outcome is read from the task's own report, which its brief asks to open with its
//! result: [`outcome_of`] passes over the headings, the preambles and the tables a first line cut as it falls would
//! show. A report that says nothing of the kind gives no line, and the card says so. What it changed is counted from
//! the calls it made, never from what its report claims.
//!
//! [`Started`] says who started a session or a task: the owner, a conversation, Theseus itself, or an agent at the
//! command line.

use serde::{Deserialize, Serialize};

/// The most characters of a line of a card.
pub const LINE_CHARS: usize = 180;

/// A finished task's card.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct TaskCard {
    /// What was asked: the first line of its brief.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub asked: Option<String>,
    /// What came of it, in one line: its report's own result, a review's verdict, or why it ended without one.
    pub outcome: String,
    /// What is left for the owner; absent when its report names nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub left: Option<String>,
    /// What it changed: `2 files: a.rs, b.rs · 1 commit`, or `changed nothing`.
    pub changed: String,
    /// A panel's role that ran again: what it changed because of the review, by its own report's words. Absent when its
    /// report does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub after_review: Option<String>,
}

/// What a task changed, counted from its calls.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changed {
    /// The files its own edits left changed, by path, each once.
    pub files: Vec<String>,
    /// `git commit`s it ran that succeeded.
    pub commits: u32,
    /// What it wrote on the code host (a comment, a reply, an issue).
    pub posts: u32,
    /// The other commands it ran: what they changed is not known.
    pub commands: u32,
    /// The other tools it called that may change something (an account, a calendar), by name, each once.
    pub acts: Vec<String>,
}

/// The files a card names; the rest are counted.
const FILES_NAMED: usize = 3;

impl Changed {
    pub fn words(&self) -> String {
        let count = |n: u32, one: &str, many: &str| match n {
            0 => None,
            1 => Some(format!("1 {one}")),
            n => Some(format!("{n} {many}")),
        };
        let mut parts = Vec::new();
        if !self.files.is_empty() {
            let base = |p: &String| p.rsplit('/').next().unwrap_or(p).to_string();
            let named: Vec<String> = self.files.iter().take(FILES_NAMED).map(base).collect();
            let more = self.files.len().saturating_sub(FILES_NAMED);
            let more = match more {
                0 => String::new(),
                n => format!(" and {n} more"),
            };
            let n = count(self.files.len() as u32, "file", "files").unwrap_or_default();
            parts.push(format!("{n}: {}{more}", named.join(", ")));
        }
        parts.extend(count(self.commits, "commit", "commits"));
        parts.extend(count(self.posts, "post on GitHub", "posts on GitHub"));
        if !self.acts.is_empty() {
            let named: Vec<&str> = self
                .acts
                .iter()
                .take(FILES_NAMED)
                .map(String::as_str)
                .collect();
            let more = match self.acts.len().saturating_sub(FILES_NAMED) {
                0 => String::new(),
                n => format!(" and {n} more"),
            };
            parts.push(format!("used {}{more}", named.join(", ")));
        }
        if parts.is_empty() {
            return match count(self.commands, "command", "commands") {
                // A command may write anywhere, so nothing is claimed of it.
                Some(n) => format!("changed no file itself · ran {n}"),
                None => "changed nothing".into(),
            };
        }
        parts.join(" · ")
    }
}

/// Who started a session or a task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum StartedBy {
    Owner,
    /// A conversation's or a task's own model.
    Conversation,
    /// Theseus itself: its own work, a routine.
    Theseus,
    /// An agent at the command line, or a job's own `theseus`.
    Agent,
}

/// Who started it, and the agent's name when one did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Started {
    pub by: StartedBy,
    /// The agent's program (`claude`), for an agent's; `mail watch` for a task that one of the owner's watches started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub name: Option<String>,
    /// Not the owner's own work: an agent's or Theseus's, or a task under a conversation of theirs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub others: bool,
}

impl Started {
    pub fn new(by: StartedBy, name: Option<String>) -> Self {
        Self {
            by,
            name,
            others: matches!(by, StartedBy::Theseus | StartedBy::Agent),
        }
    }

    /// `started by you`, `started by a conversation`, `started by Theseus`, `started by an agent (claude)`.
    pub fn words(&self) -> String {
        match (self.by, self.name.as_deref()) {
            (StartedBy::Owner, _) => "started by you".into(),
            (StartedBy::Conversation, _) => "started by a conversation".into(),
            (StartedBy::Theseus, _) => "started by Theseus".into(),
            (StartedBy::Agent, Some(n)) => format!("started by an agent ({n})"),
            (StartedBy::Agent, None) => "started by an agent".into(),
        }
    }
}

/// A line's words with its Markdown taken off: list marks, quotes, emphasis, code ticks, links to their text.
fn plain(line: &str) -> String {
    let mut s = line
        .trim()
        .trim_start_matches(['-', '*', '+', '>', '•'])
        .trim_start();
    // `1. `, `2) `
    let digits = s.chars().take_while(char::is_ascii_digit).count();
    if (1..=2).contains(&digits) {
        if let Some(rest) = s[digits..]
            .strip_prefix(". ")
            .or_else(|| s[digits..].strip_prefix(") "))
        {
            s = rest;
        }
    }
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '`' | '*' => {}
            ']' if chars.peek() == Some(&'(') => {
                for d in chars.by_ref() {
                    if d == ')' {
                        break;
                    }
                }
            }
            '[' => {}
            _ => out.push(c),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The labels a report's result line may open with, taken off it.
const RESULT_LABELS: [&str; 10] = [
    "outcome",
    "result",
    "decision",
    "conclusion",
    "done",
    "summary",
    "tl;dr",
    "answer",
    "verdict",
    "report",
];

/// `line` without a leading label of `labels`, and whether it had one.
fn unlabelled<'a>(line: &'a str, labels: &[&str]) -> (&'a str, bool) {
    let Some((head, rest)) = line.split_once(':') else {
        return (line, false);
    };
    let head = head.trim().to_lowercase();
    match labels.contains(&head.as_str()) && !rest.trim().is_empty() {
        true => (rest.trim(), true),
        false => (line, false),
    }
}

/// `s` cut at a word to `LINE_CHARS`.
fn clipped(s: &str) -> String {
    if s.chars().count() <= LINE_CHARS {
        return s.to_string();
    }
    let head: String = s.chars().take(LINE_CHARS - 1).collect();
    let at = head
        .rfind(' ')
        .filter(|i| *i > LINE_CHARS / 2)
        .unwrap_or(head.len());
    format!("{}…", head[..at].trim_end_matches([',', ';', ':', ' ']))
}

/// The first sentence of `s`, whole, with those after it that fit the line.
fn sentences(s: &str) -> String {
    if s.chars().count() <= LINE_CHARS {
        return s.to_string();
    }
    let mut end = None;
    let bytes: Vec<(usize, char)> = s.char_indices().collect();
    for (n, (i, c)) in bytes.iter().enumerate() {
        if n >= LINE_CHARS {
            break;
        }
        let next_is_space = bytes.get(n + 1).is_none_or(|(_, d)| d.is_whitespace());
        if matches!(c, '.' | '!' | '?') && next_is_space {
            end = Some(i + c.len_utf8());
        }
    }
    match end {
        Some(i) => s[..i].to_string(),
        None => clipped(s),
    }
}

/// The prose lines of a report, their Markdown taken off, the headings and what is no sentence left out. Each with
/// whether a heading stands right above it, by that heading's words.
fn prose(report: &str) -> Vec<(Option<String>, String)> {
    let mut out = Vec::new();
    let (mut fence, mut heading) = (false, None);
    for raw in report.lines() {
        let t = raw.trim();
        if t.starts_with("```") || t.starts_with("~~~") {
            fence = !fence;
            continue;
        }
        if fence || t.is_empty() || t.starts_with('|') || t.starts_with("<!--") {
            continue;
        }
        if t.chars().all(|c| matches!(c, '-' | '=' | '*' | '_' | ' ')) {
            continue;
        }
        let bold_alone = t.len() > 4
            && t.starts_with("**")
            && t.trim_end_matches([':', '.']).ends_with("**")
            && t[2..].find("**").is_some_and(|i| i + 2 >= t.len() - 3);
        if t.starts_with('#') || bold_alone {
            heading = Some(plain(t.trim_start_matches('#').trim_end_matches(':')).to_lowercase());
            continue;
        }
        let p = plain(t);
        if p.is_empty() {
            continue;
        }
        out.push((heading.take(), p));
    }
    out
}

/// Whether a line says only that the work ended, or that nothing was changed by it: true, and no use as what came of it
/// (issue 163: "Read-only pass done, no files changed." of a task asked for summaries).
fn only_done(line: &str) -> bool {
    const ENDS: [&str; 22] = [
        "done",
        "all done",
        "complete",
        "completed",
        "finished",
        "task complete",
        "task completed",
        "task done",
        "read-only",
        "read only",
        "read-only pass",
        "read-only pass done",
        "read-only task",
        "read-only task done",
        "no files changed",
        "no files were changed",
        "no file was changed",
        "nothing changed",
        "nothing was changed",
        "no changes",
        "no changes made",
        "no changes were made",
    ];
    let said = line.to_lowercase();
    let mut parts = (said.split([',', '.', ';', '!', ':', '(', ')', '—', '–']))
        .flat_map(|p| p.split(" and "))
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .peekable();
    parts.peek().is_some() && parts.all(|p| ENDS.contains(&p))
}

/// What came of a task, from its own report: the line it labels as its result, else its first line that says
/// something. Headings, preambles (`Here is what I found:`) and tables are passed over. None when it has no such line.
pub fn outcome_of(report: &str) -> Option<String> {
    let lines = prose(report);
    let labelled = lines.iter().find_map(|(_, l)| {
        let (rest, had) = unlabelled(l, &RESULT_LABELS);
        // What followed the label (`Decision: keep it`) starts the line now, so with a capital, unless its first word is a path
        // or the like (`docs/cache.md`).
        let word = rest.split(' ').next().unwrap_or_default();
        had.then(|| match word.chars().all(char::is_alphabetic) {
            true => super::panel::role_name(rest),
            false => rest.to_string(),
        })
    });
    let first = || {
        lines
            .iter()
            .map(|(_, l)| l)
            .find(|l| {
                !l.ends_with(':') && l.contains(' ') && !unlabelled(l, &CHANGED).1 && !only_done(l)
            })
            .or_else(|| lines.first().map(|(_, l)| l))
            .map(|l| l.trim_end_matches(':').to_string())
    };
    labelled
        .or_else(first)
        .map(|l| sentences(&l))
        .filter(|l| !l.is_empty())
}

/// The words a report names what a review made it change with, as a label or a heading. A panel's brief asks for the first
/// (`task_panel::brief_for`).
const CHANGED: [&str; 5] = [
    "changed",
    "what changed",
    "what i changed",
    "changes",
    "changed after the review",
];

/// What a role that ran again changed because of the review: the line its report labels so, or the first under a heading that
/// says so. None when the report does not say it.
pub fn changed_of(report: &str) -> Option<String> {
    labelled_or_headed(report, &CHANGED).map(|l| sentences(&l))
}

/// The line of `report` that one of `words` labels, its label off, or the first under a heading that is one of them.
fn labelled_or_headed(report: &str, words: &[&str]) -> Option<String> {
    prose(report).into_iter().find_map(|(heading, l)| {
        let (rest, had) = unlabelled(&l, words);
        if had {
            return Some(rest.to_string());
        }
        heading.filter(|h| words.contains(&h.as_str())).map(|_| l)
    })
}

/// The words a report names what is left with, for the owner or undone, as a label or a heading. A run that would end with
/// steps of its own open is asked for a `Not done:` line (issue 164).
const LEFT: [&str; 16] = [
    "not done",
    "left undone",
    "left for you",
    "left for the owner",
    "for you",
    "for the owner",
    "for the owner to decide",
    "needs you",
    "needs the owner",
    "to decide",
    "decision needed",
    "decisions needed",
    "for you to decide",
    "open question",
    "open questions",
    "waiting on you",
];

/// What a report leaves for the owner: the line it labels so, or the first under a heading that says so. None when it
/// names nothing, or says there is nothing.
pub fn left_of(report: &str) -> Option<String> {
    let found = labelled_or_headed(report, &LEFT)?;
    (!says_nothing(&found)).then(|| sentences(&found))
}

/// Whether an answer about what is left is, whole, that there is nothing. Anything more than these words is kept: what comes
/// after them may be the owner's to do (`Nothing to decide. Restart the service before deploying.`).
fn says_nothing(answer: &str) -> bool {
    const WHOLE: [&str; 14] = [
        "none",
        "nothing",
        "no",
        "n/a",
        "na",
        "nil",
        "nothing left",
        "nothing is left",
        "nothing to do",
        "nothing to decide",
        "nothing is needed",
        "nothing needed",
        "no action needed",
        "no open questions",
    ];
    let said = answer
        .trim()
        .trim_end_matches(['.', '!', ' '])
        .to_lowercase();
    WHOLE.contains(&said.as_str())
}

/// A brief's one line: its first line that says something.
pub fn asked_of(brief: &str) -> Option<String> {
    prose(brief)
        .into_iter()
        .map(|(_, l)| sentences(&l))
        .find(|l| !l.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_outcome_is_the_reports_result_and_not_its_first_line_as_it_falls() {
        let is = |report: &str, want: &str| assert_eq!(outcome_of(report).as_deref(), Some(want));
        is(
            "The tide table now covers December.\n\nMore.",
            "The tide table now covers December.",
        );
        is(
            "# Harbour cache\n\nDecision: keep the set in memory.",
            "Keep the set in memory.",
        );
        is(
            "**Report**\n\nHere is what I found:\n\n- The gate is **green** on `main`.\n- Nothing else.",
            "The gate is green on main.",
        );
        is(
            "| a | b |\n|---|---|\n| 1 | 2 |\n\nBoth lists agree.",
            "Both lists agree.",
        );
        is(
            "```\nlog\n```\nSee [the page](http://x.test/a) for the count.",
            "See the page for the count.",
        );
        is("Done.", "Done.");
        is(
            "Result: `docs/cache.md` is written.",
            "docs/cache.md is written.",
        );
        // That it ended is not what came of it, unless it says nothing else (issue 163).
        is(
            "Read-only pass done, no files changed.\n\n- `tides.md`: when the harbour floods\n- `ropes.md`: which to buy",
            "tides.md: when the harbour floods",
        );
        is("Done. No files changed.", "Done. No files changed.");
        is("Done: the chart is drawn.", "The chart is drawn.");
        is(
            "The read-only pass found two leaks, and no files changed.",
            "The read-only pass found two leaks, and no files changed.",
        );
        assert_eq!(outcome_of(""), None);
        assert_eq!(outcome_of("# Only a heading"), None);
        assert_eq!(
            outcome_of(
                "Notes first.\n\n**Outcome:** the ladder holds at three rungs.\n\nMore notes."
            )
            .as_deref(),
            Some("The ladder holds at three rungs.")
        );
    }

    #[test]
    fn a_long_result_keeps_whole_sentences_or_is_cut_at_a_word() {
        let first = format!("The first {} holds.", "word ".repeat(20).trim());
        let long = format!("{first} {}", "And more of it follows here. ".repeat(10));
        let got = outcome_of(&long).unwrap();
        assert!(
            got.starts_with(&first) && got.ends_with('.') && got.chars().count() <= LINE_CHARS,
            "{got}"
        );
        let run = "syllables ".repeat(40);
        let got = outcome_of(&run).unwrap();
        assert!(
            got.ends_with("syllables…") && got.chars().count() <= LINE_CHARS,
            "{got}"
        );
    }

    #[test]
    fn what_a_review_changed_is_the_reports_own_line_and_never_its_outcome() {
        let report = "Changed: the set is written before the answer goes out.\n\nThe cache holds after a crash.";
        assert_eq!(
            changed_of(report).as_deref(),
            Some("the set is written before the answer goes out.")
        );
        assert_eq!(
            outcome_of(report).as_deref(),
            Some("The cache holds after a crash.")
        );
        assert_eq!(
            changed_of("Done.\n\n## What changed\n\n- One more test.\n- Two.").as_deref(),
            Some("One more test.")
        );
        assert_eq!(changed_of("The set changed: twice a day."), None);
        assert_eq!(changed_of("The cache holds."), None);
    }

    #[test]
    fn what_is_left_for_the_owner_is_named_by_the_report_or_not_said() {
        assert_eq!(
            left_of("Done.\n\nFor you: choose between two names for the buoy.").as_deref(),
            Some("choose between two names for the buoy.")
        );
        assert_eq!(
            left_of("Done.\n\n## Open questions\n\n1. Is the pier open in winter?\n2. More.")
                .as_deref(),
            Some("Is the pier open in winter?")
        );
        for ask in [
            "No approval has been given yet; please approve the release.",
            "Nothing can proceed until you choose the target.",
            "None of the three names fits: choose one.",
            "No. Please pick another day.",
            "Nothing to decide. Restart the service before deploying.",
            "No; approve the release in the console.",
            "None. All is settled.",
        ] {
            assert_eq!(
                left_of(&format!("Done.\n\nFor you: {ask}")).as_deref(),
                Some(ask)
            );
        }
        assert_eq!(left_of("Done.\n\nLeft for you: nothing."), None);
        assert_eq!(
            left_of(
                "Done.

**Open questions**

None."
            ),
            None
        );
        assert_eq!(left_of("Done, and the pier is open for you: enjoy."), None);
    }

    #[test]
    fn what_changed_is_counted_and_a_commands_effects_are_never_claimed() {
        let c = |files: &[&str], commits, posts, commands| {
            Changed {
                files: files.iter().map(|s| s.to_string()).collect(),
                commits,
                posts,
                commands,
                acts: vec![],
            }
            .words()
        };
        assert_eq!(c(&[], 0, 0, 0), "changed nothing");
        assert_eq!(c(&[], 0, 0, 4), "changed no file itself · ran 4 commands");
        assert_eq!(c(&["/a/tides.md"], 1, 0, 3), "1 file: tides.md · 1 commit");
        assert_eq!(
            c(&["/a/1.rs", "/a/2.rs", "/a/3.rs", "/a/4.rs"], 0, 2, 0),
            "4 files: 1.rs, 2.rs, 3.rs and 1 more · 2 posts on GitHub"
        );
        let acted = Changed {
            acts: vec!["calendar.create".into()],
            ..Default::default()
        };
        assert_eq!(acted.words(), "used calendar.create");
    }

    #[test]
    fn who_started_it_is_said_and_an_agents_is_not_the_owners_own() {
        assert_eq!(
            Started::new(StartedBy::Owner, None).words(),
            "started by you"
        );
        let a = Started::new(StartedBy::Agent, Some("claude".into()));
        assert_eq!(a.words(), "started by an agent (claude)");
        assert!(a.others && !Started::new(StartedBy::Conversation, None).others);
    }
}
