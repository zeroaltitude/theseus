//! `git.show` (the owner's amendment to #230, 2026-12-05: default safe tools for common looks): one revision, read.
//! A commit's header (its hash, parents, author, date and message) and its stat, with the diff when asked and
//! capped; or one file as it was at a revision, numbered and windowed as `fs.read` gives a file. It is what `git
//! show` and `git show REV:PATH` were run in a shell for, native through gitoxide as `git.diff` and `git.log` are.
//!
//! **Read the way `git.diff` reads.** It stays under the root that holds the call's path, never reads a path on
//! the floor (checked before the blob is touched, in history too), and says how many paths it left out. A merge is
//! shown against its first parent, and says so; a root commit against the empty tree. Renames are not detected.
//!
//! **Bounded, and it says where it stopped.** The stat covers 300 files and says how many more changed; the diff
//! stops at 40,000 characters, at a file's end, with the way to read on (`git_diff` of `PARENT..REV` and its paths);
//! one file's diff is cut at 8,000 characters with a line that says so; a file is read to 16 MiB, in a window of at
//! most 2,000 lines and 100,000 characters, with the footer `fs.read` gives and the offset to read on from.

use serde::Deserialize;
use serde_json::{json, Value};

use crate::git::{blob_text, file_diff, fmt_date, open, tree_blobs, NotShown, Repo};
use crate::{
    parse, sys, Access, Plan, Resource, Retry, Tool, ToolClass, ToolCtx, ToolFailure, ToolOutput,
};

/// The tool's canonical name.
pub const NAME: &str = "git.show";
/// Files whose +/- counts the stat gives.
const STAT_FILES: usize = 300;
/// Characters of diff in one call, and of one file's diff.
const DIFF_CHARS: usize = 40_000;
const FILE_DIFF_CHARS: usize = 8_000;
/// A commit message's lines and characters.
const MESSAGE_LINES: usize = 60;
const MESSAGE_CHARS: usize = 6_000;
/// A file at a revision: the lines a window gives by default and at most, and the bytes it is read to.
const LINES_DEFAULT: usize = 2_000;
const LINES_MAX: usize = 2_000;
const FILE_BYTES: u64 = crate::fs::MAX_FILE_BYTES;
/// The longest line a file's window shows, as `fs.read`'s.
const LINE_CHARS: usize = crate::fs::MAX_LINE_CHARS;
/// A path or a name shown, in characters.
const NAME_CHARS: usize = 240;
/// What a commit's stat and diff read of its changed files: a side of a file to this many bytes, and all the files of
/// one call to the other. Past either, the file is not counted and says why (a commit that imports a tree must not be
/// read whole into the daemon).
const BLOB_BYTES: u64 = 256 * 1024;
const READ_BYTES: u64 = 16 * 1024 * 1024;

pub struct Show;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ShowArgs {
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    rev: Option<String>,
    #[serde(default)]
    diff: bool,
    #[serde(default)]
    file: Option<String>,
    #[serde(default)]
    offset: Option<usize>,
    #[serde(default)]
    limit: Option<usize>,
}

impl ShowArgs {
    /// What a call may combine: a window and a file go together, a diff and a commit.
    fn checked(&self) -> Result<(), String> {
        if self.file.is_none() && (self.offset.is_some() || self.limit.is_some()) {
            return Err(
                "offset and limit are for `file`: name the file to read at the revision".into(),
            );
        }
        if self.file.is_some() && self.diff {
            return Err("diff is for a commit: with `file`, the file is what is shown".into());
        }
        if self.offset == Some(0) || self.limit.is_some_and(|n| n == 0 || n > LINES_MAX) {
            return Err(format!("offset is from 1, and limit is 1 to {LINES_MAX}"));
        }
        if self.file.as_deref().is_some_and(|f| f.trim().is_empty()) {
            return Err("file is empty: name a repository-relative path".into());
        }
        Ok(())
    }
}

impl Tool for Show {
    fn name(&self) -> &'static str {
        NAME
    }
    fn description(&self) -> &'static str {
        "One git revision, read: a commit's hash, parents, author, date and message, and its changed files with \
         +/- counts (`diff` adds the diff, capped); or `file` at that revision, numbered like fs_read, with \
         offset and limit. For `git show` and `git show REV:PATH`. A merge is shown against its first parent."
    }
    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": {"type": "string", "description": "A directory inside the repository. Default: the working directory."},
                "rev": {"type": "string", "description": "The revision: a hash, a branch, a tag, HEAD~2. Default HEAD."},
                "diff": {"type": "boolean", "description": "Add the commit's diff, capped. Default false: the stat alone."},
                "file": {"type": "string", "description": "A repository-relative path: show this file as it is at the revision, instead of the commit."},
                "offset": {"type": "integer", "minimum": 1, "description": "With file: the first line. Default 1."},
                "limit": {"type": "integer", "minimum": 1, "maximum": LINES_MAX, "description": "With file: lines to read. Default 2000."}
            },
            "additionalProperties": false
        })
    }
    fn class(&self) -> ToolClass {
        ToolClass::Read
    }
    fn retry(&self) -> Retry {
        Retry::SafeToRepeat
    }
    fn plan(&self, input: &Value, ctx: &ToolCtx) -> Result<Plan, String> {
        let a: ShowArgs = parse(input)?;
        a.checked()?;
        let dir = a
            .path
            .as_deref()
            .map(|p| ctx.resolve(p))
            .unwrap_or_else(|| ctx.cwd.clone());
        let rev = a.rev.as_deref().unwrap_or("HEAD");
        let summary = match &a.file {
            Some(f) => format!("git show {rev}:{f} in {}", dir.display()),
            None => format!("git show {rev} in {}", dir.display()),
        };
        Ok(Plan {
            summary,
            resources: vec![Resource {
                path: dir,
                access: Access::Read,
            }],
            ..Default::default()
        })
    }
    fn run(&self, input: &Value, ctx: &ToolCtx) -> Result<ToolOutput, ToolFailure> {
        let a: ShowArgs = parse(input).map_err(ToolFailure::new)?;
        a.checked().map_err(ToolFailure::refusal)?;
        let r = open(ctx, a.path.as_deref())?;
        let rev = a.rev.clone().unwrap_or_else(|| "HEAD".into());
        let commit = commit_of(&r, &rev)?;
        let out = match &a.file {
            Some(file) => file_at(ctx, &r, &commit, &rev, file, &a)?,
            None => commit_view(ctx, &r, &commit, &rev, a.diff)?,
        };
        Ok(ToolOutput {
            text: r
                .note()
                .into_iter()
                .chain([out.text])
                .collect::<Vec<_>>()
                .join("\n"),
            meta: out.meta,
        })
    }
    /// A file's window is cut like `fs.read`'s: at the last whole line, with the footer that names the offset.
    fn result_max_chars(&self) -> Option<usize> {
        Some(crate::fs_read_cap::FS_READ_MAX_CHARS)
    }
    fn rest(&self, _left_out: &str) -> String {
        "git_show of one file with an offset and a limit, or git_diff narrowed by paths, returns them".into()
    }
}

/// The commit a revision names.
fn commit_of<'r>(r: &'r Repo, rev: &str) -> Result<gix::Commit<'r>, ToolFailure> {
    let id = r
        .repo
        .rev_parse_single(rev)
        .map_err(|e| ToolFailure::refusal(format!("unknown revision {rev:?}: {e}")))?;
    id.object()
        .map_err(|e| ToolFailure::new(e.to_string()))?
        .peel_to_commit()
        .map_err(|e| ToolFailure::refusal(format!("{rev} is not a commit: {e}")))
}

/// A name or a path from the repository, as one line, cut through the call's cutter.
fn shown(ctx: &ToolCtx, s: &str) -> String {
    shown_n(ctx, s, NAME_CHARS)
}

/// [`shown`] to `max` characters.
fn shown_n(ctx: &ToolCtx, s: &str, max: usize) -> String {
    let one = sys::clean(s);
    let (head, cut) = ctx.cut.get().head(&one, max);
    format!("{head}{}", if cut { "…" } else { "" })
}

/// What a call gives: its words, and its meta.
struct Said {
    text: String,
    meta: Value,
}

// ---------------------------------------------------------------- a commit

fn commit_view(
    ctx: &ToolCtx,
    r: &Repo,
    commit: &gix::Commit<'_>,
    rev: &str,
    with_diff: bool,
) -> Result<Said, ToolFailure> {
    let parents: Vec<gix::ObjectId> = commit.parent_ids().map(|p| p.detach()).collect();
    let mut lines = header(ctx, commit, &parents);
    let (changes, not_shown) = changes_of(r, commit, parents.first().copied())?;
    let against = match parents.len() {
        0 => " (a root commit: against the empty tree)",
        1 => "",
        _ => " (a merge: against its first parent)",
    };
    let (rows, adds, dels, counted) = stat(ctx, &changes);
    let counts = format!(
        "{}{against}, +{adds} -{dels}",
        sys::count(changes.len() as u64, "file changed", "files changed")
    );
    lines.push(String::new());
    lines.push(counts);
    lines.extend(rows);
    if changes.len() > counted {
        lines.push(format!(
            "[the stat covers the first {counted} of {} files, in path order; git_diff of the revisions with paths narrows it]",
            changes.len()
        ));
    }
    let uncounted = changes
        .iter()
        .take(STAT_FILES)
        .filter(|c| c.unread.is_some())
        .count();
    if uncounted > 0 {
        lines.push(format!(
            "[{} not counted: a side over 256 KiB, or the call's 16 MiB read spent; git_show of the file at the revision reads it]",
            sys::count(uncounted as u64, "file was", "files were")
        ));
    }
    let mut diffed = 0;
    if with_diff {
        let (body, n) = diff_body(ctx, &changes);
        diffed = n;
        lines.push(String::new());
        lines.push(body);
        if n < changes.len() {
            let parent = parents.first().map_or("the empty tree".into(), |p| {
                p.to_hex_with_len(8).to_string()
            });
            lines.push(format!(
                "[the diff shows {n} of {} files; git_diff with rev {parent}..{} and paths reads the rest]",
                changes.len(),
                commit.id().to_hex_with_len(8)
            ));
        }
    }
    lines.extend(not_shown.line().map(|l| format!("[{l}]")));
    let mut meta = json!({
        "repo": r.wd.to_string_lossy(), "rev": rev, "commit": commit.id().to_string(),
        "parents": parents.len(), "files": changes.len(), "insertions": adds, "deletions": dels,
        "diffed": diffed, "not_counted": uncounted,
    });
    r.annotate(&mut meta, &not_shown);
    Ok(Said {
        text: lines.join("\n"),
        meta,
    })
}

/// The commit's header lines: hash, parents, who and when, and the message indented.
fn header(ctx: &ToolCtx, commit: &gix::Commit<'_>, parents: &[gix::ObjectId]) -> Vec<String> {
    let mut lines = vec![format!("commit {}", commit.id())];
    if !parents.is_empty() {
        let short: Vec<String> = parents
            .iter()
            .map(|p| p.to_hex_with_len(8).to_string())
            .collect();
        lines.push(format!("Parents: {}", short.join(" ")));
    }
    let who = |sig: Result<gix::actor::SignatureRef<'_>, _>| match sig {
        Ok(s) => (
            shown(ctx, &s.name.to_string()),
            s.time().map(|t| t.seconds).unwrap_or(0),
        ),
        Err(_) => ("?".to_string(), 0),
    };
    let (author, a_at) = who(commit.author());
    lines.push(format!("Author: {author}, {}", fmt_date(a_at)));
    let (committer, c_at) = who(commit.committer());
    if committer != author || c_at != a_at {
        lines.push(format!("Committer: {committer}, {}", fmt_date(c_at)));
    }
    lines.push(String::new());
    lines.extend(message_lines(ctx, commit));
    lines
}

/// The message, indented four, to its lines and characters, and said when cut.
fn message_lines(ctx: &ToolCtx, commit: &gix::Commit<'_>) -> Vec<String> {
    let raw = commit
        .message_raw()
        .map(|m| m.to_string())
        .unwrap_or_default();
    let text = raw.trim_end();
    let mut out = Vec::new();
    let (mut chars, mut cut) = (0usize, false);
    for (i, l) in text.lines().enumerate() {
        if i >= MESSAGE_LINES || chars + l.len() > MESSAGE_CHARS {
            cut = true;
            break;
        }
        chars += l.len();
        out.push(format!("    {}", shown_n(ctx, l, LINE_CHARS)));
    }
    if cut {
        out.push("    [the message is longer; it is cut here]".into());
    }
    out
}

/// One changed file: its path, and what it was and is (`None` for absent, text, or a binary).
struct Change {
    path: String,
    old: Option<Option<String>>,
    new: Option<Option<String>>,
    /// Why its blobs were not read, when they were not: then `old` and `new` say only which side there is.
    unread: Option<&'static str>,
}

/// The files that differ between the commit's tree and its first parent's (or the empty tree), paths the call may
/// read, in path order, with what was left out.
fn changes_of(
    r: &Repo,
    commit: &gix::Commit<'_>,
    parent: Option<gix::ObjectId>,
) -> Result<(Vec<Change>, NotShown), ToolFailure> {
    let pre = r.prefix.as_deref();
    let here = tree_blobs(&r.repo, &commit.id().to_string(), pre)?;
    let before = match parent {
        Some(p) => tree_blobs(&r.repo, &p.to_string(), pre)?,
        None => Default::default(),
    };
    let mut paths: Vec<&String> = here.keys().chain(before.keys()).collect();
    paths.sort();
    paths.dedup();
    let (mut out, mut not_shown) = (Vec::new(), NotShown::default());
    let mut budget = READ_BYTES;
    for p in paths {
        let (n, o) = (here.get(p), before.get(p));
        if n == o {
            continue;
        }
        if let Err(why) = r.check(p) {
            not_shown.add(p, why);
            continue;
        }
        // The stat and the diff cover the first `STAT_FILES` files: the rest are counted and never read.
        let change = match out.len() < STAT_FILES {
            true => read_change(&r.repo, p, o, n, &mut budget)?,
            false => unread(p, o, n, "past the stat"),
        };
        out.push(change);
    }
    Ok((out, not_shown))
}

/// A change whose blobs were not read, and why.
fn unread(
    path: &str,
    o: Option<&gix::ObjectId>,
    n: Option<&gix::ObjectId>,
    why: &'static str,
) -> Change {
    Change {
        path: path.to_string(),
        old: o.map(|_| None),
        new: n.map(|_| None),
        unread: Some(why),
    }
}

/// A changed file with its two sides read, when both fit what is left of the call's read budget and neither is over
/// `BLOB_BYTES` (sizes are asked of the object's header first): else neither is read, and why.
fn read_change(
    repo: &gix::Repository,
    path: &str,
    o: Option<&gix::ObjectId>,
    n: Option<&gix::ObjectId>,
    budget: &mut u64,
) -> Result<Change, ToolFailure> {
    let size = |id: Option<&gix::ObjectId>| -> Result<u64, ToolFailure> {
        id.map_or(Ok(0), |id| {
            repo.find_header(*id)
                .map(|h| h.size())
                .map_err(|e| ToolFailure::new(e.to_string()))
        })
    };
    let (so, sn) = (size(o)?, size(n)?);
    let why = if so.max(sn) > BLOB_BYTES {
        Some("a side is over 256 KiB")
    } else if so + sn > *budget {
        Some("the call's 16 MiB read limit is spent")
    } else {
        None
    };
    if let Some(why) = why {
        return Ok(unread(path, o, n, why));
    }
    *budget -= so + sn;
    let read = |id: Option<&gix::ObjectId>| -> Result<Option<Option<String>>, ToolFailure> {
        id.map(|id| blob_text(repo, *id)).transpose()
    };
    Ok(Change {
        path: path.to_string(),
        old: read(o)?,
        new: read(n)?,
        unread: None,
    })
}

/// The stat rows for the first `STAT_FILES` changes, their added and deleted lines, and how many were counted.
fn stat(ctx: &ToolCtx, changes: &[Change]) -> (Vec<String>, usize, usize, usize) {
    let (mut rows, mut adds, mut dels) = (Vec::new(), 0, 0);
    for c in changes.iter().take(STAT_FILES) {
        let p = shown(ctx, &c.path);
        let kind = match (&c.old, &c.new) {
            (None, _) => " (new)",
            (_, None) => " (deleted)",
            _ => "",
        };
        if let Some(why) = c.unread {
            rows.push(format!("{p} | not counted: {why}{kind}"));
            continue;
        }
        if matches!(c.old, Some(None)) || matches!(c.new, Some(None)) {
            rows.push(format!("{p} | binary{kind}"));
            continue;
        }
        let (_, a, d) = file_diff(
            &p,
            c.old.as_ref().map(|o| o.as_deref().unwrap_or("")),
            c.new.as_ref().map(|n| n.as_deref().unwrap_or("")),
            0,
        );
        adds += a;
        dels += d;
        rows.push(format!("{p} | +{a} -{d}{kind}"));
    }
    (rows, adds, dels, changes.len().min(STAT_FILES))
}

/// The diff, to its character cap, whole files first; and how many files it shows.
fn diff_body(ctx: &ToolCtx, changes: &[Change]) -> (String, usize) {
    let (mut out, mut shown_files) = (String::new(), 0);
    for c in changes.iter().take(STAT_FILES) {
        let p = shown(ctx, &c.path);
        let text = if let Some(why) = c.unread {
            format!("diff --git a/{p} b/{p}\n[not shown: {why}]\n")
        } else if matches!(c.old, Some(None)) || matches!(c.new, Some(None)) {
            format!("diff --git a/{p} b/{p}\nBinary files differ\n")
        } else {
            file_diff(
                &p,
                c.old.as_ref().map(|o| o.as_deref().unwrap_or("")),
                c.new.as_ref().map(|n| n.as_deref().unwrap_or("")),
                3,
            )
            .0
        };
        let text = cut_file(text);
        if shown_files > 0 && out.len() + text.len() > DIFF_CHARS {
            break;
        }
        out.push_str(&text);
        shown_files += 1;
    }
    (out.trim_end().to_string(), shown_files)
}

/// One file's diff to `FILE_DIFF_CHARS`, at a line, with a line that says it was cut.
fn cut_file(text: String) -> String {
    if text.len() <= FILE_DIFF_CHARS {
        return text;
    }
    let mut out = String::new();
    for l in text.lines() {
        if out.len() + l.len() + 1 > FILE_DIFF_CHARS {
            break;
        }
        out.push_str(l);
        out.push('\n');
    }
    out.push_str(&format!(
        "[this file's diff is cut at {FILE_DIFF_CHARS} characters; git_show of the file at the revision, with an offset, reads it]\n"
    ));
    out
}

// ---------------------------------------------------------------- a file at a revision

fn file_at(
    ctx: &ToolCtx,
    r: &Repo,
    commit: &gix::Commit<'_>,
    rev: &str,
    file: &str,
    a: &ShowArgs,
) -> Result<Said, ToolFailure> {
    let rel = file.trim_start_matches("./");
    if let Some(pre) = r.prefix.as_deref() {
        if !std::path::Path::new(rel).starts_with(pre) {
            return Err(ToolFailure::refusal(format!(
                "{} is outside {}, the part of the repository at {} that git_show reads",
                shown(ctx, rel),
                r.root.display(),
                r.wd.display()
            )));
        }
    }
    r.check(rel).map_err(|why| {
        ToolFailure::refusal(match why {
            crate::git::Out::Floor => format!(
                "{} is on the floor (Theseus's own state): git_show does not read it",
                shown(ctx, rel)
            ),
            crate::git::Out::Roots => {
                format!("{} is not under the roots git_show reads", shown(ctx, rel))
            }
        })
    })?;
    let tree = commit.tree().map_err(|e| ToolFailure::new(e.to_string()))?;
    let entry = tree
        .lookup_entry_by_path(rel)
        .map_err(|e| ToolFailure::new(e.to_string()))?
        .ok_or_else(|| {
            ToolFailure::refusal(format!(
                "{} is not in {rev} ({}): git_diff with stat lists what a revision changed",
                shown(ctx, rel),
                commit.id().to_hex_with_len(8)
            ))
        })?;
    let mode = entry.mode();
    if mode.is_tree() {
        return Err(ToolFailure::refusal(format!(
            "{} is a directory at {rev}: name a file in it",
            shown(ctx, rel)
        )));
    }
    if mode.is_commit() {
        return Err(ToolFailure::refusal(format!(
            "{} is a submodule at {rev}: its commit is {}",
            shown(ctx, rel),
            entry.object_id().to_hex_with_len(8)
        )));
    }
    let id = entry.object_id();
    let size = r
        .repo
        .find_header(id)
        .map_err(|e| ToolFailure::new(e.to_string()))?
        .size();
    if size > FILE_BYTES {
        return Err(ToolFailure::refusal(format!(
            "{} is {} at {rev}, over the {} git_show reads of a file: git_diff of the revisions with this path shows what changed in it",
            shown(ctx, rel),
            sys::size(size),
            sys::size(FILE_BYTES)
        )));
    }
    let data = r
        .repo
        .find_object(id)
        .map_err(|e| ToolFailure::new(e.to_string()))?
        .data
        .clone();
    let head = format!(
        "{} at {} ({})",
        shown(ctx, rel),
        shown(ctx, rev),
        commit.id().to_hex_with_len(8)
    );
    Ok(window(head, rel, &data, mode.is_link(), ctx, a))
}

/// A file's bytes as a numbered window, as `fs.read` gives one: the rows that fit, the last whole line, and the
/// footer that names the offset to read on from.
fn window(head: String, rel: &str, data: &[u8], link: bool, ctx: &ToolCtx, a: &ShowArgs) -> Said {
    let mut meta = json!({"file": rel, "bytes": data.len()});
    if link {
        let target = String::from_utf8_lossy(data);
        return Said {
            text: format!("{head}\na symbolic link to {}", shown(ctx, &target)),
            meta,
        };
    }
    if data.iter().take(8192).any(|b| *b == 0) {
        meta["binary"] = json!(true);
        let what =
            crate::magic::kind(data).map_or("a binary file".to_string(), |k| k.with_article());
        return Said {
            text: format!(
                "{head}\nis {what}, {} bytes; git_show returns text only",
                data.len()
            ),
            meta,
        };
    }
    let text = String::from_utf8_lossy(data);
    let lines: Vec<&str> = text.lines().collect();
    let total = lines.len();
    let from = a.offset.unwrap_or(1).max(1);
    let limit = a.limit.unwrap_or(LINES_DEFAULT);
    let mut out = format!("{head}\n");
    let mut room = crate::fs_read_cap::Room::new(ctx.max_read_bytes);
    let mut last = from.saturating_sub(1);
    for (i, line) in lines.iter().enumerate().skip(from - 1).take(limit) {
        // Cut through the call's cutter, which never falls inside a value the runtime knows (`fs.read` cuts plainly).
        let l = match ctx.cut.get().head(line, LINE_CHARS) {
            (head, true) => format!("{head}… [line truncated]"),
            (head, false) => head.to_string(),
        };
        let row = format!("{:>6}\t{l}\n", i + 1);
        if !room.takes(&row) {
            break;
        }
        out.push_str(&row);
        last = i + 1;
    }
    if total == 0 {
        out.push_str("(empty file)\n");
    } else if from > total {
        out = format!("{head}\n(offset {from} is past the end: the file has {total} lines)\n");
    } else if last < total {
        out.push_str(&format!(
            "[showing lines {from}-{last} of {total}; pass offset={} to read on]\n",
            last + 1
        ));
    }
    meta["lines_total"] = json!(total);
    meta["from"] = json!(from);
    meta["to"] = json!(last);
    Said { text: out, meta }
}
