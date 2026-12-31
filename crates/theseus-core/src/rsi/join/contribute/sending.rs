//! What is sent of a change (issues 160 and 172): one commit, made for sending. Its parent is where the change left the
//! root's main, its files are the reviewed change's, its message is the pull request's text, and its author is an address
//! that may be public ([`super::road::Way::by`]). The builder's own commits stay here: their messages name local things,
//! and an earlier one may hold what a later one took out.
//!
//! It is made from nothing but the change and the account, so the same change gives the same commit: the one the
//! reviewer was shown, the one the card names, and the one that is pushed.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use super::super::git;
use super::private::{ADDED, PATHS};
use crate::rsi::tree::Place;

/// The most of a title.
const TITLE: usize = 90;

/// What would be sent, whole.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sending {
    /// The commit made for sending.
    pub commit: String,
    /// Where the change left the root's main.
    pub base: String,
    /// The commit its branch holds already, which it goes on: what is sent is another version of a change that is on a pull
    /// request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    /// The branch it goes to.
    pub branch: String,
    pub title: String,
    pub text: String,
    pub files: usize,
    pub size: String,
}

/// Who a commit is by: a name and an address.
pub type By<'a> = (&'a str, &'a str);

/// What the builder said of its change, on one line, with no name of the loop's own.
fn said_of(why: &str, item: &str) -> String {
    let why = match item {
        "" => why.to_string(),
        _ => why.replace(&format!("({item})"), "").replace(item, ""),
    };
    let line = why.split_whitespace().collect::<Vec<_>>().join(" ");
    line.strip_prefix("self: ").unwrap_or(&line).to_string()
}

/// The change's one line, as a title: no name of the loop's own.
pub fn title_of(why: &str, item: &str) -> String {
    let line = said_of(why.lines().next().unwrap_or(""), item);
    let (head, cut) = crate::scrub::safe::head(&line, TITLE);
    match (head.trim(), cut) {
        ("", _) => "A fix Theseus made to itself".into(),
        (t, true) => format!("{t}…"),
        (t, false) => t.to_string(),
    }
}

/// The most of a sentence that a card shows in a cut title's place.
const SENTENCE: usize = 400;

/// `title` as a card asks about it: where it was cut, the whole first sentence of what it was cut from, `said`.
fn whole_title(title: &str, said: &str) -> String {
    let said = said.lines().next().unwrap_or_default().trim();
    let cut = title.strip_suffix('…').is_some_and(|t| said.starts_with(t));
    let end = said.find(". ").map_or(said.len(), |i| i + 1);
    match cut && said[..end].chars().count() <= SENTENCE {
        true => said[..end].to_string(),
        false => title.to_string(),
    }
}

/// [`title_of`] a change, for a card of his: its first sentence whole.
pub fn asked_of(why: &str, item: &str) -> String {
    whole_title(&title_of(why, item), &said_of(why, item))
}

impl Sending {
    /// What it is called on the card that asks about it. What is sent has [`Self::title`], which the card names beside it.
    pub fn asked(&self) -> String {
        whole_title(&self.title, &self.text)
    }
}

/// How everything Theseus writes on GitHub ends.
pub const BY: &str = "*— written by Theseus*";

/// How a change was proved before it was sent: by a test that fails without its fix; or, for one that changes test files
/// alone and so has no fix to take out (`planted::Outcome::TestOnly`), by nothing a run can show.
const PROVED: &str = "a test in this change fails, or no longer builds, when the fix is taken out";
const READ: &str = "it changes tests alone, so it had no fix to take out and no run could prove it";
/// Who read it before it was sent, or that nobody did (`join::unreviewed`).
const REVIEWED: &str = "a second model read the change and accepted it";
const UNREAD: &str =
    "no second model read the change, because the one that made it decided that it needs no review";

/// The pull request's text: what was wrong and what changed, how it was checked, whose yes it had, who wrote it.
fn text_of(said: &str, files: usize, size: &str, base: &str, ours: bool) -> String {
    format!(
        "{said}Theseus found this fault in its own work and wrote the fix.\n\n\
         - Size: {files} file(s){size}.\n\
         - Checked before it was sent: {PROVED}; \
         the project's gate passed on the change; {REVIEWED}.\n\
         - Written against {base}.\n\n{yes}\n\n{BY}",
        said = match said {
            "" => String::new(),
            s => format!("{s}\n\n"),
        },
        size = match size {
            "" => String::new(),
            s => format!(", {s}"),
        },
        yes = match ours {
            true => "The maintainer said yes to it. Theseus merges it once the whole gate has passed on the merge with main.",
            false => "The person this Theseus runs for chose to send it.",
        },
    )
}

/// The pull request's whole text: `s`'s, with who read it, once somebody has. What goes on a pull request leaves its text as
/// it is.
pub fn with_review(s: &Sending, review: &str) -> String {
    if s.after.is_some() {
        return s.text.clone();
    }
    let text = s.text.strip_suffix(BY).unwrap_or(&s.text);
    format!("{text}{review}\n\n{BY}")
}

impl Sending {
    /// The line that the text of a pull request gets before a version goes on it that no second model read: that text is of
    /// the version before, and may say that a review accepted it. None for any other sending.
    pub fn unread_line(&self) -> Option<String> {
        let unread = self.after.is_some() && self.text.contains(&format!("; {UNREAD}.\n"));
        unread.then(|| {
            format!(
                "The version at commit {}: {UNREAD}. What this text says of a review is of a version before it.",
                super::super::short(&self.commit)
            )
        })
    }
}

/// The ref the root's main is kept in, fetched from the root's own address and from nowhere else.
const ROOT_REF: &str = "refs/theseus/root-main";

/// The root's main of now, read from `url`: what the checkout calls its `origin` decides nothing of what is public.
pub fn root_main(p: &Place, url: &str) -> Result<String> {
    super::push::root_main(p, url, ROOT_REF)?
        .with_context(|| format!("the shared Theseus could not be read at {url}"))
}

/// Why a change cannot be sent as it is, whenever it is looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unfit {
    /// It holds what cannot be read before it is sent.
    NotText,
    /// What it changed it changed back.
    Empty,
}

impl std::fmt::Display for Unfit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NotText => {
                "it holds a file that is not plain text, which cannot be read before it is sent"
            }
            Self::Empty => "it changes no file: there is nothing to send",
        })
    }
}

impl std::error::Error for Unfit {}

/// What git prints, byte for byte: nothing trimmed, and nothing that is not text passed off as text.
pub(in crate::rsi::join) fn exact(p: &Place, args: &[&str]) -> Result<String> {
    let o = p.git(&p.repo, args)?;
    if !o.status.success() {
        bail!("git {} failed", args.first().unwrap_or(&""));
    }
    String::from_utf8(o.stdout).map_err(|_| Unfit::NotText.into())
}

/// Who `s` is by and when, as anybody will read it.
pub fn by_of(p: &Place, s: &Sending) -> Result<String> {
    p.git_ok(
        &p.repo,
        &[
            "show",
            "-s",
            "--date=iso",
            "--format=%an <%ae>, %ad",
            &s.commit,
        ],
    )
}

/// What a commit made for sending is made of.
pub struct Of<'a> {
    /// The reviewed head.
    pub head: &'a str,
    /// The builder's words of it, and the item they may name.
    pub why: &'a str,
    pub item: &'a str,
    pub by: By<'a>,
    /// This Theseus merges it itself: the branch is in the root, and its text says so.
    pub ours: bool,
    /// No second model read it: its text says so.
    pub unread: bool,
    /// What was sent of the change before, and is on its pull request.
    pub on: Option<&'a Sending>,
}

/// The commit made for sending `of`, against the root's `main`.
pub fn make(p: &Place, main: &str, of: &Of<'_>) -> Result<Sending> {
    let (head, by) = (of.head, of.by);
    let title = title_of(of.why, of.item);
    let said = Some(said_of(of.why, of.item)).filter(|s| *s != title);
    let base = git::merge_base(p, main, head)?;
    let tree = p.git_ok(
        &p.repo,
        &["rev-parse", "--verify", &format!("{head}^{{tree}}")],
    )?;
    let names = p.git_ok(
        &p.repo,
        &["diff", "--name-only", "--no-renames", &base, &tree],
    )?;
    let files = names.lines().filter(|l| !l.trim().is_empty()).count();
    if files == 0 {
        return Err(Unfit::Empty.into());
    }
    let stat = p.git_ok(
        &p.repo,
        &["diff", "--shortstat", "--no-renames", &base, &tree],
    )?;
    let size = stat
        .split_once(", ")
        .map(|(_, s)| s.trim().to_string())
        .unwrap_or_default();
    // plain cut: a commit's first digits
    let short = base.get(..12).unwrap_or(&base);
    let text = text_of(&said.unwrap_or_default(), files, &size, short, of.ours);
    let text = match names.lines().all(super::super::planted::is_test_path) {
        true => text.replace(PROVED, READ),
        false => text,
    };
    let text = match of.unread {
        true => text.replace(REVIEWED, UNREAD),
        false => text,
    };
    // The change's own time, in no zone: a clock would make each asking another commit.
    let at = p.git_ok(&p.repo, &["show", "-s", "--format=%ct", head])?;
    let mut parents = vec![];
    if let Some(on) = of.on {
        parents.push(on.commit.as_str());
    }
    // The root's main it stands on, unless what it goes on holds that already.
    if of
        .on
        .map_or(Ok(true), |on| git::holds(p, &on.commit, &base).map(|h| !h))?
    {
        parents.push(&base);
    }
    let commit = commit_of(p, (&tree, &parents), (&title, &text), by, &at)?;
    Ok(Sending {
        branch: (of.on).map_or_else(|| branch_of(&commit, of.ours), |on| on.branch.clone()),
        commit,
        after: of.on.map(|on| on.commit.clone()),
        base,
        title,
        text,
        files,
        size,
    })
}

/// The branch of the commit `c`: named by it alone, so it says nothing of the item it came from.
fn branch_of(c: &str, ours: bool) -> String {
    // plain cut: a commit's first digits
    let short = c.get(..8).unwrap_or(c);
    match ours {
        true => format!("self/{short}"),
        false => format!("theseus/{short}"),
    }
}

/// One commit of `tree` on `parents`, by `by` at `at` (unix seconds), unsigned: a signature holds the time it was made.
fn commit_of(
    p: &Place,
    (tree, parents): (&str, &[&str]),
    (title, text): (&str, &str),
    by: By<'_>,
    at: &str,
) -> Result<String> {
    let mut place = p.clone();
    for who in ["AUTHOR", "COMMITTER"] {
        for (k, v) in [
            ("NAME", by.0),
            ("EMAIL", by.1),
            ("DATE", &format!("@{at} +0000")),
        ] {
            place.env.push((format!("GIT_{who}_{k}").into(), v.into()));
        }
    }
    let mut a = vec!["-c", "commit.gpgsign=false", "commit-tree", tree];
    a.extend(parents.iter().flat_map(|parent| ["-p", parent]));
    a.extend(["-m", title, "-m", text]);
    place
        .git_ok(&p.repo, &a)
        .context("the commit made for sending")
}

/// The commit that takes a merge back (issue 172), as something to send: `tree` on `base`, main's own state with the merge
/// undone. What it holds was public before, so nothing of it is checked.
pub fn undoing(
    p: &Place,
    (tree, base): (&str, &str),
    (title, text): (&str, &str),
    by: By<'_>,
) -> Result<Sending> {
    let at = p.git_ok(&p.repo, &["show", "-s", "--format=%ct", base])?;
    let text = format!("{text}\n\n{BY}");
    let commit = commit_of(p, (tree, &[base]), (title, &text), by, &at)?;
    Ok(Sending {
        branch: branch_of(&commit, true),
        commit,
        after: None,
        base: base.to_string(),
        title: title.to_string(),
        text,
        files: 0,
        size: String::new(),
    })
}

/// `p` for reading what is to be published: no replacement object or graft of this clone stands in for the bytes that a
/// push would send.
pub fn as_sent(p: &Place) -> Place {
    let mut p = p.clone();
    for (k, v) in [
        ("GIT_NO_REPLACE_OBJECTS", "1"),
        ("GIT_GRAFT_FILE", "/dev/null"),
    ] {
        p.env.push((k.into(), v.into()));
    }
    p
}

/// The change as it is sent, whole, with no tool of a config's in between.
pub fn diff(p: &Place, s: &Sending, how: &[&str]) -> Result<String> {
    let mut a = vec![
        "diff",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--no-renames",
    ];
    a.extend(how);
    a.extend([s.base.as_str(), s.commit.as_str()]);
    exact(p, &a)
}

/// Everything that leaves with `s`, in named parts, for Jev and the check for secrets: the title, the text, the paths, and what
/// each file gains. What it takes away is public on main. Who it is by leaves with it too. A file that is not text cannot
/// be read, so it is an error.
pub fn parts(p: &Place, s: &Sending) -> Result<Vec<(String, String)>> {
    let range = [s.base.as_str(), s.commit.as_str()];
    let numstat = p.git_ok(
        &p.repo,
        &[
            "diff",
            "--numstat",
            "--no-renames",
            "--no-textconv",
            range[0],
            range[1],
        ],
    )?;
    if numstat.lines().any(|l| l.starts_with("-\t-\t")) {
        return Err(Unfit::NotText.into());
    }
    let paths = exact(
        p,
        &[
            "-c",
            "core.quotePath=false",
            "diff",
            "--name-only",
            "--no-renames",
            range[0],
            range[1],
        ],
    )?;
    let diff = diff(p, s, &["-U0"])?;
    Ok([
        ("the title".into(), s.title.clone()),
        ("the text".into(), s.text.clone()),
        (PATHS.into(), paths),
        ("who it is by".into(), by_of(p, s)?),
    ]
    .into_iter()
    .chain(added(&diff))
    .collect())
}

/// What each file gains in a `-U0` diff, read by its hunks' counts: a line that itself begins `++` is one too.
fn added(diff: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    let mut left = (0usize, 0usize);
    // By the line feed alone: a carriage return before it is sent too, and may stand inside a secret.
    for l in diff.split('\n') {
        if left == (0, 0) {
            if let Some(h) = l.strip_prefix("@@ -") {
                let count = |s: &str| s.split_once(',').map_or(Some(1), |(_, n)| n.parse().ok());
                let mut it = h.split(' ');
                let (old, new) = (it.next().unwrap_or(""), it.next().unwrap_or(""));
                left = (
                    count(old).unwrap_or(0),
                    count(new.trim_start_matches('+')).unwrap_or(0),
                );
            } else if let Some(f) = l.strip_prefix("+++ ") {
                let f = f.trim_end_matches('\t').trim_matches('"');
                let f = f.strip_prefix("b/").unwrap_or(f);
                out.push((format!("{ADDED}{f}"), String::new()));
            }
            continue;
        }
        if let Some(t) = l.strip_prefix('+') {
            // A hunk with no file before it is no diff of git's, and is read all the same.
            if out.is_empty() {
                out.push((format!("{ADDED}a file"), String::new()));
            }
            if let Some((_, text)) = out.last_mut() {
                text.push_str(t);
                text.push('\n');
            }
            left.1 = left.1.saturating_sub(1);
        } else if l.starts_with('-') {
            left.0 = left.0.saturating_sub(1);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_keeps_no_name_of_the_loops_own() {
        assert_eq!(
            title_of("self: Stop the gate twice (tsk_19ab)\nmore", "tsk_19ab"),
            "Stop the gate twice"
        );
        assert_eq!(title_of("", "tsk_1"), "A fix Theseus made to itself");
        assert!(title_of(&"long ".repeat(60), "x").ends_with('…'));
    }

    #[test]
    fn the_text_says_what_was_wrong_whole_and_whose_yes_it_had() {
        let (ours, theirs) = (
            text_of("It stopped twice.", 2, "+3 -1", "abc", true),
            text_of("It stopped twice.", 2, "", "abc", false),
        );
        assert!(
            ours.starts_with("It stopped twice.\n\nTheseus found this fault"),
            "{ours}"
        );
        assert!(ours.contains("The maintainer said yes to it."), "{ours}");
        assert!(
            theirs.contains("The person this Theseus runs for chose to send it."),
            "{theirs}"
        );
        let s = Sending {
            commit: "c".into(),
            after: None,
            base: "b".into(),
            branch: "self/c".into(),
            title: "t".into(),
            text: ours,
            files: 2,
            size: String::new(),
        };
        let whole = with_review(&s, "The review, by a model: accepted.");
        assert!(
            whole.ends_with("accepted.\n\n*— written by Theseus*"),
            "{whole}"
        );
        assert_eq!(whole.matches("written by Theseus").count(), 1);
    }

    #[test]
    fn every_added_line_is_read_whatever_it_begins_with() {
        let d = "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1 +1,3 @@\n-old\n+new\n+++ a line that looks like a header\n+@@ -9 +9 @@\n\
                 @@ -9,0 +12 @@ fn f()\n+last\n";
        assert_eq!(
            added(d),
            [(
                "what is added to x".to_string(),
                "new\n++ a line that looks like a header\n@@ -9 +9 @@\nlast\n".to_string()
            )]
        );
        assert_eq!(
            added("+++ b/x\n@@ -0,0 +1,2 @@\n+one\r\n+two\r\n")[0].1,
            "one\r\ntwo\r\n",
            "to the byte, however its lines end"
        );
        let two = format!(
            "{d}diff --git \"a/a b\" b/y\n--- /dev/null\n+++ \"b/a b\"\n@@ -0,0 +1 @@\n+y\n"
        );
        assert_eq!(
            added(&two)[1],
            ("what is added to a b".into(), "y\n".into())
        );
    }

    /// A card asks about a change by its whole first sentence, where its title had to be cut; what is sent keeps its title.
    #[test]
    fn a_cut_title_is_asked_about_by_its_whole_sentence() {
        let first = "Read a chart's name as its path: the two tools that open charts call the same thing by two names, \
                     and a sailor who mixed them up was refused.";
        let why = format!("{first} Now the chart opens.");
        let title = title_of(&why, "tide-1");
        assert!(
            title.ends_with('…') && title.chars().count() <= TITLE + 1,
            "{title}"
        );
        assert_eq!(asked_of(&why, "tide-1"), first);
        let s = Sending {
            title,
            text: text_of(&said_of(&why, "tide-1"), 1, "", "main", true),
            ..Sending::default()
        };
        assert_eq!(s.asked(), first);
        // One that was not cut, and one whose sentence is no sentence, go by their title.
        assert_eq!(
            asked_of("Trim the sails. Then rest.", ""),
            "Trim the sails. Then rest."
        );
        let endless = "tide ".repeat(200);
        assert_eq!(asked_of(&endless, ""), title_of(&endless, ""));
    }
}
