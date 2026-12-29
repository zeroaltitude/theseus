//! `fs.grep`'s result budget (issue 136). A content search shows its matching lines up to
//! [`BUDGET_CHARS`] (about 5,000 tokens), and a search cut by the budget or by its default
//! `max_results` says its TRUE total of matching lines and files, counted to the end of its files
//! (within [`COUNT_WITHIN`]; past it, "at least"), and how to narrow it: the directory that holds
//! most of them, the extension most of them are in, a more exact pattern. An explicit
//! `max_results` keeps its meaning: the search stops there and says that more may match, and
//! its rows are not held to the budget (the caller asked for that many; the runtime's own result
//! cap still applies, as before the budget).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::grep_files::{Found, InFile, Missed, Search};

/// The most characters of rows a content result shows: about 5,000 tokens at four characters a
/// token. A 5k cap removes about half of what searches cost in the history the build read.
pub const BUDGET_CHARS: usize = 20_000;

/// How long the count of a cut search's true total may take.
pub(crate) const COUNT_WITHIN: Duration = Duration::from_secs(2);

/// The rows a content search shows, taken while the budget lasts.
#[derive(Default)]
pub(crate) struct Shown {
    pub lines: Vec<String>,
    chars: usize,
    /// Matching lines shown (context rows are not counted).
    pub hits: usize,
    /// Files with a matching line shown.
    pub files: usize,
    /// The budget cut the rows.
    pub cut: bool,
    /// The rows are not held to the budget: the search named its own `max_results`.
    pub unbounded: bool,
}

impl Shown {
    /// One file's rows (`path`'s), after a `--` when `sep` and rows came before.
    pub fn take(&mut self, path: &str, lines: Vec<String>, sep: bool) {
        if self.cut {
            return;
        }
        if sep && !self.lines.is_empty() {
            self.chars += 3;
            self.lines.push("--".into());
        }
        let mut any = false;
        for l in lines {
            let n = l.chars().count() + 1;
            if !self.unbounded && self.chars + n > BUDGET_CHARS {
                self.cut = true;
                break;
            }
            // A matching row is `path:N:text`; a context row `path-N-text`.
            if l.strip_prefix(path).is_some_and(|r| r.starts_with(':')) {
                self.hits += 1;
                any = true;
            }
            self.chars += n;
            self.lines.push(l);
        }
        self.files += usize::from(any);
    }
}

/// A search's total: its matching lines and files, each file's count, and whether the count
/// reached the end of the files.
pub(crate) struct Total {
    pub hits: usize,
    pub per_file: Vec<(String, usize)>,
    pub complete: bool,
}

/// Count the matching lines of every file in `files`, within `within`, on top of `per_file`'s, and how many files there
/// were: those past the time are walked and not opened. What could not be looked at whole goes to `missed`; the first
/// file is the one the search's cap fell in, of which `told` says what the search told already.
fn count(
    files: impl Iterator<Item = PathBuf>,
    s: &Search,
    within: Duration,
    mut per_file: Vec<(String, usize)>,
    (missed, told): (&mut Missed, &InFile),
) -> (Total, usize) {
    let t0 = Instant::now();
    let s = Search {
        content: false,
        ..s.clone()
    };
    let mut searcher = s.searcher();
    let mut hits: usize = per_file.iter().map(|(_, n)| n).sum();
    let (mut n, mut complete) = (0usize, true);
    for f in files {
        complete = complete && !(n % 16 == 0 && t0.elapsed() > within);
        let first = n == 0;
        n += 1;
        if !complete {
            continue;
        }
        match s.search(&mut searcher, &f, usize::MAX) {
            Found::Unread => missed.unread(|| f.display().to_string()),
            Found::Read(mut r) => {
                if first {
                    r.binary &= !told.binary;
                    r.pieces = r.pieces.saturating_sub(told.pieces);
                }
                missed.file(&r);
                complete = complete && !r.stopped;
                if r.hits > 0 {
                    hits += r.hits;
                    per_file.push((f.display().to_string(), r.hits));
                }
            }
        }
    }
    let total = Total {
        hits,
        per_file,
        complete,
    };
    (total, n)
}

/// A content search's total when it was cut (`shown`, for a content search), and how many files
/// `rest`, those the search never opened, holds. When the default cap stopped it, it is counted
/// to the end of them, from the file the cap fell in; else it is what the search found (complete
/// unless an explicit cap stopped it); `None` for an uncut search, or a cap given and no budget cut.
pub(crate) fn total(
    shown: Option<&Shown>,
    explicit: bool,
    capped: bool,
    (rest, s): (impl Iterator<Item = PathBuf>, &Search),
    (hits, files_hit): (usize, &[(PathBuf, usize)]),
    (missed, told): (&mut Missed, &InFile),
) -> (Option<Total>, usize) {
    let named = |f: &[(PathBuf, usize)]| -> Vec<(String, usize)> {
        f.iter()
            .map(|(p, n)| (p.display().to_string(), *n))
            .collect()
    };
    match (shown, files_hit.split_last()) {
        (Some(_), Some(((last, _), whole))) if capped && !explicit => {
            let files = std::iter::once(last.clone()).chain(rest);
            let (total, n) = count(files, s, COUNT_WITHIN, named(whole), (missed, told));
            (Some(total), n - 1)
        }
        (shown, _) => {
            let total = shown.filter(|s| s.cut).map(|_| Total {
                hits,
                per_file: named(files_hit),
                complete: !capped,
            });
            (total, rest.count())
        }
    }
}

/// A cut search's total in its meta (an uncut one, or one an explicit cap stopped, adds none).
pub(crate) fn meta(meta: &mut serde_json::Value, total: Option<&Total>) {
    if let Some(t) = total {
        meta["matching_lines_total"] = serde_json::json!(t.hits);
        meta["files_with_matches_total"] = serde_json::json!(t.per_file.len());
        meta["total_complete"] = serde_json::json!(t.complete);
    }
}

/// What a search's result ends with, past its rows.
pub(crate) struct Closing<'a> {
    pub shown: &'a Shown,
    pub explicit: bool,
    pub max: usize,
    /// `N files under /w searched` (a one-file search says `in /w/a.rs` instead).
    pub scope: String,
    pub walked: &'a str,
    pub base: &'a Path,
    pub pattern: &'a str,
    pub glob: bool,
}

impl Closing<'_> {
    /// `rows`, then `line` (the search's own scope line), or, for a cut search, its true total
    /// and what it shows in place of it (an explicit cap keeps its line and says the budget
    /// after it), and how to narrow it.
    pub fn close(&self, rows: &str, line: String, total: Option<&Total>) -> String {
        let Some(t) = total else {
            return format!("{rows}\n{line}");
        };
        let line = match self.explicit {
            false => {
                let scope = match self.base.is_file() {
                    true => format!("in {}", self.base.display()),
                    false => self.scope.clone(),
                };
                said(t, self.shown, self.max, &scope, self.walked)
            }
            true => format!(
                "{line}\n[shown: the first {} of these, cut at the result's budget of about \
                 5,000 tokens]",
                count_of(self.shown.hits, "matching line", "matching lines"),
            ),
        };
        let narrow = narrow(self.base, &t.per_file, self.pattern, self.glob);
        format!("{rows}\n{line}\n{narrow}")
    }
}

fn count_of(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The line that says a cut search's true total and what it shows. `searched` is the files under
/// the scope, `walked` the walk's own words (empty for one file).
pub(crate) fn said(total: &Total, shown: &Shown, max: usize, scope: &str, walked: &str) -> String {
    let at_least = if total.complete { "" } else { "at least " };
    let files = total.per_file.len();
    let why = match shown.cut {
        true => "cut at the result's budget of about 5,000 tokens".to_string(),
        false => format!("at most {max} rows by default (max_results)"),
    };
    let counted = match total.complete {
        true => String::new(),
        false => format!(
            "; the count stopped after {} s, so there are more",
            COUNT_WITHIN.as_secs()
        ),
    };
    format!(
        "[{at_least}{} in {at_least}{} ({scope}{walked}{counted}); shown: the first {} from {}, {why}]",
        count_of(total.hits, "matching line", "matching lines"),
        count_of(files, "file", "files"),
        count_of(shown.hits, "matching line", "matching lines"),
        count_of(shown.files, "file", "files"),
    )
}

/// How to narrow a cut search: the directory under `base` that holds most of its matches (when
/// they are in more than one), the extension most are in (when no glob was given and there are
/// several), and a more exact pattern.
pub(crate) fn narrow(
    base: &Path,
    per_file: &[(String, usize)],
    pattern: &str,
    glob: bool,
) -> String {
    let total: usize = per_file.iter().map(|(_, n)| n).sum();
    let mut ways = Vec::new();
    if let Some((dir, n)) = busiest_dir(base, per_file) {
        ways.push(format!(
            "path={} (it holds {n} of the {total})",
            base.join(dir).display()
        ));
    }
    if !glob {
        let mut by_ext: BTreeMap<String, usize> = BTreeMap::new();
        for (p, n) in per_file {
            let ext = Path::new(p)
                .extension()
                .map(|e| e.to_string_lossy().into_owned());
            if let Some(e) = ext {
                *by_ext.entry(e).or_default() += n;
            }
        }
        if by_ext.len() > 1 {
            if let Some((e, n)) = by_ext
                .iter()
                .max_by_key(|(e, n)| (**n, std::cmp::Reverse(*e)))
            {
                ways.push(format!("glob=*.{e} ({n} of them)"));
            }
        }
    }
    let word = !pattern.is_empty() && pattern.chars().all(|c| c.is_alphanumeric() || c == '_');
    ways.push(match word {
        true => format!(
            "a more exact pattern (\\b{pattern}\\b for the whole word, or its definition's form, \
             e.g. fn {pattern})"
        ),
        false => "a more exact pattern".into(),
    });
    format!("[narrow it: {}]", ways.join("; "))
}

/// The directory below `base`, as deep as one holds every match (to four levels), whose share is
/// the largest, when the matches are in more than one place.
fn busiest_dir(base: &Path, per_file: &[(String, usize)]) -> Option<(PathBuf, usize)> {
    let total: usize = per_file.iter().map(|(_, n)| n).sum();
    for depth in 1..=4 {
        let mut by_dir: BTreeMap<PathBuf, usize> = BTreeMap::new();
        for (p, n) in per_file {
            let rel = Path::new(p).strip_prefix(base).ok()?;
            let parts: Vec<_> = rel.components().collect();
            // A file directly in the directory is its own entry, not a directory.
            if parts.len() <= depth {
                *by_dir.entry(rel.to_path_buf()).or_default() += n;
                continue;
            }
            let dir: PathBuf = parts[..depth].iter().collect();
            *by_dir.entry(dir).or_default() += n;
        }
        let (dir, n) = by_dir
            .iter()
            .max_by_key(|(d, n)| (**n, std::cmp::Reverse((*d).clone())))?;
        if by_dir.len() > 1 {
            let is_dir = base.join(dir).is_dir();
            return (is_dir && *n < total).then(|| (dir.clone(), *n));
        }
        if !base.join(dir).is_dir() {
            return None;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_taken_while_the_budget_lasts_and_only_matches_count() {
        let mut s = Shown::default();
        let row = |n: usize, m: bool| {
            format!(
                "/w/a.rs{}{n}{}{}",
                if m { ':' } else { '-' },
                if m { ':' } else { '-' },
                "x".repeat(90)
            )
        };
        s.take(
            "/w/a.rs",
            vec![row(1, false), row(2, true), row(3, false)],
            true,
        );
        assert_eq!((s.hits, s.files, s.cut), (1, 1, false));
        let many: Vec<String> = (10..400).map(|n| row(n, true)).collect();
        s.take("/w/a.rs", many, true);
        assert!(s.cut);
        assert!(s.lines.iter().map(|l| l.chars().count() + 1).sum::<usize>() <= BUDGET_CHARS);
        assert_eq!(s.lines[3], "--", "a separator between groups when asked");
        let before = s.lines.len();
        s.take("/w/b.rs", vec![row(1, true)], false);
        assert_eq!(s.lines.len(), before, "nothing more once cut");
    }

    /// A default search past its 200 rows counts its true total and says how to narrow it; a
    /// search whose rows outgrow the budget is cut there, its total exact; an explicit
    /// max_results keeps its own words.
    #[test]
    fn a_cut_search_says_its_true_total_and_how_to_narrow_it() {
        use crate::Tool;
        let d = tempfile::tempdir().unwrap();
        let base = d.path().canonicalize().unwrap();
        std::fs::create_dir_all(base.join("deep/er")).unwrap();
        for i in 0..30 {
            let text: String = (0..10).map(|l| format!("needle {i} {l}\n")).collect();
            std::fs::write(base.join(format!("deep/er/f{i:02}.txt")), text).unwrap();
        }
        std::fs::write(base.join("top.md"), "needle up here\n").unwrap();
        let ctx = crate::ToolCtx::for_tests(&base);
        let out = crate::fs::Grep
            .run(&serde_json::json!({"pattern": "needle"}), &ctx)
            .unwrap();
        let tail: Vec<&str> = out.text.lines().rev().take(2).collect();
        assert!(
            tail[1].starts_with("[301 matching lines in 31 files (31 files under ")
                && tail[1].contains("; shown: the first 200 matching lines from ")
                && tail[1].ends_with(" files, at most 200 rows by default (max_results)]"),
            "{}",
            tail[1]
        );
        assert_eq!(
            tail[0],
            format!(
                "[narrow it: path={} (it holds 300 of the 301); glob=*.txt (300 of them); a more \
                 exact pattern (\\bneedle\\b for the whole word, or its definition's form, e.g. \
                 fn needle)]",
                base.join("deep").display()
            )
        );
        assert_eq!(out.meta["matching_lines_total"], 301);
        assert_eq!(out.meta["total_complete"], true);
        // Rows past the budget: 150 lines of 200 characters, cut near 20,000 characters.
        let long: String = (0..150)
            .map(|l| format!("wide {l} {}\n", "w".repeat(190)))
            .collect();
        std::fs::write(base.join("wide.txt"), long).unwrap();
        let out = crate::fs::Grep
            .run(&serde_json::json!({"pattern": "wide"}), &ctx)
            .unwrap();
        assert!(
            out.text.chars().count() < BUDGET_CHARS + 1_000,
            "{}",
            out.text.len()
        );
        assert_eq!(out.meta["budget_cut"], true);
        assert_eq!(out.meta["matching_lines_total"], 150);
        let line = out.text.lines().rev().nth(1).unwrap();
        assert!(
            line.starts_with("[150 matching lines in 1 file ("),
            "{line}"
        );
        assert!(
            line.contains("cut at the result's budget of about 5,000 tokens]"),
            "{line}"
        );
        // An explicit max_results: every row it asked for, not held to the budget (the runtime's
        // result cap still applies), and no total of the budget's.
        let out = crate::fs::Grep
            .run(
                &serde_json::json!({"pattern": "wide", "max_results": 1000}),
                &ctx,
            )
            .unwrap();
        assert_eq!(out.text.matches(":wide ").count(), 150, "{}", out.text);
        assert!(
            out.text.chars().count() > BUDGET_CHARS,
            "{}",
            out.text.len()
        );
        assert!(out.meta.get("matching_lines_total").is_none());
    }

    #[test]
    fn the_narrowing_names_the_busiest_directory_the_commonest_extension_and_a_word() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path();
        for dir in ["crates/core/src", "crates/tools/src", "docs"] {
            std::fs::create_dir_all(base.join(dir)).unwrap();
        }
        let p = |rel: &str| base.join(rel).display().to_string();
        let per = vec![
            (p("crates/core/src/a.rs"), 30),
            (p("crates/core/src/b.rs"), 20),
            (p("crates/tools/src/c.rs"), 10),
            (p("docs/d.md"), 5),
        ];
        let n = narrow(base, &per, "total", false);
        assert_eq!(
            n,
            format!(
                "[narrow it: path={} (it holds 60 of the 65); glob=*.rs (60 of them); a more exact \
                 pattern (\\btotal\\b for the whole word, or its definition's form, e.g. fn total)]",
                base.join("crates").display()
            )
        );
        // All under one directory: the narrowing goes down to where they part.
        let under = &per[..3];
        let n = narrow(base, under, "a.b", true);
        assert_eq!(
            n,
            format!(
                "[narrow it: path={} (it holds 50 of the 60); a more exact pattern]",
                base.join("crates/core").display()
            )
        );
    }
}
