//! What is sent of a change (issue 160): one commit, made for sending. Its parent is where the change left the root's
//! main, its files are the reviewed change's, its message is the pull request's text, and its author is the account's
//! no-reply address. The builder's own commits stay here: their messages name local things, and an earlier one may
//! hold what a later one took out.
//!
//! It is made from nothing but the change and the account, so the same change gives the same commit: the one the
//! reviewer was shown, the one the card names, and the one that is pushed.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use super::super::git;
use crate::rsi::tree::Place;

/// The most of a title.
const TITLE: usize = 90;

/// What would be sent, whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sending {
    /// The commit made for sending.
    pub commit: String,
    /// Where the change left the root's main.
    pub base: String,
    /// The branch of the fork it goes to.
    pub branch: String,
    pub title: String,
    pub text: String,
    pub files: usize,
    pub size: String,
}

/// The name of the part that lists the files.
pub const PATHS: &str = "the files' names";

/// Who a commit is by: a name and an address.
pub type By<'a> = (&'a str, &'a str);

/// The change's one line, as a title: no name of the loop's own.
pub fn title_of(why: &str, item: &str) -> String {
    let line = why.lines().next().unwrap_or("").trim();
    let line = line.replace(&format!("({item})"), "").replace(item, "");
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    let line = line.strip_prefix("self: ").unwrap_or(&line);
    let (head, cut) = crate::scrub::safe::head(line, TITLE);
    match (head.trim(), cut) {
        ("", _) => "A fix Theseus made to itself".into(),
        (t, true) => format!("{t}…"),
        (t, false) => t.to_string(),
    }
}

/// The pull request's text: what the change is, how it was checked, who wrote it.
fn text_of(title: &str, files: usize, size: &str, base: &str) -> String {
    format!(
        "{title}\n\nTheseus found this fault in its own work and wrote the fix.\n\n\
         - Size: {files} file(s){size}.\n\
         - Checked before it was sent: a test in this change fails, or no longer builds, when the fix is taken out; \
         the project's gate passed on the change; a second model read the change and accepted it.\n\
         - Written against {base}.\n\n\
         The person this Theseus runs for chose to send it.\n\n*— written by Theseus*",
        size = match size {
            "" => String::new(),
            s => format!(", {s}"),
        },
    )
}

/// The text's own words, with nothing of a change in them.
pub fn template() -> String {
    text_of("", 0, "", "")
}

/// The ref the root's main is kept in, fetched from the root's own address and from nowhere else.
const ROOT_REF: &str = "refs/theseus/root-main";

/// The root's main of now, read from `url`: what the checkout calls its `origin` decides nothing of what is public.
pub fn root_main(p: &Place, url: &str) -> Result<String> {
    let to = format!("+refs/heads/main:{ROOT_REF}");
    let from_url = p.git(
        &p.repo,
        &["fetch", "-q", "--no-tags", "--refmap=", url, &to],
    )?;
    if !from_url.status.success() {
        bail!("the shared Theseus could not be read at {url}");
    }
    p.git_ok(
        &p.repo,
        &["rev-parse", "--verify", &format!("{ROOT_REF}^{{commit}}")],
    )
}

/// What git prints, byte for byte: nothing trimmed, and nothing that is not text passed off as text.
fn exact(p: &Place, args: &[&str]) -> Result<String> {
    let o = p.git(&p.repo, args)?;
    if !o.status.success() {
        bail!("git {} failed", args.first().unwrap_or(&""));
    }
    String::from_utf8(o.stdout).map_err(|_| {
        anyhow::anyhow!(
            "it holds a file that is not plain text, which cannot be read before it is sent"
        )
    })
}

/// The commit made for sending `head`, against the root's `main`, by `by`.
pub fn make(p: &Place, main: &str, head: &str, title: &str, by: By<'_>) -> Result<Sending> {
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
        bail!("the change changes no file");
    }
    let stat = p.git_ok(
        &p.repo,
        &["diff", "--shortstat", "--no-renames", &base, &tree],
    )?;
    let size = stat
        .split_once(", ")
        .map(|(_, s)| s.trim().to_string())
        .unwrap_or_default();
    let text = text_of(title, files, &size, base.get(..12).unwrap_or(&base));
    // The change's own time, in no zone: a clock would make each asking another commit.
    let at = p.git_ok(&p.repo, &["show", "-s", "--format=%ct", head])?;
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
    let body = text.split_once("\n\n").map_or("", |(_, b)| b);
    let commit = place
        .git_ok(
            &p.repo,
            &[
                "-c",
                "commit.gpgsign=false",
                "commit-tree",
                &tree,
                "-p",
                &base,
                "-m",
                title,
                "-m",
                body,
            ],
        )
        .context("the commit made for sending")?;
    Ok(Sending {
        branch: format!("theseus/{}", commit.get(..8).unwrap_or(&commit)),
        commit,
        base,
        title: title.to_string(),
        text: body.to_string(),
        files,
        size,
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

/// Everything that leaves with `s`, in named parts, for the private check: the title, the text, the paths, and every
/// added line. The author is the account's public name, which is no secret of its own. A file that is not text cannot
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
        bail!("it holds a file that is not text, which cannot be read before it is sent");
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
    Ok(vec![
        ("the title".into(), s.title.clone()),
        ("the text".into(), s.text.clone()),
        (PATHS.into(), paths),
        ("the change's added lines".into(), added(&diff)),
    ])
}

/// The added lines of a `-U0` diff, read by its hunks' counts: a line that itself begins `++` is one too.
fn added(diff: &str) -> String {
    let mut out = String::new();
    let mut left = (0usize, 0usize);
    for l in diff.lines() {
        if left == (0, 0) {
            if let Some(h) = l.strip_prefix("@@ -") {
                let count = |s: &str| s.split_once(',').map_or(Some(1), |(_, n)| n.parse().ok());
                let mut it = h.split(' ');
                let (old, new) = (it.next().unwrap_or(""), it.next().unwrap_or(""));
                left = (
                    count(old).unwrap_or(0),
                    count(new.trim_start_matches('+')).unwrap_or(0),
                );
            }
            continue;
        }
        if let Some(t) = l.strip_prefix('+') {
            out.push_str(t);
            out.push('\n');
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
    fn every_added_line_is_read_whatever_it_begins_with() {
        let d = "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1 +1,3 @@\n-old\n+new\n+++ a line that looks like a header\n+@@ -9 +9 @@\n\
                 @@ -9,0 +12 @@ fn f()\n+last\n";
        assert_eq!(
            added(d),
            "new\n++ a line that looks like a header\n@@ -9 +9 @@\nlast\n"
        );
    }
}
