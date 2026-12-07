//! The bounds on a fix's commit (issue 36), judged by code on that commit alone, before the gate
//! runs again. Each refusal has its bound's name (the `self.fix.refused` row's `bound`) and its own
//! words:
//!
//! - `size`: more lines (added and removed) or files than `[self_fix] lines` and `files`;
//! - `second`: a fix at this point of this branch was tried before ([`super::make`]);
//! - `guarded-path`: a path the join's keel table holds (`keel::classify`, the table itself, not a
//!   copy), or the loop's own judge ([`JUDGE`]): the loop does not repair its own judge;
//! - `tests`: a test that existed before the branch changed. Two readings, and either refuses:
//!   main's own keel guard run on the one commit (`keel::keel_guard`, `--base <before> --head
//!   <fix>`, as the join runs it on the branch), and the narrow rule, which needs no guard: the
//!   fix may not change a test file that is on the merge-base at all, nor remove or change an
//!   assertion or a test attribute, nor add `#[ignore]`, in any file that is on the merge-base;
//! - `history`: the tree's git state moved under the fixer ([`State`]): only the code commits.

use std::path::Path;

use anyhow::Result;

use crate::rsi::backlog::base_red;
use crate::rsi::join::keel;
use crate::rsi::tree::{Place, Tree};

/// The loop's own judge, which no fix may touch (beside every path the keel table holds).
pub const JUDGE: &[&str] = &[
    // Every script, the gate and the keel guard among them, and the lints the gate holds.
    "scripts/",
    "clippy.toml",
    // The fixer's own confinement and roles, the jail its commands run in, how a red is read
    // (the second look, the machine's fault), and what a builder is told.
    "crates/theseus-core/src/rsi/own_tree.rs",
    "crates/theseus-core/src/rsi/tree_git.rs",
    "crates/theseus-core/src/rsi/roles.rs",
    "crates/theseus-core/src/rsi/jail.rs",
    "crates/theseus-core/src/rsi/rerun.rs",
    // What waives a failure as main's, and what grants a base red's test as in scope (issue 80).
    "crates/theseus-core/src/rsi/base_red.rs",
    "crates/theseus-core/src/rsi/backlog/base_red.rs",
    "crates/theseus-core/src/rsi/infra.rs",
    "crates/theseus-core/src/rsi/backlog/brief.rs",
    "crates/theseus-core/src/rsi/join.rs",
    "crates/theseus-core/src/rsi/join/",
    "crates/theseus-core/src/rsi/pipeline.rs",
    "crates/theseus-core/src/rsi/pipeline/",
    "crates/theseus-core/src/rsi/pr.rs",
    "crates/theseus-core/src/rsi/pr_fix.rs",
    "crates/theseus-core/src/config/self_fix.rs",
];

/// A bound that refused a fix: its name and its words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub bound: &'static str,
    pub why: String,
}

impl Refusal {
    fn new(bound: &'static str, why: impl Into<String>) -> Self {
        Self {
            bound,
            why: why.into(),
        }
    }
}

/// One commit's change: each file with its lines added and removed, and its diff with no context.
#[derive(Debug, Clone, Default)]
pub struct Change {
    pub files: Vec<(String, u64, u64)>,
    pub diff: String,
}

impl Change {
    /// What `head` changed against `before`, read in `dir`.
    pub fn of(p: &Place, dir: &Path, before: &str, head: &str) -> Result<Self> {
        let range = format!("{before}..{head}");
        let stat = p.git_ok(dir, &["diff", "--numstat", "--no-renames", &range])?;
        let files = stat
            .lines()
            .filter_map(|l| {
                let mut f = l.splitn(3, '\t');
                let add = f.next()?.parse::<u64>().unwrap_or(0);
                let del = f.next()?.parse::<u64>().unwrap_or(0);
                Some((f.next()?.to_string(), add, del))
            })
            .collect();
        let diff = p.git_ok(dir, &["diff", "-U0", "--no-renames", &range])?;
        Ok(Self { files, diff })
    }

    /// Lines added and removed, together.
    pub fn lines(&self) -> u64 {
        self.files.iter().map(|(_, a, d)| a + d).sum()
    }

    pub fn paths(&self) -> Vec<String> {
        self.files.iter().map(|(p, _, _)| p.clone()).collect()
    }
}

/// (a) The size: at most `lines` changed lines and `files` files.
pub fn size(c: &Change, lines: u64, files: u64) -> Option<Refusal> {
    let (n, f) = (c.lines(), c.files.len() as u64);
    (n > lines || f > files).then(|| {
        Refusal::new(
            "size",
            format!(
                "the fix changed {n} lines in {f} files, and a fix may change at most {lines} \
                 lines in {files} files"
            ),
        )
    })
}

/// (c) A path the keel table holds, or the loop's own judge.
pub fn guarded(c: &Change) -> Option<Refusal> {
    let paths = c.paths();
    if let Some(h) = keel::classify(&paths, &c.diff).into_iter().next() {
        return Some(Refusal::new(
            "guarded-path",
            format!(
                "the fix touches what the keel holds for the owner ({}: {})",
                h.class, h.at
            ),
        ));
    }
    let judge = paths.iter().find(|p| {
        JUDGE
            .iter()
            .any(|j| p.as_str() == *j || (j.ends_with('/') && p.starts_with(j)))
    })?;
    Some(Refusal::new(
        "guarded-path",
        format!("the fix touches {judge}, which is the self loop's own judge"),
    ))
}

/// Whether `path` is a test file by its name: under a `tests` folder, or named as one.
pub fn is_test_file(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let mut dirs = path.split('/').rev().skip(1);
    dirs.any(|s| s == "tests" || s == "test" || s.starts_with("tests_"))
        || name == "tests.rs"
        || name.starts_with("tests_")
        || name.starts_with("test_")
        || name.ends_with("_test.rs")
        || name.ends_with("_tests.rs")
        || name.contains(".test.")
        || name.contains(".spec.")
}

/// Each line of a diff's hunks (its `@@` lines and the lines under them), with the file it is in: the old path (`a/`
/// left out) and the new (`b/` left out). A `---` or `+++` line is a header only between a `diff --git` line (or the
/// diff's start) and that file's first `@@`; under a hunk it is a removed or an added line whose own text begins `--`
/// or `++` (a line of SQL in a test's string), never a new file that turns the reading of the rest off.
fn body(diff: &str) -> Vec<(&str, &str, &str)> {
    let (mut out, mut old, mut new, mut header) = (Vec::new(), "", "", true);
    for l in diff.lines() {
        if l.starts_with("diff --git ") {
            (old, new, header) = ("", "", true);
        } else if !header {
            out.push((old, new, l));
        } else if let Some(f) = l.strip_prefix("--- ") {
            old = f.strip_prefix("a/").unwrap_or(f);
        } else if let Some(f) = l.strip_prefix("+++ ") {
            new = f.strip_prefix("b/").unwrap_or(f);
        } else if l.starts_with("@@ ") {
            header = false;
            out.push((old, new, l));
        }
    }
    out
}

/// The words of a line that is a test's check or its attribute: removing or changing one weakens
/// a test.
fn is_check(line: &str) -> bool {
    let l = line.trim();
    l.contains("assert")
        || l.starts_with("#[test")
        || l.starts_with("#[tokio::test")
        || l.contains("expect_err")
        || l.contains("should_panic")
}

/// (d) The narrow rule, on the fix's own diff (made from `before`): no test file that is on the
/// merge-base `base` is changed at all; in any file that is, no check is removed or changed and no
/// `#[ignore]` is added, and no line of a test that was in it on the merge-base is changed, nor a
/// line put right above one (`super::regions`). Files the branch itself added are the fixer's to
/// repair.
///
/// `scope` is the tests an item has in scope for editing (a base red's own, issue 80: `backlog::base_red`): the file of
/// such a test may change **only inside that one test function**, every hunk wholly in it ([`scoped_file`]), every line a
/// plain statement that names no value a check reads ([`plain_edit`]); nothing else of this rule is looser, and an
/// assertion changed or removed, an `#[ignore]`, and every other test are refused as before. That narrows a scoped edit;
/// it does not prove the test still tests anything, which only the review of the diff reads.
pub fn tests(
    p: &Place,
    dir: &Path,
    base: &str,
    before: &str,
    c: &Change,
    scope: &[(String, String)],
) -> Option<Refusal> {
    let existed: Vec<&str> = c
        .files
        .iter()
        .map(|(path, _, _)| path.as_str())
        .filter(|path| {
            p.git(dir, &["cat-file", "-e", &format!("{base}:{path}")])
                .is_ok_and(|o| o.status.success())
        })
        .collect();
    for path in &existed {
        if is_test_file(path) && !scoped_file(p, dir, base, before, c, path, scope) {
            return Some(Refusal::new(
                "tests",
                format!(
                    "the fix changes {path}, a test file that existed before the branch: a fix may \
                     not change a test the branch did not write"
                ),
            ));
        }
    }
    for (old, new, l) in body(&c.diff) {
        let file = if existed.contains(&new) { new } else { old };
        if l.starts_with("@@ ") || !existed.contains(&file) {
            continue;
        }
        let weakened = match l.as_bytes().first() {
            Some(b'-') => is_check(&l[1..]),
            Some(b'+') => l.contains("#[ignore"),
            _ => false,
        };
        if weakened {
            return Some(Refusal::new(
                "tests",
                format!(
                    "the fix weakens a test in {file}, which existed before the branch: {}",
                    crate::scrub::safe::head(l.trim(), 160).0
                ),
            ));
        }
    }
    inline(p, dir, base, before, c, &existed, scope)
}

/// Whether `path`, a test file on the merge-base, may change under `scope`: it is the file of a test the scope names,
/// and every hunk of the fix to it lies wholly inside that one test function and opens or closes no brace the old
/// lines did not. A helper, an import, a constant or a neighbour in the file is not the scope's.
fn scoped_file(
    p: &Place,
    dir: &Path,
    base: &str,
    before: &str,
    c: &Change,
    path: &str,
    scope: &[(String, String)],
) -> bool {
    if !base_red::allows_file(scope, path) {
        return false;
    }
    let show = |rev: &str| p.git_ok(dir, &["show", &format!("{rev}:{path}")]).ok();
    let (Some(was), Some(on_base)) = (show(before), show(base)) else {
        return false;
    };
    if !plain_edit(&c.diff, path, &format!("{was}\n{on_base}")) {
        return false;
    }
    let hunks = hunk_balances(&c.diff, path);
    let own = |name: &str| base_red::allows(scope, path, name);
    !hunks.is_empty()
        && super::regions::confined(
            &was,
            &on_base,
            &hunks
                .iter()
                .map(|(header, sound)| super::regions::Hunk {
                    header,
                    sound: *sound,
                })
                .collect::<Vec<_>>(),
            &own,
        )
}

/// The `@@` lines of `path`'s part of a `-U0` diff, each with whether its braces are sound: the lines it adds hold as
/// many as the lines it removes, and never close one they did not open (a hunk that ended the test early and began
/// other code would net to zero, and is refused by the second half).
fn hunk_balances<'a>(diff: &'a str, path: &str) -> Vec<(&'a str, bool)> {
    // (header, added so far, lowest the running count of the added lines reached, removed)
    let mut hunks: Vec<(&str, i64, i64, i64)> = Vec::new();
    for (old, _, l) in body(diff) {
        let on = old == path;
        if on && l.starts_with("@@ ") {
            hunks.push((l, 0, 0, 0));
        } else if let (true, Some(h), Some(b)) = (on, hunks.last_mut(), l.as_bytes().first()) {
            match b {
                b'+' => {
                    h.1 += super::regions::braces(&l[1..]);
                    h.2 = h.2.min(h.1);
                }
                b'-' => h.3 += super::regions::braces(&l[1..]),
                _ => {}
            }
        }
    }
    hunks
        .into_iter()
        .map(|(header, added, lowest, removed)| (header, added == removed && lowest >= 0))
        .collect()
}

/// The words a scoped edit may not add: control flow that can end or skip a test before its checks, an escape from the
/// process, and any brace or comment opener (a brace is a boundary, and a block comment hides one). What is left is a
/// plain statement: a path, a literal, a command, a setup call. A fix that needs more is the owner's to read.
const FAIL_OPEN: &[&str] = &[
    "return",
    "exit(",
    "abort(",
    "if ",
    "if(",
    "match ",
    "while ",
    "loop",
    "for ",
    "break",
    "continue",
    "?;",
    "fn ",
    "mod ",
    "#[",
    "#!",
    "/*",
    "*/",
    "{",
    "}",
    "unsafe",
    "macro_rules",
    "catch_unwind",
    "should_panic",
    "cfg(",
];

/// The words, as whole words of the code outside its strings, a scoped edit may not add or remove, beside
/// [`FAIL_OPEN`]: a `use` or an ` as ` can rename a macro or a function onto a check (`use std::dbg as assert_eq;`),
/// and the rest end the process or defer what follows (`std::process::exit (0)`, with the space `FAIL_OPEN` misses).
const FAIL_OPEN_WORDS: &[&str] = &[
    "use",
    "as",
    "extern",
    "async",
    "await",
    "return",
    "exit",
    "_exit",
    "abort",
    "if",
    "match",
    "while",
    "loop",
    "for",
    "break",
    "continue",
    "fn",
    "mod",
    "unsafe",
    "impl",
    "trait",
    "struct",
    "enum",
    "union",
    "type",
    "const",
    "static",
    "macro_rules",
    "catch_unwind",
    "set_hook",
    "should_panic",
    "cfg",
    "ignore",
];

/// `text` with the contents of its string literals left out, and its whole words. None when a string is not closed
/// on the line (a fix that opens one above a check and closes it below has made the check string data), or the line
/// opens a raw string or a raw identifier (`r"`, `r#`, `br"`, `cr"`), which no counting of quotes reads.
fn code_of(text: &str) -> Option<String> {
    let (mut out, mut in_str, mut esc, mut prev) = (String::new(), false, false, ' ');
    for c in text.chars() {
        if in_str {
            match (esc, c) {
                (true, _) => esc = false,
                (false, '\\') => esc = true,
                (false, '"') => {
                    in_str = false;
                    out.push('"');
                }
                _ => {}
            }
        } else {
            if prev == 'r' && (c == '"' || c == '#') {
                return None;
            }
            if c == '"' {
                in_str = true;
            }
            out.push(c);
        }
        prev = c;
    }
    (!in_str).then_some(out)
}

/// The whole words of `code`, each with the character before it and the one after it (spaces skipped).
fn words(code: &str) -> Vec<(char, &str, char)> {
    let b = code.as_bytes();
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let (mut out, mut i) = (Vec::new(), 0);
    while i < b.len() {
        if !word(b[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && word(b[i]) {
            i += 1;
        }
        if b[start].is_ascii_digit() {
            continue;
        }
        let before = code[..start].trim_end().chars().next_back().unwrap_or(' ');
        let after = code[i..].trim_start().chars().next().unwrap_or(' ');
        out.push((before, &code[start..i], after));
    }
    out
}

/// The names `file`'s checks read: each word of a check line ([`is_check`]) that is not a macro, a method, a field or
/// a path segment, nor a word of the language (`Some`, `None`, `true`, ...). A name a check calls is one (`ready` in
/// `assert!(ready())`: `let ready = fine;` would rebind it). A scoped edit that names one can rebind or change what a
/// check reads (`let output = ...` above `assert!(output.status.success())`).
fn checked_names(file: &str) -> Vec<String> {
    const LANGUAGE: &[&str] = &[
        "Some", "None", "Ok", "Err", "true", "false", "self", "Self", "crate", "super", "mut",
        "ref", "let", "in", "as", "_",
    ];
    let mut out: Vec<String> = Vec::new();
    for l in file
        .lines()
        .filter(|l| is_check(l) && !l.trim().starts_with("#["))
    {
        let code = code_of(l).unwrap_or_else(|| l.to_string());
        for (before, w, after) in words(&code) {
            let named = !matches!(before, '.' | ':')
                && !matches!(after, '!' | ':')
                && !LANGUAGE.contains(&w);
            if named && !out.iter().any(|o| o == w) {
                out.push(w.to_string());
            }
        }
    }
    out
}

/// Whether every line the fix adds to or removes from `path` is a plain statement (see [`FAIL_OPEN`]). A line of a
/// string literal that merely holds such a word is refused too: a fix that does that is read by the owner. Beside
/// those words, each line must close every string it opens and open no raw string, hold none of
/// [`FAIL_OPEN_WORDS`], no closure bar (`|`), and as many `(`/`[` as `)`/`]` (never closing one first), so it cannot
/// make the next line string data, a closure that is never called or a macro's ignored input
/// (`let _ = stringify!(` above a check); and it may not name a name `checks` read ([`checked_names`] of the file as it
/// was), so it cannot rebind or change what a check reads by that name.
///
/// This narrows what a fix can do; it does not prove the edited test still tests anything (an alias made before the
/// edit, a value one binding away from the check, a line of a multi-line string a check compares against, global
/// state, an environment variable can each still change what a check sees). A scoped edit is shown to
/// the reviewer as the edit of a test.
fn plain_edit(diff: &str, path: &str, checks: &str) -> bool {
    let checked = checked_names(checks);
    for (old, _, l) in body(diff) {
        if old != path || l.starts_with("@@ ") {
        } else if let Some(text) = l.strip_prefix(['+', '-']) {
            if FAIL_OPEN.iter().any(|w| text.contains(w)) {
                return false;
            }
            let Some(code) = code_of(text) else {
                return false;
            };
            let (mut depth, mut sound) = (0i64, true);
            for c in code.chars() {
                match c {
                    '(' | '[' => depth += 1,
                    ')' | ']' => depth -= 1,
                    '|' => sound = false,
                    _ => {}
                }
                sound &= depth >= 0;
            }
            if !sound || depth != 0 {
                return false;
            }
            if words(&code)
                .iter()
                .any(|(_, w, _)| FAIL_OPEN_WORDS.contains(w) || checked.iter().any(|n| n == w))
            {
                return false;
            }
        }
    }
    true
}

/// The region half of the narrow rule (`super::regions`), for each file on the merge-base.
fn inline(
    p: &Place,
    dir: &Path,
    base: &str,
    before: &str,
    c: &Change,
    existed: &[&str],
    scope: &[(String, String)],
) -> Option<Refusal> {
    let show = |rev: &str, path: &str| p.git_ok(dir, &["show", &format!("{rev}:{path}")]).ok();
    for path in existed.iter().filter(|f| f.ends_with(".rs")) {
        let hunks = hunks_of(&c.diff, path);
        if hunks.is_empty() {
            continue;
        }
        let (Some(was), Some(on_base)) = (show(before, path), show(base, path)) else {
            continue;
        };
        let checks = format!("{was}\n{on_base}");
        let own =
            |name: &str| base_red::allows(scope, path, name) && plain_edit(&c.diff, path, &checks);
        if let Some(r) = super::regions::touched_except(&was, &on_base, &hunks, &own) {
            return Some(Refusal::new(
                "tests",
                format!(
                    "the fix changes the test {} in {path} (lines {} to {}), which was there \
                     before the branch: a fix may not change a test the branch did not write",
                    r.name, r.start, r.end
                ),
            ));
        }
    }
    None
}

/// The `@@` lines of `path`'s part of a `-U0` diff.
fn hunks_of<'a>(diff: &'a str, path: &str) -> Vec<&'a str> {
    body(diff)
        .into_iter()
        .filter(|(old, _, l)| *old == path && l.starts_with("@@ "))
        .map(|(_, _, l)| l)
        .collect()
}

/// (d) Main's own keel guard on the fix's commit alone: any finding refuses it. A main with no
/// guard has nothing to say (the narrow rule still holds).
pub fn guard(p: &Place, dir: &Path, main: &str, before: &str, head: &str) -> Option<Refusal> {
    let hits = match keel::keel_guard(p, dir, main, before, head) {
        Ok(h) => h,
        Err(e) => {
            return Some(Refusal::new(
                "tests",
                format!("main's keel guard could not judge the fix: {e:#}"),
            ))
        }
    };
    // The guard's own lines: its summary first, then each finding; the finding is what is said.
    let first = hits.first()?.at.clone();
    let finding = hits
        .iter()
        .map(|h| h.at.trim())
        .find(|a| !a.starts_with("keel:"))
        .map_or(first, str::to_string);
    Some(Refusal::new(
        "tests",
        format!("main's keel guard found, in the fix alone: {finding}"),
    ))
}

/// The tree's git state the fixer must leave as it found it: its head, its branch and that
/// branch's ref, the stash, and no merge, rebase or pick under way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    head: String,
    branch: String,
    tip: String,
    stash: String,
    busy: Vec<String>,
}

impl State {
    pub fn of(p: &Place, t: &Tree) -> Result<Self> {
        let git = |args: &[&str]| p.git_ok(&t.dir, args).unwrap_or_default();
        let gitdir = git(&["rev-parse", "--absolute-git-dir"]);
        let busy = [
            "MERGE_HEAD",
            "CHERRY_PICK_HEAD",
            "REVERT_HEAD",
            "rebase-merge",
            "rebase-apply",
        ]
        .into_iter()
        .filter(|f| Path::new(&gitdir).join(f).exists())
        .map(str::to_string)
        .collect();
        Ok(Self {
            head: p.git_ok(&t.dir, &["rev-parse", "HEAD"])?,
            branch: git(&["symbolic-ref", "-q", "HEAD"]),
            tip: git(&[
                "rev-parse",
                "-q",
                "--verify",
                &format!("refs/heads/{}", t.branch),
            ]),
            stash: git(&["rev-parse", "-q", "--verify", "refs/stash"]),
            busy,
        })
    }

    /// (e) Why the fixer touched the history, or none.
    pub fn moved(&self, now: &Self) -> Option<Refusal> {
        let what = if self.head != now.head {
            "its head moved"
        } else if self.branch != now.branch {
            "its branch was switched"
        } else if self.tip != now.tip {
            "its branch was moved"
        } else if self.stash != now.stash {
            "the stash changed"
        } else if !now.busy.is_empty() {
            "a merge, rebase or pick was left under way"
        } else {
            return None;
        };
        Some(Refusal::new(
            "history",
            format!(
                "the fixer touched the branch's git state ({what}): only Theseus commits a fix"
            ),
        ))
    }
}
